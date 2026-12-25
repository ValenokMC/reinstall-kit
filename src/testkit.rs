//! Helpers shared by the tests (compiled only for `cargo test`).
//! Every test works inside a folder of its own under %TEMP%, which is removed when the guard is dropped,
//! also when the test fails. Nothing here touches the network, the Task Scheduler or a window.
#![cfg(test)]

use crate::out::{Msg, Out};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

/// A temporary folder that is deleted on drop.
pub struct Tmp(PathBuf);

impl Tmp {
    pub fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!("rk-test-{}-{}-{}", tag, std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}
impl AsRef<Path> for Tmp {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(crate::sync::long(&self.0));
    }
}

pub fn put(p: &Path, text: &str) {
    put_bytes(p, text.as_bytes());
}
/// A console program for a test (cmd, attrib), started with no window. The test binary is a windowed
/// program with no console of its own, so without this every call opens a terminal that stays on screen.
pub fn cmd(prog: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut c = std::process::Command::new(prog);
    c.creation_flags(CREATE_NO_WINDOW).stdin(std::process::Stdio::null());
    c
}
pub fn put_bytes(p: &Path, data: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}
/// Deterministic pseudo-random bytes (so a wrong copy cannot look right).
pub fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Every file under `dir` as (relative path with `/`, content), sorted. A missing folder is an empty tree.
pub fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.push((rel, fs::read(&p).unwrap()));
            }
        }
    }
    let mut v = vec![];
    walk(dir, dir, &mut v);
    v.sort();
    v
}

/// What a finished job said.
pub struct Run {
    pub code: i32,
    pub lines: Vec<String>,
    pub msgs: Vec<Msg>,
}
impl Run {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
    /// The (done, total) pairs of all progress messages, in the order they came.
    pub fn bytes(&self) -> Vec<(u64, u64)> {
        self.msgs.iter().filter_map(|m| if let Msg::Bytes(d, t) = m { Some((*d, *t)) } else { None }).collect()
    }
    pub fn toasts(&self) -> usize {
        self.msgs.iter().filter(|m| matches!(m, Msg::Toast(..))).count()
    }
}

/// Runs a job the way the headless modes do and collects everything it sent. `watch` sees every message as
/// it arrives (on the collecting thread) and may ask the job to stop.
pub fn run_job(job: impl FnOnce(Out) -> i32 + Send, mut watch: impl FnMut(&Msg, &Out)) -> Run {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = Out::new(tx, None);
    let watcher = out.clone();
    std::thread::scope(|s| {
        let closer = out.clone();
        let h = s.spawn(move || {
            let code = job(out);
            closer.send(Msg::Done(code)); // for helpers that do not end with Done themselves
            code
        });
        let (mut lines, mut msgs) = (vec![], vec![]);
        // every job ends with Done; `watcher` keeps the channel open, so the end is not "no more senders"
        for m in rx {
            watch(&m, &watcher);
            match m {
                Msg::Line(l) => lines.push(l),
                Msg::Done(_) => break,
                other => msgs.push(other),
            }
        }
        Run { code: h.join().unwrap(), lines, msgs }
    })
}

/// Tests that change process-wide things (the program's own folder, the disk list, "is the disk encrypted")
/// run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// A whole installation in a temp folder: the program's folder with `settings.json`, a source folder and
/// places for copies. While it lives, the program thinks `app/` is its own folder, no other disk exists,
/// the user profile is `profile/`, and BitLocker is off.
pub struct Sandbox {
    _lock: MutexGuard<'static, ()>,
    pub tmp: Tmp,
    pub app: PathBuf,
    pub src: PathBuf,
    pub profile: PathBuf,
}

impl Sandbox {
    pub fn new(tag: &str) -> Sandbox {
        let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = Tmp::new(tag);
        let (app, src, profile) = (tmp.join("app"), tmp.join("src"), tmp.join("profile"));
        for d in [&app, &src, &profile] {
            fs::create_dir_all(d).unwrap();
        }
        // a stand-in for the program file that gets copied into every kit
        fs::write(app.join("ReinstallKit.exe"), b"stub").unwrap();
        crate::settings::set_app_dir_for_tests(Some(app.clone()));
        crate::disk::set_other_roots_for_tests(Some(vec![]));
        crate::sys::set_encrypted_for_tests(Some(false));
        crate::sys::set_profile_for_tests(Some(profile.to_string_lossy().into_owned()));
        Sandbox { _lock: lock, tmp, app, src, profile }
    }
    /// A place for copies (a folder, no marker yet).
    pub fn place(&self, name: &str) -> PathBuf {
        let p = self.tmp.join(name);
        fs::create_dir_all(&p).unwrap();
        p
    }
    /// A place that has the marker: the disk for copies.
    pub fn marked_place(&self, name: &str) -> PathBuf {
        let p = self.place(name);
        crate::disk::mark(&p.to_string_lossy()).unwrap();
        p
    }
    pub fn kit(place: &Path) -> PathBuf {
        place.join(crate::settings::KIT_FOLDER)
    }
    /// Writes settings.json: one item `data` for `src` unless `items` says otherwise.
    pub fn settings(&self, places: &[&Path], extra: serde_json::Value) {
        let mut v = serde_json::json!({
            "version": 1, "language": "en", "secretsOnlyEncrypted": true, "keepVersionsDays": 30, "copyThreads": 2, "notify": false, "schedule": {"enabled": false, "time": "03:00"},
            "destinations": places.iter().map(|p| serde_json::json!({"path": p.to_string_lossy()})).collect::<Vec<_>>(),
            "inventory": {"programs": false, "extensions": false, "packages": false, "tasks": false, "startup": false, "env": false, "wsl": false, "wifi": false, "drivers": false},
            "items": [ self.item("data", r"files\data", &self.src, false) ],
        });
        if let (Some(a), Some(b)) = (v.as_object_mut(), extra.as_object()) {
            for (k, x) in b {
                a.insert(k.clone(), x.clone());
            }
        }
        fs::write(self.app.join("settings.json"), serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }
    pub fn item(&self, id: &str, dest: &str, path: &Path, secret: bool) -> serde_json::Value {
        serde_json::json!({"id": id, "group": "custom", "title": id, "path": path.to_string_lossy(), "dest": dest, "exclude": [], "secret": secret, "enabled": true})
    }
    pub fn update(&self, dry: bool, auto: bool) -> Run {
        run_job(|o| crate::update::run(dry, auto, o), |_, _| {})
    }
    pub fn check(&self) -> Run {
        run_job(crate::check::run, |_, _| {})
    }
    pub fn restore(&self, kit: &Path, dry: bool) -> Run {
        let steps = ["folders", "apps", "secrets", "programs", "extensions", "packages", "tasks", "startup", "wsl", "wifi"].iter().map(|s| s.to_string()).collect();
        run_job(|o| crate::restore::run(kit.to_string_lossy().into_owned(), dry, steps, o), |_, _| {})
    }
    pub fn journal(&self) -> String {
        fs::read_to_string(self.app.join("journal.txt")).unwrap_or_default()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        crate::settings::set_app_dir_for_tests(None);
        crate::disk::set_other_roots_for_tests(None);
        crate::sys::set_encrypted_for_tests(None);
        crate::sys::set_profile_for_tests(None);
    }
}
