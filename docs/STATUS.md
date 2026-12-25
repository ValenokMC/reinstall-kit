# Reinstall Kit — Project Status

Last updated: 2026-12-25. Also see [`README.md`](../README.md) and [`README.ru.md`](../README.ru.md).

## Release v1.5.0 (2026-12-25)

- Windows environment inventory and restore cover user PATH, other HKCU string variables, user fonts and custom hosts entries. The existing encrypted-only policy applies to user-env.json because variable values may contain secrets. PATH merges without duplicate entries, existing variables and font files are preserved, and elevated hosts updates save hosts.rk-bak before appending missing lines.
- Scheduler inventory walks user folders to depth 16 with a visited set, excluding Microsoft and the existing updater filters. Restore reads both legacy flat XML and prefixed nested paths, strips UserId and creates missing tasks without replacing existing ones.
- Winget import checks the exit status and English/Russian output for incomplete installations and points to programs-report.md. Editor extensions install in batches of 12 with individual retries on batch failure.
- Restore has 11 choices, with Windows environment third under System. Wi-Fi and drivers remain optional. Both catalogs have 539 matching keys.
- Review fixes: hosts elevation is checked only for missing entries, and permission warnings no longer suppress earlier errors. Font registration checks existing paths regardless of case, distinguishes collections from single fonts and prunes obsolete backup fonts after successful copying. Check flags exposed user-env.json even without other secret items. Manual cleanup on confirmed unencrypted destinations also covers disabled environment inventory. Both plan headings use uppercase.
- Verification: 151 release tests passed; zero raw UI literal matches outside `theme.rs`; `build.ps1 -Installer` built `ReinstallKit.exe` and `ReinstallKit-setup.exe`. Live Windows restore and registry writes were not exercised.

## Release v1.4.0 (2026-12-25)

- Scanning uses up to four concurrent workers, avoids a duplicate profile walk, and measures filtered content. Glob matching no longer builds character vectors per path.
- The existing `inventory/` folder now includes `programs-report.md` alongside the unchanged winget JSON and registry CSV formats. The report combines winget, registry, current-user Store apps and top-level custom folders and installers. Name matching is approximate. Wi-Fi XML is reused in memory only after checking each target's encryption policy.
- Other apps (AppData) is collapsed and opt-in. Discovery skips catalog vendors, system folders and caches, with time limits and up to 40 suggestions. Selected folders restore under Apps. Both languages have 525 matching keys.
- Verification: 142 release tests passed, including filter, discovery (with `%APPDATA%\...` env expansion), selection persistence, inventory, Wi-Fi guard and contrast coverage. Zero raw UI literal matches outside `theme.rs`. `build.ps1 -Installer` built `ReinstallKit.exe` and `ReinstallKit-setup.exe`. Live multi-drive backup and performance benchmarks were not run.

## Release v1.3.1 (2026-12-25)

- Settings → About now checks for program updates only on click. A worker runs system curl without a console, reads the latest GitHub release tag and compares the three numeric version components. Download and release notes open fixed GitHub URLs in the browser. There is no automatic installation or startup request.
- English and Russian catalogs have 522 matching keys. Headless coverage includes all four check states and browser targets without a network request.
- Verification: 137 release tests passed, including contrast; zero raw UI literals outside `theme.rs`; `build.ps1 -Installer` built `ReinstallKit.exe` and `ReinstallKit-setup.exe`. Live network and browser behavior remain untested.

## Release v1.3.0 (2026-12-25)

- Complete UI redesign from scratch under UI Canon (Variant A — Calm Windows Tool) recorded in `DESIGN.md`: replaced the 220px sidebar with top navigation tabs, flat 1px-hairline sections without heavy shadows, responsive paired summary cards (`Backup drive` + `Schedule`), full-width `Backup contents` visible at `1040×700`, and a 2×2 `Restore` grid.
- Centralized all colors, fonts, spacing, radii, strokes, and control sizes in `src/ui/theme.rs` (zero raw literals outside `theme.rs`). Control borders use `#778394` (light) and `#727D8D` (dark), clearing 3:1 across all surfaces including `okbg`/`warnbg`/`errbg` (light Check button 3.40:1 on green verdict card).
- Keyboard & accessibility fixes: `scroll_to_me` on Tab focus inside `ScrollArea` (verified on `820×600`), header focus-ring clearance, removed phantom Tab stop between Settings and Other kit, clean Windows UI Automation tree, and native light/dark title bar theme applied even in `--safe-gfx`.
- Copy & UX polish: explicit "No drive selected" + primary "Choose drive" action when no destination is configured, safe-plan guidance pinned above Restore footer buttons with centered selection count, monospace paths/sizes and single missing-folder badge in Backup Contents, unified bilingual copy (`assets/lang/{en,ru}.json`, 513 matching keys).
- Verification: `cargo test --release` passed 134 tests; `build.ps1 -Installer` builds `dist/ReinstallKit/ReinstallKit.exe` and `dist/ReinstallKit-setup.exe`. High Contrast, window geometry persistence, and clean-Windows restore drill remain open.

## Current state

- **Latest release:** **v1.5.0** (2026-12-25) — Windows environment migration (PATH/env, user fonts, hosts), Task Scheduler subfolders, winget error reporting, and batched editor extension installs, published to GitHub Releases (`ReinstallKit.exe` + `ReinstallKit-setup.exe`).
- **Previous release (v1.4.0, 2026-12-25):** faster parallel scanning & filtering, 4-source `programs-report.md`, and opt-in AppData auto-discovery.
- **Previous release (v1.3.1, 2026-12-25):** on-demand GitHub Releases update check in Settings → About.
- **Previous release (v1.3.0, 2026-12-25):** full UI Canon redesign (Variant A).
- **Previous release (v1.2.0, 2026-12-09):** Core copy engine rewrite, dark/light/Windows themes, safe graphics mode, open browser file handling, screen reader support.

## Where work stopped

- **Real clean-Windows restore NOT tested yet:** Actual end-to-end restore onto a fresh Windows installation (including winget installs, WSL archives, Wi-Fi/driver restore, Windows 10) remains untested (planned via Windows Sandbox).
- **UI window checks left open after 1.2.0:**
  - Installed v1.2.0 window was not visually reopened/inspected after silent setup.
  - Native window checks still open: remembering window dimensions, second-instance launch behavior, Windows High Contrast theme, selectable/copyable captions.
  - Verify the new selection scrolling with real drives and native display scaling.
- **Owner external-drive check (from 2026-11-19 incident):** When the foreign external drive that temporarily received `I:` copies (Nov 19–21) is reconnected by the owner, list its `ReinstallKit` / backup folders (read-only) and let the owner decide on cleanup.

## Next steps

1. Visually inspect the installed 1.2.0 UI and verify window size memory / high contrast / scroll-into-view on Backup Drive selection.
2. Perform a full clean-Windows restore drill inside Windows Sandbox or a clean VM.
3. Keep `docs/perf.md` and `assets/catalog.json` up to date as new tools are added.

## Open questions

- Should any non-critical UI polish (window geometry persistence) target a `1.2.1` patch or wait for restore-drill testing first?
