# Reinstall Kit — Project Status

Last updated: 2026-12-11. Also see [`README.md`](../README.md) and [`README.ru.md`](../README.ru.md).

## Current state

- **Latest release & commit:** **v1.2.0** (`5af95b4`, 2026-12-09: `Section names are things, not questions: Backup drive, Schedule, Backup contents`, preceded by `e112e8b` `Reinstall Kit 1.2.0`).
- **What changed in 1.1.0–1.2.0 (05–09.12):**
  - Core copy engine rewrite, dark/light/Windows themes, safe graphics mode (`--safe-gfx` / `RK_SAFE_GFX=1`), 120+ automated tests (`cargo test`).
  - Redesigned Home summary cards (Where / When / What), renamed sections to nouns ("Backup drive", "Schedule", "Backup contents"), open browser files handled without failing backup runs, screen reader / accessibility support.
  - v1.2.0 is built, installed locally, and published to GitHub Releases (127 automated tests passed during release session).

## Where work stopped

- **Real clean-Windows restore NOT tested yet:** Actual end-to-end restore onto a fresh Windows installation (including winget installs, WSL archives, Wi-Fi/driver restore, Windows 10) remains untested (planned via Windows Sandbox).
- **UI window checks left open after 1.2.0:**
  - Installed v1.2.0 window was not visually reopened/inspected after silent setup.
  - Native window checks still open: remembering window dimensions, second-instance launch behavior, Windows High Contrast theme, selectable/copyable captions.
  - On the Backup Drive selection page, a selected folder card can fall below the initial scroll fold.
- **Owner external-drive check (from 2026-11-19 incident):** When the foreign external drive that temporarily received `I:` copies (Nov 19–21) is reconnected by the owner, list its `ReinstallKit` / backup folders (read-only) and let the owner decide on cleanup.

## Next steps

1. Visually inspect the installed 1.2.0 UI and verify window size memory / high contrast / scroll-into-view on Backup Drive selection.
2. Perform a full clean-Windows restore drill inside Windows Sandbox or a clean VM.
3. Keep `docs/perf.md` and `assets/catalog.json` up to date as new tools are added.

## Open questions

- Should any non-critical UI polish (scroll-to-selected drive, window geometry persistence) target a `1.2.1` patch or wait for restore-drill testing first?
