# LBF Menu

**Find, disable and restore Explorer context-menu entries** — part of [LBF Tools](https://github.com/LBF-Tools).

[فارسی](README.fa.md)

Slow or cluttered right-click menus are usually caused by entries other programs add. LBF Menu lists every classic
context-menu entry and lets you switch them off — **only for your own account, without administrator rights, and
always reversibly**.

- Lists commands and shell extensions for **all files, files and folders, folders, folder background, drives and the desktop**, plus your **Send To** items.
- Shows the real menu text, the program or DLL behind each entry and its publisher.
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

Every change is recorded in `%LOCALAPPDATA%\LBF\menu\journal.toml`; **Undo all changes** reverts them.
Entries disabled machine-wide by an administrator are shown as *Disabled (system)* and left alone.

`lbfmenu --list` prints the inventory as tab-separated text.

| Measured (release, x64) | LBF Menu | Budget |
|---|---|---|
| Start → window | ~33 ms | ≤ 50 ms |
| Idle private memory | ~2.1 MB | ≤ 4 MB |
| Program size | ~1.0 MB | ≤ 1.5 MB |

Planned: timing each extension to find what slows the menu down, custom commands, packaged (MSIX) Windows 11 menu entries.

MIT License.
