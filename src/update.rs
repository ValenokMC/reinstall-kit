//! "Update the kit": copies everything selected into every available place.
//! Only new and changed files are copied; previous versions and deleted files go to
//! "_versions\<date>" and are removed after settings.keepVersionsDays days.
use crate::disk::{self, Place};
use crate::lang::fmt_size;
use crate::out::{Msg, Out};
use crate::scan::EDITOR_CLIS;
use crate::settings::{app_dir, item_title, Item, Settings, KIT_FOLDER};
use crate::sync::{execute, plan_sync, Ctl, Stats};
use crate::{sys, tr};
use chrono::Local;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn pad(s: &str, n: usize) -> String {
    let len = s.chars().count();
    if len > n {
        s.chars().take(n - 1).collect::<String>() + "…"
    } else {
        format!("{}{}", s, " ".repeat(n - len))
    }
}

/// Left in the kit by an update that had errors; removed by the next one without errors.
pub const ERRORS_FILE: &str = "_errors.txt";

/// When the last update of the kit had errors: (date and time, path of its log).
pub fn last_errors(kit: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(kit.join(ERRORS_FILE)).ok()?;
    let mut lines = text.lines();
    let when = lines.next().unwrap_or("").trim().to_string();
    let log = lines.nth(1).unwrap_or("").trim().to_string();
    Some((when, log))
}

pub fn journal(text: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(app_dir().join("journal.txt")) {
        let _ = writeln!(f, "{} {}", Local::now().format("%Y-%m-%d %H:%M"), text);
    }
}
pub fn last_journal_line(kind: &str) -> Option<String> {
    let text = fs::read_to_string(app_dir().join("journal.txt")).ok()?;
    text.lines().rev().find(|l| l.contains(kind)).map(|s| s.to_string())
}

pub fn log_file(prefix: &str, dry: bool) -> PathBuf {
    let dir = app_dir().join("logs");
    let _ = fs::create_dir_all(&dir);
    dir.join(format!("{}_{}{}.log", prefix, Local::now().format("%Y-%m-%d_%H%M"), if dry { "_dry" } else { "" }))
}
pub fn append_log(log: &Path, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(log) {
        for l in lines {
            let _ = writeln!(f, "{}", l);
        }
    }
}

fn write_text(path: &Path, text: &str) {
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    let _ = fs::write(path, text);
}

fn csv(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Table of installed programs from the registry (includes what winget does not know about).
#[cfg(test)]
fn installed_programs_csv() -> String {
    programs_csv(&registry_programs())
}

type Program = (String, String, String, String);

fn registry_programs() -> Vec<Program> {
    use winreg::enums::*;
    let mut rows: Vec<(String, String, String, String)> = vec![];
    for (hive, path) in [
        (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    ] {
        let Ok(key) = winreg::RegKey::predef(hive).open_subkey(path) else { continue };
        for name in key.enum_keys().flatten() {
            let Ok(sub) = key.open_subkey(&name) else { continue };
            let get = |v: &str| sub.get_value::<String, _>(v).unwrap_or_default();
            let display = get("DisplayName");
            if display.is_empty() || sub.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
                continue;
            }
            rows.push((display, get("DisplayVersion"), get("Publisher"), get("InstallLocation")));
        }
    }
    rows.sort_by_key(|r| r.0.to_lowercase());
    rows.dedup_by_key(|r| r.0.to_lowercase());
    rows
}

fn programs_csv(rows: &[Program]) -> String {
    let mut s = String::from("\u{feff}\"DisplayName\",\"DisplayVersion\",\"Publisher\",\"InstallLocation\"\r\n");
    for r in rows {
        s += &format!("{},{},{},{}\r\n", csv(&r.0), csv(&r.1), csv(&r.2), csv(&r.3));
    }
    s
}

fn store_programs() -> Option<Vec<Program>> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let script = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Get-AppxPackage | Where-Object {
    !$_.IsFramework -and !$_.NonRemovable -and
    $_.Name -notmatch '^Microsoft\.(Windows|VCLibs|UI\.|NET\.|Services\.)'
} | ForEach-Object {
    ConvertTo-Json -Compress -InputObject @($_.Name, [string]$_.Version, $_.Publisher, $_.PackageFamilyName)
}"#;
    let exe = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut child = Command::new(exe).args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(0x0800_0000).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        pipe.read_to_string(&mut text).ok()?;
        Some(text)
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if start.elapsed() < Duration::from_secs(8) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let text = reader.join().ok()??;
    Some(text.trim_start_matches('\u{feff}').lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
}

fn portable_programs(items: &[&Item], always: &[String]) -> Vec<String> {
    use std::os::windows::fs::MetadataExt;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut names = vec![];
    for item in items.iter().filter(|m| m.enabled && !m.secret && matches!(m.group.as_str(), "custom" | "installers")) {
        if std::time::Instant::now() >= deadline { break; }
        let mut patterns = item.exclude.clone();
        patterns.extend_from_slice(always);
        patterns.extend_from_slice(&item.secret_files);
        let filter = crate::sync::Filter::new(&patterns);
        let Ok(entries) = fs::read_dir(sys::item_path(item)) else { continue };
        for e in entries.flatten() {
            if std::time::Instant::now() >= deadline { break; }
            let Ok(md) = e.metadata() else { continue };
            if md.file_attributes() & 0x400 != 0 { continue; }
            let name = e.file_name().to_string_lossy().into_owned();
            if !item.files.is_empty() && !item.files.iter().any(|f| f.eq_ignore_ascii_case(&name)) { continue; }
            if md.is_dir() {
                if filter.dir_excluded(&name) || filter.excluded(&name) { continue; }
            } else {
                let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
                if !matches!(ext.as_str(), "exe" | "msi") || filter.excluded(&name) { continue; }
            }
            names.push(format!("{} / {}{}", item.title, name, if md.is_dir() { "/" } else { "" }));
        }
    }
    names.sort();
    names.dedup();
    names
}

fn report_text(s: &str) -> String {
    s.replace(['\r', '\n'], " ").replace('&', "&amp;").replace('<', "&lt;").replace('[', "\\[")
}

fn programs_report(export: &str, registry: &[Program], store: Option<&[Program]>, portable: &[String]) -> String {
    use std::collections::{BTreeSet, HashSet};
    let data: serde_json::Value = serde_json::from_str(export.trim_start_matches('\u{feff}')).unwrap_or_default();
    let ids: BTreeSet<_> = data["Sources"].as_array().into_iter().flatten()
        .flat_map(|source| source["Packages"].as_array().into_iter().flatten())
        .filter_map(|pkg| pkg["PackageIdentifier"].as_str()).filter(|id| !id.is_empty()).collect();
    let normalize = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let mut known = HashSet::new();
    let mut report = String::from("# Программы\n\n## Автоматическая установка (winget)\n\n");
    if ids.is_empty() { report.push_str("Список winget пуст или недоступен.\n"); }
    for id in ids {
        report += &format!("- {}\n", report_text(id));
        known.insert(normalize(id));
        // Winget normally exports Publisher.Package, without a display name.
        if let Some((_, package)) = id.split_once('.') { known.insert(normalize(package)); }
    }
    known.remove("");
    report += "\n## Установить вручную (нет в winget)\n\nСопоставление по названиям приблизительное.\n";
    for (title, rows) in [("Реестр Windows", Some(registry)), ("Microsoft Store", store)] {
        report += &format!("\n### {title}\n\n");
        let Some(rows) = rows else { report += "Список недоступен.\n"; continue };
        let mut manual = BTreeSet::new();
        for (name, version, publisher, extra) in rows {
            let key = normalize(name);
            if known.contains(&key) || known.contains(&(normalize(publisher) + &key))
                || (title == "Microsoft Store" && known.contains(&normalize(extra))) { continue; }
            let field = |s: &str| if s.is_empty() { "—".to_string() } else { report_text(s) };
            manual.insert(format!("- {} · {} · {}\n", field(name), field(version), field(publisher)));
        }
        if manual.is_empty() { report += "Нет записей.\n"; }
        for line in manual { report += &line; }
    }
    if !portable.is_empty() {
        report += "\n## Портативные программы и установщики\n\n";
        for name in portable { report += &format!("- {}\n", report_text(name)); }
    }
    report
}

fn utf16_bytes(s: &str) -> Vec<u8> {
    let mut v = vec![0xff, 0xfe];
    for u in s.encode_utf16() {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v
}

fn age_days(p: &Path) -> Option<f64> {
    let m = fs::metadata(p).ok()?.modified().ok()?;
    Some(m.elapsed().ok()?.as_secs_f64() / 86400.0)
}

fn git_row(r: &str) -> String {
    let g = |args: &[&str]| sys::run("git", &[&["-C", r], args].concat()).map(|(_, o)| o.trim().to_string()).unwrap_or_default();
    // one call gives the branch and the uncommitted changes
    let status = g(&["status", "--porcelain=v2", "--branch"]);
    let branch = status.lines().find_map(|l| l.strip_prefix("# branch.head ")).unwrap_or("").trim().replace("(detached)", "HEAD");
    let dirty = status.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).count();
    format!("{},{},{},{},{}\r\n", csv(r), csv(&branch), csv(&g(&["log", "-1", "--format=%h %ci %s"])), dirty, csv(&g(&["remote", "get-url", "origin"])))
}

/// `npm ls -g` costs a second even when there is nothing to list; ask only where global packages can be.
fn npm_may_have_globals() -> bool {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    Path::new(&appdata).join("npm").is_dir()
        || std::env::var_os("NPM_CONFIG_PREFIX").is_some()
        || std::env::var("USERPROFILE").map(|u| Path::new(&u).join(".npmrc").exists()).unwrap_or(false)
}

/// Lists and system things, collected once into `dir` (a temporary folder) and then copied into every kit.
/// The external programs run side by side. Returns the names of the lists that were made.
fn collect_inventory(s: &Settings, items: &[&Item], dir: &Path) -> Vec<String> {
    let _ = fs::create_dir_all(dir);
    let inv = &s.inventory;
    let mut done: Vec<String> = vec![];
    std::thread::scope(|sc| {
        let programs = inv.programs.then(|| {
            sc.spawn(|| {
                let f = dir.join("winget-export.json");
                if sys::has_tool("winget") {
                    sys::run("winget", &["export", "-o", &f.to_string_lossy(), "--accept-source-agreements", "--disable-interactivity"]);
                }
                let export = fs::read_to_string(f).unwrap_or_default();
                let registry = registry_programs();
                write_text(&dir.join("installed-programs.csv"), &programs_csv(&registry));
                let store = store_programs();
                let portable = portable_programs(items, &s.exclude_always);
                write_text(&dir.join("programs-report.md"), &programs_report(&export, &registry, store.as_deref(), &portable));
            })
        });
        let extensions = inv.extensions.then(|| {
            sc.spawn(|| {
                std::thread::scope(|s2| {
                    for cli in EDITOR_CLIS.iter().filter(|c| sys::has_tool(c)) {
                        s2.spawn(move || {
                            if let Some((0, text)) = sys::run(cli, &["--list-extensions"]) {
                                if !text.trim().is_empty() {
                                    write_text(&dir.join(format!("extensions-{}.txt", cli)), &text);
                                }
                            }
                        });
                    }
                });
            })
        });
        let packages = inv.packages.then(|| {
            sc.spawn(|| {
                std::thread::scope(|s2| {
                    s2.spawn(|| {
                        if let Some((0, text)) = sys::run("pip", &["list", "--format=freeze", "--disable-pip-version-check"]) {
                            write_text(&dir.join("pip-global.txt"), &text);
                        }
                    });
                    if npm_may_have_globals() {
                        s2.spawn(|| {
                            if let Some((_, text)) = sys::run("npm", &["ls", "-g", "--depth=0", "--json"]) {
                                if text.trim_start().starts_with('{') {
                                    write_text(&dir.join("npm-global.json"), &text);
                                }
                            }
                        });
                    }
                });
            })
        });
        let tasks = inv.tasks.then(|| {
            sc.spawn(|| {
                let td = dir.join("tasks");
                let _ = fs::create_dir_all(&td);
                for (name, xml) in sys::user_tasks() {
                    if let Some(file) = sys::task_file(&name) {
                        let path = td.join(file);
                        let _ = fs::create_dir_all(path.parent().unwrap()).and_then(|_| fs::write(path, utf16_bytes(&xml)));
                    }
                }
            })
        });
        let startup = inv.startup.then(|| {
            sc.spawn(|| {
                let sd = dir.join("startup");
                let _ = fs::create_dir_all(&sd);
                if let Some(st) = sys::known_folder("Startup") {
                    if let Ok(rd) = fs::read_dir(st) {
                        for e in rd.flatten() {
                            let name = e.file_name();
                            if e.path().is_file() && name.to_string_lossy().to_lowercase() != "desktop.ini" {
                                let _ = fs::copy(e.path(), sd.join(name));
                            }
                        }
                    }
                }
                let reg = dir.join("startup-registry.reg");
                sys::run("reg", &["export", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", &reg.to_string_lossy(), "/y"]);
            })
        });
        // How the system was laid out - for reference; the kit never changes these things itself.
        let layout = sc.spawn(|| {
            let mut layout = String::from("Drives:\r\n");
            // (tests do not ask the real disks)
            #[cfg(not(test))]
            for d in sys::drives() {
                layout += &format!("  {} {:<14} {:>8.0} GB, free {:>8.0} GB{}\r\n", d.root, d.label, d.total as f64 / 1073741824.0, d.free as f64 / 1073741824.0, if d.enc { ", BitLocker" } else { "" });
            }
            layout += "Profile folders:\r\n";
            for k in ["Desktop", "MyDocuments", "MyPictures", "MyVideos", "MyMusic", "Downloads"] {
                layout += &format!("  {:<12} = {}\r\n", k, sys::known_folder(k).unwrap_or_default());
            }
            layout += &format!("WSL: {}\r\n", sys::wsl_distros().join(", "));
            layout += &format!("Computer: {}\r\n", std::env::var("COMPUTERNAME").unwrap_or_default());
            write_text(&dir.join("system-layout.txt"), &layout);
        });
        // State of git repositories in project folders: branch, last commit, uncommitted changes.
        let git = sys::has_tool("git").then(|| {
            sc.spawn(|| {
                let mut repos: Vec<String> = vec![];
                for m in items.iter().filter(|m| m.group == "projects") {
                    let p = sys::item_path(m);
                    if Path::new(&p).join(".git").exists() {
                        repos.push(p.clone());
                    }
                    if let Ok(rd) = fs::read_dir(&p) {
                        for e in rd.flatten() {
                            if e.path().join(".git").exists() {
                                repos.push(e.path().to_string_lossy().into_owned());
                            }
                        }
                    }
                }
                if repos.is_empty() {
                    return;
                }
                let next = std::sync::atomic::AtomicUsize::new(0);
                let rows: std::sync::Mutex<Vec<(usize, String)>> = std::sync::Mutex::new(vec![]);
                std::thread::scope(|s2| {
                    for _ in 0..repos.len().min(3) {
                        s2.spawn(|| loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(r) = repos.get(i) else { break };
                            let row = git_row(r);
                            if let Ok(mut v) = rows.lock() {
                                v.push((i, row));
                            }
                        });
                    }
                });
                let mut rows = rows.into_inner().unwrap_or_default();
                rows.sort_by_key(|r| r.0);
                let mut text = String::from("\u{feff}\"Repo\",\"Branch\",\"Commit\",\"Dirty\",\"Remote\"\r\n");
                for (_, r) in rows {
                    text += &r;
                }
                write_text(&dir.join("git-repos-state.csv"), &text);
            })
        });
        for (flag, name) in [(programs, "inv.programs"), (extensions, "inv.extensions"), (packages, "inv.packages"), (tasks, "inv.tasks"), (startup, "inv.startup")] {
            if let Some(h) = flag {
                let _ = h.join();
                done.push(tr!(name));
            }
        }
        let _ = layout.join();
        if let Some(h) = git {
            let _ = h.join();
        }
    });
    done
}

/// Copies a folder tree (files are overwritten, nothing else is touched).
fn copy_tree(from: &Path, to: &Path) {
    let _ = fs::create_dir_all(to);
    if let Ok(rd) = fs::read_dir(from) {
        for e in rd.flatten() {
            let target = to.join(e.file_name());
            if e.path().is_dir() {
                copy_tree(&e.path(), &target);
            } else {
                let _ = fs::copy(e.path(), &target);
            }
        }
    }
}

/// `C:\a\b` -> `/mnt/c/a/b`, the way WSL sees a Windows path. None for anything that is not a drive path.
pub fn wsl_path(p: &str) -> Option<String> {
    let b = p.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return None;
    }
    Some(format!("/mnt/{}{}", (b[0] as char).to_ascii_lowercase(), p[2..].replace('\\', "/")))
}

/// Puts the collected lists into this kit and adds what depends on the kit itself: WSL archives, Wi-Fi, drivers.
// Kept in memory only, never in the shared temporary inventory directory.
#[derive(Default)]
struct WifiExport {
    profiles: Option<Vec<(std::ffi::OsString, Vec<u8>)>>,
}

fn read_wifi_profiles(dir: &Path) -> std::io::Result<Vec<(std::ffi::OsString, Vec<u8>)>> {
    let mut profiles = vec![];
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if e.file_type()?.is_file() && e.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xml")) {
            profiles.push((e.file_name(), fs::read(e.path())?));
        }
    }
    Ok(profiles)
}

fn save_inventory(wifi: &mut WifiExport, s: &Settings, kit: &Path, enc: bool, may_purge: bool, collected: &Path, mut done: Vec<String>, out: &Out) {
    let dir = kit.join("inventory");
    let _ = fs::create_dir_all(&dir);
    for sub in ["tasks", "startup"] {
        if collected.join(sub).is_dir() {
            let _ = fs::remove_dir_all(dir.join(sub)); // these two are rebuilt from scratch each time
        }
    }
    copy_tree(collected, &dir);
    let inv = &s.inventory;
    let allowed = !s.secrets_only_encrypted || enc;
    if !allowed && may_purge {
        if let Err(e) = fs::remove_file(dir.join("user-env.json")) {
            if e.kind() != std::io::ErrorKind::NotFound {
                out.line(tr!("env.fail"));
            }
        }
    }
    if inv.env {
        if !allowed {
            out.line(tr!("upd.env.enc"));
        }
        if crate::environment::backup(&dir, allowed) {
            done.push(tr!("inv.env"));
        } else {
            out.line(tr!("env.fail"));
        }
    }
    if inv.wsl {
        // Home folders of each Linux distribution, once a week.
        for distro in sys::wsl_distros() {
            let safe: String = distro.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
            let tgz = kit.join("wsl").join(format!("{}-home.tgz", safe));
            if age_days(&tgz).map(|a| a < 7.0).unwrap_or(false) {
                continue;
            }
            let tmp = PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into())).join("ReinstallKit");
            let _ = fs::create_dir_all(&tmp);
            let _ = fs::create_dir_all(kit.join("wsl"));
            let t = tmp.join(format!("{}-home.tgz", safe));
            let ts = t.to_string_lossy().into_owned();
            let ok = match wsl_path(&ts) {
                Some(lin) => sys::run_ok("wsl", &["-d", &distro, "-u", "root", "--", "tar", "-czf", &lin, "-C", "/home", "."]),
                None => false,
            };
            if ok && fs::metadata(&t).map(|m| m.len() > 0).unwrap_or(false) && (fs::rename(&t, &tgz).is_ok() || fs::copy(&t, &tgz).is_ok()) {
                out.line(tr!("upd.wsl.ok", distro));
            } else {
                out.line(tr!("upd.wsl.fail", distro));
            }
            let _ = fs::remove_file(&t);
        }
    }
    if inv.wifi {
        if s.secrets_only_encrypted && !enc {
            out.line(tr!("upd.wifi.enc"));
            // Wi-Fi keys saved here earlier (in clear text) go too, by the same rule as the other secrets.
            if may_purge {
                let _ = fs::remove_dir_all(dir.join("wifi"));
            }
        } else {
            let wd = dir.join("wifi");
            let _ = fs::remove_dir_all(&wd);
            let _ = fs::create_dir_all(&wd);
            let saved = if let Some(profiles) = &wifi.profiles {
                profiles.iter().all(|(name, data)| fs::write(wd.join(name), data).is_ok())
            } else {
                let folder = format!("folder={}", wd.to_string_lossy());
                let mut args = vec!["wlan", "export", "profile", &folder];
                if sys::is_elevated() { args.push("key=clear"); }
                let ok = sys::run_ok("netsh", &args);
                if ok {
                    wifi.profiles = read_wifi_profiles(&wd).ok();
                }
                ok
            };
            if !saved {
                out.line(tr!("upd.wifi.fail"));
            } else if sys::is_elevated() {
                done.push(tr!("inv.wifi"));
            } else {
                out.line(tr!("upd.wifi.nopass"));
            }
        }
    }
    if inv.drivers {
        let dd = kit.join("drivers");
        if age_days(&dd.join("_exported.txt")).map(|a| a < 30.0).unwrap_or(false) {
            // exported recently
        } else if sys::is_elevated() {
            let _ = fs::create_dir_all(&dd);
            sys::run("pnputil", &["/export-driver", "*", &dd.to_string_lossy()]);
            write_text(&dd.join("_exported.txt"), &Local::now().format("%Y-%m-%d").to_string());
            done.push(tr!("inv.drivers"));
        } else {
            out.line(tr!("upd.drivers.admin"));
        }
    }
    if !done.is_empty() {
        out.line(tr!("upd.inventory", done.join(", ")));
    }
}

/// Same size and (to 2 s) the same time.
fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(x), Ok(y)) = (fs::metadata(a), fs::metadata(b)) else { return false };
    if x.len() != y.len() {
        return false;
    }
    match (x.modified(), y.modified()) {
        (Ok(p), Ok(q)) => p.duration_since(q).unwrap_or_else(|e| e.duration()).as_secs() < 2,
        _ => false,
    }
}

/// The kit carries its own copy of the program, so it can restore on a clean Windows with nothing installed.
fn copy_program_into(kit: &Path) {
    let dir = kit.join("_kit");
    let _ = fs::create_dir_all(&dir);
    #[cfg(test)]
    let exe: std::io::Result<PathBuf> = Ok(app_dir().join("ReinstallKit.exe")); // a small stand-in: the test program itself is big
    #[cfg(not(test))]
    let exe = std::env::current_exe();
    if let Ok(exe) = exe {
        let target = dir.join("ReinstallKit.exe");
        if !same_file(&exe, &target) {
            let _ = fs::copy(&exe, &target);
        }
    }
    for f in ["settings.json", "catalog.json"] {
        let p = app_dir().join(f);
        if p.exists() {
            let _ = fs::copy(&p, dir.join(f));
        }
    }
    write_text(&kit.join("Open Reinstall Kit.cmd"), "@echo off\r\nstart \"\" \"%~dp0_kit\\ReinstallKit.exe\"\r\n");
}

/// Old versions and old logs are removed, so nothing piles up.
/// A folder of "_versions" made by the program: its name is a date, 2026-01-31. Anything else there was
/// put by hand and is never removed (Check names it).
pub fn is_day_folder(name: &str) -> bool {
    name.len() == 10 && name.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() })
}

fn prune(kit: &Path, keep_days: i64) {
    let limit = (Local::now().date_naive() - chrono::Duration::days(keep_days)).format("%Y-%m-%d").to_string();
    if let Ok(rd) = fs::read_dir(kit.join("_versions")) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if is_day_folder(&name) && name < limit {
                let _ = fs::remove_dir_all(crate::sync::long(&e.path()));
            }
        }
    }
    if let Ok(rd) = fs::read_dir(app_dir().join("logs")) {
        for e in rd.flatten() {
            if age_days(&e.path()).map(|a| a > 60.0).unwrap_or(false) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// On a disk that is not encrypted the secrets must not stay: their folders and the secret files of other
/// items are removed from the kit and from "_versions". This is the one place where files are really deleted,
/// and it only touches secret paths of the items inside the kit. Returns the number of files removed.
fn purge_secrets(kit: &Path, items: &[&Item], out: &Out, errors: &mut Vec<String>) -> u64 {
    let days: Vec<PathBuf> = fs::read_dir(kit.join("_versions")).map(|rd| rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.path()).collect()).unwrap_or_default();
    let mut total = 0;
    for m in items {
        if m.dest.is_empty() || crate::settings::dest_problem(&m.dest).is_some() {
            continue; // never delete by a path that was not checked
        }
        let mut n = 0;
        let mut places = vec![kit.join(&m.dest)];
        places.extend(days.iter().map(|d| d.join(&m.dest)));
        if m.secret {
            for p in &places {
                match crate::sync::purge_dir(p) {
                    Ok(c) => n += c,
                    Err(e) => errors.push(format!("{}: {}", p.display(), e)),
                }
            }
        } else if !m.secret_files.is_empty() {
            for p in &places {
                let (c, errs) = crate::sync::purge_matching(p, &m.secret_files);
                n += c;
                errors.extend(errs);
            }
        }
        if n > 0 {
            out.line(tr!("upd.purged", item_title(m), n));
            total += n;
        }
    }
    total
}

/// One folder of one item, ready to be copied.
struct Job<'a> {
    title: String,
    name: String,
    item: Option<&'a Item>,
    plan: Option<crate::sync::Plan>,
    errs: Vec<String>,
    /// Ready-made row for an item that is not copied here.
    row: Option<String>,
}

/// Exit codes: 0 done, 1 done with errors or with a place or item that was skipped, 2 nothing to do or
/// not set up, 3 skipped (automatic run), 4 stopped on request.
pub fn run(dry: bool, auto: bool, out: Out) -> i32 {
    let code = run_inner(dry, auto, &out);
    out.send(Msg::Done(code));
    code
}

fn run_inner(dry: bool, auto: bool, out: &Out) -> i32 {
    // Nothing in the journal for a dry run: it would pass as the last real run.
    let jr = |text: &str| {
        if !dry {
            journal(text);
        }
    };
    let s = match Settings::load_checked(&crate::settings::settings_path()) {
        Ok(Some(s)) => s,
        Ok(None) => {
            if !auto {
                out.line(tr!("upd.notconfigured"));
            }
            return if auto { 3 } else { 2 };
        }
        Err(e) => {
            let text = tr!("upd.badsettings", e);
            out.line(text.clone());
            jr(&format!("skip: {}", text));
            if auto && !dry {
                out.send(Msg::Toast(tr!("toast.badsettings"), e));
            }
            return if auto { 3 } else { 2 };
        }
    };
    // Items whose folder inside the kit is unusable are not copied, and that is said loudly.
    let bad = s.validate();
    for (_, msg) in &bad {
        out.line(msg.clone());
        jr(&format!("skip: {}", msg));
    }
    let items: Vec<&Item> = s.items.iter().enumerate().filter(|(i, m)| m.enabled && !bad.iter().any(|(b, _)| b == i)).map(|(_, m)| m).collect();
    let dests = s.dests();
    if dests.is_empty() || items.is_empty() {
        if !auto {
            out.line(tr!("upd.notconfigured"));
        }
        return if auto { 3 } else { 2 };
    }
    let Some(_lock) = sys::single_instance() else {
        if !auto {
            out.line(tr!("upd.running"));
        } else {
            journal(&format!("skip: {}", tr!("upd.running")));
        }
        return if auto { 3 } else { 2 };
    };

    // Which places are available right now. A place is found by the marker file inside its kit folder,
    // never by the drive letter alone: letters move when another disk is plugged in. No marker (or the
    // marker on several disks) means nothing is copied there and no folder is created.
    let mut targets: Vec<PathBuf> = vec![];
    let mut problems: Vec<String> = vec![];
    let mut skipped = bad.len();
    for d in &dests {
        let place = match disk::resolve(d) {
            Place::Ready(p) => p,
            Place::Offline => {
                if !auto {
                    out.line(tr!("upd.dest.missing", d));
                    skipped += 1; // by hand an unplugged disk is a reason to tell; on schedule it is the normal state
                }
                continue;
            }
            Place::Unmarked(found) => {
                let mut text = tr!("upd.dest.nomark", d, disk::MARKER);
                if !found.is_empty() {
                    text = format!("{} {}", text, tr!("upd.dest.unmarked", found.join(", ")));
                }
                out.line(text.clone());
                jr(&format!("skip: {}", text));
                problems.push(d.clone());
                skipped += 1;
                continue;
            }
            Place::Many(found) => {
                let text = tr!("upd.dest.many", d, found.join(", "));
                out.line(text.clone());
                jr(&format!("skip: {}", text));
                problems.push(d.clone());
                skipped += 1;
                continue;
            }
        };
        if !place.trim_end_matches('\\').eq_ignore_ascii_case(d.trim_end_matches('\\')) {
            out.line(tr!("upd.dest.moved", d, place));
        }
        let kit = Path::new(&place).join(KIT_FOLDER);
        if auto && age_days(&kit.join("_updated.txt")).map(|a| a * 24.0 < 20.0).unwrap_or(false) {
            continue; // updated less than 20 hours ago
        }
        targets.push(kit);
    }
    if targets.is_empty() {
        if !auto {
            out.line(tr!("upd.nowhere"));
        } else if !problems.is_empty() && s.notify {
            out.send(Msg::Toast(tr!("toast.nomark"), problems.join("; ")));
        }
        return if auto { 3 } else { 2 };
    }

    let stamp = Local::now().format("%Y-%m-%d").to_string();
    let log = log_file("update", dry);
    let steps = targets.len() * (items.len() + 2);
    let mut step = 0;
    let mut any_err = 0u64;
    let mut toast: Vec<String> = vec![];
    let wanted = s.copy_threads as usize;
    let mut ctl = Ctl::new(Some(out.clone()), wanted);
    ctl.background = auto;
    if auto {
        sys::background_thread();
    }
    let inv_dir = std::env::temp_dir().join(format!("ReinstallKit-lists-{}-{}", std::process::id(), Local::now().format("%s%f")));

    let code = std::thread::scope(|sc| {
        // The lists of programs and the like are collected while the files are being copied.
        let mut collector = if dry { None } else { Some(sc.spawn(|| collect_inventory(&s, &items, &inv_dir))) };
        let mut collected: Option<Vec<String>> = None;

        let mut wifi = WifiExport::default();
        for kit in &targets {
            let started = std::time::Instant::now();
            let kit_s = kit.to_string_lossy().into_owned();
            let place = kit.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            // One update of a kit at a time, whichever copy of the program runs it.
            let Some(_kit_lock) = sys::lock_kit(kit) else {
                out.line(tr!("upd.kit.busy", kit_s));
                jr(&format!("skip: {}", tr!("upd.kit.busy", kit_s)));
                skipped += 1;
                continue;
            };
            ctl.watch_place(kit);
            let enc = sys::is_encrypted(&kit_s);
            ctl.set_threads(sys::threads_for(sys::media_of(&kit_s), wanted, auto));
            let secrets_off = s.secrets_only_encrypted && !enc;
            // Deleting secrets needs certainty: never from the scheduled run, and only when Windows says the
            // disk has no BitLocker at all (not suspended, not still encrypting, not "cannot tell").
            let may_purge = secrets_off && !dry && !auto && sys::surely_not_encrypted(&kit_s);
            // The kit folder is never created here: it already exists, because the marker is inside it.
            out.line("");
            out.line(format!("{}{}{}", tr!("upd.kit", kit_s), if enc { format!("  {}", tr!("upd.kit.enc")) } else { String::new() }, if dry { format!("   {}", tr!("upd.dry")) } else { String::new() }));
            let mut total = Stats::default();
            let mut rows: Vec<String> = vec![];
            let mut log_errs: Vec<String> = vec![];

            if may_purge {
                let removed = purge_secrets(kit, &items, out, &mut log_errs);
                total.errors += log_errs.len() as u64;
                if removed > 0 {
                    jr(&format!("secrets removed from {}: {}", place, removed));
                }
            } else if secrets_off && !dry && items.iter().any(|m| (m.secret || !m.secret_files.is_empty()) && crate::settings::dest_problem(&m.dest).is_none() && kit.join(&m.dest).exists()) {
                out.line(tr!("upd.secrets.kept"));
            }

            // First look at everything, so the window knows how much there is to copy.
            out.status(tr!("upd.step.plan"));
            let mut jobs: Vec<Job> = vec![];
            for m in &items {
                let title = item_title(m);
                let name = pad(&title, 35);
                let mut job = Job { title, name, item: Some(m), plan: None, errs: vec![], row: None };
                if m.secret && secrets_off {
                    job.row = Some(format!("{} {}", job.name, tr!("upd.row.enc")));
                } else {
                    let src = sys::item_path(m);
                    if src.is_empty() || !Path::new(&src).is_dir() {
                        job.row = Some(format!("{} {}", job.name, tr!("upd.row.missing")));
                    } else {
                        let mut ex = m.exclude.clone();
                        if ["personal", "projects", "custom"].contains(&m.group.as_str()) {
                            ex.extend(s.exclude_always.iter().cloned());
                        }
                        if secrets_off {
                            ex.extend(m.secret_files.iter().cloned());
                        }
                        let versions = kit.join("_versions").join(&stamp).join(&m.dest);
                        job.plan = Some(plan_sync(Path::new(&src), &kit.join(&m.dest), &versions, Some(kit), &ex, &m.files, ctl.threads(), &mut job.errs));
                        if let Some(p) = &mut job.plan {
                            // An open browser keeps its cookies and the like locked: not an error of the copy.
                            p.busy_ok = m.group == "browsers";
                            ctl.plan(p.bytes());
                        }
                    }
                }
                jobs.push(job);
                if ctl.stopped() {
                    break;
                }
            }
            ctl.report(true);

            for job in jobs {
                step += 1;
                out.progress(step, steps, &job.title);
                if ctl.stopped() {
                    break;
                }
                if let Some(r) = job.row {
                    out.line(r.clone());
                    rows.push(r);
                    continue;
                }
                let (Some(plan), Some(_)) = (job.plan, job.item) else { continue };
                let mut errs = job.errs;
                let st = execute(&plan, dry, &ctl, &mut errs);
                ctl.report(true);
                append_log(&log, &errs);
                total.copied += st.copied;
                total.bytes += st.bytes;
                total.versioned += st.versioned;
                total.errors += st.errors;
                total.cleaned += st.cleaned;
                total.stopped |= st.stopped;
                let r = format!("{} {}", job.name, tr!("upd.row", format!("{:>6}", st.copied), format!("{:>9}", fmt_size(st.bytes)), format!("{:>5}", st.versioned), st.errors));
                out.line(r.clone());
                rows.push(r);
                if st.held > 0 {
                    out.line(tr!("upd.held", job.title, st.held));
                }
                if st.links > 0 {
                    out.line(tr!("upd.links", job.title, st.links));
                    append_log(&log, &plan.links.iter().map(|l| tr!("upd.link.log", l)).collect::<Vec<_>>());
                }
                if st.cloud > 0 {
                    out.line(tr!("upd.cloud", job.title, st.cloud));
                }
                if st.busy > 0 {
                    out.line(tr!("upd.busy", job.title, st.busy));
                }
                if ctl.place_lost() {
                    break;
                }
                if st.cleaned > 0 {
                    out.line(tr!("upd.cleaned", st.cleaned));
                }
                if st.stopped {
                    break;
                }
            }
            append_log(&log, &log_errs);

            // The disk was unplugged or swapped meanwhile: nothing more is written there.
            if ctl.place_lost() || !ctl.place_ok() {
                let text = tr!("upd.place.lost", place);
                out.line(text.clone());
                jr(&format!("update: {}", text));
                any_err += 1;
                toast.push(text);
                continue;
            }
            if total.stopped || ctl.stopped() {
                out.line(tr!("upd.stopped"));
                jr("update: stopped on request");
                return 4;
            }

            step += 1;
            out.progress(step, steps, &tr!("upd.step.inventory"));
            if !dry {
                if let Some(h) = collector.take() {
                    collected = h.join().ok();
                }
                save_inventory(&mut wifi, &s, kit, enc, may_purge, &inv_dir, collected.clone().unwrap_or_default(), out);
            }
            step += 1;
            out.progress(step, steps, &tr!("upd.step.finish"));
            if !dry && !ctl.place_ok() {
                let text = tr!("upd.place.lost", place);
                out.line(text.clone());
                jr(&format!("update: {}", text));
                any_err += 1;
                toast.push(text);
                continue;
            }
            if !dry {
                copy_program_into(kit);
                prune(kit, s.keep_days());
            }

            let free = sys::root_of(&kit_s).and_then(|r| sys::free_space(&r)).map(|f| f.0).unwrap_or(0);
            let took = crate::lang::fmt_duration(started.elapsed().as_secs());
            let mut sum = tr!("upd.sum", place, total.copied, fmt_size(total.bytes), total.versioned, total.errors, took, fmt_size(free));
            if dry {
                sum = format!("{} {}", sum, tr!("upd.dry"));
            }
            out.line(format!("{} {}", tr!("upd.total"), sum));
            if total.errors > 0 {
                out.line(tr!("upd.errhint", log.display()));
            }
            jr(&format!("update: {}", sum));
            any_err += total.errors;
            toast.push(if total.errors > 0 { tr!("toast.line.err", place, total.errors) } else { tr!("toast.line.ok", place, total.copied) });
            // "Updated" is written only after a copy without errors: a failed one is tried again at the next run.
            if !dry && total.errors == 0 {
                let text = format!("{}\r\n{}\r\n\r\n{}\r\n", Local::now().format("%Y-%m-%d %H:%M"), sum, rows.join("\r\n"));
                write_text(&kit.join("_updated.txt"), &text);
                let _ = fs::remove_file(kit.join(ERRORS_FILE));
            }
            // A copy with errors leaves a note in the kit, so that Check and the window can say so
            // (the stamp above stays as it was: the kit is as fresh as the last copy without errors).
            if !dry && total.errors > 0 {
                let text = format!("{}\r\n{}\r\n{}\r\n", Local::now().format("%Y-%m-%d %H:%M"), sum, log.display());
                write_text(&kit.join(ERRORS_FILE), &text);
            }
        }
        -1
    });
    let _ = fs::remove_dir_all(&inv_dir);
    if code == 4 {
        return 4;
    }

    if auto && !dry && s.notify {
        for p in &problems {
            toast.push(tr!("toast.line.nomark", p));
        }
        out.send(Msg::Toast(if any_err > 0 || !problems.is_empty() { tr!("toast.err") } else { tr!("toast.ok") }, toast.join("; ")));
    }
    if any_err > 0 || skipped > 0 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_separates_winget_manual_store_and_portable() {
        let export = r#"{"Sources":[{"Packages":[{"PackageIdentifier":"Vendor.MyTool"}]},{"Packages":[{"PackageIdentifier":"Store.Photo"}]}]}"#;
        let row = |name: &str| (name.to_string(), "1.2".into(), "Vendor".into(), String::new());
        let report = programs_report(export, &[row("My Tool"), row("Manual")], Some(&[row("Store.Photo"), row("Paint")]), &["Apps / setup.exe".into()]);
        let (auto, manual) = report.split_once("## Установить вручную").unwrap();
        assert!(auto.contains("Vendor.MyTool") && auto.contains("Store.Photo"));
        assert!(!manual.contains("My Tool") && !manual.contains("Store.Photo"));
        let (registry, rest) = manual.split_once("### Microsoft Store").unwrap();
        assert!(registry.contains("Manual · 1.2 · Vendor"));
        let (store, files) = rest.split_once("## Портативные").unwrap();
        assert!(store.contains("Paint · 1.2 · Vendor") && files.contains("setup.exe"));
        assert!(!programs_report("bad", &[], None, &[]).contains("Портативные"));
    }

    #[test]
    fn portable_listing_is_shallow_and_filtered() {
        let tmp = crate::testkit::Tmp::new("portable");
        for name in ["Apps/nested.exe", "run.EXE", "setup.msi", "info.txt", "private.exe"] {
            crate::testkit::put(&tmp.join(name), "x");
        }
        let item = Item { group: "custom".into(), enabled: true, title: "Tools".into(), path: tmp.display().to_string(),
            secret_files: vec!["private.exe".into()], ..Default::default() };
        assert_eq!(portable_programs(&[&item], &[]), ["Tools / Apps/", "Tools / run.EXE", "Tools / setup.msi"]);
    }

    #[test]
    fn wsl_paths_do_not_panic() {
        assert_eq!(wsl_path(r"C:\ProgramData\ReinstallKit\x.tgz").as_deref(), Some("/mnt/c/ProgramData/ReinstallKit/x.tgz"));
        assert_eq!(wsl_path("é"), None);
        assert_eq!(wsl_path("a"), None);
        assert_eq!(wsl_path(r"\\server\share"), None);
        assert_eq!(wsl_path(""), None);
    }

    #[test]
    fn small_helpers() {
        assert_eq!(pad("ab", 5), "ab   ");
        assert_eq!(pad("abcdef", 4), "abc…");
        assert_eq!(pad("абв", 3), "абв");
        assert_eq!(pad("", 2), "  ");
        assert_eq!(csv("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv(""), "\"\"");
        let u = utf16_bytes("aб");
        assert_eq!(u, vec![0xff, 0xfe, b'a', 0, 0x31, 0x04]);
    }

    #[test]
    fn same_file_means_same_size_and_time() {
        let tmp = crate::testkit::Tmp::new("samefile");
        let (a, b) = (tmp.join("a"), tmp.join("b"));
        crate::testkit::put(&a, "12345");
        crate::testkit::put(&b, "12345");
        let t = fs::metadata(&a).unwrap().modified().unwrap();
        fs::OpenOptions::new().write(true).open(&b).unwrap().set_modified(t).unwrap();
        assert!(same_file(&a, &b));
        fs::OpenOptions::new().write(true).open(&b).unwrap().set_modified(t + std::time::Duration::from_secs(1)).unwrap();
        assert!(same_file(&a, &b), "within 2 seconds counts as the same");
        fs::OpenOptions::new().write(true).open(&b).unwrap().set_modified(t + std::time::Duration::from_secs(60)).unwrap();
        assert!(!same_file(&a, &b));
        crate::testkit::put(&b, "123456");
        assert!(!same_file(&a, &b), "another size");
        assert!(!same_file(&a, &tmp.join("missing")));
        assert!(age_days(&a).unwrap() < 1.0 && age_days(&tmp.join("missing")).is_none());
    }

    // Speed №9: the program file is not copied into the kit again while it is the same.
    #[test]
    fn the_program_is_copied_into_the_kit_once() {
        let sb = crate::testkit::Sandbox::new("copyprog");
        let kit = sb.tmp.join("kit");
        fs::create_dir_all(&kit).unwrap();
        fs::write(sb.app.join("settings.json"), "{}").unwrap();
        fs::write(sb.app.join("catalog.json"), "{\"apps\": []}").unwrap();
        copy_program_into(&kit);
        let target = kit.join("_kit").join("ReinstallKit.exe");
        assert_eq!(fs::read(&target).unwrap(), b"stub");
        assert!(kit.join("_kit/settings.json").is_file() && kit.join("_kit/catalog.json").is_file());
        assert!(kit.join("Open Reinstall Kit.cmd").is_file());
        let cmd = fs::read_to_string(kit.join("Open Reinstall Kit.cmd")).unwrap();
        assert!(cmd.contains("_kit\\ReinstallKit.exe") && cmd.contains("\r\n"));
        // the same file is left alone: its time does not change
        let t = fs::metadata(&target).unwrap().modified().unwrap();
        copy_program_into(&kit);
        assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(), t);
        // a newer program replaces it
        fs::write(sb.app.join("ReinstallKit.exe"), b"stub of a newer version").unwrap();
        copy_program_into(&kit);
        assert_eq!(fs::read(&target).unwrap(), b"stub of a newer version");
    }

    #[test]
    fn copy_tree_overwrites_and_adds() {
        let tmp = crate::testkit::Tmp::new("copytree");
        crate::testkit::put(&tmp.join("from/a.txt"), "new a");
        crate::testkit::put(&tmp.join("from/sub/b.txt"), "b");
        crate::testkit::put(&tmp.join("to/a.txt"), "old a");
        crate::testkit::put(&tmp.join("to/keep.txt"), "keep");
        copy_tree(&tmp.join("from"), &tmp.join("to"));
        assert_eq!(fs::read_to_string(tmp.join("to/a.txt")).unwrap(), "new a");
        assert_eq!(fs::read_to_string(tmp.join("to/sub/b.txt")).unwrap(), "b");
        assert!(tmp.join("to/keep.txt").is_file(), "nothing else is touched");
        copy_tree(&tmp.join("missing"), &tmp.join("to2")); // no source: no panic
    }

    // The lists collected once go into each kit; tasks and startup are rebuilt, Wi-Fi never goes to a plain disk.
    #[test]
    fn inventory_is_saved_into_the_kit() {
        let sb = crate::testkit::Sandbox::new("inventory");
        let (kit, lists) = (sb.tmp.join("kit"), sb.tmp.join("lists"));
        crate::testkit::put(&lists.join("installed-programs.csv"), "programs");
        crate::testkit::put(&lists.join("tasks/new-task.xml"), "new");
        crate::testkit::put(&kit.join("inventory/tasks/old-task.xml"), "old");
        crate::testkit::put(&kit.join("inventory/other.txt"), "kept");
        let mut s = Settings::default();
        s.inventory = crate::settings::Inventory { programs: false, extensions: false, packages: false, tasks: false, startup: false, env: false, wsl: false, wifi: true, drivers: false };
        s.secrets_only_encrypted = true;
        let r = crate::testkit::run_job(
            |o| {
                let mut wifi = WifiExport { profiles: Some(vec![("profile.xml".into(), b"fixture".to_vec())]) };
                let encrypted = kit.with_file_name("encrypted");
                save_inventory(&mut wifi, &s, &encrypted, true, false, &lists, vec![], &o);
                assert_eq!(fs::read(encrypted.join("inventory/wifi/profile.xml")).unwrap(), b"fixture");
                save_inventory(&mut wifi, &s, &kit, false, true, &lists, vec![], &o);
                0
            },
            |_, _| {},
        );
        assert_eq!(fs::read_to_string(kit.join("inventory/installed-programs.csv")).unwrap(), "programs");
        assert!(kit.join("inventory/tasks/new-task.xml").is_file());
        assert!(!kit.join("inventory/tasks/old-task.xml").exists(), "the tasks list is rebuilt from scratch");
        assert!(kit.join("inventory/other.txt").is_file());
        assert!(r.text().contains("upd.wifi.enc"), "Wi-Fi passwords are not written to a disk that is not encrypted");
        assert!(!kit.join("inventory/wifi").exists());
    }

    #[test]
    fn collecting_nothing_runs_nothing() {
        let sb = crate::testkit::Sandbox::new("collect");
        let mut s = Settings::default();
        s.inventory = crate::settings::Inventory { programs: false, extensions: false, packages: false, tasks: false, startup: false, env: false, wsl: false, wifi: false, drivers: false };
        let dir = sb.tmp.join("lists");
        let done = collect_inventory(&s, &[], &dir);
        assert!(done.is_empty());
        assert!(dir.join("system-layout.txt").is_file(), "the layout note is always written");
        assert!(!dir.join("winget-export.json").exists());
    }

    #[test]
    fn the_journal_and_the_logs_live_in_the_program_folder() {
        let sb = crate::testkit::Sandbox::new("journal");
        assert_eq!(last_journal_line(" update: "), None);
        journal("update: first");
        journal("restore: something");
        journal("update: second");
        assert_eq!(sb.journal().lines().count(), 3);
        assert!(last_journal_line(" update: ").unwrap().ends_with("update: second"));
        assert!(last_journal_line(" restore: ").unwrap().ends_with("restore: something"));
        let log = log_file("update", true);
        assert!(log.starts_with(&sb.app) && log.to_string_lossy().ends_with("_dry.log"));
        assert!(!log_file("restore", false).to_string_lossy().ends_with("_dry.log"));
        append_log(&log, &[]);
        assert!(!log.exists(), "no errors, no log file");
        append_log(&log, &["one".into(), "two".into()]);
        assert_eq!(fs::read_to_string(&log).unwrap(), "one\ntwo\n");
    }

    // Old logs are removed together with old versions, new ones stay.
    #[test]
    fn old_logs_are_pruned() {
        let sb = crate::testkit::Sandbox::new("prunelogs");
        let kit = sb.tmp.join("kit");
        fs::create_dir_all(&kit).unwrap();
        let (old, new) = (sb.app.join("logs/update_old.log"), sb.app.join("logs/update_new.log"));
        crate::testkit::put(&old, "old");
        crate::testkit::put(&new, "new");
        fs::OpenOptions::new().write(true).open(&old).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86400)).unwrap();
        prune(&kit, 30);
        assert!(!old.exists() && new.is_file());
    }

    // The list of installed programs is read from the registry (read only).
    #[test]
    fn installed_programs_list_has_a_header_and_four_columns() {
        let s = installed_programs_csv();
        assert!(s.starts_with("\u{feff}\"DisplayName\",\"DisplayVersion\",\"Publisher\",\"InstallLocation\"\r\n"));
        for line in s.lines().skip(1) {
            assert!(line.starts_with('"') && line.ends_with('"'), "{}", line);
        }
    }
}
