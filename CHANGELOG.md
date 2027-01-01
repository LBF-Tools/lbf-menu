# Changelog

## 0.1.0 — 2027-01-01

- Inventory of classic context-menu verbs and shell extensions (all files, files and folders, folders, folder background, drives, desktop) and Send To items, with display names, program/DLL and publisher.
- Per-user, no-admin disable/enable with a persistent journal and “Undo all changes”.
- Windows 11 classic-menu toggle; Restart Explorer.
- Search, hide Windows entries, `--list` CLI.
- English and Persian UI, light/dark theme.
- Checked before the first release (2027-01-01), fixed:
  - switching a Send To item off or on could replace, and so lose, another file of the same name; on a portable copy on another
    drive it did not work at all;
  - "Undo all changes" forgot what it could not undo (access denied, name taken) and said that everything was undone;
  - changes were written to the journal only after they were made: after a crash, or when the journal could not be saved, they
    were not known any more. Now the journal comes first, and without it nothing is changed;
  - a damaged journal was treated as an empty one, one in use by another program was replaced by a new one;
  - switching on an entry that another tool had disabled, and the Windows 11 menu, could not be undone;
  - the list on the screen was trusted although it could be old: entries that were gone got an empty one in their place, and
    what another program had disabled counted as disabled here;
  - double-click with several entries selected changed all of them;
  - "Hide Windows entries" hid programs of Microsoft and others that are started through `rundll32` and the like, or written in .NET;
  - entries whose text cannot be read any more were shown as `@file,-1` or without a name; the publisher of commands started
    through Windows programs was Microsoft;
  - a second start did nothing instead of showing the window; settings of the other tools could be overwritten with old ones;
    one message per entry when several could not be changed.
- Not yet: entries of single file types, New, Open with, timing of extensions, own commands, Windows 11 (MSIX) entries.
