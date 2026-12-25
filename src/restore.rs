//! "Restore after reinstalling": brings folders, settings, programs and schedules back from a kit.
//! Files are only ever added or replaced, never deleted. System-level things (moving profile folders
//! to another drive, page file, built-in apps) are deliberately not touched.
use crate::out::{Msg, Out};
use crate::settings::{item_title, Item, Settings};
use crate::sync::{execute, plan_restore, Ctl, Plan};
use crate::update::{append_log, journal, log_file};
use crate::{sys, tr};
use chrono::{DateTime, Local};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const STEPS: [&str; 11] = ["folders", "apps", "secrets", "programs", "extensions", "packages", "tasks", "startup", "env", "wifi", "drivers"];

fn step_of(m: &Item) -> &'static str {
    match m.group.as_str() {
        "secrets" => "secrets",
        "personal" | "projects" | "custom" => "folders",
        _ => "apps",
    }
}

fn read_utf16_or_utf8(p: &Path) -> String {
    let b = fs::read(p).unwrap_or_default();
    if b.len() >= 2 && b[0] == 0xff && b[1] == 0xfe {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').to_string()
    }
}

/// Removes every <UserId>...</UserId>: the task is then registered for whoever restores it
/// (on the old Windows the user had a different internal id).
fn strip_user_id(xml: &str) -> String {
    let mut s = xml.to_string();
    while let (Some(a), Some(b)) = (s.find("<UserId>"), s.find("</UserId>")) {
        if b < a {
            break;
        }
        s.replace_range(a..b + "</UserId>".len(), "");
    }
    s
}

fn import_ok(result: Option<(i32, String)>) -> bool {
    let Some((0, text)) = result else { return false };
    let text = text.to_lowercase();
    ![
        "failed",
        "not installed",
        "not found",
        "no package found",
        "unavailable",
        "not available",
        "unable to install",
        "no applicable installer",
        "couldn’t install",
        "couldn't install",
        "could not",
        "не удалось",
        "не установлен",
        "не найден",
        "недоступ",
        "пропущен",
        "ошибка",
    ]
    .iter()
    .any(|s| text.contains(s))
}

fn install_extensions(ext: &[String], mut run: impl FnMut(&[&str]) -> bool) -> usize {
    let mut failed = 0;
    for batch in ext.chunks(12) {
        let mut args: Vec<_> = batch.iter().flat_map(|x| ["--install-extension", x.as_str()]).collect();
        args.push("--force");
        if !run(&args) {
            failed += batch
                .iter()
                .filter(|x| !run(&["--install-extension", x.as_str(), "--force"]))
                .count();
        }
    }
    failed
}

#[test]
fn winget_status() {
    assert!(import_ok(Some((0, "Successfully installed".into()))));
    assert!(!import_ok(None));
    for (code, text) in [
        (1, ""),
        (0, "Failed to install"),
        (0, "Package not installed"),
        (0, "Пакет недоступен"),
    ] {
        assert!(!import_ok(Some((code, text.into()))));
    }
}

#[test]
fn extension_batch_retries_only_failed_group() {
    let ids: Vec<_> = (0..14).map(|i| format!("test.ext{i}")).collect();
    let mut calls = vec![];
    let bad = install_extensions(&ids, |args| {
        calls.push(args.to_vec().join(" "));
        !args.contains(&"test.ext13")
    });
    assert_eq!(bad, 1);
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0].matches("--install-extension").count(), 12);
    assert_eq!(calls[1], "--install-extension test.ext12 --install-extension test.ext13 --force");
}

pub fn run(kit: String, dry: bool, steps: Vec<String>, out: Out) -> i32 {
    let code = run_inner(&kit, dry, &steps, &out);
    out.send(Msg::Done(code));
    code
}

fn run_inner(kit_s: &str, dry: bool, steps: &[String], out: &Out) -> i32 {
    let kit = Path::new(kit_s);
    let settings = Settings::load(&kit.join("_kit").join("settings.json"));
    let (Some(s), true) = (settings, kit.join("files").is_dir()) else {
        out.line(tr!("rst.nokit", kit_s));
        return 2;
    };
    let on = |name: &str| steps.iter().any(|x| x == name);
    let inv = kit.join("inventory");
    let log = log_file("restore", dry);
    let mut errors = 0u64;
    // An item whose folder name inside the kit is unusable (empty, outside the kit...) is not restored.
    let bad = s.validate();
    let items: Vec<&Item> = s.items.iter().enumerate().filter(|(i, m)| m.enabled && !bad.iter().any(|(b, _)| b == i)).map(|(_, m)| m).collect();
    let total = items.len() + 8;
    let mut step = 0;
    let head = |t: String| {
        out.line("");
        out.line(t);
    };
    let skip = |t: String| out.line(format!("  {}", tr!("rst.skip", t)));
    let say = |t: String| out.line(format!("  {}", t));
    for (_, msg) in &bad {
        say(msg.clone());
    }

    out.line(format!("{}{}", tr!("rst.kit", kit_s), if dry { format!("   {}", tr!("rst.dry")) } else { String::new() }));
    if let Ok(w) = fs::metadata(kit.join("_updated.txt")).and_then(|m| m.modified()) {
        out.line(tr!("rst.kit.date", DateTime::<Local>::from(w).format("%d.%m.%Y %H:%M")));
    }

    // ---- Look at everything first, so the window knows how much there is to copy ----
    // Reading from the kit disk: a stick or a share takes fewer side-by-side reads than an SSD.
    let ctl = Ctl::new(Some(out.clone()), sys::threads_for(sys::media_of(&kit_s), s.copy_threads as usize, false));
    out.status(tr!("rst.step.plan"));
    let mut prepared: HashMap<String, (String, bool, Plan, Vec<String>)> = HashMap::new();
    for m in &items {
        let step_name = step_of(m);
        let src = kit.join(&m.dest);
        if !on(step_name) || !src.is_dir() {
            continue;
        }
        let mut dst = sys::item_path(m);
        let moved = !sys::drive_there(&dst);
        if moved {
            // The drive this folder lived on does not exist here: put it inside the user profile instead.
            // The whole folder name of the item is kept, so two items never end up in one folder.
            dst = format!(r"{}\Restored\{}", sys::user_profile(), m.dest);
        }
        let mut errs = vec![];
        let plan = plan_restore(&src, Path::new(&dst), step_name == "folders", ctl.threads(), &mut errs);
        ctl.plan(plan.bytes());
        prepared.insert(m.dest.clone(), (dst, moved, plan, errs));
        if ctl.stopped() {
            break;
        }
    }
    ctl.report(true);

    // ---- Folders, program settings, secrets ----
    for name in ["folders", "apps", "secrets"] {
        let list: Vec<&&Item> = items.iter().filter(|m| step_of(m) == name).collect();
        if list.is_empty() {
            continue;
        }
        head(tr!(&format!("rst.h.{}", name)));
        if !on(name) {
            skip(tr!("rst.notselected"));
            step += list.len();
            continue;
        }
        for m in list {
            let title = item_title(m);
            step += 1;
            out.progress(step, total, &title);
            if ctl.stopped() {
                break;
            }
            let Some((dst, moved, plan, mut errs)) = prepared.remove(&m.dest) else {
                say(tr!("rst.item.absent", title));
                continue;
            };
            if moved {
                say(tr!("rst.item.moved", title, dst));
            }
            let st = execute(&plan, dry, &ctl, &mut errs);
            ctl.report(true);
            append_log(&log, &errs);
            errors += st.errors;
            let mut msg = if dry { tr!("rst.item.would", title, dst, st.copied) } else { tr!("rst.item.done", title, dst, st.copied) };
            if st.errors > 0 {
                msg = format!("{}  {}", msg, tr!("rst.item.err", st.errors));
            }
            say(msg);
            if st.stopped {
                break;
            }
        }
        if ctl.stopped() {
            break;
        }
    }
    if ctl.stopped() {
        out.line("");
        out.line(tr!("rst.stopped"));
        journal("restore: stopped on request");
        return 4;
    }

    // ---- Programs ----
    head(tr!("rst.h.programs"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.programs"));
    let wg = inv.join("winget-export.json");
    if !on("programs") {
        skip(tr!("rst.notselected"));
    } else if !wg.exists() {
        say(tr!("rst.programs.none"));
    } else {
        let ids: Vec<String> = fs::read_to_string(&wg)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim_start_matches('\u{feff}')).ok())
            .map(|v| {
                v["Sources"].as_array().into_iter().flatten()
                    .flat_map(|s| s["Packages"].as_array().cloned().unwrap_or_default())
                    .filter_map(|p| p["PackageIdentifier"].as_str().map(|x| x.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if !sys::has_tool("winget") {
            say(tr!("rst.programs.nowinget"));
        } else if dry {
            say(tr!("rst.programs.would", ids.len()));
            out.line(format!("    {}", ids.join(", ")));
        } else {
            say(tr!("rst.programs.start", ids.len()));
            let result = sys::run("winget", &["import", "-i", &wg.to_string_lossy(), "--accept-package-agreements", "--accept-source-agreements", "--ignore-unavailable", "--disable-interactivity"]);
            if import_ok(result) {
                say(tr!("rst.programs.done"));
            } else {
                errors += 1;
                say(tr!("rst.programs.partial", inv.join("programs-report.md").display()));
            }
        }
        let csv = inv.join("installed-programs.csv");
        if csv.exists() {
            say(tr!("rst.programs.csv", csv.display()));
        }
    }

    // ---- Editor extensions ----
    head(tr!("rst.h.extensions"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.extensions"));
    if !on("extensions") {
        skip(tr!("rst.notselected"));
    } else {
        let mut any = false;
        for e in fs::read_dir(&inv).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(cli) = name.strip_prefix("extensions-").and_then(|n| n.strip_suffix(".txt")) else { continue };
            if !crate::scan::EDITOR_CLIS.contains(&cli) { continue; }
            any = true;
            let ext: Vec<String> = fs::read_to_string(e.path()).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            if !sys::has_tool(cli) {
                say(tr!("rst.ext.nocli", cli, ext.len()));
            } else if dry {
                say(tr!("rst.ext.would", cli, ext.len()));
            } else {
                let (valid, invalid): (Vec<_>, Vec<_>) = ext.iter().cloned().partition(|id|
                    id.contains('.') && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
                let bad = invalid.len() + install_extensions(&valid, |args| sys::run_ok(cli, args));
                errors += bad as u64;
                say(tr!("rst.ext.done", cli, ext.len() - bad, bad));
            }
        }
        if !any {
            say(tr!("rst.none"));
        }
    }

    // ---- Global packages ----
    head(tr!("rst.h.packages"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.packages"));
    if !on("packages") {
        skip(tr!("rst.notselected"));
    } else {
        let mut any = false;
        if let Ok(text) = fs::read_to_string(inv.join("pip-global.txt")) {
            any = true;
            let names: Vec<String> = text.lines().map(|l| l.split(['=', '@', ' ']).next().unwrap_or("").trim().to_string())
                .filter(|n| !n.is_empty() && !["pip", "setuptools", "wheel"].contains(&n.as_str())).collect();
            if !sys::has_tool("pip") {
                say(tr!("rst.pkg.notool", "pip", names.len()));
            } else if dry {
                say(tr!("rst.pkg.would", "pip", names.len()));
            } else {
                let mut args = vec!["install", "--disable-pip-version-check", "-q"];
                args.extend(names.iter().map(|n| n.as_str()));
                let code = sys::run("pip", &args).map(|r| r.0).unwrap_or(-1);
                say(tr!("rst.pkg.done", "pip", names.len(), code));
            }
        }
        if let Ok(text) = fs::read_to_string(inv.join("npm-global.json")) {
            any = true;
            let names: Vec<String> = serde_json::from_str::<serde_json::Value>(&text).ok()
                .and_then(|v| v["dependencies"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()))
                .unwrap_or_default().into_iter().filter(|n| n != "npm" && n != "corepack").collect();
            if !sys::has_tool("npm") {
                say(tr!("rst.pkg.notool", "npm", names.len()));
            } else if dry || names.is_empty() {
                say(tr!("rst.pkg.would", "npm", names.len()));
            } else {
                let mut args = vec!["install", "-g"];
                args.extend(names.iter().map(|n| n.as_str()));
                let code = sys::run("npm", &args).map(|r| r.0).unwrap_or(-1);
                say(tr!("rst.pkg.done", "npm", names.len(), code));
            }
        }
        if !any {
            say(tr!("rst.none"));
        }
    }

    // ---- Scheduled tasks ----
    head(tr!("rst.h.tasks"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.tasks"));
    if !on("tasks") {
        skip(tr!("rst.notselected"));
    } else {
        let mut any = false;
        for (name, file) in sys::task_files(&inv.join("tasks")) {
            let name = name.as_str();
            any = true;
            if sys::task_state(name).is_some() {
                say(tr!("rst.task.exists", name));
            } else if dry {
                say(tr!("rst.task.would", name));
            } else {
                match sys::restore_task(name, &strip_user_id(&read_utf16_or_utf8(&file))) {
                    Ok(()) => say(tr!("rst.task.done", name)),
                    Err(err) => {
                        errors += 1;
                        say(tr!("rst.task.fail", name, err));
                    }
                }
            }
        }
        if !any {
            say(tr!("rst.none"));
        }
    }

    // ---- Startup shortcuts ----
    head(tr!("rst.h.startup"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.startup"));
    if !on("startup") {
        skip(tr!("rst.notselected"));
    } else {
        let startup = sys::known_folder("Startup").unwrap_or_default();
        let mut any = false;
        for e in fs::read_dir(inv.join("startup")).into_iter().flatten().flatten() {
            any = true;
            let name = e.file_name().to_string_lossy().into_owned();
            let target = Path::new(&startup).join(&name);
            if target.exists() {
                say(tr!("rst.startup.exists", name));
            } else if dry {
                say(tr!("rst.startup.would", name));
            } else if fs::copy(e.path(), &target).is_ok() {
                say(tr!("rst.startup.done", name));
            } else {
                errors += 1;
            }
        }
        if !any {
            say(tr!("rst.none"));
        }
        let reg = inv.join("startup-registry.reg");
        if reg.exists() {
            say(tr!("rst.startup.reg", reg.display()));
        }
    }

    head(tr!("rst.h.env"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.env"));
    if on("env") {
        errors += crate::environment::restore(&inv, dry, &say);
    } else {
        skip(tr!("rst.notselected"));
    }

    // ---- Optional: Wi-Fi networks and drivers ----
    head(tr!("rst.h.optional"));
    step += 1;
    out.progress(step, total, &tr!("rst.h.optional"));
    let wd = inv.join("wifi");
    if wd.is_dir() {
        let profiles: Vec<_> = fs::read_dir(&wd).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".xml")).collect();
        if !on("wifi") {
            skip(tr!("rst.wifi.off", profiles.len()));
        } else if dry {
            say(tr!("rst.wifi.would", profiles.len()));
        } else {
            for p in &profiles {
                sys::run("netsh", &["wlan", "add", "profile", &format!("filename={}", p.path().to_string_lossy()), "user=current"]);
            }
            say(tr!("rst.wifi.done", profiles.len()));
        }
    }
    let dd = kit.join("drivers");
    if dd.is_dir() {
        if !on("drivers") {
            skip(tr!("rst.drivers.off"));
        } else if dry {
            say(tr!("rst.drivers.would", fs::read_dir(&dd).map(|r| r.flatten().filter(|e| e.path().is_dir()).count()).unwrap_or(0)));
        } else if !sys::is_elevated() {
            say(tr!("rst.drivers.admin"));
        } else {
            sys::run("pnputil", &["/add-driver", &format!(r"{}\*.inf", dd.to_string_lossy()), "/subdirs", "/install"]);
            say(tr!("rst.drivers.done"));
        }
    }
    for e in fs::read_dir(kit.join("wsl")).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().ends_with(".tgz") {
            say(tr!("rst.wsl", e.path().display()));
        }
    }
    let layout = inv.join("system-layout.txt");
    if layout.exists() {
        say(tr!("rst.layout", layout.display()));
    }

    out.progress(total, total, &tr!("chk.done"));
    out.line("");
    if dry {
        out.line(tr!("rst.sum.dry"));
    } else if errors > 0 {
        out.line(tr!("rst.sum.err", errors, log.display()));
        journal(&format!("restore: errors {}", errors));
    } else {
        out.line(tr!("rst.sum.ok"));
        journal("restore: done");
    }
    if errors > 0 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(group: &str) -> Item {
        Item { group: group.into(), ..Default::default() }
    }

    #[test]
    fn items_are_restored_in_three_groups() {
        assert_eq!(step_of(&item("secrets")), "secrets");
        for g in ["personal", "projects", "custom"] {
            assert_eq!(step_of(&item(g)), "folders", "{}", g);
        }
        for g in ["apps", "browsers", "", "anything else"] {
            assert_eq!(step_of(&item(g)), "apps", "{}", g);
        }
    }

    #[test]
    fn text_files_are_read_in_either_encoding() {
        let tmp = crate::testkit::Tmp::new("encoding");
        let utf16: Vec<u8> = [0xffu8, 0xfe].into_iter().chain("Привет, мир".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        crate::testkit::put_bytes(&tmp.join("u16.txt"), &utf16);
        crate::testkit::put_bytes(&tmp.join("u8.txt"), "\u{feff}Привет, мир".as_bytes());
        crate::testkit::put_bytes(&tmp.join("plain.txt"), b"plain");
        crate::testkit::put_bytes(&tmp.join("empty.txt"), b"");
        assert_eq!(read_utf16_or_utf8(&tmp.join("u16.txt")), "Привет, мир");
        assert_eq!(read_utf16_or_utf8(&tmp.join("u8.txt")), "Привет, мир");
        assert_eq!(read_utf16_or_utf8(&tmp.join("plain.txt")), "plain");
        assert_eq!(read_utf16_or_utf8(&tmp.join("empty.txt")), "");
        assert_eq!(read_utf16_or_utf8(&tmp.join("missing.txt")), "");
    }

    // A task exported on the old Windows carries the old user id; it is removed so the task gets the new user's.
    #[test]
    fn user_ids_are_removed_from_exported_tasks() {
        assert_eq!(strip_user_id("<a><UserId>S-1-5-21-1</UserId><b/></a>"), "<a><b/></a>");
        assert_eq!(strip_user_id("<UserId>x</UserId><UserId>y</UserId>z"), "z");
        assert_eq!(strip_user_id("no ids here"), "no ids here");
        assert_eq!(strip_user_id("</UserId>broken<UserId>"), "</UserId>broken<UserId>", "a reversed pair is left alone");
        assert_eq!(strip_user_id("<UserId>open only"), "<UserId>open only");
    }
}
