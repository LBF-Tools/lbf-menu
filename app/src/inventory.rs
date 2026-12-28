// SPDX-License-Identifier: MIT
//! Reads every classic context-menu entry from the merged `HKEY_CLASSES_ROOT`
//! view plus the user's Send To folder.

use lbf_win::fileinfo::{expand_env, load_indirect_string, program_from_command, version_string};
use lbf_win::registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RegKey, read_string};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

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
    /// Full path of a Send To item (enabled or parked).
    pub file: Option<PathBuf>,
}

impl Entry {
    pub fn enabled(&self) -> bool {
        self.state == State::Enabled
    }
    pub fn is_microsoft(&self) -> bool {
        self.company.starts_with("Microsoft")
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
    fn get(&mut self, p: &Option<PathBuf>) -> String {
        let Some(p) = p else { return String::new() };
        self.0.entry(p.clone()).or_insert_with(|| version_string(p, "CompanyName").unwrap_or_default()).clone()
    }
}

fn clsid_info(clsid: &str) -> (String, Option<PathBuf>) {
    let base = format!(r"CLSID\{clsid}");
    let name = read_string(HKEY_CLASSES_ROOT, &base, "").map(|s| load_indirect_string(&s)).unwrap_or_default();
    let dll = read_string(HKEY_CLASSES_ROOT, &format!(r"{base}\InprocServer32"), "").map(|s| PathBuf::from(expand_env(s.trim_matches('"'))));
    (name, dll)
}

fn blocked(root: lbf_win::registry::HKEY, clsid: &str) -> bool {
    RegKey::open(root, r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked")
        .ok()
        .flatten()
        .is_some_and(|k| k.value_names().iter().any(|v| v.eq_ignore_ascii_case(clsid)))
}

fn key_exists(root: lbf_win::registry::HKEY, path: &str) -> bool {
    RegKey::open(root, path).ok().flatten().is_some()
}

fn scan_verbs(loc: Location, companies: &mut Companies, out: &mut Vec<Entry>) {
    let shell = format!(r"{}\shell", loc.root());
    let Ok(Some(k)) = RegKey::open(HKEY_CLASSES_ROOT, &shell) else { return };
    for verb in k.subkeys() {
        let path = format!(r"{shell}\{verb}");
        let Ok(Some(v)) = RegKey::open(HKEY_CLASSES_ROOT, &path) else { continue };
        if v.has_value("ProgrammaticAccessOnly") {
            continue;
        }
        let label = v
            .get_string("MUIVerb")
            .ok()
            .flatten()
            .filter(|s| !s.is_empty())
            .or_else(|| v.get_string("").ok().flatten().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| verb.clone());
        let mut source = read_string(HKEY_CLASSES_ROOT, &format!(r"{path}\command"), "").unwrap_or_default();
        let mut clsid = None;
        let mut program = program_from_command(&source).filter(|_| !source.is_empty());
        let handler_clsid = v
            .get_string("ExplorerCommandHandler")
            .ok()
            .flatten()
            .or_else(|| read_string(HKEY_CLASSES_ROOT, &format!(r"{path}\command"), "DelegateExecute"))
            .filter(|s| is_guid(s));
        if let Some(c) = handler_clsid {
            let (_, dll) = clsid_info(&c);
            if source.is_empty() {
                source = dll.as_ref().map(|d| d.display().to_string()).unwrap_or_else(|| c.clone());
                program = dll;
            }
            clsid = Some(c);
        }
        if source.is_empty() && v.has_value("SubCommands") {
            source = "(submenu)".into();
        }
        let cu = format!(r"Software\Classes\{path}");
        let lm = format!(r"Software\Classes\{path}");
        let user_disabled = RegKey::open(HKEY_CURRENT_USER, &cu).ok().flatten().is_some_and(|k| k.has_value("LegacyDisable"));
        let machine_disabled = RegKey::open(HKEY_LOCAL_MACHINE, &lm).ok().flatten().is_some_and(|k| k.has_value("LegacyDisable"));
        let state = if machine_disabled {
            State::DisabledMachine
        } else if user_disabled || v.has_value("LegacyDisable") {
            State::DisabledUser
        } else {
            State::Enabled
        };
        let user_only = key_exists(HKEY_CURRENT_USER, &cu) && !key_exists(HKEY_LOCAL_MACHINE, &lm);
        out.push(Entry {
            location: loc,
            kind: Kind::Verb,
            name: clean_label(&load_indirect_string(&label)),
            key: verb,
            company: companies.get(&program),
            source,
            clsid,
            state,
            user_only,
            file: None,
        });
    }
}

fn scan_handlers(loc: Location, companies: &mut Companies, out: &mut Vec<Entry>) {
    let base = format!(r"{}\shellex\ContextMenuHandlers", loc.root());
    let Ok(Some(k)) = RegKey::open(HKEY_CLASSES_ROOT, &base) else { return };
    for name in k.subkeys() {
        let default = read_string(HKEY_CLASSES_ROOT, &format!(r"{base}\{name}"), "").unwrap_or_default();
        let clsid = if is_guid(&default) {
            default
        } else if is_guid(&name) {
            name.clone()
        } else {
            continue;
        };
        let (friendly, dll) = clsid_info(&clsid);
        let display = if is_guid(&name) { if friendly.is_empty() { name.clone() } else { friendly } } else { name.clone() };
        let state = if blocked(HKEY_LOCAL_MACHINE, &clsid) {
            State::DisabledMachine
        } else if blocked(HKEY_CURRENT_USER, &clsid) {
            State::DisabledUser
        } else {
            State::Enabled
        };
        let rel = format!(r"Software\Classes\{base}\{name}");
        out.push(Entry {
            location: loc,
            kind: Kind::Handler,
            key: name,
            name: display,
            source: dll.as_ref().map(|d| d.display().to_string()).unwrap_or_default(),
            company: companies.get(&dll),
            clsid: Some(clsid),
            state,
            user_only: key_exists(HKEY_CURRENT_USER, &rel) && !key_exists(HKEY_LOCAL_MACHINE, &rel),
            file: None,
        });
    }
}

/// The user's Send To folder.
pub fn send_to_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\SendTo")
}

fn scan_send_to(parked: &std::path::Path, out: &mut Vec<Entry>) {
    for (dir, state) in [(send_to_dir(), State::Enabled), (parked.to_path_buf(), State::DisabledUser)] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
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
                file: Some(p),
            });
        }
    }
}

/// Scans everything. `parked_send_to` is where disabled Send To items are kept.
pub fn scan(parked_send_to: &std::path::Path) -> Vec<Entry> {
    let mut companies = Companies::default();
    let mut out = Vec::new();
    for loc in Location::REGISTRY {
        scan_verbs(loc, &mut companies, &mut out);
        scan_handlers(loc, &mut companies, &mut out);
    }
    scan_send_to(parked_send_to, &mut out);
    out.sort_by(|a, b| a.location.cmp(&b.location).then_with(|| lbf_text::natural_cmp(&a.name, &b.name)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels() {
        assert_eq!(clean_label("&Open with Code"), "Open with Code");
        assert_eq!(clean_label("Save && Quit"), "Save & Quit");
    }
    #[test]
    fn scan_finds_system_entries() {
        let entries = scan(&std::env::temp_dir().join("lbf-menu-test-parked"));
        assert!(!entries.is_empty(), "a Windows install always has context-menu entries");
    }
}
