# LBF Menu

**Find, disable and restore Explorer context-menu entries** — part of [LBF Tools](https://github.com/LBF-Tools).

[فارسی](README.fa.md)

Slow or cluttered right-click menus are usually caused by entries other programs add. LBF Menu lists the classic
context-menu entries that are registered for the places below and lets you switch them off — **only for your own account, without administrator rights, and
always reversibly**.

- Lists commands and shell extensions for **all files, files and folders, folders, folder background, drives and the desktop**, plus your **Send To** items.
- Shows the menu text (for extensions their name), the program or DLL behind each entry and its publisher.
- **Disable / Enable** (double-click toggles), **Undo all changes**, search, “Hide Windows entries”.
- **Windows 11:** one click to always show the full classic menu (and back).
- **Restart Explorer** button so changes apply immediately.
- English and Persian (right-to-left), light/dark theme, Windows 10 and 11.

## How it works (no admin, fully reversible)

| Entry type | How it is disabled for you |
|---|---|
| Command (`shell\<verb>`) | `LegacyDisable` in a per-user override key (`HKCU\Software\Classes\…`) |
| Shell extension | Its CLSID in your `Shell Extensions\Blocked` list (affects that extension everywhere) |
| Send To item | The file is moved to `%LOCALAPPDATA%\LBF\menu\sendto-disabled` |

Every change is recorded in `%LOCALAPPDATA%\LBF\menu\journal.toml` (portable: in `data` next to the program) before it is
made; **Undo all changes** reverts them. Entries that an administrator disabled for all users cannot be enabled here.
Entries disabled machine-wide by an administrator are shown as *Disabled (system)* and left alone.

`lbfmenu --list` prints the inventory as tab-separated text.

| Measured (release, x64) | LBF Menu | Budget |
|---|---|---|
| Start → window | ~33 ms | ≤ 50 ms |
| Idle private memory | ~2.1 MB | ≤ 4 MB |
| Program size | ~1.1 MB | ≤ 1.5 MB |

Not listed yet: entries of single file types, “New”, “Open with” and packaged (MSIX) Windows 11 menu entries. Also planned:
timing each extension to find what slows the menu down, and custom commands.

## Install

Portable: download the zip from [Releases](https://github.com/LBF-Tools/lbf-menu/releases), extract it anywhere and run
`lbfmenu.exe`. The program is not signed yet, so Windows SmartScreen may warn on first start; `SHA256SUMS` on the release
page lets you check the download.

## Uninstall

1. Choose **Undo all changes** first, if you want your context menus as they were: Send To items that are switched off are kept in the data folder.
2. Close the program and delete the folder you extracted it to.
3. To delete your settings and data too, delete `%APPDATA%\LBF\menu` and `%LOCALAPPDATA%\LBF\menu`, as far as they exist.

With a file named `portable` next to the program, its data is in the `data` folder there instead. Preferences shared by all LBF
tools are in `%APPDATA%\LBF\common.toml`.

[Code signing policy](https://github.com/LBF-Tools/.github/blob/main/CODE_SIGNING.md) · [Privacy](https://github.com/LBF-Tools/.github/blob/main/PRIVACY.md)

MIT License.
