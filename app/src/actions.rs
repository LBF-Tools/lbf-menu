// SPDX-License-Identifier: MIT
//! Reversible, per-user changes. Nothing here needs administrator rights:
//! * verbs: `LegacyDisable` in an HKCU override key (merged over HKLM by Windows);
//! * handlers: the CLSID in HKCU `Shell Extensions\Blocked`;
//! * Send To: the file is moved to a parking folder.
//!
//! The journal keeps for everything that was changed how it was before the first change. It is written before the change,
//! so that a crash in between leaves a record too many, which does no harm, and never one too few.

use crate::inventory::{BLOCKED, Entry, Kind, Places, State, verb_path};
use lbf_core::settings as cfg;
use lbf_i18n::tr;
use lbf_win::registry::{RegKey, View, delete_tree};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::{KEY_READ, KEY_WRITE};

const CLASSIC_MENU: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
/// Written into the list of blocked extensions, so that ours can be told from those of other programs.
const MARK: &str = "Disabled by LBF Menu";

/// Something that was changed, and how it was before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Change {
    /// `was`: the text of `LegacyDisable`, if it was there. `had_key`: the user's own key existed.
    Verb {
        key: String,
        had_key: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<String>,
    },
    /// `was`: the text in the list of blocked extensions, if it was there.
    Handler {
        clsid: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was: Option<String>,
    },
    SendTo {
        from: PathBuf,
        to: PathBuf,
    },
    ClassicMenu {
        was: bool,
    },
}

impl Change {
    fn same_target(&self, other: &Change) -> bool {
        match (self, other) {
            (Change::Verb { key: a, .. }, Change::Verb { key: b, .. }) => a.eq_ignore_ascii_case(b),
            (Change::Handler { clsid: a, .. }, Change::Handler { clsid: b, .. }) => a.eq_ignore_ascii_case(b),
            (Change::SendTo { to: a, .. }, Change::SendTo { to: b, .. }) => a == b,
            (Change::ClassicMenu { .. }, Change::ClassicMenu { .. }) => true,
            _ => false,
        }
    }

    /// The entry was switched on before the first change.
    fn was_enabled(&self) -> bool {
        match self {
            Change::Verb { was, .. } | Change::Handler { was, .. } => was.is_none(),
            Change::SendTo { .. } => true,
            Change::ClassicMenu { was } => *was,
        }
    }

    fn label(&self) -> String {
        match self {
            Change::Verb { key, .. } => key.rsplit('\\').next().unwrap_or(key).to_string(),
            Change::Handler { clsid, .. } => clsid.clone(),
            Change::SendTo { from, .. } => from.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            Change::ClassicMenu { .. } => "Windows 11".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub changes: Vec<Change>,
}

#[derive(Debug)]
pub struct Error(pub String);

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        Error(e.message())
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        // The text of Windows without Rust's English "(os error 5)".
        match e.raw_os_error() {
            Some(code) => windows::core::Error::from(windows::Win32::Foundation::WIN32_ERROR(code as u32).to_hresult()).into(),
            None => Error(e.to_string()),
        }
    }
}

/// What became of the entries [`Store::apply`] was given; those already in the wanted state are not counted.
#[derive(Debug, Default)]
pub struct Outcome {
    pub changed: usize,
    /// An extension was switched off: that counts everywhere it appears.
    pub handler_off: bool,
    pub needs_admin: Vec<String>,
    /// Name and reason.
    pub failed: Vec<(String, String)>,
}

/// Changes entries and remembers how they were.
pub struct Store {
    pub places: Places,
    pub file: PathBuf,
}

impl Store {
    /// The journal, and whether it was damaged. What can still be read of a damaged one is kept, and a copy of the file.
    /// One that exists but cannot be read is an error: writing a new one would lose it.
    pub fn load(&self) -> Result<(Journal, bool), Error> {
        let bytes = match std::fs::read(&self.file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(e) => return Err(e.into()),
        };
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(j) = toml::from_str(&text) {
            return Ok((j, false));
        }
        let changes = text.split("[[changes]]").skip(1).filter_map(|part| toml::from_str(part).ok()).collect();
        std::fs::write(self.file.with_extension("toml.broken"), &bytes)?;
        let j = Journal { changes };
        self.save(&j)?;
        Ok((j, true))
    }

    fn save(&self, j: &Journal) -> Result<(), Error> {
        Ok(cfg::save(&self.file, j)?)
    }

    /// How the target of `e` is now.
    fn before(&self, e: &Entry) -> Result<Change, Error> {
        Ok(match e.kind {
            Kind::Verb => {
                let key = verb_path(e.location, &e.key);
                let (root, path) = self.places.user(&key);
                let k = RegKey::open(root, &path)?;
                Change::Verb { key, had_key: k.is_some(), was: k.and_then(|k| text_if_there(&k, "LegacyDisable")) }
            }
            Kind::Handler => {
                let clsid = e.clsid.clone().unwrap_or_default();
                let (root, path) = self.places.user(BLOCKED);
                let was = RegKey::open(root, &path)?.and_then(|k| text_if_there(&k, &clsid));
                Change::Handler { clsid, was }
            }
            Kind::SendTo => {
                let file = e.file.clone().unwrap_or_default();
                let name = file.file_name().unwrap_or_default().to_os_string();
                if e.enabled() {
                    Change::SendTo { to: free_name(&self.places.parked.join(name)), from: file }
                } else {
                    Change::SendTo { from: self.places.send_to.join(name), to: file }
                }
            }
        })
    }

    /// Switches `entries` on or off for the current user. `Err`: nothing was changed, or the journal could not be written
    /// at the end.
    pub fn apply(&self, entries: &[Entry], enable: bool) -> Result<Outcome, Error> {
        let mut out = Outcome::default();
        let (mut j, _) = self.load()?;
        // The entry, how it was, and whether the journal knew that already.
        let mut todo: Vec<(&Entry, Change, bool)> = Vec::new();
        for e in entries {
            // The list on the screen may be old by now.
            match self.places.state(e) {
                None => out.failed.push((e.name.clone(), tr("gone"))),
                Some(s) if (s == State::Enabled) == enable => {}
                Some(State::DisabledMachine) => out.needs_admin.push(e.name.clone()),
                Some(_) => match self.before(e) {
                    Err(x) => out.failed.push((e.name.clone(), x.0)),
                    // The same extension in several places is one change.
                    Ok(now) if todo.iter().any(|(_, c, _)| c.same_target(&now)) => {}
                    Ok(now) => match j.changes.iter().find(|c| c.same_target(&now)) {
                        Some(c) => todo.push((e, c.clone(), true)),
                        None => {
                            j.changes.push(now.clone());
                            todo.push((e, now, false));
                        }
                    },
                },
            }
        }
        if todo.is_empty() {
            return Ok(out);
        }
        self.save(&j)?;
        for (e, before, known) in todo {
            let back = before.was_enabled() == enable;
            let r = if back { self.restore(&before) } else { self.switch(&before, enable) };
            // As it was before the first change, or not changed at all: nothing to undo.
            let done_with = if back { r.is_ok() } else { r.is_err() && !known };
            if done_with {
                j.changes.retain(|c| *c != before);
            }
            match r {
                Ok(()) => {
                    out.changed += 1;
                    out.handler_off |= !enable && e.kind == Kind::Handler;
                }
                Err(x) => out.failed.push((e.name.clone(), x.0)),
            }
        }
        self.save(&j)?;
        Ok(out)
    }

    /// Makes a change that is not simply the way back.
    fn switch(&self, c: &Change, enable: bool) -> Result<(), Error> {
        match c {
            Change::Verb { key, .. } => self.set_verb(key, (!enable).then_some("")),
            Change::Handler { clsid, .. } => self.set_blocked(clsid, (!enable).then_some(MARK)),
            Change::SendTo { from, to } => {
                std::fs::create_dir_all(to.parent().unwrap_or(&self.places.parked))?;
                move_file(from, to)
            }
            Change::ClassicMenu { .. } => self.write_classic_menu(enable),
        }
    }

    /// Puts the target of `c` back as it was.
    fn restore(&self, c: &Change) -> Result<(), Error> {
        match c {
            Change::Verb { key, had_key, was } => {
                self.set_verb(key, was.as_deref())?;
                if !had_key { self.delete_if_empty(key) } else { Ok(()) }
            }
            Change::Handler { clsid, was } => self.set_blocked(clsid, was.as_deref()),
            Change::SendTo { from, to } => {
                // A portable copy may have moved with its folder, or be used by somebody else.
                let here = self.places.parked.join(to.file_name().unwrap_or_default());
                let Some(file) = [to, &here].into_iter().find(|p| p.is_file()) else { return Ok(()) };
                let target =
                    if from.parent().is_some_and(Path::is_dir) { from.clone() } else { self.places.send_to.join(from.file_name().unwrap_or_default()) };
                move_file(file, &free_name(&target))
            }
            Change::ClassicMenu { was } => self.write_classic_menu(*was),
        }
    }

    fn set_verb(&self, key: &str, legacy: Option<&str>) -> Result<(), Error> {
        let (root, path) = self.places.user(key);
        match legacy {
            Some(text) => {
                let new = RegKey::open(root, &path)?.is_none();
                let r = RegKey::create(root, &path)?.set_string("LegacyDisable", text);
                if r.is_err() && new {
                    self.delete_if_empty(key)?;
                }
                Ok(r?)
            }
            None => match RegKey::open_with(root, &path, KEY_READ | KEY_WRITE, View::Default)? {
                Some(k) => Ok(k.delete_value("LegacyDisable")?),
                None => Ok(()),
            },
        }
    }

    fn delete_if_empty(&self, key: &str) -> Result<(), Error> {
        let (root, path) = self.places.user(key);
        let empty = RegKey::open(root, &path)?.is_some_and(|k| k.subkeys().is_empty() && k.value_names().is_empty());
        if empty { Ok(delete_tree(root, &path)?) } else { Ok(()) }
    }

    fn set_blocked(&self, clsid: &str, text: Option<&str>) -> Result<(), Error> {
        let (root, path) = self.places.user(BLOCKED);
        match text {
            Some(t) => Ok(RegKey::create(root, &path)?.set_string(clsid, t)?),
            None => match RegKey::open_with(root, &path, KEY_READ | KEY_WRITE, View::Default)? {
                Some(k) => Ok(k.delete_value(clsid)?),
                None => Ok(()),
            },
        }
    }

    /// Everything to take back: what the journal says, and what is ours without doubt although the journal lost it.
    fn undoable(&self) -> Result<Journal, Error> {
        let (mut j, _) = self.load()?;
        let mut more: Vec<Change> = Vec::new();
        for f in std::fs::read_dir(&self.places.parked).into_iter().flatten().flatten().filter(|f| f.path().is_file()) {
            more.push(Change::SendTo { from: self.places.send_to.join(f.file_name()), to: f.path() });
        }
        let (root, path) = self.places.user(BLOCKED);
        if let Some(k) = RegKey::open(root, &path)? {
            let ours = k.value_names().into_iter().filter(|n| k.get_string(n).ok().flatten().as_deref() == Some(MARK));
            more.extend(ours.map(|clsid| Change::Handler { clsid, was: None }));
        }
        more.retain(|m| !j.changes.iter().any(|c| c.same_target(m)));
        j.changes.extend(more);
        Ok(j)
    }

    pub fn anything_to_undo(&self) -> Result<bool, Error> {
        Ok(!self.undoable()?.changes.is_empty())
    }

    /// Puts everything back. Returns what did not work (name and reason); that stays in the journal.
    pub fn undo(&self) -> Result<Vec<(String, String)>, Error> {
        let j = self.undoable()?;
        let mut failed = Vec::new();
        let mut left = Journal::default();
        for c in j.changes {
            if let Err(e) = self.restore(&c) {
                failed.push((c.label(), e.0));
                left.changes.push(c);
            }
        }
        self.save(&left)?;
        Ok(failed)
    }

    /// Windows 11: the classic (full) context menu is shown by default.
    pub fn classic_menu(&self) -> bool {
        let (root, path) = self.places.user(&format!(r"{CLASSIC_MENU}\InprocServer32"));
        lbf_win::registry::read_string(root, &path, "").is_some()
    }

    pub fn set_classic_menu(&self, on: bool) -> Result<(), Error> {
        let (mut j, _) = self.load()?;
        if !j.changes.iter().any(|c| matches!(c, Change::ClassicMenu { .. })) {
            j.changes.push(Change::ClassicMenu { was: self.classic_menu() });
            self.save(&j)?;
        }
        self.write_classic_menu(on)?;
        j.changes.retain(|c| *c != Change::ClassicMenu { was: on });
        self.save(&j)
    }

    fn write_classic_menu(&self, on: bool) -> Result<(), Error> {
        if on {
            let (root, path) = self.places.user(&format!(r"{CLASSIC_MENU}\InprocServer32"));
            Ok(RegKey::create(root, &path)?.set_string("", "")?)
        } else {
            let (root, path) = self.places.user(CLASSIC_MENU);
            Ok(delete_tree(root, &path)?)
        }
    }
}

/// The text of a value; a value that is no text counts as an empty one, because only its presence matters to Explorer.
fn text_if_there(k: &RegKey, name: &str) -> Option<String> {
    k.has_value(name).then(|| k.get_string(name).ok().flatten().unwrap_or_default())
}

/// `path`, or `name (2).lnk` and so on if that is taken.
fn free_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut p = path.to_path_buf();
    let mut n = 2;
    while p.symlink_metadata().is_ok() {
        p = path.with_file_name(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    p
}

/// Moves a file, to another drive too. Never replaces one.
fn move_file(from: &Path, to: &Path) -> Result<(), Error> {
    use windows::Win32::Storage::FileSystem::{MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let (f, t) = (lbf_win::wide::wide_path(from), lbf_win::wide::wide_path(to));
    let (f, t) = (lbf_win::wide::pcwstr(&f), lbf_win::wide::pcwstr(&t));
    // SAFETY: both names end with a NUL and live across the call.
    Ok(unsafe { MoveFileExW(f, t, MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) }?)
}

/// Restarts Explorer so menu changes apply immediately.
pub fn restart_explorer() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let windir = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    // With its full path: a `taskkill.exe` next to this program is none of ours.
    let _ = std::process::Command::new(windir.join(r"System32\taskkill.exe")).args(["/f", "/im", "explorer.exe"]).creation_flags(CREATE_NO_WINDOW).status();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = std::process::Command::new(windir.join("explorer.exe")).spawn();
}

/// All tests work on `HKCU\Software\LBF Tools\Test\…` and temporary folders, never on real entries.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::{Location, scan};
    use lbf_win::registry::HKEY_CURRENT_USER;
    use std::sync::atomic::{AtomicU32, Ordering};

    const GUID: &str = "{0B1F0000-0000-4000-8000-00000000ABCD}";

    /// A scratch registry and scratch folders, deleted at the end.
    struct Scratch {
        key: String,
        dir: PathBuf,
        store: Store,
    }
    impl Scratch {
        fn new() -> Scratch {
            static N: AtomicU32 = AtomicU32::new(0);
            let id = format!("menu-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
            let key = format!(r"Software\LBF Tools\Test\{id}");
            let dir = std::env::temp_dir().join(format!("lbf-{id}"));
            let store = Store { places: Places::scratch(&key, &dir), file: dir.join("journal.toml") };
            std::fs::create_dir_all(&store.places.send_to).unwrap();
            Scratch { key, dir, store }
        }
        /// Sets a value for the user or the machine.
        fn set(&self, machine: bool, path: &str, name: &str, text: &str) {
            let (root, p) = if machine { self.store.places.machine(path) } else { self.store.places.user(path) };
            RegKey::create(root, &p).unwrap().set_string(name, text).unwrap();
        }
        fn verb(&self, machine: bool, class: &str, verb: &str) {
            self.set(machine, &format!(r"Software\Classes\{class}\shell\{verb}\command"), "", r#""C:\Gone\tool.exe" "%1""#);
        }
        fn handler(&self, class: &str, name: &str, clsid: &str) {
            self.set(true, &format!(r"Software\Classes\{class}\shellex\ContextMenuHandlers\{name}"), "", clsid);
        }
        fn find(&self, loc: Location, key: &str) -> Entry {
            scan(&self.store.places).into_iter().find(|e| e.location == loc && e.key == key).expect("listed")
        }
        /// Everything below the scratch key, to compare before and after.
        fn dump(&self) -> Vec<String> {
            fn walk(path: &str, out: &mut Vec<String>) {
                let k = RegKey::open(HKEY_CURRENT_USER, path).unwrap().unwrap();
                out.push(path.to_string());
                out.extend(k.value_names().iter().map(|n| format!("{path} : {n} = {:?}", k.get_string(n).unwrap())));
                for s in k.subkeys() {
                    walk(&format!(r"{path}\{s}"), out);
                }
            }
            let mut out = Vec::new();
            walk(&self.key, &mut out);
            out
        }
        fn send_to(&self, name: &str, text: &str) {
            std::fs::write(self.store.places.send_to.join(name), text).unwrap();
        }
        fn texts(dir: &Path) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap()).collect();
            v.sort();
            v
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = delete_tree(HKEY_CURRENT_USER, &self.key);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn the_same_name_in_several_places() {
        let s = Scratch::new();
        for (machine, class) in [(true, "*"), (true, "Directory"), (true, "Drive"), (false, "Drive"), (false, "Directory")] {
            s.verb(machine, class, "Tool");
        }
        s.verb(false, "*", "Mine");
        let before = s.dump();
        let e = s.find(Location::Folders, "Tool");
        assert_eq!(s.store.apply(&[e], false).unwrap().changed, 1);
        for (loc, state) in [(Location::AllFiles, State::Enabled), (Location::Folders, State::DisabledUser), (Location::Drives, State::Enabled)] {
            assert_eq!(s.find(loc, "Tool").state, state, "{loc:?}");
        }
        let all = [s.find(Location::AllFiles, "Tool"), s.find(Location::AllFiles, "Mine"), s.find(Location::Drives, "Tool")];
        assert_eq!(s.store.apply(&all, false).unwrap().changed, 3);
        assert_eq!(s.store.load().unwrap().0.changes.len(), 4);
        // One by one or all at once: everything is as before, and no key is left behind.
        assert_eq!(s.store.apply(&[s.find(Location::AllFiles, "Mine")], true).unwrap().changed, 1);
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(s.dump(), before);
        assert_eq!(s.store.load().unwrap().0, Journal::default());
    }

    #[test]
    fn a_list_that_is_old() {
        let s = Scratch::new();
        s.verb(true, "*", "A");
        s.verb(true, "*", "B");
        let (a, b) = (s.find(Location::AllFiles, "A"), s.find(Location::AllFiles, "B"));
        // Meanwhile another program switched A off, and B was uninstalled.
        s.set(false, r"Software\Classes\*\shell\A", "LegacyDisable", "theirs");
        delete_tree(HKEY_CURRENT_USER, &s.store.places.machine(r"Software\Classes\*\shell\B").1).unwrap();
        let out = s.store.apply(&[a, b], false).unwrap();
        assert_eq!((out.changed, out.failed.len()), (0, 1));
        assert!(!s.store.anything_to_undo().unwrap(), "what somebody else did is not ours to undo");
        assert!(RegKey::open(HKEY_CURRENT_USER, &s.store.places.user(r"Software\Classes\*\shell\B").1).unwrap().is_none(), "no entry without a program");
    }

    #[test]
    fn enabling_can_be_undone_too() {
        let s = Scratch::new();
        s.verb(true, "*", "A");
        s.set(false, r"Software\Classes\*\shell\A", "LegacyDisable", "theirs");
        s.handler("*", "H", GUID);
        s.set(false, BLOCKED, GUID, "their note");
        let before = s.dump();
        let both = [s.find(Location::AllFiles, "A"), s.find(Location::AllFiles, "H")];
        assert_eq!(s.store.apply(&both, true).unwrap().changed, 2);
        assert_ne!(s.dump(), before);
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(s.dump(), before);
        // The way back by hand is the same.
        let both = [s.find(Location::AllFiles, "A"), s.find(Location::AllFiles, "H")];
        s.store.apply(&both, true).unwrap();
        s.store.apply(&[s.find(Location::AllFiles, "A"), s.find(Location::AllFiles, "H")], false).unwrap();
        assert_eq!(s.dump(), before);
        assert!(!s.store.anything_to_undo().unwrap());
    }

    #[test]
    fn an_extension_in_several_places_is_one_change() {
        let s = Scratch::new();
        s.handler("*", "H", GUID);
        s.handler("Directory", "H", &GUID.to_lowercase());
        let both = [s.find(Location::AllFiles, "H"), s.find(Location::Folders, "H")];
        assert_eq!(s.store.apply(&both, false).unwrap().changed, 1);
        assert_eq!(s.find(Location::Folders, "H").state, State::DisabledUser);
        // Switched on from the other place, whose id is written in small letters.
        assert_eq!(s.store.apply(&[s.find(Location::Folders, "H")], true).unwrap().changed, 1);
        assert!(!s.store.anything_to_undo().unwrap());
        // Blocked for everybody: only an administrator can change that.
        s.set(true, BLOCKED, GUID, "");
        assert_eq!(s.store.apply(&[s.find(Location::AllFiles, "H")], true).unwrap().needs_admin, ["H"]);
    }

    /// Denies changes to a scratch key, or allows them again.
    fn lock(path: &str, on: bool) {
        use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
        use windows::Win32::System::Registry::{REG_SAM_FLAGS, RegSetKeySecurity};
        const WRITE_DAC: REG_SAM_FLAGS = REG_SAM_FLAGS(0x40000);
        let sddl = lbf_win::wide(if on { "D:P(A;;KRWD;;;WD)" } else { "D:P(A;;KA;;;WD)" });
        let k = RegKey::open_with(HKEY_CURRENT_USER, path, WRITE_DAC, View::Default).unwrap().unwrap();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a valid text; the small descriptor is left to the end of the test process.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(lbf_win::wide::pcwstr(&sddl), SDDL_REVISION_1, &mut sd, None).unwrap();
            RegSetKeySecurity(k.raw(), DACL_SECURITY_INFORMATION, sd).ok().unwrap();
        }
    }

    #[test]
    fn access_denied_changes_nothing_and_forgets_nothing() {
        let s = Scratch::new();
        s.verb(false, "*", "A");
        s.verb(false, "*", "B");
        let key = |v: &str| s.store.places.user(&verb_path(Location::AllFiles, v)).1;
        lock(&key("A"), true);
        let out = s.store.apply(&[s.find(Location::AllFiles, "A"), s.find(Location::AllFiles, "B")], false).unwrap();
        assert_eq!((out.changed, out.failed.len()), (1, 1), "the others are still changed");
        assert_eq!(s.store.load().unwrap().0.changes.len(), 1);
        lock(&key("A"), false);
        s.store.apply(&[s.find(Location::AllFiles, "A")], false).unwrap();
        // Undo that is refused stays in the journal and works later.
        lock(&key("A"), true);
        let failed = s.store.undo().unwrap();
        assert_eq!(failed.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["A"]);
        assert_eq!(s.find(Location::AllFiles, "B").state, State::Enabled);
        assert_eq!(s.find(Location::AllFiles, "A").state, State::DisabledUser);
        lock(&key("A"), false);
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(s.find(Location::AllFiles, "A").state, State::Enabled);
    }

    #[test]
    fn without_a_journal_nothing_is_changed() {
        let s = Scratch::new();
        s.verb(true, "*", "A");
        s.store.apply(&[s.find(Location::AllFiles, "A")], false).unwrap();
        let (saved, before) = (std::fs::read(&s.store.file).unwrap(), s.dump());
        // In use by another program: neither changed nor taken for an empty one.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&s.store.file).unwrap();
        assert!(s.store.apply(&[s.find(Location::AllFiles, "A")], true).is_err());
        assert!(s.store.undo().is_err());
        drop(held);
        assert_eq!((std::fs::read(&s.store.file).unwrap(), s.dump()), (saved, before));
        // It cannot be written: a folder is in the way.
        let s = Scratch::new();
        s.verb(true, "*", "A");
        std::fs::create_dir_all(s.dir.join("journal.toml.tmp")).unwrap();
        assert!(s.store.apply(&[s.find(Location::AllFiles, "A")], false).is_err());
        assert_eq!(s.find(Location::AllFiles, "A").state, State::Enabled);
    }

    #[test]
    fn a_crash_in_between_does_no_harm() {
        let s = Scratch::new();
        s.verb(true, "*", "A");
        s.verb(false, "*", "B");
        s.send_to("Tool.lnk", "mine");
        let before = s.dump();
        // The journal was written, the changes were not made.
        let changes = [("*", "A"), ("*", "B")].iter().map(|(_, v)| s.store.before(&s.find(Location::AllFiles, v)).unwrap());
        let mut j = Journal { changes: changes.collect() };
        j.changes.push(s.store.before(&s.find(Location::SendTo, "Tool.lnk")).unwrap());
        s.store.save(&j).unwrap();
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(s.dump(), before);
        assert_eq!(Scratch::texts(&s.store.places.send_to), ["mine"]);
        // Or the user simply goes on.
        s.store.save(&j).unwrap();
        let all = [s.find(Location::AllFiles, "A"), s.find(Location::AllFiles, "B"), s.find(Location::SendTo, "Tool.lnk")];
        assert_eq!(s.store.apply(&all, false).unwrap().changed, 3);
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(s.find(Location::AllFiles, "A").state, State::Enabled);
        assert_eq!(Scratch::texts(&s.store.places.send_to), ["mine"]);
    }

    #[test]
    fn a_damaged_journal() {
        let s = Scratch::new();
        for v in ["A", "B"] {
            s.verb(true, "*", v);
            s.store.apply(&[s.find(Location::AllFiles, v)], false).unwrap();
        }
        s.handler("*", "H", GUID);
        s.store.apply(&[s.find(Location::AllFiles, "H")], false).unwrap();
        s.send_to("Tool.lnk", "mine");
        s.store.apply(&[s.find(Location::SendTo, "Tool.lnk")], false).unwrap();
        // One record is broken: the others still count.
        let text = std::fs::read_to_string(&s.store.file).unwrap();
        std::fs::write(&s.store.file, text.replacen("had_key = false", "had_key = fal", 1)).unwrap();
        let (j, damaged) = s.store.load().unwrap();
        assert_eq!((j.changes.len(), damaged), (3, true));
        assert!(s.dir.join("journal.toml.broken").exists());
        // Nothing of it can be read: extensions and Send To items are found without it.
        std::fs::write(&s.store.file, vec![0u8; 300]).unwrap();
        assert_eq!(s.store.load().unwrap(), (Journal::default(), true));
        assert_eq!(s.store.load().unwrap(), (Journal::default(), false), "said once");
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(s.find(Location::AllFiles, "H").state, State::Enabled);
        assert_eq!(Scratch::texts(&s.store.places.send_to), ["mine"]);
        // Commands can be switched on one by one.
        let a = s.find(Location::AllFiles, "A");
        assert_eq!(a.state, State::DisabledUser);
        assert_eq!(s.store.apply(&[a], true).unwrap().changed, 1);
        assert_eq!(s.find(Location::AllFiles, "A").state, State::Enabled);
    }

    #[test]
    fn send_to_never_replaces_a_file() {
        let s = Scratch::new();
        let off = || s.store.apply(&[s.find(Location::SendTo, "Tool.lnk")], false).unwrap();
        s.send_to("Tool.lnk", "mine");
        assert_eq!(off().changed, 1);
        // The program puts its shortcut back; it is switched off again, and comes back once more.
        s.send_to("Tool.lnk", "second");
        assert_eq!(scan(&s.store.places).iter().filter(|e| e.key == "Tool.lnk").count(), 2);
        let on = scan(&s.store.places).into_iter().find(|e| e.key == "Tool.lnk" && e.enabled()).unwrap();
        assert_eq!(s.store.apply(&[on], false).unwrap().changed, 1);
        assert_eq!(Scratch::texts(&s.store.places.parked), ["mine", "second"]);
        s.send_to("Tool.lnk", "third");
        assert!(s.store.undo().unwrap().is_empty());
        assert_eq!(Scratch::texts(&s.store.places.send_to), ["mine", "second", "third"]);
        assert!(Scratch::texts(&s.store.places.parked).is_empty());
        assert!(!s.store.anything_to_undo().unwrap());
    }

    #[test]
    fn a_portable_copy_that_moved() {
        let s = Scratch::new();
        s.send_to("Tool.lnk", "mine");
        s.store.apply(&[s.find(Location::SendTo, "Tool.lnk")], false).unwrap();
        let mut places = s.store.places.clone();
        places.parked = s.dir.join("elsewhere");
        std::fs::rename(&s.store.places.parked, &places.parked).unwrap();
        let moved = Store { places, file: s.store.file.clone() };
        assert!(moved.undo().unwrap().is_empty());
        assert_eq!(Scratch::texts(&s.store.places.send_to), ["mine"]);
    }

    #[test]
    fn the_classic_menu_is_undone_too() {
        let s = Scratch::new();
        s.verb(true, "*", "A");
        s.store.set_classic_menu(true).unwrap();
        assert!(s.store.classic_menu() && s.store.anything_to_undo().unwrap());
        s.store.set_classic_menu(false).unwrap();
        assert!(!s.store.classic_menu() && !s.store.anything_to_undo().unwrap());
        s.store.set_classic_menu(true).unwrap();
        assert!(s.store.undo().unwrap().is_empty());
        assert!(!s.store.classic_menu());
    }

    #[test]
    fn odd_entries_are_shown() {
        let s = Scratch::new();
        let classes = r"Software\Classes\*\shell";
        s.set(true, &format!(r"{classes}\گزینهٔ من 日本 \u{{1F600}} & «x»"), "", "");
        s.set(true, &format!(r"{classes}\Broken"), "MUIVerb", r"@C:\Gone\gone.dll,-12");
        s.set(true, &format!(r"{classes}\Blank"), "", "   ");
        s.set(true, &format!(r"{classes}\Sub"), "SubCommands", "");
        s.set(true, &format!(r"{classes}\{}", "n".repeat(255)), "", &"long ".repeat(5000));
        s.set(true, &format!(r"{classes}\EmptyCommand\command"), "", "");
        s.set(true, &format!(r"{classes}\Quote\command"), "", "\"");
        s.set(true, r"Software\Classes\Directory\shellex\ContextMenuHandlers\Odd", "", "not an id");
        s.handler("Directory", GUID, "");
        s.set(true, &format!(r"Software\Classes\CLSID\{GUID}\InprocServer32"), "", "mscoree.dll");
        s.set(true, &format!(r"Software\Classes\CLSID\{GUID}\InprocServer32"), "CodeBase", "file:///C:/Gone/their menu.dll");
        let list = scan(&s.store.places);
        assert_eq!(list.len(), 8);
        assert!(list.iter().all(|e| !e.name.trim().is_empty()));
        let name = |key: &str| list.iter().find(|e| e.key == key).unwrap().name.clone();
        assert_eq!((name("Broken"), name("Blank")), ("Broken".into(), "Blank".into()));
        let net = list.iter().find(|e| e.key == GUID).unwrap();
        assert_eq!((net.source.as_str(), net.windows), (r"C:\Gone\their menu.dll", false));
        // Each of them can be switched off and on again.
        let before = s.dump();
        assert_eq!(s.store.apply(&list, false).unwrap().changed, 8);
        assert!(scan(&s.store.places).iter().all(|e| e.state == State::DisabledUser));
        assert_eq!(s.store.apply(&scan(&s.store.places), true).unwrap().changed, 8);
        assert_eq!(
            s.dump().iter().filter(|l| l.contains(r"\machine")).collect::<Vec<_>>(),
            before.iter().filter(|l| l.contains(r"\machine")).collect::<Vec<_>>()
        );
        assert!(!s.dump().iter().any(|l| l.contains("LegacyDisable")));
    }
}
