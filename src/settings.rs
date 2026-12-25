//! settings.json (next to the program) and the catalog of known programs.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const KIT_FOLDER: &str = "ReinstallKit";
pub const GROUPS: [&str; 12] = ["personal", "projects", "custom", "editors", "ai", "make", "dev", "gaming", "other", "discovered", "browsers", "secrets"];
pub const INV_IDS: [&str; 9] = ["programs", "extensions", "packages", "tasks", "startup", "env", "wsl", "wifi", "drivers"];
pub const JUNK: [&str; 9] = ["node_modules/**", ".venv/**", "venv/**", "__pycache__/**", ".pytest_cache/**", ".mypy_cache/**", "*.pyc", "Thumbs.db", "desktop.ini"];

fn yes() -> bool {
    true
}
fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Dest {
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    pub time: String,
}
impl Default for Schedule {
    fn default() -> Self {
        Schedule { enabled: true, time: "13:00".into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Inventory {
    pub programs: bool,
    pub extensions: bool,
    pub packages: bool,
    pub tasks: bool,
    pub startup: bool,
    #[serde(default = "yes")]
    pub env: bool,
    pub wsl: bool,
    pub wifi: bool,
    pub drivers: bool,
}
impl Inventory {
    pub fn get(&self, id: &str) -> bool {
        match id {
            "programs" => self.programs,
            "extensions" => self.extensions,
            "packages" => self.packages,
            "tasks" => self.tasks,
            "startup" => self.startup,
            "env" => self.env,
            "wsl" => self.wsl,
            "wifi" => self.wifi,
            "drivers" => self.drivers,
            _ => false,
        }
    }
    pub fn set(&mut self, id: &str, v: bool) {
        match id {
            "programs" => self.programs = v,
            "extensions" => self.extensions = v,
            "packages" => self.packages = v,
            "tasks" => self.tasks = v,
            "startup" => self.startup = v,
            "env" => self.env = v,
            "wsl" => self.wsl = v,
            "wifi" => self.wifi = v,
            "drivers" => self.drivers = v,
            _ => {}
        }
    }
}

/// One thing to save: a folder (or a few files from a folder).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub group: String,
    pub title: String,
    /// Where it is on the computer; may use %USERPROFILE%, %APPDATA%, %LOCALAPPDATA%, %DOCUMENTS%.
    pub path: String,
    /// For personal folders: which one (Desktop, MyDocuments, ...), so restore finds its current place.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub known: String,
    /// Folder inside the kit.
    pub dest: String,
    /// Save only these files from the folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub exclude: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub secret: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secret_files: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    #[serde(rename = "_help")]
    pub help: String,
    pub version: u32,
    pub language: String,
    /// "auto" (as in Windows), "light" or "dark".
    #[serde(default)]
    pub theme: String,
    /// "Transparency effects": the Windows 11 frosted glass under the window. Off unless switched on;
    /// takes effect at the next start.
    pub glass: bool,
    /// Safe graphics: no transparency and no window effects at all, for a video driver that trips over them.
    #[serde(skip_serializing_if = "is_false")]
    pub safe_graphics: bool,
    pub destinations: Vec<Dest>,
    pub secrets_only_encrypted: bool,
    pub keep_versions_days: u32,
    /// Threads for copying small files (1 = one by one). More helps on an SSD, less is gentler to an external HDD.
    pub copy_threads: u32,
    pub schedule: Schedule,
    pub notify: bool,
    pub exclude_always: Vec<String>,
    pub inventory: Inventory,
    pub items: Vec<Item>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            help: "Reinstall Kit settings. You can edit this file by hand; the Set up button in the program rewrites it. \
                   items: what to save (path = where it is on the computer, dest = folder inside the kit, exclude = patterns to skip, \
                   secret = goes only to an encrypted drive when secretsOnlyEncrypted is true). See README for details."
                .into(),
            version: 1,
            language: "auto".into(),
            theme: "auto".into(),
            glass: false,
            safe_graphics: false,
            destinations: vec![],
            secrets_only_encrypted: true,
            keep_versions_days: 30,
            copy_threads: 4,
            schedule: Schedule::default(),
            notify: true,
            exclude_always: JUNK.iter().map(|s| s.to_string()).collect(),
            inventory: Inventory::default(),
            items: vec![],
        }
    }
}

impl Settings {
    /// The settings, or None when there is no usable file (`load_checked` tells "no file" from "broken file").
    pub fn load(path: &Path) -> Option<Settings> {
        Settings::load_checked(path).ok().flatten()
    }
    /// Ok(None): there is no settings file. Err: the file is there but cannot be read or parsed
    /// (the text says where in the file the mistake is).
    pub fn load_checked(path: &Path) -> Result<Option<Settings>, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {}", path.display(), e)),
        };
        let mut s: Settings = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("{}: {}", path.display(), parse_error(&e)))?;
        s.normalize();
        Ok(Some(s))
    }
    /// Folder names inside the kit use backslashes, file names inside a folder use slashes.
    pub fn normalize(&mut self) {
        for it in &mut self.items {
            it.dest = normalize_dest(&it.dest);
            // a hand-written entry without an id is known by its folder
            if it.id.is_empty() {
                it.id = it.dest.clone();
            }
            it.files = it.files.iter().map(|f| f.trim().replace('\\', "/").trim_matches('/').to_string()).filter(|f| !f.is_empty()).collect();
        }
    }
    /// Items that must not be copied because their `dest` would break the kit: (index in `items`, message).
    /// Only enabled items count. Of two items that overlap, the first one stays.
    pub fn validate(&self) -> Vec<(usize, String)> {
        let mut bad = vec![];
        let mut taken: Vec<(String, String)> = vec![]; // (dest in lower case, title)
        for (i, m) in self.items.iter().enumerate() {
            if !m.enabled {
                continue;
            }
            let title = item_title(m);
            if let Some(why) = dest_problem(&m.dest) {
                bad.push((i, crate::lang::tf(&format!("cfg.dest.{}", why), &[&title, &m.dest])));
                continue;
            }
            let low = m.dest.to_lowercase();
            if let Some((_, other)) = taken.iter().find(|(d, _)| overlaps(d, &low)) {
                bad.push((i, crate::lang::tf("cfg.dest.overlap", &[&title, &m.dest, other])));
                continue;
            }
            taken.push((low, title));
        }
        bad
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        std::fs::write(path, text.replace('\n', "\r\n") + "\r\n")
    }
    pub fn dests(&self) -> Vec<String> {
        self.destinations.iter().map(|d| d.path.trim().to_string()).filter(|p| !p.is_empty()).collect()
    }
    #[allow(dead_code)]
    pub fn active_items(&self) -> Vec<&Item> {
        self.items.iter().filter(|i| i.enabled).collect()
    }
    pub fn keep_days(&self) -> i64 {
        self.keep_versions_days.max(1) as i64
    }
}

/// Folders of the kit that belong to the program: no item may live in them.
pub const SERVICE_DIRS: [&str; 5] = ["_kit", "_versions", "inventory", "wsl", "drivers"];

pub fn normalize_dest(d: &str) -> String {
    d.trim().replace('/', "\\").trim_end_matches('\\').to_string()
}

/// Why `dest` (already normalized) cannot be a folder inside the kit; None = fine.
/// The answer is the end of the message key: empty, abs, dotdot, chars, service.
pub fn dest_problem(dest: &str) -> Option<&'static str> {
    if dest.trim().is_empty() {
        return Some("empty");
    }
    if dest.contains(':') || dest.starts_with('\\') {
        return Some("abs");
    }
    for seg in dest.split('\\') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.trim_end_matches(['.', ' ']).is_empty() {
            return Some("dotdot");
        }
        if seg.contains(['<', '>', '"', '|', '?', '*']) {
            return Some("chars");
        }
    }
    let first = dest.split('\\').next().unwrap_or("");
    if SERVICE_DIRS.iter().any(|s| s.eq_ignore_ascii_case(first)) {
        return Some("service");
    }
    None
}

/// One folder is the same as, or inside, the other (both in lower case, normalized).
fn overlaps(a: &str, b: &str) -> bool {
    a == b || a.strip_prefix(b).map(|r| r.starts_with('\\')).unwrap_or(false) || b.strip_prefix(a).map(|r| r.starts_with('\\')).unwrap_or(false)
}

#[cfg(test)]
static APP_DIR_FOR_TESTS: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
/// Tests only: pretend the program lives in this folder (its settings, journal and logs go there).
#[cfg(test)]
pub fn set_app_dir_for_tests(dir: Option<PathBuf>) {
    *APP_DIR_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()) = dir;
}
/// The folder of the program: its settings.json, journal and logs live here.
pub fn app_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = APP_DIR_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return d;
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}
pub fn settings_path() -> PathBuf {
    app_dir().join("settings.json")
}

/// One entry of the catalog of known programs.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct CatalogApp {
    pub id: String,
    pub name: String,
    pub group: String,
    pub path: String,
    pub exclude: Vec<String>,
    pub files: Vec<String>,
    pub secret: bool,
    pub secret_files: Vec<String>,
    pub default: Option<bool>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct CatalogFile {
    apps: Vec<CatalogApp>,
}

/// The built-in catalog, extended (or overridden by id) with an optional catalog.json next to the program.
pub fn catalog() -> Vec<CatalogApp> {
    let mut apps = serde_json::from_str::<CatalogFile>(include_str!("../assets/catalog.json")).map(|c| c.apps).unwrap_or_default();
    if let Ok(text) = std::fs::read_to_string(app_dir().join("catalog.json")) {
        if let Ok(extra) = serde_json::from_str::<CatalogFile>(text.trim_start_matches('\u{feff}')) {
            for a in extra.apps {
                if let Some(old) = apps.iter_mut().find(|x| x.id == a.id) {
                    *old = a;
                } else {
                    apps.push(a);
                }
            }
        }
    }
    apps
}

/// Where settings.json is broken, in the user's language (the parser itself speaks English only).
fn parse_error(e: &serde_json::Error) -> String {
    use serde_json::error::Category;
    match e.classify() {
        Category::Eof => crate::tr!("set.err.eof", e.line()),
        Category::Syntax => crate::tr!("set.err.syntax", e.line(), e.column()),
        Category::Data => crate::tr!("set.err.data", e.line(), e.column()),
        Category::Io => e.to_string(),
    }
}

/// The catalog names some things in English ("SSH keys (.ssh)"); the texts have them in each language.
pub fn catalog_title(id: &str, name: &str) -> String {
    let key = format!("cat.{}", id);
    if crate::lang::has(&key) {
        crate::lang::t(&key)
    } else {
        name.to_string()
    }
}

pub fn item_title(m: &Item) -> String {
    let key = format!("item.{}", m.id);
    if m.group == "personal" && crate::lang::has(&key) {
        return crate::lang::t(&key);
    }
    if !["personal", "projects", "custom"].contains(&m.group.as_str()) && crate::lang::has(&format!("cat.{}", m.id)) {
        return catalog_title(&m.id, &m.title);
    }
    if m.title.is_empty() {
        m.id.clone()
    } else {
        m.title.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(dest: &str) -> Item {
        Item { id: dest.into(), group: "custom".into(), dest: dest.into(), enabled: true, ..Default::default() }
    }

    // Finding 4: which folder names inside the kit are allowed.
    #[test]
    fn dest_rules() {
        assert_eq!(dest_problem(""), Some("empty"));
        assert_eq!(dest_problem("   "), Some("empty"));
        assert_eq!(dest_problem(r"C:\Backup\x"), Some("abs"));
        assert_eq!(dest_problem(r"\\server\share"), Some("abs"));
        assert_eq!(dest_problem(r"\files\x"), Some("abs"));
        assert_eq!(dest_problem(r"..\..\x"), Some("dotdot"));
        assert_eq!(dest_problem(r"files\..\x"), Some("dotdot"));
        assert_eq!(dest_problem(r"files\.\x"), Some("dotdot"));
        assert_eq!(dest_problem(r"files\\x"), Some("dotdot"));
        assert_eq!(dest_problem(r"files\a?b"), Some("chars"));
        assert_eq!(dest_problem(r"_kit"), Some("service"));
        assert_eq!(dest_problem(r"_VERSIONS\2026"), Some("service"));
        assert_eq!(dest_problem(r"Inventory"), Some("service"));
        assert_eq!(dest_problem(r"wsl\x"), Some("service"));
        assert_eq!(dest_problem(r"files\Документы"), None);
        assert_eq!(dest_problem(r"files\my_kit"), None);
        assert_eq!(dest_problem(r"apps\inventory"), None);
    }

    #[test]
    fn dest_is_normalized_and_overlaps_are_found() {
        assert_eq!(normalize_dest(" files/Docs/ "), r"files\Docs");
        let mut s = Settings::default();
        s.items = vec![item("files/a"), item(r"files\a\sub"), item(r"FILES\A"), item("files/ab"), item(""), item(r"..\x"), item("files/b")];
        s.items[6].enabled = false;
        s.normalize();
        assert_eq!(s.items[0].dest, r"files\a");
        let bad: Vec<usize> = s.validate().into_iter().map(|b| b.0).collect();
        // nested, same (other case), empty and ".." are refused; "files\ab" is a different folder, so it stays
        assert_eq!(bad, vec![1, 2, 4, 5]);
        // a disabled item is nobody's business
        s.items[6].dest = String::new();
        assert!(!s.validate().iter().any(|b| b.0 == 6));
    }

    #[test]
    fn files_get_forward_slashes_and_empty_ids_are_filled() {
        let mut s = Settings::default();
        let mut it = item("files/x");
        it.id = String::new();
        it.files = vec![r"sub\c2.txt".into(), "  ".into(), "/lead.txt".into()];
        s.items = vec![it];
        s.normalize();
        assert_eq!(s.items[0].files, vec!["sub/c2.txt", "lead.txt"]);
        assert_eq!(s.items[0].id, r"files\x");
    }

    // Finding 6: "no file" and "a broken file" are different things.
    #[test]
    fn missing_and_broken_settings_are_told_apart() {
        let dir = crate::testkit::Tmp::new("settings");
        let p = dir.join("settings.json");
        let _ = std::fs::remove_file(&p);
        assert!(matches!(Settings::load_checked(&p), Ok(None)));
        std::fs::write(&p, "{\n  \"language\": \"en\",\n  \"items\": [ oops ]\n}").unwrap();
        crate::lang::init("en");
        let err = Settings::load_checked(&p).err().expect("a broken file is an error");
        assert!(err.contains("line 3"), "{}", err); // the place of the mistake is named, in the user's language
        assert!(!err.contains("expected"), "{}", err);
        crate::lang::init("ru");
        let err = Settings::load_checked(&p).err().unwrap();
        assert!(err.contains("строке 3"), "{}", err);
        assert!(err.contains("settings.json"));
        assert!(Settings::load(&p).is_none());
        std::fs::write(&p, "\u{feff}{\"language\":\"ru\",\"copyThreads\":2,\"items\":[{\"dest\":\"files/x\"}]}").unwrap();
        let s = Settings::load_checked(&p).unwrap().unwrap();
        assert_eq!((s.language.as_str(), s.copy_threads, s.items[0].dest.as_str(), s.items[0].enabled), ("ru", 2, r"files\x", true));
        assert_eq!(Settings::default().copy_threads, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Finding 4, more shapes of a folder name.
    #[test]
    fn dest_rules_edge_cases() {
        for ok in ["a", "files\\a b", "files\\Документы\\Ещё", "x.y", "a-b_c", "files\\...x", "apps\\wsl", "_kitten"] {
            assert_eq!(dest_problem(ok), None, "{}", ok);
        }
        for (bad, why) in [
            (".", "dotdot"), ("..", "dotdot"), ("...", "dotdot"), ("a\\ .", "dotdot"), ("a\\\\b", "dotdot"), ("a\\..", "dotdot"),
            ("a|b", "chars"), ("a\\<b>", "chars"), ("q\"q", "chars"), ("a*", "chars"),
            ("c:", "abs"), ("C:\\x", "abs"), ("\\x", "abs"), ("\\\\srv\\sh", "abs"), ("a:b", "abs"),
            ("_kit\\x", "service"), ("INVENTORY", "service"), ("Drivers\\a", "service"), ("_Versions", "service"),
        ] {
            assert_eq!(dest_problem(&normalize_dest(bad)), Some(why), "{}", bad);
        }
        // normalization is idempotent and trims
        for d in [" files/a/ ", "files\\\\a", "\\files"] {
            assert_eq!(normalize_dest(&normalize_dest(d)), normalize_dest(d));
        }
    }

    // Finding 6, more broken files: each is an error that names the file, none is "not set up".
    #[test]
    fn broken_settings_files_are_all_errors() {
        let dir = crate::testkit::Tmp::new("badset");
        let p = dir.join("settings.json");
        for (name, text) in [
            ("truncated", "{\"items\": [{\"dest\": \"files/x\""),
            ("empty file", ""),
            ("only spaces", "   \n"),
            ("not an object", "[1, 2]"),
            ("wrong type", "{\"copyThreads\": \"many\"}"),
            ("trailing comma", "{\"language\": \"en\",}"),
            ("a comment", "{ // no comments in JSON\n}"),
            ("not json at all", "hello"),
        ] {
            std::fs::write(&p, text).unwrap();
            let e = Settings::load_checked(&p).err().unwrap_or_else(|| panic!("{} must be an error", name));
            assert!(e.contains("settings.json"), "{}: {}", name, e);
            assert!(Settings::load(&p).is_none(), "{}", name);
        }
        // these are fine: defaults fill what is missing, unknown keys are ignored, a BOM is skipped
        for text in ["{}", "{\"future\": 1}", "\u{feff}{\"language\": \"en\"}", "{\"items\": []}"] {
            std::fs::write(&p, text).unwrap();
            assert!(matches!(Settings::load_checked(&p), Ok(Some(_))), "{}", text);
        }
        std::fs::write(&p, "{}").unwrap();
        let s = Settings::load(&p).unwrap();
        assert_eq!((s.copy_threads, s.keep_versions_days, s.secrets_only_encrypted, s.notify), (4, 30, true, true));
        assert!(s.items.is_empty() && s.dests().is_empty());
        // a folder in place of the file cannot be read: an error, not "no file"
        let sub = dir.join("settings-dir");
        std::fs::create_dir_all(&sub).unwrap();
        assert!(Settings::load_checked(&sub).is_err());
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = crate::testkit::Tmp::new("saveset");
        let p = dir.join("settings.json");
        let mut s = Settings::default();
        s.language = "ru".into();
        s.copy_threads = 3;
        s.keep_versions_days = 7;
        s.destinations = vec![Dest { path: r"G:\Бэкапы".into() }, Dest { path: "  ".into() }, Dest { path: r"\\nas\kit".into() }];
        let mut it = item(r"files\Документы");
        it.path = "%USERPROFILE%\\Documents".into();
        it.files = vec!["a.txt".into()];
        it.secret = true;
        it.secret_files = vec!["*.pem".into()];
        s.items = vec![it];
        s.save(&p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("\r\n"), "written with Windows line ends");
        let back = Settings::load_checked(&p).unwrap().unwrap();
        assert_eq!((back.language.as_str(), back.copy_threads, back.keep_versions_days), ("ru", 3, 7));
        assert_eq!(back.dests(), vec![r"G:\Бэкапы".to_string(), r"\\nas\kit".to_string()], "blank places are dropped");
        assert_eq!(back.items.len(), 1);
        assert_eq!((back.items[0].dest.as_str(), back.items[0].path.as_str(), back.items[0].secret), (r"files\Документы", "%USERPROFILE%\\Documents", true));
        assert_eq!(back.items[0].secret_files, vec!["*.pem"]);
        assert_eq!(back.active_items().len(), 1);
    }

    #[test]
    fn catalog_names_follow_the_language() {
        crate::lang::init("ru");
        let ssh = Item { id: "ssh".into(), group: "secrets".into(), title: "SSH keys (.ssh)".into(), ..Default::default() };
        assert_eq!(item_title(&ssh), "Ключи SSH (.ssh)");
        assert_eq!(catalog_title("vscode", "VS Code"), "VS Code", "a program's own name stays");
        let mine = Item { id: "ssh".into(), group: "custom".into(), title: "my ssh".into(), ..Default::default() };
        assert_eq!(item_title(&mine), "my ssh", "the user's own folder keeps its name");
        crate::lang::init("en");
        assert_eq!(item_title(&ssh), "SSH keys (.ssh)");
    }

    #[test]
    fn keep_days_never_below_one_and_inventory_switches_work() {
        let mut s = Settings::default();
        for (set, want) in [(0, 1), (1, 1), (30, 30), (365, 365)] {
            s.keep_versions_days = set;
            assert_eq!(s.keep_days(), want);
        }
        let mut inv = Inventory::default();
        for id in ["programs", "extensions", "packages", "tasks", "startup", "env", "wsl", "wifi", "drivers"] {
            inv.set(id, false);
            assert!(!inv.get(id), "{}", id);
            inv.set(id, true);
            assert!(inv.get(id), "{}", id);
        }
        assert!(!inv.get("nothing"));
        inv.set("nothing", true); // unknown names change nothing
    }

    #[test]
    fn item_titles_and_the_catalog() {
        let mut m = item("x");
        assert_eq!(item_title(&m), "x");
        m.title = "My things".into();
        assert_eq!(item_title(&m), "My things");
        // the built-in catalog is valid: ids are unique and every entry has a folder
        let apps = catalog();
        assert!(apps.len() > 5);
        let mut ids: Vec<&str> = apps.iter().map(|a| a.id.as_str()).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate ids in the catalog");
        assert!(apps.iter().all(|a| !a.id.is_empty() && !a.path.is_empty()));
    }

    // catalog.json next to the program adds entries and overrides built-in ones by id.
    #[test]
    fn catalog_json_next_to_the_program_extends_the_built_in_one() {
        let sb = crate::testkit::Sandbox::new("catalog");
        let builtin = catalog();
        let first = builtin[0].id.clone();
        std::fs::write(
            sb.app.join("catalog.json"),
            format!("\u{feff}{{\"apps\": [{{\"id\": \"{}\", \"name\": \"Changed\", \"path\": \"X\"}}, {{\"id\": \"brand-new\", \"name\": \"New\", \"path\": \"Y\"}}]}}", first),
        )
        .unwrap();
        let apps = catalog();
        assert_eq!(apps.len(), builtin.len() + 1);
        assert_eq!(apps.iter().find(|a| a.id == first).unwrap().name, "Changed");
        assert!(apps.iter().any(|a| a.id == "brand-new"));
        // a broken catalog.json is ignored
        std::fs::write(sb.app.join("catalog.json"), "{ nope").unwrap();
        assert_eq!(catalog().len(), builtin.len());
        // the settings path follows the program's folder
        assert_eq!(settings_path(), sb.app.join("settings.json"));
    }

    #[test]
    fn graphics_fields_default_off() {
        let s: Settings = serde_json::from_str(r#"{"version":1,"theme":"dark"}"#).unwrap();
        assert!(!s.glass && !s.safe_graphics);
        let text = serde_json::to_string(&Settings::default()).unwrap();
        assert!(text.contains("\"glass\":false") && !text.contains("safeGraphics"));
        let s: Settings = serde_json::from_str(r#"{"safeGraphics":true}"#).unwrap();
        assert!(s.safe_graphics);
    }
}
