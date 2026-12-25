# Reinstall Kit

Windows backup & post-reinstall restore utility written in Rust with an egui UI (`ValenokMC/reinstall-kit`, GPL-3.0). Builds a single ~2.5 MB self-contained executable (`ReinstallKit.exe`) and Inno Setup installer (`ReinstallKit-setup.exe`). Daily incremental backups copy personal folders, projects, app settings, and encrypted-drive-only secrets to destinations identified strictly by marker file `.reinstallkit-disk`.

## Language

- Communicate with the owner in Russian, plain words.
- Code, commit messages, and agent docs (`AGENTS.md`, `docs/STATUS.md`) are in English; UI texts live in bilingual `assets/lang/{en,ru}.json`.

## Owner & context

- **Public repository.** Never commit personal settings (`settings.json`), `journal.txt`, logs, local Windows user profile or drive paths, keys, or tokens.
- Note the split of responsibilities: application source code lives here; the owner's personal backup list, restore scripts, and schedules live outside this repo.

## Layout

- `src/main.rs` — CLI flags (`--auto`, `--update`, `--update-dry`, `--check`, `--restore-dry`, `--scan`, `--schedule`, `--unschedule`, `--mark`) & app entry.
- `src/scan.rs`, `src/update.rs`, `src/check.rs`, `src/restore.rs`, `src/sync.rs` — core engine (atomic `*.rk-part` copy, 30-day `_versions/`, BitLocker guard, restore steps).
- `src/disk.rs`, `src/sys.rs`, `src/settings.rs`, `src/lang.rs`, `src/out.rs` — marker-file disk lookup, Task Scheduler/Windows APIs, config validation.
- `src/ui/` — egui UI (`theme.rs`, `widgets.rs`, `modal.rs`, `pages/`, headless UI tests `tests.rs`).
- `src/e2e.rs`, `src/testkit.rs` — end-to-end sandboxed tests.
- `assets/catalog.json`, `assets/lang/{en,ru}.json` — known apps catalog & UI strings.
- `installer/ReinstallKit.iss`, `build.ps1`, `build.rs` — build & Inno Setup packaging.

## Stack & commands

Rust (`x86_64-pc-windows-gnu` with MinGW-w64/WinLibs or MSVC), Inno Setup 6 for installer. Because GNU `ld` cannot handle non-Latin paths, `build.ps1` sets a Latin `CARGO_TARGET_DIR`.

```powershell
cargo test --release
powershell -ExecutionPolicy Bypass -File build.ps1
powershell -ExecutionPolicy Bypass -File build.ps1 -Installer
```

## Rules

- **Marker-file invariant (`src/disk.rs`):** Never write a backup to a drive solely by configured drive letter! Destinations MUST contain `ReinstallKit\.reinstallkit-disk` (no marker or duplicate marker = abort without creating folders). Never copy markers or delete anything on foreign drives.
- **BitLocker secret protection:** `secretsOnlyEncrypted` items may only be written to verified BitLocker-protected drives; never loosen this check.
- **Keep `.iss` UTF-8 BOM:** `installer/ReinstallKit.iss` MUST keep its UTF-8 BOM when bumping `#define AppVer` (avoid plain PowerShell `Set-Content` rewrites that drop BOM).
- **Installer safety:** Before running silent install locally, verify `ReinstallKit.exe` is not running and that `settings.json` next to the installed exe is untouched (`verify exe hash == dist` and `settings.json` unchanged).
- **GUI testing note:** Run automated tests in headless/software mode cleanly; never hijack the user's display or close open apps.
- **Single official tool rule:** Keep one official Reinstall Kit executable/schedule (do not create competing backup tools).

## Secrets

- None in repo (`settings.json`, `journal.txt`, `logs/` are in `.gitignore`). User secrets live only on encrypted external destinations when backed up.

## Workflow

- Commit and release (`tag vX.Y.Z`, GitHub Release with `ReinstallKit.exe` + `ReinstallKit-setup.exe`) only on explicit owner request. In PowerShell, pass commit/release messages via `-F <file>`. No AI authorship lines. Never use `--no-verify` or `force push`.

## Status

- Read `docs/STATUS.md` first; update `docs/STATUS.md` at the end of every work session.

## Tool-specific notes

- Use `AGENTS.md` across all agents (`CLAUDE.md` and `GEMINI.md` reference `@AGENTS.md`).

<!-- UI-CANON:START -->
## Интерфейс по UI Canon
Перед созданием или правкой UI подключи глобальный скилл `ui-canon` (UI Canon `CANON.md`) и следуй §1.
Пол (`rules/00-floor.md` в Canon) нерушим.
Прочитай `DESIGN.md` продукта и указанный в нём единый файл токенов.
Нет Паспорта — заведи по `templates/DESIGN.md` из Canon. До кода согласуй Почерк и Замок токенов с владельцем.
Замок токенов обязателен. Изменения сначала запиши в Паспорт, затем в файл токенов.
Вне файла темы запрещены новые шрифты, сырые цвета (`#hex`, `rgb()`, `Color32::from_rgb`) и ручные размеры, кегли и отступы (литералы в `px`, `.size()`, `vec2`).
Для нового элемента копируй ближайшего соседа того же назначения.
Соблюдай «Словарь продукта» из `DESIGN.md` и единый тон. Называй разделы по предмету, без вопросов, «бровей» и хайп-слов.
Перед сдачей пройди Приёмку. Для веба запусти `canon-lint`, для остальных стеков проверь контраст и токены.
Покажи реальные скриншоты экрана.
<!-- UI-CANON:END -->
