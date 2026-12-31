// SPDX-License-Identifier: MIT
//! The LBF Menu window.

use crate::actions::{self, Error, Store};
use crate::inventory::{self, Entry, Kind, Places, State};
use crate::{TOOL, WINDOW_CLASS};
use lbf_core::{AppPaths, CommonSettings, ThemePref, settings as cfg};
use lbf_i18n::{Arg, num, tr, tr_args};
use lbf_ui::dialogs::{self, Icon};
use lbf_ui::layout::Rect;
use lbf_ui::listview::Align;
use lbf_ui::theme::TextColor;
use lbf_ui::window::{self, WindowSpec};
use lbf_ui::{Ctl, EditOpts, Flow, Handler, ListView, NMHDR, Win};
use windows::Win32::Foundation::{LPARAM, LRESULT};
use windows::Win32::UI::Controls::{NM_CUSTOMDRAW, NM_DBLCLK, NMITEMACTIVATE};

const ID_SEARCH: u16 = 100;
const ID_DISABLE: u16 = 101;
const ID_ENABLE: u16 = 102;
const ID_UNDO: u16 = 103;
const ID_RESTART: u16 = 104;
const ID_REFRESH: u16 = 105;
const ID_MORE: u16 = 106;
const ID_HIDE_MS: u16 = 107;
const ID_LIST: u16 = 200;
const ID_STATUS: u16 = 201;

const MENU_CLASSIC: u16 = 900;
const MENU_LANG_SYS: u16 = 910;
const MENU_LANG_EN: u16 = 911;
const MENU_LANG_FA: u16 = 912;
const MENU_THEME_SYS: u16 = 920;
const MENU_THEME_LIGHT: u16 = 921;
const MENU_THEME_DARK: u16 = 922;
const MENU_ABOUT: u16 = 930;

const COL_STATUS: i32 = 3;
const MSG_SCANNED: u32 = lbf_ui::WM_TOOL + 1;

struct Ui {
    search: Ctl,
    buttons: Vec<Ctl>,
    more: Ctl,
    hide_ms: Ctl,
    list: ListView,
    status: Ctl,
}

struct App {
    paths: AppPaths,
    common: CommonSettings,
    store: Store,
    entries: Vec<Entry>,
    /// The entries were read at least once: the scan from the start is no news any more.
    scanned: bool,
    /// Indices into `entries` currently shown, in list order.
    shown: Vec<usize>,
    ui: Option<Ui>,
}

pub fn run(paths: AppPaths, common: CommonSettings) {
    let store = Store { places: Places::real(&paths.data_dir), file: paths.data_dir.join("journal.toml") };
    let app = App { paths, common, store, entries: vec![], scanned: false, shown: vec![], ui: None };
    let spec = WindowSpec {
        class: WINDOW_CLASS.into(),
        title: tr("app-title"),
        width: 1040,
        height: 620,
        min_width: 640,
        min_height: 360,
        accept_files: false,
        main: true,
        popup: false,
    };
    if let Ok(w) = window::create(spec, Box::new(app)) {
        window::show(w);
        lbf_ui::run();
    }
}

fn type_label(k: Kind) -> String {
    tr(match k {
        Kind::Verb => "type-verb",
        Kind::Handler => "type-handler",
        Kind::SendTo => "type-sendto",
    })
}

fn state_label(s: State) -> (String, TextColor) {
    match s {
        State::Enabled => (tr("state-enabled"), TextColor::Normal),
        State::DisabledUser => (format!("✗ {}", tr("state-disabled")), TextColor::Bad),
        State::DisabledMachine => (format!("✗ {}", tr("state-disabled-admin")), TextColor::Muted),
    }
}

/// Up to ten lines for a message.
fn some_lines(lines: &[String]) -> String {
    let more = if lines.len() > 10 { "\n…" } else { "" };
    format!("{}{more}", lines[..lines.len().min(10)].join("\n"))
}

/// A message of Windows, which need not be in the language of this program: its full stop stays at its end.
fn windows_text(s: &str) -> String {
    if s.is_ascii() { lbf_i18n::ltr(s.trim()) } else { s.trim().to_string() }
}

fn show_error(w: Win, id: &str, e: &str) {
    dialogs::message(Some(w.hwnd), &tr_args(id, &[("msg", Arg::from(windows_text(e)))]), &tr("app-title"), Icon::Error);
}

impl App {
    fn ui(&self) -> &Ui {
        self.ui.as_ref().expect("created")
    }

    fn rescan(&mut self) {
        self.entries = inventory::scan(&self.store.places);
        self.scanned = true;
        self.refill();
    }

    /// Reads the entries again and shows `text` below them.
    fn rescan_with(&mut self, text: &str) {
        self.rescan();
        self.ui().status.set_text(text);
        self.ui().status.set_color(Some(TextColor::Ok));
    }

    fn refill(&mut self) {
        let ui = self.ui();
        let query = ui.search.text();
        let hide_ms = ui.hide_ms.checked();
        let shown: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !(hide_ms && e.windows && e.enabled()))
            .filter(|(_, e)| {
                query.trim().is_empty()
                    || lbf_text::matches_all_terms(
                        &lbf_text::fold(&format!("{} {} {} {} {}", e.name, e.key, e.company, e.source, tr(e.location.label_id()))),
                        &query,
                    )
            })
            .map(|(i, _)| i)
            .collect();
        ui.list.clear();
        for (row, &i) in shown.iter().enumerate() {
            let e = &self.entries[i];
            let (st, color) = state_label(e.state);
            let r = ui.list.push_row(&[
                &lbf_i18n::ltr(&e.name),
                &tr(e.location.label_id()),
                &type_label(e.kind),
                &st,
                &lbf_i18n::ltr(&e.company),
                &lbf_i18n::ltr(&e.source),
            ]);
            debug_assert_eq!(r as usize, row);
            ui.list.set_row_color(r, color);
        }
        let disabled = self.entries.iter().filter(|e| e.state == State::DisabledUser).count();
        ui.status.set_text(&tr_args(
            "summary",
            &[("shown", Arg::Str(num(shown.len()))), ("total", Arg::Str(num(self.entries.len()))), ("disabled", Arg::Str(num(disabled)))],
        ));
        ui.status.set_color(Some(TextColor::Muted));
        self.shown = shown;
    }

    fn selected_entries(&self) -> Vec<usize> {
        self.ui().list.selected().into_iter().filter_map(|r| self.shown.get(r as usize).copied()).collect()
    }

    /// Switches the entries at `which` (indices into `entries`) on or off.
    fn apply(&mut self, w: Win, which: Vec<usize>, enable: bool) {
        if which.is_empty() {
            dialogs::message(Some(w.hwnd), &tr("nothing-selected"), &tr("app-title"), Icon::Info);
            return;
        }
        let entries: Vec<Entry> = which.iter().map(|&i| self.entries[i].clone()).collect();
        let out = match self.store.apply(&entries, enable) {
            Ok(o) => o,
            Err(Error(e)) => {
                self.rescan();
                return show_error(w, "error-journal", &e);
            }
        };
        if out.changed > 0 {
            lbf_shell_notify();
            let mut msg = tr_args("changed", &[("count", Arg::from(out.changed))]);
            if out.handler_off {
                msg = format!("{msg}  {}", tr("handler-shared"));
            }
            self.rescan_with(&msg);
        } else {
            self.rescan();
        }
        self.reselect(&entries[0]);
        if !out.needs_admin.is_empty() {
            dialogs::message(Some(w.hwnd), &tr_args("needs-admin", &[("names", Arg::from(some_lines(&out.needs_admin)))]), &tr("app-title"), Icon::Warning);
        }
        self.show_failed(w, &out.failed);
    }

    fn show_failed(&self, w: Win, failed: &[(String, String)]) {
        if !failed.is_empty() {
            let lines: Vec<String> = failed.iter().map(|(name, why)| format!("{}: {}", lbf_i18n::ltr(name), windows_text(why))).collect();
            dialogs::message(Some(w.hwnd), &tr_args("error-change", &[("list", Arg::from(some_lines(&lines)))]), &tr("error"), Icon::Error);
        }
    }

    /// Selects `e` again after the list was filled anew.
    fn reselect(&self, e: &Entry) {
        let same = |x: &Entry| x.location == e.location && x.kind == e.kind && x.key == e.key;
        if let Some(row) = self.shown.iter().position(|&i| same(&self.entries[i])) {
            self.ui().list.select_only(row as i32);
        }
    }

    fn undo_all(&mut self, w: Win) {
        match self.store.anything_to_undo() {
            Err(Error(e)) => return show_error(w, "error-journal", &e),
            Ok(false) => return dialogs::message(Some(w.hwnd), &tr("nothing-to-undo"), &tr("app-title"), Icon::Info),
            Ok(true) => {}
        }
        if !dialogs::ask_yes_no(Some(w.hwnd), &tr("confirm-undo"), &tr("app-title")) {
            return;
        }
        let r = self.store.undo();
        lbf_shell_notify();
        match r {
            Ok(failed) if failed.is_empty() => self.rescan_with(&tr("undone")),
            Ok(failed) => {
                self.rescan();
                self.show_failed(w, &failed);
            }
            Err(Error(e)) => {
                self.rescan();
                show_error(w, "error-journal", &e);
            }
        }
    }

    /// Changes one of the settings all tools share, and only that one: the others may have been changed by another tool.
    fn save_common(&mut self, w: Win, change: impl Fn(&mut CommonSettings)) {
        change(&mut self.common);
        let mut saved: CommonSettings = cfg::load(&self.paths.common_file);
        change(&mut saved);
        if let Err(e) = cfg::save(&self.paths.common_file, &saved) {
            show_error(w, "error-settings", &Error::from(e).0);
        }
    }

    fn more_menu(&mut self, w: Win) {
        let check = |b: bool, s: String| if b { format!("✓ {s}") } else { s };
        let lang = self.common.language.clone().unwrap_or_default();
        let classic = self.store.classic_menu();
        let win11 = lbf_win::os::OsVersion::get().is_windows_11();
        let mut items = vec![];
        if win11 {
            items.push(Some((MENU_CLASSIC, tr(if classic { "menu-classic-off" } else { "menu-classic-on" }))));
            items.push(None);
        }
        items.extend([
            Some((MENU_LANG_SYS, check(lang.is_empty(), tr("menu-lang-system")))),
            Some((MENU_LANG_EN, check(lang == "en", tr("menu-lang-en")))),
            Some((MENU_LANG_FA, check(lang == "fa", tr("menu-lang-fa")))),
            None,
            Some((MENU_THEME_SYS, check(self.common.theme == ThemePref::System, tr("menu-theme-system")))),
            Some((MENU_THEME_LIGHT, check(self.common.theme == ThemePref::Light, tr("menu-theme-light")))),
            Some((MENU_THEME_DARK, check(self.common.theme == ThemePref::Dark, tr("menu-theme-dark")))),
            None,
            Some((MENU_ABOUT, tr("menu-about"))),
        ]);
        let refs: Vec<lbf_ui::tray::MenuItem> = items.iter().map(|i| i.as_ref().map(|(id, s)| (*id, s.as_str()))).collect();
        let Some(choice) = lbf_ui::tray::popup_menu(w.hwnd, &refs) else { return };
        match choice {
            MENU_CLASSIC => match self.store.set_classic_menu(!classic) {
                Ok(()) => {
                    if dialogs::ask_yes_no(Some(w.hwnd), &tr("confirm-restart"), &tr("app-title")) {
                        actions::restart_explorer();
                    }
                }
                Err(Error(e)) => show_error(w, "error-journal", &e),
            },
            MENU_LANG_SYS | MENU_LANG_EN | MENU_LANG_FA => {
                let language = match choice {
                    MENU_LANG_EN => Some("en".to_string()),
                    MENU_LANG_FA => Some("fa".to_string()),
                    _ => None,
                };
                self.save_common(w, |c| c.language = language.clone());
                dialogs::message(Some(w.hwnd), &tr("restart-to-apply"), &tr("app-title"), Icon::Info);
            }
            MENU_THEME_SYS | MENU_THEME_LIGHT | MENU_THEME_DARK => {
                let theme = match choice {
                    MENU_THEME_LIGHT => ThemePref::Light,
                    MENU_THEME_DARK => ThemePref::Dark,
                    _ => ThemePref::System,
                };
                self.save_common(w, |c| c.theme = theme);
                lbf_ui::theme::init(self.common.theme);
                w.retheme();
                self.ui().list.apply_theme();
            }
            MENU_ABOUT => {
                let text = tr_args("about-text", &[("name", Arg::from(TOOL.name)), ("version", Arg::from(TOOL.version))]);
                dialogs::message(Some(w.hwnd), &text, &tr("about"), Icon::Info);
            }
            _ => {}
        }
    }
}

fn lbf_shell_notify() {
    // Ask Explorer to refresh association-dependent UI (menus, icons).
    // SAFETY: documented broadcast with null items.
    unsafe {
        windows::Win32::UI::Shell::SHChangeNotify(windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED, windows::Win32::UI::Shell::SHCNF_IDLIST, None, None);
    }
}

impl Handler for App {
    fn on_create(&mut self, w: Win) {
        let search = Ctl::edit(w, ID_SEARCH, "", EditOpts::default());
        search.set_cue(&tr("search-cue"));
        let buttons = vec![
            Ctl::button(w, ID_DISABLE, &tr("disable")),
            Ctl::button(w, ID_ENABLE, &tr("enable")),
            Ctl::button(w, ID_UNDO, &tr("undo-all")),
            Ctl::button(w, ID_REFRESH, &tr("refresh")),
            Ctl::button(w, ID_RESTART, &tr("restart-explorer")),
        ];
        let more = Ctl::button(w, ID_MORE, &format!("{} ▾", tr("more")));
        let hide_ms = Ctl::checkbox(w, ID_HIDE_MS, &tr("hide-microsoft"), false);
        let list = ListView::create(w, ID_LIST);
        list.set_columns(&[
            (tr("col-name"), w.s(240), Align::Start),
            (tr("col-where"), w.s(130), Align::Start),
            (tr("col-type"), w.s(90), Align::Start),
            (tr("col-status"), w.s(130), Align::Start),
            (tr("col-company"), w.s(170), Align::Start),
            (tr("col-source"), w.s(420), Align::Start),
        ]);
        let status = Ctl::label(w, ID_STATUS, "");
        status.set_text(&tr("working"));
        self.ui = Some(Ui { search, buttons, more, hide_ms, list, status });
        // Scan off the UI thread so the window appears immediately.
        let ui = w.handle();
        let places = self.store.places.clone();
        std::thread::spawn(move || {
            ui.post(MSG_SCANNED, inventory::scan(&places));
        });
    }

    fn layout(&mut self, w: Win, client: Rect) {
        let Some(ui) = &self.ui else { return };
        let mut f = Flow::new(client, w.dpi(), 12, 8);
        let lh = f.line_h();
        let search_w = f.s(300).min(f.remaining() / 3);
        f.place_edit(&ui.search, search_w);
        for b in &ui.buttons {
            f.place_auto(b);
        }
        let more_w = ui.more.preferred_width() + f.s(24);
        if f.remaining() >= more_w {
            f.x = f.right - more_w;
        }
        f.place(&ui.more, more_w, lh);
        f.newline();
        let cw = ui.hide_ms.preferred_width() + f.s(8);
        f.place(&ui.hide_ms, cw, f.s(22));
        f.newline();
        let list_h = (client.h - f.y - lh - f.gap - f.s(12)).max(f.s(80));
        f.place_fill(&ui.list.ctl(), list_h);
        f.newline();
        f.place_fill(&ui.status, lh);
    }

    fn on_command(&mut self, w: Win, id: u16, code: u16) {
        match id {
            ID_SEARCH if code == 0x0300 => self.refill(),
            ID_HIDE_MS => self.refill(),
            ID_DISABLE => self.apply(w, self.selected_entries(), false),
            ID_ENABLE => self.apply(w, self.selected_entries(), true),
            ID_UNDO => self.undo_all(w),
            ID_REFRESH => self.rescan(),
            ID_RESTART => {
                if dialogs::ask_yes_no(Some(w.hwnd), &tr("confirm-restart"), &tr("app-title")) {
                    actions::restart_explorer();
                }
            }
            ID_MORE => self.more_menu(w),
            _ => {}
        }
    }

    /// A second start: show the window that is already there.
    fn on_forwarded_args(&mut self, w: Win, _args: Vec<String>) {
        w.activate();
    }

    fn on_app(&mut self, w: Win, msg: u32, _wparam: windows::Win32::Foundation::WPARAM, lparam: LPARAM) {
        if msg == MSG_SCANNED {
            // SAFETY: MSG_SCANNED is only posted with a Vec<Entry>.
            let entries = unsafe { lbf_ui::post::take::<Vec<Entry>>(lparam) };
            if !self.scanned {
                self.entries = entries;
                self.scanned = true;
                self.refill();
            }
            match self.store.load() {
                Ok((_, false)) => {}
                Ok((_, true)) => dialogs::message(Some(w.hwnd), &tr("journal-damaged"), &tr("app-title"), Icon::Warning),
                Err(Error(e)) => show_error(w, "error-journal", &e),
            }
        }
    }

    fn on_notify(&mut self, w: Win, nm: &NMHDR, lparam: LPARAM) -> Option<LRESULT> {
        if nm.idFrom != ID_LIST as usize {
            return None;
        }
        match nm.code {
            NM_CUSTOMDRAW => Some(self.ui().list.custom_draw(lparam, Some(COL_STATUS))),
            NM_DBLCLK => {
                // Double-click toggles the clicked entry, whatever else is selected.
                // SAFETY: NM_DBLCLK from a list view carries NMITEMACTIVATE.
                let row = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) }.iItem;
                if let Some(&i) = usize::try_from(row).ok().and_then(|r| self.shown.get(r)) {
                    let enable = !self.entries[i].enabled();
                    self.apply(w, vec![i], enable);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}
