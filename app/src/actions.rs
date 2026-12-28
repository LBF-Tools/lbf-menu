// SPDX-License-Identifier: MIT
//! Reversible, per-user changes. Nothing here needs administrator rights:
//! * verbs: `LegacyDisable` in an HKCU override key (merged over HKLM by Windows);
//! * handlers: the CLSID in HKCU `Shell Extensions\Blocked`;
//! * Send To: the file is moved to a parking folder.
//!
//! Every change is appended to a journal so it can be undone, even after restarts.

use crate::inventory::{Entry, Kind, State};
use lbf_win::registry::{HKEY_CURRENT_USER, RegKey, delete_tree};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
const CLASSIC_MENU: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Change {
    VerbDisabled { key: String, created_key: bool },
    HandlerBlocked { clsid: String },
    SendToParked { from: PathBuf, to: PathBuf },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Journal {
    #[serde(default)]
    pub changes: Vec<Change>,
}

#[derive(Debug)]
pub enum Error {
    NeedsAdmin,
    Io(String),
}

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        Error::Io(e.message())
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}

fn verb_key(e: &Entry) -> String {
    format!(r"Software\Classes\{}\shell\{}", e.location.root(), e.key)
}

/// Disables `e` for the current user and returns the journal record.
pub fn disable(e: &Entry, parked_dir: &Path) -> Result<Change, Error> {
    match e.kind {
        Kind::Verb => {
            let key = verb_key(e);
            let created_key = RegKey::open(HKEY_CURRENT_USER, &key)?.is_none();
            RegKey::create(HKEY_CURRENT_USER, &key)?.set_string("LegacyDisable", "")?;
            Ok(Change::VerbDisabled { key, created_key })
        }
        Kind::Handler => {
            let clsid = e.clsid.clone().unwrap_or_default();
            RegKey::create(HKEY_CURRENT_USER, BLOCKED)?.set_string(&clsid, "Disabled by LBF Menu")?;
            Ok(Change::HandlerBlocked { clsid })
        }
        Kind::SendTo => {
            let from = e.file.clone().ok_or_else(|| Error::Io("missing file".into()))?;
            std::fs::create_dir_all(parked_dir)?;
            let to = parked_dir.join(from.file_name().unwrap_or_default());
            std::fs::rename(&from, &to)?;
            Ok(Change::SendToParked { from, to })
        }
    }
}

/// Re-enables `e` for the current user.
pub fn enable(e: &Entry, journal: &Journal) -> Result<(), Error> {
    if e.state == State::DisabledMachine {
        return Err(Error::NeedsAdmin);
    }
    match e.kind {
        Kind::Verb => {
            let key = verb_key(e);
            let created = journal.changes.iter().any(|c| matches!(c, Change::VerbDisabled { key: k, created_key: true } if *k == key));
            revert(&Change::VerbDisabled { key, created_key: created })
        }
        Kind::Handler => revert(&Change::HandlerBlocked { clsid: e.clsid.clone().unwrap_or_default() }),
        Kind::SendTo => {
            let from = e.file.clone().ok_or_else(|| Error::Io("missing file".into()))?;
            let to = crate::inventory::send_to_dir().join(from.file_name().unwrap_or_default());
            std::fs::rename(&from, &to)?;
            Ok(())
        }
    }
}

/// Undoes one journal record.
pub fn revert(c: &Change) -> Result<(), Error> {
    match c {
        Change::VerbDisabled { key, created_key } => {
            if let Some(k) = RegKey::open_with(HKEY_CURRENT_USER, key, windows::Win32::System::Registry::KEY_ALL_ACCESS, lbf_win::registry::View::Default)? {
                k.delete_value("LegacyDisable")?;
                let empty = k.subkeys().is_empty() && k.value_names().is_empty();
                drop(k);
                if *created_key && empty {
                    delete_tree(HKEY_CURRENT_USER, key)?;
                }
            }
            Ok(())
        }
        Change::HandlerBlocked { clsid } => {
            if let Some(k) = RegKey::open_with(HKEY_CURRENT_USER, BLOCKED, windows::Win32::System::Registry::KEY_SET_VALUE, lbf_win::registry::View::Default)? {
                k.delete_value(clsid)?;
            }
            Ok(())
        }
        Change::SendToParked { from, to } => {
            if to.exists() && !from.exists() {
                std::fs::rename(to, from)?;
            }
            Ok(())
        }
    }
}

/// Windows 11: show the classic (full) context menu by default.
pub fn classic_menu_enabled() -> bool {
    lbf_win::registry::read_string(HKEY_CURRENT_USER, &format!(r"{CLASSIC_MENU}\InprocServer32"), "").is_some()
}

pub fn set_classic_menu(on: bool) -> Result<(), Error> {
    if on {
        RegKey::create(HKEY_CURRENT_USER, &format!(r"{CLASSIC_MENU}\InprocServer32"))?.set_string("", "")?;
    } else {
        delete_tree(HKEY_CURRENT_USER, CLASSIC_MENU)?;
    }
    Ok(())
}

/// Restarts Explorer so menu changes apply immediately.
pub fn restart_explorer() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("taskkill").args(["/f", "/im", "explorer.exe"]).creation_flags(CREATE_NO_WINDOW).status();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let windir = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let _ = std::process::Command::new(windir.join("explorer.exe")).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn journal_roundtrip() {
        let j = Journal {
            changes: vec![
                Change::VerbDisabled { key: r"Software\Classes\*\shell\X".into(), created_key: true },
                Change::HandlerBlocked { clsid: "{00000000-0000-0000-0000-000000000000}".into() },
            ],
        };
        let s = toml::to_string(&j).unwrap();
        let back: Journal = toml::from_str(&s).unwrap();
        assert_eq!(back.changes, j.changes);
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::inventory::{Location, State};

    /// Disables and re-enables a throw-away verb created only for this test (HKCU).
    #[test]
    fn verb_disable_enable_roundtrip() {
        let verb = format!("LBFMenuSelfTest{}", std::process::id());
        let key = format!(r"Software\Classes\*\shell\{verb}");
        RegKey::create(HKEY_CURRENT_USER, &format!(r"{key}\command")).unwrap().set_string("", "notepad.exe \"%1\"").unwrap();
        let find =
            || crate::inventory::scan(&std::env::temp_dir().join("lbf-menu-test")).into_iter().find(|e| e.location == Location::AllFiles && e.key == verb);
        let e = find().expect("test verb visible");
        assert_eq!(e.state, State::Enabled);
        let change = disable(&e, Path::new(".")).unwrap();
        assert_eq!(change, Change::VerbDisabled { key: key.clone(), created_key: false });
        assert_eq!(find().unwrap().state, State::DisabledUser);
        enable(&find().unwrap(), &Journal { changes: vec![change] }).unwrap();
        assert_eq!(find().unwrap().state, State::Enabled);
        delete_tree(HKEY_CURRENT_USER, &key).unwrap();
        assert!(find().is_none());
    }
}
