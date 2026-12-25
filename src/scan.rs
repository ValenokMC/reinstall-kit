//! Looks at this computer and suggests what to save. Read-only.
use crate::out::{Msg, Out};
use crate::settings::{catalog, Item, Settings};
use crate::sync::{measure_filtered, Filter};
use crate::sys;
use crate::tr;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize)]
pub struct Found {
    pub item: Item,
    pub full: String,
    pub bytes: u64,
    pub partial: bool,
    pub def: bool,
    pub count: usize,
    pub gone: bool,
    /// Id of the personal folder this project lies in (empty if none): it is saved with that folder while the folder is ticked.
    pub inside: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct InvInfo {
    pub id: String,
    pub available: bool,
    pub def: bool,
    pub note: String,
}
#[derive(Clone, Debug, Serialize, Default)]
pub struct ScanResult {
    pub items: Vec<Found>,
    pub inventory: Vec<InvInfo>,
    pub drives: Vec<sys::Drive>,
    pub elevated: bool,
}

pub const EDITOR_CLIS: [&str; 5] = ["code", "code-insiders", "cursor", "codium", "windsurf"];

fn new_item(id: &str, group: &str, title: &str, path: &str, dest: String) -> Item {
    Item { id: id.into(), group: group.into(), title: title.into(), path: path.into(), dest, enabled: true, ..Default::default() }
}

fn under(path: &str, roots: &[String]) -> bool {
    let p = path.to_lowercase();
    roots.iter().any(|r| {
        let r = r.to_lowercase();
        p == r || p.starts_with(&(r + "\\"))
    })
}

/// Folders that look like backups or archives (English and Russian names) are not projects.
fn looks_like_backup(name: &str) -> bool {
    let n = name.to_lowercase();
    n == "backup" || n == "backups" || n == "archive" || n == "archives"
        || n.starts_with("бэкап") || n.starts_with("резерв") || n.starts_with("архив") || n.starts_with("копия")
}
fn looks_like_date(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() >= 10 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit) && b[7] == b'-'
}

/// Breadth-first search for folders holding a ".git" folder.
fn find_repos(root: &str, max_depth: usize, deadline: Instant, skip_top: Option<&str>, dest_roots: &[String], found: &mut Vec<String>) {
    const SKIP: [&str; 18] = ["windows", "program files", "program files (x86)", "programdata", "system volume information", "appdata", "node_modules",
        "recovery", "perflogs", "msocache", "config.msi", "onedrivetemp", "_versions", "reinstallkit", "vendor", "site-packages", "steamapps", "steamlibrary"];
    let mut q: VecDeque<(String, usize)> = VecDeque::new();
    q.push_back((root.trim_end_matches('\\').to_string(), 0));
    while let Some((dir, depth)) = q.pop_front() {
        if Instant::now() > deadline {
            break;
        }
        let Ok(rd) = std::fs::read_dir(format!("{}\\", dir)) else { continue };
        let mut subs = vec![];
        let (mut is_repo, mut is_kit) = (false, false);
        for ent in rd.flatten() {
            if Instant::now() >= deadline { return; }
            let Ok(md) = ent.metadata() else { continue };
            if !md.is_dir() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                is_repo = true;
            } else if name == "_versions" || name == "_kit" {
                is_kit = true; // a kit made by this program is a copy, not a project
            }
            if md.file_attributes() & 0x400 == 0 {
                subs.push(name);
            }
        }
        if is_kit {
            continue;
        }
        if is_repo && depth > 0 {
            found.push(dir);
            continue;
        }
        if depth >= max_depth {
            continue;
        }
        for name in subs {
            let low = name.to_lowercase();
            if SKIP.contains(&low.as_str()) || name.starts_with('.') || name.starts_with('$') || looks_like_backup(&name) || looks_like_date(&name) {
                continue;
            }
            if depth == 0 && skip_top.map(|s| s.eq_ignore_ascii_case(&name)).unwrap_or(false) {
                continue;
            }
            let full = format!("{}\\{}", dir, name);
            if under(&full, dest_roots) {
                continue;
            }
            q.push_back((full, depth + 1));
        }
    }
}

// File-only entries at %USERPROFILE% do not cover the entire profile.
fn catalog_coverage(apps: &[crate::settings::CatalogApp], paths: &[String]) -> Vec<String> {
    let mut covered = vec![];
    for (app, root) in apps.iter().zip(paths) {
        if app.files.is_empty() {
            covered.push(root.clone());
        } else {
            covered.extend(app.files.iter().map(|f| Path::new(root).join(f).display().to_string()));
        }
    }
    covered
}

fn discover_apps(roots: &[(&str, String)], catalog_paths: &[String]) -> Vec<Found> {
    const SKIP: &[&str] = &["microsoft", "windows", "packages", "temp", "cache", "crashdumps", "d3dscache",
        "nvidia", "nvidia corporation", "amd", "intel", "google", "mozilla", "programs", "elevateddiagnostics",
        "connecteddevicesplatform", "comms", "peerdistrepub", "publishers", "squirreltemp", "pip", "npm-cache",
        "uv", "nuget", "yarn", "pnpm", "fontconfig", "iconcache", "application data", "temporary internet files"];
    let mut result = Vec::new();
    let covered: Vec<_> = catalog_paths.iter().map(|p| p.replace('/', "\\").trim_end_matches('\\').to_lowercase()).collect();
    let mut seen = HashSet::new();
    let mut excludes: Vec<String> = crate::settings::JUNK.iter().map(|p| p.to_string()).collect();
    excludes.extend(["Cache/**", "Code Cache/**", "GPUCache/**", "Crashpad/**", "Temp/**"].map(String::from));
    let filter = Filter::new(&excludes);
    for (token, root) in roots {
        if root.is_empty() { continue; }
        let deadline = Instant::now() + Duration::from_millis(900);
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for e in entries.flatten() {
            let now = Instant::now();
            if now >= deadline { break; }
            let Ok(name) = e.file_name().into_string() else { continue };
            if SKIP.contains(&name.to_lowercase().as_str()) || name.starts_with('.') { continue; }
            let Ok(md) = e.metadata() else { continue };
            if !md.is_dir() || md.file_attributes() & 0x400 != 0 { continue; }
            let full = e.path().to_string_lossy().into_owned();
            let key = full.to_lowercase();
            let path = Path::new(&key);
            if covered.iter().any(|p| path.starts_with(p) || Path::new(p).starts_with(path)) || !seen.insert(key) { continue; }
            let limit = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(45));
            let (bytes, partial) = measure_filtered(&e.path(), Some(&filter), limit);
            if bytes == 0 { continue; }
            let path = format!(r"%{}%\{}", token, name);
            let mut item = new_item(&format!("discovered:{token}:{name}"), "discovered", &name, &path,
                format!(r"files\apps\discovered\{}\{}", token, name));
            item.enabled = false;
            item.exclude = excludes.clone();
            result.push(Found { item, full, bytes, partial, def: false, count: 0, gone: false, inside: String::new() });
        }
    }
    result.sort_by_key(|r| (std::cmp::Reverse(r.bytes), r.full.to_lowercase()));
    result.truncate(40);
    result
}

fn measure_items(items: &mut [Found], settings: Option<&Settings>) {
    let default_settings = Settings::default();
    let settings = settings.unwrap_or(&default_settings);
    let queue = std::sync::Mutex::new(items.iter_mut());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| loop {
                let Some(f) = queue.lock().unwrap().next() else { break };
                let item = settings.items.iter().find(|i| i.enabled && i.id.eq_ignore_ascii_case(&f.item.id)).unwrap_or(&f.item);
                let mut patterns = item.exclude.clone();
                if matches!(item.group.as_str(), "personal" | "projects") {
                    patterns.extend(settings.exclude_always.iter().cloned());
                }
                let filter = Filter::new(&patterns);
                let root = Path::new(&f.full);
                if !item.files.is_empty() {
                    f.bytes = item.files.iter().filter(|p| !filter.excluded(&p.replace('\\', "/")))
                        .filter_map(|p| std::fs::metadata(root.join(p)).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
                    continue;
                }
                let ms = match item.group.as_str() { "personal" => 2500, "projects" => 1000, _ => 400 };
                (f.bytes, f.partial) = measure_filtered(root, Some(&filter), Duration::from_millis(ms));
            });
        }
    });
}

pub fn scan(settings: Option<&Settings>, out: &Out) -> ScanResult {
    let mut res = ScanResult { elevated: sys::is_elevated(), ..Default::default() };

    // ---- Personal folders, at their real location ----
    out.status(tr!("scan.personal"));
    let mut personal: Vec<(String, String)> = vec![];
    for (id, known, def) in [("desktop", "Desktop", true), ("documents", "MyDocuments", true), ("pictures", "MyPictures", true),
                             ("videos", "MyVideos", false), ("music", "MyMusic", false), ("downloads", "Downloads", false)] {
        let Some(full) = sys::known_folder(known) else { continue };
        if !Path::new(&full).is_dir() {
            continue;
        }
        personal.push((id.to_string(), full.trim_end_matches('\\').to_string()));
        let mut item = new_item(id, "personal", &tr!(&format!("item.{}", id)), &sys::tokenize(&full), format!("files\\personal\\{}", known));
        item.known = known.into();
        res.items.push(Found { item, full, bytes: 0, partial: false, def, count: 0, gone: false, inside: String::new() });
    }

    // ---- Project folders: look for git repositories ----
    out.status(tr!("scan.projects"));
    let dest_roots: Vec<String> = settings.map(|s| s.dests().iter().map(|d| d.trim_end_matches('\\').to_string()).collect()).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(25);
    let drives = sys::drives();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let apps = catalog();
    let catalog_paths: Vec<_> = apps.iter().map(|a| sys::expand(&a.path).replace('/', "\\")).collect();
    let (mut repos, discovered, tasks, wifi, winget) = std::thread::scope(|scope| {
        let discovery = scope.spawn(|| {
            let roots = ["APPDATA", "LOCALAPPDATA"].map(|key| (key, std::env::var(key).unwrap_or_default()));
            discover_apps(&roots, &catalog_coverage(&apps, &catalog_paths))
        });
        let tasks = scope.spawn(|| sys::user_tasks().len());
        let tools = scope.spawn(|| (sys::run_ok("netsh", &["wlan", "show", "profiles"]), sys::has_tool("winget")));
        let mut repos = vec![];
        // Reserve the profile for its own deeper walk, including redirected profiles.
        let mut skip = dest_roots.clone();
        if !profile.is_empty() { skip.push(profile.trim_end_matches('\\').to_string()); }
        for d in drives.iter().filter(|d| !d.removable) {
            if !d.root.trim_end_matches('\\').eq_ignore_ascii_case(profile.trim_end_matches('\\')) {
                find_repos(&d.root, 4, deadline, if d.system { Some("Users") } else { None }, &skip, &mut repos);
            }
        }
        if !profile.is_empty() && !under(&profile, &dest_roots) {
            find_repos(&profile, 4, deadline, None, &dest_roots, &mut repos);
        }
        let (wifi, winget) = tools.join().unwrap();
        (repos, discovery.join().unwrap(), tasks.join().unwrap(), wifi, winget)
    });
    repos.sort_by_key(|r| r.to_lowercase());
    repos.dedup_by_key(|r| r.to_lowercase());
    // Projects inside a personal folder stay on the list: the page hides them while that folder is ticked.
    let personal_roots: Vec<String> = personal.iter().map(|p| p.1.clone()).collect();
    // Several projects in one folder are offered as that one folder.
    let mut by_parent: HashMap<String, Vec<String>> = HashMap::new();
    for r in &repos {
        let parent = Path::new(r).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        by_parent.entry(parent).or_default().push(r.clone());
    }
    let mut cands: Vec<(String, usize)> = vec![];
    for (parent, list) in by_parent {
        let is_root = parent.trim_end_matches('\\').len() <= 2 || parent.eq_ignore_ascii_case(&profile)
            || personal_roots.iter().any(|p| p.eq_ignore_ascii_case(parent.trim_end_matches('\\')));
        if list.len() >= 2 && !is_root {
            cands.push((parent, list.len()));
        } else {
            cands.extend(list.into_iter().map(|r| (r, 1)));
        }
    }
    cands.sort_by_key(|c| c.0.to_lowercase());
    let all: Vec<String> = cands.iter().map(|c| c.0.clone()).collect();
    let mut used: HashSet<String> = HashSet::new();
    for (path, count) in cands {
        let others: Vec<String> = all.iter().filter(|a| **a != path).cloned().collect();
        if under(&path, &others) {
            continue;
        }
        let leaf = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
        let mut dn = leaf.clone();
        let mut i = 2;
        while !used.insert(dn.to_lowercase()) {
            dn = format!("{} ({})", leaf, i);
            i += 1;
        }
        let item = new_item(&format!("proj:{}", path), "projects", &leaf, &sys::tokenize(&path), format!("files\\projects\\{}", dn));
        let inside = personal.iter().find(|p| under(&path, std::slice::from_ref(&p.1))).map(|p| p.0.clone()).unwrap_or_default();
        res.items.push(Found { item, full: path, bytes: 0, partial: false, def: true, count, gone: false, inside });
    }

    // ---- Settings of known programs, from the catalog ----
    out.status(tr!("scan.apps"));
    for (a, full) in apps.into_iter().zip(catalog_paths) {
        if !Path::new(&full).is_dir() || (!a.files.is_empty() && !a.files.iter().any(|p| Path::new(&full).join(p).is_file())) {
            continue;
        }
        let is_secret = a.group == "secrets";
        let dest = if is_secret { format!("files\\secrets\\{}", a.id) } else { format!("files\\apps\\{}", a.id) };
        let mut item = new_item(&a.id, &a.group, &crate::settings::catalog_title(&a.id, &a.name), &a.path, dest);
        item.exclude = a.exclude.clone();
        item.files = a.files.clone();
        item.secret = is_secret || a.secret;
        item.secret_files = a.secret_files.clone();
        res.items.push(Found { item, full, bytes: 0, partial: false, def: a.default.unwrap_or(true), count: 0, gone: false, inside: String::new() });
    }

    measure_items(&mut res.items, settings);
    res.items.extend(discovered);

    // ---- Lists and system things ----
    out.status(tr!("scan.system"));
    let inv = |id: &str, available: bool, def: bool, note: String| InvInfo { id: id.into(), available, def, note };
    res.inventory.push(inv("programs", true, true, if winget { tr!("scan.winget.yes") } else { tr!("scan.winget.no") }));
    let clis: Vec<&str> = EDITOR_CLIS.iter().copied().filter(|c| sys::has_tool(c)).collect();
    res.inventory.push(inv("extensions", !clis.is_empty(), !clis.is_empty(), clis.join(", ")));
    let pk: Vec<&str> = ["pip", "npm"].into_iter().filter(|c| sys::has_tool(c)).collect();
    res.inventory.push(inv("packages", !pk.is_empty(), !pk.is_empty(), pk.join(", ")));
    res.inventory.push(inv("tasks", true, true, tr!("scan.count", tasks)));
    let startup = sys::known_folder("Startup").unwrap_or_default();
    let sc = std::fs::read_dir(&startup).map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase() != "desktop.ini").count()).unwrap_or(0);
    res.inventory.push(inv("startup", true, true, tr!("scan.count", sc)));
    res.inventory.push(inv("env", true, true, String::new()));
    let wsl = sys::wsl_distros();
    res.inventory.push(inv("wsl", !wsl.is_empty(), !wsl.is_empty(), wsl.join(", ")));
    res.inventory.push(inv("wifi", wifi, false, tr!("scan.wifi.note")));
    res.inventory.push(inv("drivers", true, false, tr!("scan.drivers.note")));

    res.drives = drives;
    res
}

/// Runs the scan and sends the result to the window.
pub fn run(settings: Option<Settings>, out: Out) {
    let r = scan(settings.as_ref(), &out);
    out.send(Msg::Scan(Box::new(r)));
    out.send(Msg::Done(0));
}

#[test]
fn discovery_skips_catalog_vendors_junk_and_empty_folders() {
    let tmp = crate::testkit::Tmp::new("discovery");
    for file in ["Vendor/User/config", "TEMP/file", "Microsoft/file", "Foo/Cache/file", "Sample/config"] {
        crate::testkit::put(&tmp.join(file), "test");
    }
    std::fs::create_dir(tmp.join("Empty")).unwrap();
    let coverage = catalog_coverage(
        &[crate::settings::CatalogApp { files: vec![".gitconfig".into()], ..Default::default() }, Default::default()],
        &[tmp.parent().unwrap().display().to_string(), tmp.join("vendor/User").display().to_string()],
    );
    let found = discover_apps(&[("APPDATA", tmp.display().to_string())], &coverage);
    assert_eq!(found.len(), 1);
    let f = &found[0];
    assert_eq!(f.item.title, "Sample");
    assert_eq!(f.item.path, r"%APPDATA%\Sample");
    assert!(sys::expand(&f.item.path).ends_with(r"\Sample"));
    assert_eq!(f.item.group, "discovered");
    assert!(!f.def && !f.item.enabled);
    assert!(f.item.dest.starts_with(r"files\apps\"));
}
