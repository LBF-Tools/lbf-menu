// SPDX-License-Identifier: MIT
//! LBF Menu — find, disable and restore Explorer context-menu entries.
#![windows_subsystem = "windows"]

mod actions;
mod gui;
mod inventory;

use lbf_core::{AppPaths, CommonSettings, ToolInfo, settings as cfg, single_instance};

pub const TOOL: ToolInfo = ToolInfo { id: "menu", name: "LBF Menu", version: env!("CARGO_PKG_VERSION") };
pub const WINDOW_CLASS: &str = "LBF.Menu.Main";
const FTL: &[(&str, &str)] = &[("en", include_str!("../i18n/en/lbfmenu.ftl")), ("fa", include_str!("../i18n/fa/lbfmenu.ftl"))];

fn common_settings(paths: &AppPaths) -> CommonSettings {
    let mut c: CommonSettings = cfg::load(&paths.common_file);
    if let Ok(l) = std::env::var("LBF_LANG") {
        c.language = Some(l);
    }
    match std::env::var("LBF_THEME").as_deref() {
        Ok("dark") => c.theme = lbf_core::ThemePref::Dark,
        Ok("light") => c.theme = lbf_core::ThemePref::Light,
        _ => {}
    }
    c
}

/// `lbfmenu --list`: tab-separated inventory for scripts and tests.
fn list(paths: &AppPaths) -> i32 {
    lbf_win::console::attach_parent_console();
    let mut out = String::new();
    for e in inventory::scan(&inventory::Places::real(&paths.data_dir)) {
        // One line per entry, whatever is in its texts.
        let [name, key, company, source] = [&e.name, &e.key, &e.company, &e.source].map(|s| s.replace(['\t', '\r', '\n'], " "));
        let whose = if e.user_only { "user" } else { "machine" };
        out += &format!("{:?}\t{:?}\t{:?}\t{whose}\t{name}\t{key}\t{company}\t{source}\n", e.location, e.kind, e.state);
    }
    // The reader may be gone already (`lbfmenu --list | more`): no reason to crash.
    i32::from(std::io::Write::write_all(&mut std::io::stdout(), out.as_bytes()).is_err())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paths = AppPaths::new(TOOL.id);
    let common = common_settings(&paths);
    lbf_i18n::init(FTL, common.language.as_deref());
    lbf_core::crash::install(TOOL, &paths);
    if args.first().map(String::as_str) == Some("--list") {
        std::process::exit(list(&paths));
    }
    let instance = single_instance::SingleInstance::acquire(TOOL.id);
    if !instance.is_primary() && single_instance::forward_to_primary(WINDOW_CLASS, &[]) {
        return;
    }
    let _com = lbf_win::com::ComGuard::sta();
    lbf_ui::init(common.theme);
    gui::run(paths, common);
}
