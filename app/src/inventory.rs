// SPDX-License-Identifier: MIT
//! Reads the classic context-menu entries of the user and the machine, merged like `HKEY_CLASSES_ROOT`
//! merges them, plus the user's Send To folder.

use lbf_win::fileinfo::{expand_env, load_indirect_string, program_from_command, version_string};
use lbf_win::registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RegKey};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";

/// Where entries are read and changed: the real registry and folders, or scratch ones in tests.
#[derive(Debug, Clone)]
pub struct Places {
    /// Put before every per-user path (empty: the real registry).
    user: String,
    /// The same for the machine's part; then it lies in `HKEY_CURRENT_USER` too. `None`: the real `HKEY_LOCAL_MACHINE`.
    machine: Option<String>,
    pub send_to: PathBuf,
    /// Where Send To items that are switched off are kept.
    pub parked: PathBuf,
}

impl Places {
    pub fn real(data_dir: &Path) -> Places {
        let send_to = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\SendTo");
        Places { user: String::new(), machine: None, send_to, parked: data_dir.join("sendto-disabled") }
    }

    /// Everything below one scratch key and one scratch folder.
    #[cfg(test)]
    pub fn scratch(key: &str, dir: &Path) -> Places {
        Places { user: format!(r"{key}\user\"), machine: Some(format!(r"{key}\machine\")), send_to: dir.join("sendto"), parked: dir.join("parked") }
    }

    pub fn user(&self, path: &str) -> (HKEY, String) {
        (HKEY_CURRENT_USER, format!("{}{path}", self.user))
    }

    pub fn machine(&self, path: &str) -> (HKEY, String) {
        match &self.machine {
            Some(prefix) => (HKEY_CURRENT_USER, format!("{prefix}{path}")),
            None => (HKEY_LOCAL_MACHINE, path.to_string()),
        }
    }

    fn merged(&self, path: &str) -> Merged {
        Merged([self.user(path), self.machine(path)].iter().filter_map(|(root, p)| RegKey::open(*root, p).ok().flatten()).collect())
    }

    /// The state of `e` now, which may differ from the list on the screen. `None`: the entry is gone.
    pub fn state(&self, e: &Entry) -> Option<State> {
        match e.kind {
            Kind::Verb => {
                let path = verb_path(e.location, &e.key);
                self.merged(&path).exists().then(|| self.verb_state(&path))
            }
            Kind::Handler => {
                let path = format!(r"Software\Classes\{}\shellex\ContextMenuHandlers\{}", e.location.root(), e.key);
                self.merged(&path).exists().then(|| self.handler_state(e.clsid.as_deref().unwrap_or_default()))
            }
            Kind::SendTo => e.file.as_ref().filter(|f| f.exists()).map(|_| e.state),
        }
    }

    /// Defined for this user only, not for everybody.
    fn only_user(&self, path: &str) -> bool {
        let exists = |(root, p): (HKEY, String)| RegKey::open(root, &p).ok().flatten().is_some();
        exists(self.user(path)) && !exists(self.machine(path))
    }

    fn verb_state(&self, path: &str) -> State {
        let has = |(root, p): (HKEY, String)| RegKey::open(root, &p).ok().flatten().is_some_and(|k| k.has_value("LegacyDisable"));
        if has(self.machine(path)) {
            State::DisabledMachine
        } else if has(self.user(path)) {
            State::DisabledUser
        } else {
            State::Enabled
        }
    }

    fn handler_state(&self, clsid: &str) -> State {
        let has = |(root, p): (HKEY, String)| RegKey::open(root, &p).ok().flatten().is_some_and(|k| k.has_value(clsid));
        if has(self.machine(BLOCKED)) {
            State::DisabledMachine
        } else if has(self.user(BLOCKED)) {
            State::DisabledUser
        } else {
            State::Enabled
        }
    }
}

/// One key as programs see it below `HKEY_CLASSES_ROOT`: the user's values first, then the machine's.
struct Merged(Vec<RegKey>);

impl Merged {
    fn exists(&self) -> bool {
        !self.0.is_empty()
    }
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|k| k.has_value(name))
    }
    fn get(&self, name: &str) -> Option<String> {
        self.0.iter().find(|k| k.has_value(name))?.get_string(name).ok().flatten()
    }
    fn subkeys(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for name in self.0.iter().flat_map(|k| k.subkeys()) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
        out
    }
}

/// The key of a command, below the user's or the machine's root.
pub fn verb_path(loc: Location, verb: &str) -> String {
    format!(r"Software\Classes\{}\shell\{verb}", loc.root())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Location {
    AllFiles,
    AllObjects,
    Folders,
    FolderBackground,
    Drives,
    Desktop,
    SendTo,
}

impl Location {
    pub const REGISTRY: [Location; 6] =
        [Location::AllFiles, Location::AllObjects, Location::Folders, Location::FolderBackground, Location::Drives, Location::Desktop];

    /// Class key under `HKCR`.
    pub fn root(self) -> &'static str {
        match self {
            Location::AllFiles => "*",
            Location::AllObjects => "AllFilesystemObjects",
            Location::Folders => "Directory",
            Location::FolderBackground => r"Directory\Background",
            Location::Drives => "Drive",
            Location::Desktop => "DesktopBackground",
            Location::SendTo => "",
        }
    }

    /// Fluent id of the location's display name.
    pub fn label_id(self) -> &'static str {
        match self {
            Location::AllFiles => "loc-all-files",
            Location::AllObjects => "loc-all-objects",
            Location::Folders => "loc-folders",
            Location::FolderBackground => "loc-folder-background",
            Location::Drives => "loc-drives",
            Location::Desktop => "loc-desktop",
            Location::SendTo => "loc-send-to",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// Static verb (`shell\<verb>`).
    Verb,
    /// COM context-menu handler (`shellex\ContextMenuHandlers\<name>`).
    Handler,
    /// A file in the Send To folder.
    SendTo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Enabled,
    /// Disabled for the current user (reversible here).
    DisabledUser,
    /// Disabled machine-wide (needs an administrator to re-enable).
    DisabledMachine,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub location: Location,
    pub kind: Kind,
    /// Verb key, handler key or Send To file name.
    pub key: String,
    pub name: String,
    /// Command line, DLL path or file path.
    pub source: String,
    pub company: String,
    pub clsid: Option<String>,
    pub state: State,
    /// Defined only under HKCU (user-installed).
    pub user_only: bool,
    /// Belongs to Windows itself.
    pub windows: bool,
    /// Full path of a Send To item (enabled or parked).
    pub file: Option<PathBuf>,
}

impl Entry {
    pub fn enabled(&self) -> bool {
        self.state == State::Enabled
    }
}

fn clean_label(s: &str) -> String {
    // Drop mnemonic ampersands ("&Open" → "Open"), keep literal "&&".
    s.replace("&&", "\u{0}").replace('&', "").replace('\u{0}', "&").trim().to_string()
}

fn is_guid(s: &str) -> bool {
    s.len() == 38 && s.starts_with('{') && s.ends_with('}')
}

/// Cache of company names per program path (version resources are slow-ish to read).
#[derive(Default)]
struct Companies(HashMap<PathBuf, String>);
impl Companies {
    fn get(&mut self, p: Option<&Path>) -> String {
        let Some(p) = p else { return String::new() };
        self.0.entry(p.to_path_buf()).or_insert_with(|| version_string(p, "CompanyName").unwrap_or_default()).clone()
    }
}

fn windows_dir() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
}

/// `path` lies in a folder of Windows: the Windows folder (a name without a folder is looked up there too), or one like
/// `Program Files\Windows Defender`.
fn in_windows(path: &Path) -> bool {
    let p = path.to_string_lossy().to_lowercase();
    let below = |dir: String| p.starts_with(&dir.to_lowercase());
    !p.contains('\\') || below(format!(r"{}\", windows_dir())) || std::env::var("ProgramFiles").is_ok_and(|d| below(format!(r"{d}\Windows ")))
}

/// The first full path in a command line that is not in the Windows folder: `rundll32.exe`, `cmd.exe` and the like only
/// run what another program brought.
fn outside_windows(command: &str) -> Option<PathBuf> {
    let c = expand_env(command);
    c.match_indices(":\\").find_map(|(i, _)| {
        let start = i.checked_sub(1).filter(|&s| c.as_bytes()[s].is_ascii_alphabetic())?;
        let rest = c[start..].split('"').next()?;
        let p = program_from_command(rest)?;
        (!in_windows(&p)).then_some(p)
    })
}

/// Name and library of a COM class.
fn clsid_info(places: &Places, clsid: &str) -> (String, Option<PathBuf>) {
    let base = format!(r"Software\Classes\CLSID\{clsid}");
    let name = places.merged(&base).get("").map(|s| load_indirect_string(&s)).unwrap_or_default();
    let server = places.merged(&format!(r"{base}\InprocServer32"));
    let dll = server.get("").filter(|s| !s.trim().is_empty()).map(|s| PathBuf::from(expand_env(s.trim().trim_matches('"'))));
    // Extensions written in .NET all name the .NET loader; the library itself is in `CodeBase`.
    if dll.as_ref().and_then(|d| d.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("mscoree.dll"))
        && let Some(code) = server.get("CodeBase")
    {
        return (name, Some(PathBuf::from(code.trim_start_matches("file:///").replace('/', "\\"))));
    }
    (name, dll)
}

fn scan_verbs(places: &Places, loc: Location, companies: &mut Companies, out: &mut Vec<Entry>) {
    for verb in places.merged(&format!(r"Software\Classes\{}\shell", loc.root())).subkeys() {
        let path = verb_path(loc, &verb);
        let v = places.merged(&path);
        if !v.exists() || v.has("ProgrammaticAccessOnly") {
            continue;
        }
        // A text whose resource cannot be read (the program is gone) stays "@file,-1": the key says more than that.
        let name = ["MUIVerb", ""]
            .iter()
            .filter_map(|n| v.get(n))
            .map(|s| clean_label(&load_indirect_string(&s)))
            .find(|s| !s.is_empty() && !s.starts_with('@'))
            .unwrap_or_else(|| verb.clone());
        let command = places.merged(&format!(r"{path}\command"));
        let mut source = command.get("").unwrap_or_default();
        let mut program = program_from_command(&source).filter(|_| !source.trim().is_empty());
        if program.as_deref().is_some_and(in_windows) {
            program = outside_windows(&source).or(program);
        }
        let clsid = v.get("ExplorerCommandHandler").or_else(|| command.get("DelegateExecute")).filter(|s| is_guid(s));
        if let Some(c) = clsid.as_ref().filter(|_| source.trim().is_empty()) {
            program = clsid_info(places, c).1;
            source = program.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| c.clone());
        }
        if source.is_empty() && (v.has("SubCommands") || v.has("ExtendedSubCommandsKey")) {
            source = lbf_i18n::tr("submenu");
        }
        let user_only = places.only_user(&path);
        let company = companies.get(program.as_deref());
        out.push(Entry {
            location: loc,
            kind: Kind::Verb,
            name,
            windows: !user_only && is_windows(&company, program.as_deref()),
            company,
            source,
            clsid,
            state: places.verb_state(&path),
            user_only,
            file: None,
            key: verb,
        });
    }
}

/// Made by Microsoft and part of Windows: other programs of Microsoft are programs like any other.
fn is_windows(company: &str, program: Option<&Path>) -> bool {
    company.starts_with("Microsoft") && program.is_some_and(in_windows)
}

fn scan_handlers(places: &Places, loc: Location, companies: &mut Companies, out: &mut Vec<Entry>) {
    let base = format!(r"Software\Classes\{}\shellex\ContextMenuHandlers", loc.root());
    for name in places.merged(&base).subkeys() {
        let path = format!(r"{base}\{name}");
        let default = places.merged(&path).get("").unwrap_or_default();
        let clsid = if is_guid(&default) {
            default
        } else if is_guid(&name) {
            name.clone()
        } else {
            continue;
        };
        let (friendly, dll) = clsid_info(places, &clsid);
        let display = if is_guid(&name) && !friendly.trim().is_empty() && !friendly.starts_with('@') { friendly } else { name.clone() };
        let user_only = places.only_user(&path);
        let company = companies.get(dll.as_deref());
        out.push(Entry {
            location: loc,
            kind: Kind::Handler,
            key: name,
            name: display,
            source: dll.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            windows: !user_only && is_windows(&company, dll.as_deref()),
            company,
            state: places.handler_state(&clsid),
            clsid: Some(clsid),
            user_only,
            file: None,
        });
    }
}

fn scan_send_to(places: &Places, out: &mut Vec<Entry>) {
    for (dir, state) in [(&places.send_to, State::Enabled), (&places.parked, State::DisabledUser)] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().into_owned();
            if fname.eq_ignore_ascii_case("desktop.ini") || p.is_dir() {
                continue;
            }
            let display = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| fname.clone());
            out.push(Entry {
                location: Location::SendTo,
                kind: Kind::SendTo,
                key: fname,
                name: display,
                source: p.display().to_string(),
                company: String::new(),
                clsid: None,
                state,
                user_only: true,
                windows: false,
                file: Some(p),
            });
        }
    }
}

/// Scans everything.
pub fn scan(places: &Places) -> Vec<Entry> {
    let mut companies = Companies::default();
    let mut out = Vec::new();
    for loc in Location::REGISTRY {
        scan_verbs(places, loc, &mut companies, &mut out);
        scan_handlers(places, loc, &mut companies, &mut out);
    }
    scan_send_to(places, &mut out);
    out.sort_by(|a, b| a.location.cmp(&b.location).then_with(|| lbf_text::natural_cmp(&a.name, &b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lbf_win::registry::HKEY_CLASSES_ROOT;

    #[test]
    fn labels() {
        assert_eq!(clean_label("&Open with Code"), "Open with Code");
        assert_eq!(clean_label("Save && Quit"), "Save & Quit");
    }

    /// Only reads. The entries of this PC are the same as in the merged view of Windows.
    #[test]
    fn finds_the_same_as_windows() {
        let places = Places::real(&std::env::temp_dir().join("lbf-menu-test-none"));
        let entries = scan(&places);
        assert!(!entries.is_empty(), "a Windows install always has context-menu entries");
        assert!(entries.iter().all(|e| !e.name.trim().is_empty() && !e.name.starts_with('@')));
        assert!(entries.iter().all(|e| places.state(e) == Some(e.state)), "a second look gives the same states");
        for loc in Location::REGISTRY {
            let Ok(Some(k)) = RegKey::open(HKEY_CLASSES_ROOT, &format!(r"{}\shell", loc.root())) else { continue };
            let mut theirs: Vec<String> = k
                .subkeys()
                .into_iter()
                .filter(|v| !RegKey::open(HKEY_CLASSES_ROOT, &format!(r"{}\shell\{v}", loc.root())).unwrap().unwrap().has_value("ProgrammaticAccessOnly"))
                .map(|v| v.to_lowercase())
                .collect();
            let mut ours: Vec<String> = entries.iter().filter(|e| e.location == loc && e.kind == Kind::Verb).map(|e| e.key.to_lowercase()).collect();
            theirs.sort();
            ours.sort();
            assert!(ours == theirs, "{loc:?}");
        }
    }

    #[test]
    fn what_belongs_to_windows() {
        let win = windows_dir();
        let ms = "Microsoft Corporation";
        assert!(is_windows(ms, Some(Path::new(&format!(r"{win}\System32\shell32.dll")))));
        assert!(is_windows(ms, Some(Path::new("shell32.dll"))));
        assert!(!is_windows(ms, Some(Path::new(r"C:\Program Files\Editor\editor.exe"))));
        assert!(!is_windows("Somebody", Some(Path::new(&format!(r"{win}\System32\their.dll")))));
        assert!(!is_windows(ms, None));
        assert_eq!(outside_windows(&format!(r#"{win}\System32\rundll32.exe "D:\My Tool\menu.dll",Run %1"#)), Some(PathBuf::from(r"D:\My Tool\menu.dll")));
        assert_eq!(outside_windows(r#"cmd.exe /s /k pushd "%V""#), None);
    }
}
