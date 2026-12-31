app-title = LBF Menu
search-cue = Search entries, programs or companies…
disable = Disable
enable = Enable
undo-all = Undo all changes
restart-explorer = Restart Explorer
refresh = Refresh
hide-microsoft = Hide Windows entries
col-name = Entry
col-where = Shown for
col-type = Type
col-status = Status
col-company = Company
col-source = Program or DLL
type-verb = Command
type-handler = Extension
type-sendto = Send To
state-enabled = Enabled
state-disabled = Disabled
state-disabled-admin = Disabled (system)
loc-all-files = All files
loc-all-objects = Files and folders
loc-folders = Folders
loc-folder-background = Folder background
loc-drives = Drives
loc-desktop = Desktop
loc-send-to = Send To
summary = { $shown } shown · { $total } entries · { $disabled } disabled by you
changed = { $count ->
    [one] 1 change applied. Some menus update only after restarting Explorer.
   *[other] { $count } changes applied. Some menus update only after restarting Explorer.
}
undone = All changes made with LBF Menu were undone.
nothing-selected = Select one or more entries first.
needs-admin = These were disabled for all users by an administrator. LBF Menu changes only your own account, so it cannot enable them:

    { $names }
handler-shared = Note: extensions are disabled everywhere they appear (all files, folders, …).
confirm-restart = Restart Windows Explorer now? Open Explorer windows will close and the taskbar will reload.
confirm-undo = Undo every change made with LBF Menu?
menu-classic-on = Windows 11: always show the full (classic) menu
menu-classic-off = Windows 11: use the new compact menu
menu-lang-system = Language: System default
menu-lang-en = Language: English
menu-lang-fa = Language: فارسی (Persian)
menu-theme-system = Theme: System
menu-theme-light = Theme: Light
menu-theme-dark = Theme: Dark
menu-about = About LBF Menu
restart-to-apply = Restart LBF Menu to apply this change.
error-change = These could not be changed:

    { $list }
error-journal = The list of changes (journal.toml) could not be read or saved, so LBF Menu cannot remember more changes: { $msg }
error-settings = The settings could not be saved: { $msg }
gone = It no longer exists.
submenu = (submenu)
nothing-to-undo = LBF Menu has changed nothing that is not undone already.
journal-damaged = The list of changes was damaged. LBF Menu kept what could still be read, and a copy as journal.toml.broken. Commands missing from it are still shown as Disabled and can be enabled one by one.
