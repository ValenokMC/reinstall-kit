//! The copying engine: mirrors a folder into the kit, keeping previous versions of changed and
//! deleted files. Whatever leaves the kit goes to "_versions"; the one exception is `purge_*`, which
//! removes secrets that must not sit on an unencrypted disk (inside the kit only).
//!
//! A job has two steps: `plan_*` looks at both sides and lists what has to be done (nothing is
//! written), `execute` does it. A new file is first copied to a temporary neighbour (`*.rk-part`);
//! only when that succeeded does the old version move to "_versions" and the new one take its name,
//! so an error or a stop never leaves the kit without a whole version of a file.
use crate::out::Out;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

const REPARSE: u32 = 0x400;
/// A cloud file (OneDrive "Files On-Demand" and the like) whose data is not on this computer:
/// reading it would download it, so it is not copied and its copy in the kit is kept.
const NOT_LOCAL: u32 = 0x0040_0000 /* RECALL_ON_DATA_ACCESS */ | 0x0004_0000 /* RECALL_ON_OPEN */ | 0x1000 /* OFFLINE */;
/// Temporary name of a file that is being copied.
pub const PART: &str = ".rk-part";
/// Files up to this size are copied by a pool of threads; bigger ones one at a time, with progress and cancel.
const SMALL_MAX: u64 = 16 << 20;

/// Lets paths be longer than 260 characters.
pub fn long(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().replace('/', "\\");
    if s.starts_with(r"\\?\") {
        PathBuf::from(s)
    } else if let Some(rest) = s.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{}", rest))
    } else if s.len() >= 3 && s.as_bytes()[1] == b':' {
        PathBuf::from(format!(r"\\?\{}", s.trim_end_matches('\\')))
    } else {
        PathBuf::from(s)
    }
}

// ---- Skip patterns ---------------------------------------------------------------
// "/logs/**"  - from the top of the folder;   "node_modules/**", "*.pyc" - at any depth;
// "*" does not cross a folder boundary, "**" does, "?" is one character. Case does not matter.
pub struct Filter {
    pats: Vec<(bool, String)>,
}

// Both strings are lowercase. Only wildcards need to advance by a Unicode scalar.
fn gm(mut p: &str, mut s: &str) -> bool {
    while !p.is_empty() {
        if let Some(rest) = p.strip_prefix("**") {
            if rest.is_empty() || rest.strip_prefix('/').is_some_and(|r| gm(r, s)) {
                return true;
            }
            return s.char_indices().any(|(i, _)| gm(rest, &s[i..])) || gm(rest, "");
        }
        if let Some(rest) = p.strip_prefix('*') {
            loop {
                if gm(rest, s) { return true; }
                if s.is_empty() || s.starts_with('/') { return false; }
                s = &s[first_width(s)..];
            }
        }
        if s.is_empty() { return false; }
        if p.starts_with('?') {
            if s.starts_with('/') { return false; }
            p = &p[1..];
            s = &s[first_width(s)..];
        } else {
            let n = first_width(p);
            let Some(tail) = s.strip_prefix(&p[..n]) else { return false };
            p = &p[n..];
            s = tail;
        }
    }
    s.is_empty()
}

fn first_width(s: &str) -> usize {
    if s.as_bytes()[0].is_ascii() { 1 } else { s.chars().next().unwrap().len_utf8() }
}

impl Filter {
    pub fn new(patterns: &[String]) -> Filter {
        let pats = patterns
            .iter()
            .filter(|p| !p.trim().is_empty())
            .map(|p| {
                let p = p.trim().replace('\\', "/").to_lowercase();
                match p.strip_prefix('/') {
                    Some(rest) => (true, rest.to_owned()),
                    None => (false, p),
                }
            })
            .collect();
        Filter { pats }
    }
    /// `rel` is the path inside the folder, with forward slashes.
    pub fn excluded(&self, rel: &str) -> bool {
        if self.pats.is_empty() { return false; }
        let lower;
        let s = if rel.is_ascii() && !rel.as_bytes().iter().any(u8::is_ascii_uppercase) {
            rel
        } else {
            lower = rel.to_lowercase();
            &lower
        };
        for (anchored, p) in &self.pats {
            if *anchored {
                if gm(p, s) {
                    return true;
                }
            } else {
                let mut start = 0;
                loop {
                    if gm(p, &s[start..]) {
                        return true;
                    }
                    match s[start..].find('/') {
                        Some(i) => start += i + 1,
                        None => break,
                    }
                }
            }
        }
        false
    }
    pub fn is_empty(&self) -> bool {
        self.pats.is_empty()
    }
    /// True when everything inside the folder is skipped, so there is no need to look into it.
    pub fn dir_excluded(&self, rel: &str) -> bool {
        self.excluded(&format!("{}/\u{1}", rel))
    }
}


#[derive(Default, Clone, Copy, Debug)]
pub struct Stats {
    pub copied: u64,
    pub bytes: u64,
    pub versioned: u64,
    pub errors: u64,
    /// Leftover temporary files of an interrupted copy that were removed from the kit.
    pub cleaned: u64,
    /// The job was asked to stop and did not finish.
    pub stopped: bool,
    /// Files gone from the source that were NOT moved out of the kit, because too many went at once.
    pub held: u64,
    /// Links and junctions in the source: not followed, their contents are not in the kit.
    pub links: u64,
    /// Cloud files that are not on this computer (only in OneDrive and the like): not copied, the kit keeps its copy.
    pub cloud: u64,
    /// Files held open by a running program (a browser's cookies), where the plan allows that: not copied,
    /// the kit keeps its copy, and it is not an error.
    pub busy: u64,
}

/// Progress, cancellation and tuning of one running job (shared by all its threads).
pub struct Ctl {
    out: Option<Out>,
    stop: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
    started: Instant,
    last_ms: AtomicU64,
    /// Threads for small files (1 = one by one).
    threads: AtomicUsize,
    /// Worker threads lower their own priority (the scheduled run).
    pub background: bool,
    /// Files of this size or more are copied one by one, with progress and cancel.
    pub big_from: u64,
    /// The disk being written to: its marker file and volume serial, checked about once a second.
    guard: std::sync::Mutex<Option<Guard>>,
    guard_ms: AtomicU64,
    lost: AtomicBool,
}

struct Guard {
    marker: PathBuf,
    path: String,
    serial: Option<u32>,
}

impl Ctl {
    pub fn new(out: Option<Out>, threads: usize) -> Ctl {
        Ctl {
            out,
            stop: AtomicBool::new(false),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
            started: Instant::now(),
            last_ms: AtomicU64::new(0),
            threads: AtomicUsize::new(threads.clamp(1, 16)),
            background: false,
            big_from: SMALL_MAX,
            guard: std::sync::Mutex::new(None),
            guard_ms: AtomicU64::new(0),
            lost: AtomicBool::new(false),
        }
    }
    /// From now on the job writes into `kit`: if its marker disappears or another disk takes the letter
    /// (the backup disk was unplugged and a different one plugged in), the job stops instead of filling a
    /// disk nobody chose. Also clears a stop left over from the previous place.
    pub fn watch_place(&self, kit: &Path) {
        let path = kit.to_string_lossy().into_owned();
        let serial = crate::sys::volume_serial(&path);
        *self.guard.lock().unwrap_or_else(|e| e.into_inner()) = Some(Guard { marker: kit.join(crate::disk::MARKER), path, serial });
        self.lost.store(false, Ordering::Relaxed);
        self.stop.store(false, Ordering::Relaxed);
    }
    /// Checks now that the place is still the one that was found by its marker.
    pub fn place_ok(&self) -> bool {
        if self.lost.load(Ordering::Relaxed) {
            return false;
        }
        let g = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        let Some(g) = g.as_ref() else { return true };
        let ok = g.marker.is_file() && (g.serial.is_none() || crate::sys::volume_serial(&g.path) == g.serial);
        if !ok {
            self.lost.store(true, Ordering::Relaxed);
            self.stop.store(true, Ordering::Relaxed);
        }
        ok
    }
    /// The disk went away or was swapped during the job.
    pub fn place_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
    /// How many small files go side by side (set per disk: an SSD takes more than a stick or a share).
    pub fn threads(&self) -> usize {
        self.threads.load(Ordering::Relaxed)
    }
    pub fn set_threads(&self, n: usize) {
        self.threads.store(n.clamp(1, 16), Ordering::Relaxed);
    }
    pub fn stopped(&self) -> bool {
        // Between files, about once a second: is it still the same disk?
        let now = self.started.elapsed().as_millis() as u64;
        let last = self.guard_ms.load(Ordering::Relaxed);
        if now >= last + 1000 && self.guard_ms.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            self.place_ok();
        }
        self.stop.load(Ordering::Relaxed) || self.out.as_ref().map(|o| o.stopped()).unwrap_or(false)
    }
    #[cfg(test)]
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    /// Adds to the planned volume of the whole job.
    pub fn plan(&self, bytes: u64) {
        self.total.fetch_add(bytes, Ordering::Relaxed);
    }
    pub fn add(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
        self.report(false);
    }
    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }
    /// Tells the window how far it is, at most about ten times a second.
    pub fn report(&self, force: bool) {
        let Some(out) = &self.out else { return };
        let now = self.started.elapsed().as_millis() as u64;
        let last = self.last_ms.load(Ordering::Relaxed);
        if force {
            self.last_ms.store(now, Ordering::Relaxed);
        } else if now < last + 100 || self.last_ms.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
            return;
        }
        out.bytes(self.done(), self.total());
    }
}

fn is_reparse(md: &fs::Metadata) -> bool {
    md.file_attributes() & REPARSE != 0
}
/// A symbolic link or a junction (a "name surrogate"): it points somewhere else and is never followed.
/// Other reparse points are ordinary files and folders with something extra: OneDrive keeps its folders
/// and files that way, and they must be copied like any other.
fn is_link(md: &fs::Metadata) -> bool {
    md.file_type().is_symlink()
}
fn is_cloud_only(md: &fs::Metadata) -> bool {
    !md.is_dir() && md.file_attributes() & NOT_LOCAL != 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Skip {
    /// An ordinary file.
    #[default]
    No,
    /// A link or a junction (file or folder).
    Link,
    /// A cloud file whose data is not on this computer.
    Cloud,
}

pub struct Entry {
    pub rel: String,
    pub path: PathBuf,
    pub len: u64,
    pub time: SystemTime,
    pub skip: Skip,
}

/// Reads one folder: its files go to `out`, its subfolders (still to be read) to `subs`.
fn scan_dir(dir: &Path, rel: &str, filter: &Filter, out: &mut Vec<Entry>, subs: &mut Vec<(PathBuf, String)>, errors: &mut Vec<String>) {
    let no_filter = filter.is_empty();
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => {
            errors.push(format!("{}: {}", dir.display(), e));
            return;
        }
    };
    for ent in rd {
        let ent = match ent {
            Ok(e) => e,
            Err(e) => {
                errors.push(format!("{}: {}", dir.display(), e));
                continue;
            }
        };
        let md = match ent.metadata() {
            Ok(m) => m,
            // Deleted between listing the folder and looking at the file (a program's temporary file):
            // it is simply not there any more.
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                errors.push(format!("{}: {}", ent.path().display(), e));
                continue;
            }
        };
        let name = ent.file_name().to_string_lossy().into_owned();
        let r = if rel.is_empty() { name } else { format!("{}/{}", rel, name) };
        let time = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if is_reparse(&md) && is_link(&md) {
            // Reported, never followed (a loop or a copy of somewhere else entirely).
            if no_filter || !(filter.excluded(&r) || filter.dir_excluded(&r)) {
                out.push(Entry { rel: r, path: ent.path(), len: 0, time, skip: Skip::Link });
            }
            continue;
        }
        if md.is_dir() {
            if no_filter || !filter.dir_excluded(&r) {
                subs.push((ent.path(), r));
            }
        } else if no_filter || !filter.excluded(&r) {
            let skip = if is_cloud_only(&md) { Skip::Cloud } else { Skip::No };
            out.push(Entry { rel: r, path: ent.path(), len: md.len(), time, skip });
        }
    }
}

/// Lists files under `root` (relative path with '/', full path, size, modified). Links and junctions are not followed.
/// A folder or an entry that cannot be read goes to `errors`: the list is then incomplete.
fn list(root: &Path, filter: &Filter, errors: &mut Vec<String>) -> Vec<Entry> {
    only_files(list_all(root, filter, errors))
}
fn only_files(v: Vec<Entry>) -> Vec<Entry> {
    v.into_iter().filter(|e| e.skip == Skip::No).collect()
}
/// `list` plus the links and the cloud-only files that were met (marked with `skip`).
fn list_all(root: &Path, filter: &Filter, errors: &mut Vec<String>) -> Vec<Entry> {
    let mut out = vec![];
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        scan_dir(&dir, &rel, filter, &mut out, &mut stack, errors);
    }
    out
}

/// The same as `list`, with several threads reading different folders at once. Reading a folder is mostly
/// waiting (for the file system and for virus scanners), so this is several times faster than one thread.
fn list_par(root: &Path, filter: &Filter, threads: usize, errors: &mut Vec<String>) -> Vec<Entry> {
    only_files(list_par_all(root, filter, threads, errors))
}
fn list_par_all(root: &Path, filter: &Filter, threads: usize, errors: &mut Vec<String>) -> Vec<Entry> {
    use std::sync::{Condvar, Mutex};
    if threads <= 1 {
        return list_all(root, filter, errors);
    }
    // (folders waiting, folders being read right now)
    let state: Mutex<(Vec<(PathBuf, String)>, usize)> = Mutex::new((vec![(root.to_path_buf(), String::new())], 0));
    let wake = Condvar::new();
    let mut all = vec![];
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let (mut out, mut errs) = (vec![], vec![]);
                    loop {
                        let job = {
                            let mut g = state.lock().unwrap();
                            loop {
                                if let Some(j) = g.0.pop() {
                                    g.1 += 1;
                                    break Some(j);
                                }
                                if g.1 == 0 {
                                    break None; // nothing waits and nobody can add more
                                }
                                g = wake.wait(g).unwrap();
                            }
                        };
                        let Some((dir, rel)) = job else {
                            wake.notify_all();
                            break;
                        };
                        let mut subs = vec![];
                        scan_dir(&dir, &rel, filter, &mut out, &mut subs, &mut errs);
                        let mut g = state.lock().unwrap();
                        g.0.extend(subs);
                        g.1 -= 1;
                        drop(g);
                        wake.notify_all();
                    }
                    (out, errs)
                })
            })
            .collect();
        for h in handles {
            if let Ok((o, e)) = h.join() {
                all.extend(o);
                errors.extend(e);
            }
        }
    });
    all
}

fn same(len: u64, time: SystemTime, len2: u64, time2: SystemTime) -> bool {
    if len != len2 {
        return false;
    }
    let diff = match time.duration_since(time2) {
        Ok(d) => d,
        Err(e) => e.duration(),
    };
    diff.as_secs() < 2 // FAT and exFAT keep time in 2-second steps
}

fn rel_path(base: &Path, rel: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    for seg in rel.split('/') {
        p.push(seg);
    }
    p
}

fn part_name(dst: &Path) -> PathBuf {
    let mut tmp = dst.as_os_str().to_os_string();
    tmp.push(PART);
    PathBuf::from(tmp)
}

fn is_part(rel: &str) -> bool {
    rel.len() >= PART.len() && rel.is_char_boundary(rel.len() - PART.len()) && rel[rel.len() - PART.len()..].eq_ignore_ascii_case(PART)
}

fn clear_readonly(p: &Path) {
    if let Ok(md) = fs::metadata(p) {
        let mut perm = md.permissions();
        if perm.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            let _ = fs::set_permissions(p, perm);
        }
    }
}

/// One file to copy.
pub struct Task {
    rel: String,
    src: PathBuf,
    target: PathBuf,
    len: u64,
    /// A file with this name is already there (the old version goes to "_versions" in a sync).
    replaces: bool,
}

/// More files than this gone from one folder at once, and more than half of it, is not taken as deleted.
const MASS_GONE: usize = 50;

pub struct Plan {
    dst: PathBuf,
    versions: Option<PathBuf>,
    tasks: Vec<Task>,
    /// In the kit but no longer on the computer.
    extras: Vec<Entry>,
    /// Leftovers of interrupted copies inside the kit.
    parts: Vec<PathBuf>,
    /// Errors met while planning (they are already in the caller's list).
    problems: u64,
    refused: bool,
    /// Gone from the source but kept in the kit (see MASS_GONE).
    held: u64,
    /// Links and junctions met in the source (full paths), not followed.
    pub links: Vec<String>,
    /// Cloud files not on this computer: not copied, their copies in the kit are kept.
    cloud: u64,
    /// A file that its program holds open is not an error (a browser keeps its cookies open while it runs).
    pub busy_ok: bool,
}

impl Plan {
    fn new(dst: PathBuf, versions: Option<PathBuf>) -> Plan {
        Plan { dst, versions, tasks: vec![], extras: vec![], parts: vec![], problems: 0, refused: false, held: 0, links: vec![], cloud: 0, busy_ok: false }
    }
    pub fn bytes(&self) -> u64 {
        self.tasks.iter().map(|t| t.len).sum()
    }
}

/// Windows paths compare without regard to case; the `\\?\` prefix and a trailing backslash are not part of the name.
fn norm(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.trim_end_matches('\\').to_string()
}
fn inside(child: &str, parent: &str) -> bool {
    child == parent || child.strip_prefix(parent).map(|r| r.starts_with('\\')).unwrap_or(false)
}

/// Why `dst` must not be used as a mirror of `src` (None = fine).
fn refusal(src: &Path, dst: &Path, versions: Option<&Path>, kit: Option<&Path>) -> Option<String> {
    let (s, d) = (norm(src), norm(dst));
    if let Some(k) = kit {
        if norm(k) == d {
            return Some(format!("{}: refused - the destination is the kit folder itself", dst.display()));
        }
    }
    if let Some(v) = versions {
        let v = norm(v);
        if inside(&v, &d) || inside(&d, &v) {
            return Some(format!("{}: refused - the destination overlaps the folder of old versions", dst.display()));
        }
    }
    if inside(&d, &s) || inside(&s, &d) {
        return Some(format!("{}: refused - the source and the destination lie one inside the other ({})", dst.display(), src.display()));
    }
    None
}

/// Looks at `src` and the kit folder `dst` and lists what is to be done to make `dst` a mirror of `src`.
/// `only` (if not empty) limits the job to these files from the top of `src`. `kit` is the root of the kit (never mirrored into).
/// Nothing is written.
#[allow(clippy::too_many_arguments)]
pub fn plan_sync(src: &Path, dst: &Path, versions: &Path, kit: Option<&Path>, exclude: &[String], only: &[String], threads: usize, errors: &mut Vec<String>) -> Plan {
    let (src, dst, versions) = (long(src), long(dst), long(versions));
    let mut plan = Plan::new(dst.clone(), Some(versions.clone()));
    if let Some(why) = refusal(&src, &dst, Some(&versions), kit) {
        errors.push(why);
        plan.problems = 1;
        plan.refused = true;
        return plan;
    }
    let filter = Filter::new(exclude);
    let before = errors.len();

    // Both sides are read at the same time, each by several threads.
    let (files, dst_listing) = std::thread::scope(|s| {
        let dst_side = s.spawn(|| {
            let mut derr = vec![];
            let l = if dst.is_dir() { list_par(&dst, &Filter::new(&[]), threads, &mut derr) } else { vec![] };
            (l, derr)
        });
        let files: Vec<Entry> = if only.is_empty() {
            list_par_all(&src, &filter, threads, errors)
        } else {
            let mut v = vec![];
            for f in only {
                let rel = f.trim().replace('\\', "/");
                let rel = rel.trim_matches('/');
                if rel.is_empty() || filter.excluded(rel) {
                    continue;
                }
                let p = rel_path(&src, rel);
                match fs::metadata(&p) {
                    Ok(md) if md.is_file() => {
                        let skip = if is_cloud_only(&md) { Skip::Cloud } else { Skip::No };
                        v.push(Entry { rel: rel.to_string(), path: p, len: md.len(), time: md.modified().unwrap_or(SystemTime::UNIX_EPOCH), skip })
                    }
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    // Cannot say whether the file is there: it must not be taken for deleted.
                    Err(e) => errors.push(format!("{}: {}", p.display(), e)),
                }
            }
            v
        };
        (files, dst_side.join().unwrap_or_default())
    });
    // If the source could not be read completely, do not treat unseen files as deleted.
    let incomplete = errors.len() > before;

    // The kit side was read once; files are compared with this map instead of asking the disk for each of them.
    let mut dmap: HashMap<String, Entry> = HashMap::new();
    let mut dst_failed = false;
    let (dst_files, derr) = dst_listing;
    for e in dst_files {
        if is_part(&e.rel) {
            plan.parts.push(e.path);
        } else {
            dmap.insert(e.rel.to_lowercase(), e);
        }
    }
    if !derr.is_empty() {
        dst_failed = true;
        errors.extend(derr);
    }

    let source_count = files.iter().filter(|f| !is_part(&f.rel) && f.skip != Skip::Link).count();
    let mut matched = 0usize;
    for f in files {
        if is_part(&f.rel) {
            continue; // never a user's file worth saving; would clash with our own temporary names
        }
        match f.skip {
            Skip::No => {}
            // Not followed; whatever the kit has under that name stays (it may be a folder that became a link).
            Skip::Link => {
                let key = f.rel.to_lowercase();
                let under = format!("{}/", key);
                dmap.retain(|k, _| *k != key && !k.starts_with(&under));
                plan.links.push(f.path.to_string_lossy().trim_start_matches(r"\\?\").to_string());
                continue;
            }
            // Only in the cloud now: not downloaded, and the copy in the kit is not taken for deleted.
            Skip::Cloud => {
                if dmap.remove(&f.rel.to_lowercase()).is_some() {
                    matched += 1;
                }
                plan.cloud += 1;
                continue;
            }
        }
        let target = rel_path(&dst, &f.rel);
        let (mut replaces, mut skip) = (false, false);
        match dmap.remove(&f.rel.to_lowercase()) {
            Some(d) => {
                skip = same(f.len, f.time, d.len, d.time);
                replaces = true;
                matched += 1;
            }
            None if dst_failed => {
                if let Ok(md) = fs::metadata(&target) {
                    if md.is_file() {
                        replaces = true;
                        skip = same(f.len, f.time, md.len(), md.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                    }
                }
            }
            None => {}
        }
        if !skip {
            plan.tasks.push(Task { rel: f.rel, src: f.path, target, len: f.len, replaces });
        }
    }
    if !incomplete {
        plan.extras = dmap.into_values().collect();
        plan.extras.sort_by(|a, b| a.rel.cmp(&b.rel));
        // An empty source folder (a fresh Windows before the restore, a folder that is not reachable as it
        // should be, files that became cloud placeholders) must not empty the kit: when everything, or most
        // of a large folder, is gone at once, nothing is moved away and it is reported instead.
        let gone = plan.extras.len();
        if gone > 0 && (source_count == 0 || (gone >= MASS_GONE && gone * 2 > matched + gone)) {
            plan.held = gone as u64;
            plan.extras.clear();
            errors.push(format!("{}: {} files are gone from the source at once; they stay in the kit (if this is meant, remove them from the kit by hand)", src.display(), gone));
        }
    }
    plan.problems = (errors.len() - before) as u64;
    plan
}

/// Restore: lists what is to be copied from `src` (a kit folder) into `dst`. Never deletes.
/// With `keep_newer`, a file that is newer on the computer is left alone.
pub fn plan_restore(src: &Path, dst: &Path, keep_newer: bool, threads: usize, errors: &mut Vec<String>) -> Plan {
    let (src, dst) = (long(src), long(dst));
    let mut plan = Plan::new(dst.clone(), None);
    let before = errors.len();
    let files = list_par(&src, &Filter::new(&[]), threads, errors);
    // Each file is compared with its twin on the computer: asking the disk is mostly waiting, so in parallel.
    let one = |f: &Entry| -> Option<Task> {
        if is_part(&f.rel) {
            return None; // a half-copied file of the kit is not a file of the user
        }
        let target = rel_path(&dst, &f.rel);
        let mut replaces = false;
        if let Ok(md) = fs::metadata(&target) {
            let time = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if md.is_file() {
                if same(f.len, f.time, md.len(), time) {
                    return None;
                }
                replaces = true;
            }
            if keep_newer && time > f.time {
                return None;
            }
        }
        Some(Task { rel: f.rel.clone(), src: f.path.clone(), target, len: f.len, replaces })
    };
    let chunk = files.len().div_ceil(threads.max(1)).max(1);
    let tasks: Vec<Task> = std::thread::scope(|s| {
        let hs: Vec<_> = files.chunks(chunk).map(|c| s.spawn(|| c.iter().filter_map(one).collect::<Vec<_>>())).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    });
    plan.tasks = tasks;
    plan.problems = (errors.len() - before) as u64;
    plan
}

enum Outcome {
    Done { versioned: bool },
    Failed(String),
    Stopped,
    /// The file was deleted from the source after it was looked at: nothing to save.
    Gone,
    /// Held open by its program (only where the plan allows it): the kit keeps its copy.
    Busy,
}

/// The file is open in a program that lets nobody read it (ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION).
fn is_busy(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32) | Some(33))
}

fn copy_small(src: &Path, tmp: &Path) -> io::Result<u64> {
    match fs::copy(src, tmp) {
        // The kit folder for it is not there yet (a source file that is itself gone needs no folder).
        Err(e) if e.kind() == io::ErrorKind::NotFound && src.symlink_metadata().is_ok() => {
            if let Some(p) = tmp.parent() {
                fs::create_dir_all(p)?;
            }
            fs::copy(src, tmp)
        }
        r => r,
    }
}

fn hresult_to_io(hr: i32, stopped: bool) -> io::Error {
    if stopped {
        return io::Error::new(io::ErrorKind::Interrupted, "stopped");
    }
    let code = hr as u32;
    if code >> 16 == 0x8007 {
        io::Error::from_raw_os_error((code & 0xffff) as i32)
    } else {
        io::Error::new(io::ErrorKind::Other, format!("error 0x{:08x}", code))
    }
}

struct CbCtx<'a> {
    ctl: &'a Ctl,
    last: AtomicU64,
}

unsafe extern "system" fn progress_cb(msg: *const windows::Win32::Storage::FileSystem::COPYFILE2_MESSAGE, ctx: *const std::ffi::c_void) -> windows::Win32::Storage::FileSystem::COPYFILE2_MESSAGE_ACTION {
    use windows::Win32::Storage::FileSystem::*;
    let c = &*(ctx as *const CbCtx);
    if (*msg).Type == COPYFILE2_CALLBACK_CHUNK_FINISHED {
        let total = (*msg).Info.ChunkFinished.uliTotalBytesTransferred;
        let prev = c.last.swap(total, Ordering::Relaxed);
        c.ctl.add(total.saturating_sub(prev));
    }
    if c.ctl.stopped() {
        COPYFILE2_PROGRESS_CANCEL
    } else {
        COPYFILE2_PROGRESS_CONTINUE
    }
}

/// A big file: Windows' own CopyFile2 with a progress callback that can cancel the copy.
fn copy_big(src: &Path, tmp: &Path, ctl: &Ctl) -> io::Result<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::Storage::FileSystem::*;
    if let Some(p) = tmp.parent() {
        fs::create_dir_all(p)?;
    }
    let cb = CbCtx { ctl, last: AtomicU64::new(0) };
    let mut cancel = BOOL(0);
    let params = COPYFILE2_EXTENDED_PARAMETERS {
        dwSize: std::mem::size_of::<COPYFILE2_EXTENDED_PARAMETERS>() as u32,
        dwCopyFlags: 0,
        pfCancel: &mut cancel,
        pProgressRoutine: Some(progress_cb),
        pvCallbackContext: &cb as *const CbCtx as *mut std::ffi::c_void,
    };
    let r = unsafe { CopyFile2(&HSTRING::from(src.as_os_str()), &HSTRING::from(tmp.as_os_str()), Some(&params)) };
    match r {
        Ok(()) => Ok(fs::metadata(tmp).map(|m| m.len()).unwrap_or(0)),
        Err(e) => Err(hresult_to_io(e.code().0, ctl.stopped())),
    }
}

/// Moves a file into the folder of old versions. If that name is taken (several changes in one day)
/// the older one keeps its place and this one gets " (2)", " (3)"... The move never replaces a file, so two
/// threads that pick the same free name cannot overwrite each other's saved version. Returns where it went.
fn move_to_versions(file: &Path, versions: &Path, rel: &str) -> io::Result<PathBuf> {
    let first = rel_path(versions, rel);
    let stem = first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = first.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut n = 1u32;
    let mut fixed = false;
    loop {
        let target = if n == 1 { first.clone() } else { first.with_file_name(format!("{} ({}){}", stem, n, ext)) };
        if n > 1 && target.symlink_metadata().is_ok() {
            n += 1;
            continue;
        }
        match move_no_replace(file, &target) {
            Ok(()) => return Ok(target),
            Err(e) if e.raw_os_error() == Some(183) || e.raw_os_error() == Some(80) => n += 1, // the name is taken
            Err(e) if e.kind() == io::ErrorKind::NotFound && !fixed => {
                fixed = true;
                if let Some(p) = target.parent() {
                    fs::create_dir_all(p)?;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !fixed => {
                fixed = true;
                clear_readonly(file);
            }
            Err(e) => return Err(e),
        }
        if n > 10_000 {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "too many versions of one file in a day"));
        }
    }
}

/// Renames on the same volume, failing (instead of replacing) when `to` exists.
fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
    unsafe { MoveFileExW(&HSTRING::from(from.as_os_str()), &HSTRING::from(to.as_os_str()), MOVE_FILE_FLAGS(0)) }.map_err(|e| hresult_to_io(e.code().0, false))
}

/// Puts `tmp` under the name `dst`, replacing what is there.
fn rename_replace(tmp: &Path, dst: &Path) -> io::Result<()> {
    match fs::rename(tmp, dst) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            clear_readonly(dst);
            fs::rename(tmp, dst)
        }
        r => r,
    }
}

fn process(t: &Task, versions: Option<&Path>, ctl: &Ctl, busy_ok: bool) -> Outcome {
    let tmp = part_name(&t.target);
    let big = t.len >= ctl.big_from;
    let copied = if big { copy_big(&t.src, &tmp, ctl) } else { copy_small(&t.src, &tmp) };
    if let Err(e) = copied {
        let _ = fs::remove_file(&tmp);
        if e.kind() == io::ErrorKind::Interrupted {
            return Outcome::Stopped;
        }
        // Asked of the source itself, not read from the error: a "not found" may also be about the kit side.
        if matches!(t.src.symlink_metadata(), Err(m) if m.kind() == io::ErrorKind::NotFound) {
            return Outcome::Gone;
        }
        if busy_ok && is_busy(&e) {
            return Outcome::Busy;
        }
        return Outcome::Failed(format!("{}: {}", t.src.display(), e));
    }
    if !big {
        ctl.add(t.len);
    }
    // The new version is whole: now the old one may step aside.
    let mut moved = None;
    let mut versioned = false;
    if let (true, Some(v)) = (t.replaces, versions) {
        match move_to_versions(&t.target, v, &t.rel) {
            Ok(p) => {
                moved = Some(p);
                versioned = true;
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Outcome::Failed(format!("{}: {}", t.target.display(), e));
            }
        }
    }
    if let Err(e) = rename_replace(&tmp, &t.target) {
        if let Some(p) = moved {
            let _ = fs::rename(&p, &t.target); // put the old version back
        }
        let _ = fs::remove_file(&tmp);
        return Outcome::Failed(format!("{}: {}", t.target.display(), e));
    }
    Outcome::Done { versioned }
}

#[derive(Default)]
struct Acc {
    st: Stats,
    errs: Vec<String>,
    handled: usize,
}

fn run_tasks(tasks: &[&Task], versions: Option<&Path>, ctl: &Ctl, threads: usize, busy_ok: bool) -> Acc {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut acc = Acc::default();
        loop {
            if ctl.stopped() {
                break;
            }
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(t) = tasks.get(i) else { break };
            match process(t, versions, ctl, busy_ok) {
                Outcome::Done { versioned } => {
                    acc.st.copied += 1;
                    acc.st.bytes += t.len;
                    acc.st.versioned += versioned as u64;
                    acc.handled += 1;
                }
                Outcome::Failed(e) => {
                    acc.errs.push(e);
                    acc.handled += 1;
                }
                Outcome::Gone => acc.handled += 1,
                Outcome::Busy => {
                    acc.st.busy += 1;
                    acc.handled += 1;
                }
                Outcome::Stopped => break,
            }
        }
        acc
    };
    let n = threads.min(tasks.len());
    if n <= 1 {
        return work();
    }
    let mut total = Acc::default();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(|| {
                    if ctl.background {
                        crate::sys::background_thread();
                    }
                    work()
                })
            })
            .collect();
        for h in handles {
            if let Ok(a) = h.join() {
                total.st.copied += a.st.copied;
                total.st.bytes += a.st.bytes;
                total.st.versioned += a.st.versioned;
                total.st.busy += a.st.busy;
                total.errs.extend(a.errs);
                total.handled += a.handled;
            }
        }
    });
    total
}

/// Removes now-empty folders above a file that left, up to (not including) `stop`.
fn prune_parents(path: &Path, stop: &Path) {
    let mut cur = path.parent();
    while let Some(p) = cur {
        if p == stop || !p.starts_with(stop) || fs::remove_dir(p).is_err() {
            break; // fails (and that is fine) when not empty
        }
        cur = p.parent();
    }
}

/// Does what the plan says. With `dry` only counts.
pub fn execute(plan: &Plan, dry: bool, ctl: &Ctl, errors: &mut Vec<String>) -> Stats {
    let mut st = Stats { errors: plan.problems, held: plan.held, links: plan.links.len() as u64, cloud: plan.cloud, ..Default::default() };
    if plan.refused {
        return st;
    }
    if dry {
        st.copied = plan.tasks.len() as u64;
        st.bytes = plan.bytes();
        if plan.versions.is_some() {
            st.versioned = plan.tasks.iter().filter(|t| t.replaces).count() as u64 + plan.extras.len() as u64;
        }
        return st;
    }
    let before = errors.len();
    for p in &plan.parts {
        clear_readonly(p);
        match fs::remove_file(p) {
            Ok(()) => st.cleaned += 1,
            Err(e) => errors.push(format!("{}: {}", p.display(), e)),
        }
    }
    let versions = plan.versions.as_deref();
    let (small, big): (Vec<&Task>, Vec<&Task>) = plan.tasks.iter().partition(|t| t.len < ctl.big_from);
    let mut handled = 0;
    let mut add = |a: Acc, st: &mut Stats, errors: &mut Vec<String>| {
        st.copied += a.st.copied;
        st.bytes += a.st.bytes;
        st.versioned += a.st.versioned;
        st.busy += a.st.busy;
        errors.extend(a.errs);
        handled += a.handled;
    };
    let a = run_tasks(&small, versions, ctl, ctl.threads(), plan.busy_ok);
    add(a, &mut st, errors);
    let a = run_tasks(&big, versions, ctl, 1, plan.busy_ok);
    add(a, &mut st, errors);

    // What is in the kit but no longer on the computer goes to versions.
    if let Some(v) = versions {
        if !ctl.stopped() {
            for e in &plan.extras {
                match move_to_versions(&e.path, v, &e.rel) {
                    Ok(_) => {
                        st.versioned += 1;
                        prune_parents(&e.path, &plan.dst);
                    }
                    Err(err) => errors.push(format!("{}: {}", e.path.display(), err)),
                }
            }
            handled += plan.extras.len();
        }
    }
    st.stopped = handled < plan.tasks.len() + if versions.is_some() { plan.extras.len() } else { 0 };
    st.errors += (errors.len() - before) as u64;
    st
}

/// Plan and execute in one go.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn sync_dir(src: &Path, dst: &Path, versions: &Path, kit: Option<&Path>, exclude: &[String], only: &[String], dry: bool, ctl: &Ctl, errors: &mut Vec<String>) -> Stats {
    let plan = plan_sync(src, dst, versions, kit, exclude, only, ctl.threads(), errors);
    ctl.plan(plan.bytes());
    execute(&plan, dry, ctl, errors)
}

/// Restore: copies `src` into `dst`. Never deletes.
#[cfg(test)]
pub fn copy_dir(src: &Path, dst: &Path, keep_newer: bool, dry: bool, ctl: &Ctl, errors: &mut Vec<String>) -> Stats {
    let plan = plan_restore(src, dst, keep_newer, ctl.threads(), errors);
    ctl.plan(plan.bytes());
    execute(&plan, dry, ctl, errors)
}

/// Removes a folder of the kit completely (secrets that must not stay on an unencrypted disk).
/// Returns how many files were in it. The only place where files are really deleted.
pub fn purge_dir(dir: &Path) -> io::Result<u64> {
    let dir = long(dir);
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut ignore = vec![];
    let n = list(&dir, &Filter::new(&[]), &mut ignore).len() as u64;
    fs::remove_dir_all(&dir)?;
    Ok(n)
}

/// Removes the files of a kit folder that match the patterns. Returns (how many, errors).
pub fn purge_matching(dir: &Path, patterns: &[String]) -> (u64, Vec<String>) {
    let dir = long(dir);
    let mut errs = vec![];
    let mut n = 0;
    if patterns.is_empty() || !dir.is_dir() {
        return (0, errs);
    }
    let f = Filter::new(patterns);
    let mut ignore = vec![];
    for e in list(&dir, &Filter::new(&[]), &mut ignore) {
        if f.excluded(&e.rel) {
            clear_readonly(&e.path);
            match fs::remove_file(&e.path) {
                Ok(()) => {
                    n += 1;
                    prune_parents(&e.path, &dir);
                }
                Err(err) => errs.push(format!("{}: {}", e.path.display(), err)),
            }
        }
    }
    (n, errs)
}

/// Leftover `*.rk-part` files under `dir`, except in "_versions" (a part never gets there). Read by several threads.
pub fn find_parts(dir: &Path) -> Vec<PathBuf> {
    let skip = Filter::new(&["/_versions/**".to_string()]);
    list_par(&long(dir), &skip, 8, &mut vec![]).into_iter().filter(|e| is_part(&e.rel)).map(|e| e.path).collect()
}

/// Folder size with a time limit, so a huge folder never stalls the scan. Returns (bytes, cut short).
#[allow(dead_code)]
pub fn measure(path: &Path, limit_ms: u128) -> (u64, bool) {
    measure_filtered(path, None, Duration::from_millis(limit_ms.try_into().unwrap_or(u64::MAX)))
}

pub fn measure_filtered(root: &Path, filter: Option<&Filter>, limit: Duration) -> (u64, bool) {
    let start = Instant::now();
    let mut bytes = 0u64;
    let filter = filter.filter(|f| !f.is_empty());
    let mut stack = vec![(long(root), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        if start.elapsed() >= limit { return (bytes, true); }
        let Ok(rd) = fs::read_dir(dir) else { continue };
        for ent in rd.flatten() {
            if start.elapsed() >= limit { return (bytes, true); }
            let Ok(md) = ent.metadata() else { continue };
            if is_link(&md) || is_cloud_only(&md) { continue; }
            let mut rel = String::new();
            if let Some(f) = filter {
                rel = format!("{}{}", prefix, ent.file_name().to_string_lossy());
                if md.is_dir() {
                    if f.dir_excluded(&rel) { continue; }
                    rel.push('/');
                } else if f.excluded(&rel) { continue; }
            }
            if md.is_dir() {
                stack.push((ent.path(), rel));
            } else {
                bytes += md.len();
            }
        }
    }
    (bytes, false)
}


#[cfg(test)]
mod tests {
    use super::*;
    fn f(p: &[&str]) -> Filter {
        Filter::new(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }
    #[test]
    fn patterns() {
        let x = f(&["node_modules/**", "*.pyc", "/logs/**", "**/Cache/**", "lockfile", "/tdata/user_data*/**", "/globalStorage/**/cache/**"]);
        assert!(x.excluded("node_modules/a/b.js"));
        assert!(x.excluded("app/node_modules/a.js"));
        assert!(x.dir_excluded("app/node_modules"));
        assert!(!x.excluded("app/my_node_modules/a.js"));
        assert!(x.excluded("a/b/c.PYC"));
        assert!(x.excluded("logs/x.txt"));
        assert!(!x.excluded("sub/logs/x.txt"));
        assert!(x.excluded("Default/Cache/data_0"));
        assert!(x.excluded("Cache/data_0"));
        assert!(x.excluded("sub/lockfile"));
        assert!(!x.excluded("sub/lockfile.txt"));
        assert!(x.excluded("tdata/user_data#2/x"));
        assert!(x.excluded("globalStorage/a/b/cache/z"));
        assert!(!x.dir_excluded("src"));
    }

    // ---- helpers ----
    // a folder that goes away with the test, also when it fails
    fn base(name: &str) -> crate::testkit::Tmp {
        crate::testkit::Tmp::new(name)
    }
    fn ctl(threads: usize) -> Ctl {
        Ctl::new(None, threads)
    }
    fn put(p: &Path, text: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn sync(src: &Path, dst: &Path, ver: &Path, ex: &[String], only: &[String], dry: bool, c: &Ctl, errs: &mut Vec<String>) -> Stats {
        sync_dir(src, dst, ver, None, ex, only, dry, c, errs)
    }
    /// All files under `dir` as (relative path, content).
    fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut e = vec![];
        let mut v: Vec<_> = list(&long(dir), &Filter::new(&[]), &mut e).into_iter().map(|f| (f.rel.clone(), fs::read(&f.path).unwrap())).collect();
        v.sort();
        v
    }

    #[test]
    fn mirror_and_versions() {
        let b = base("mirror");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("a.txt"), "one");
        put(&src.join("sub/b.txt"), "b");
        put(&src.join("gone.txt"), "x");
        put(&src.join("node_modules/junk.js"), "x");
        let ex = vec!["node_modules/**".to_string()];
        let c = ctl(1);
        let mut errs = vec![];
        let s = sync(&src, &dst, &ver, &ex, &[], false, &c, &mut errs);
        assert_eq!((s.copied, s.versioned, s.errors), (3, 0, 0));
        assert!(!dst.join("node_modules").exists());
        // nothing changed -> nothing copied
        let s = sync(&src, &dst, &ver, &ex, &[], false, &c, &mut errs);
        assert_eq!((s.copied, s.versioned), (0, 0));
        // change one, delete one
        put(&src.join("a.txt"), "two!");
        fs::remove_file(src.join("gone.txt")).unwrap();
        let s = sync(&src, &dst, &ver, &ex, &[], true, &c, &mut errs);
        assert_eq!((s.copied, s.versioned), (1, 2)); // dry run only counts
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "one");
        let s = sync(&src, &dst, &ver, &ex, &[], false, &c, &mut errs);
        assert_eq!((s.copied, s.versioned), (1, 2));
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "two!");
        assert_eq!(fs::read_to_string(ver.join("a.txt")).unwrap(), "one");
        assert!(ver.join("gone.txt").exists() && !dst.join("gone.txt").exists());
        // restore never overwrites a newer file when asked not to
        fs::remove_file(src.join("sub/b.txt")).unwrap();
        let s = copy_dir(&dst, &src, true, false, &c, &mut errs);
        assert_eq!(s.copied, 1);
        assert!(src.join("sub/b.txt").exists());
        assert!(errs.is_empty(), "{:?}", errs);
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 1: a copy that fails must leave the kit with the whole old version, and nothing in "versions".
    #[test]
    fn failed_copy_keeps_the_old_version() {
        use std::os::windows::fs::OpenOptionsExt;
        let b = base("fail");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("big.bin"), "version one");
        let c = ctl(1);
        let mut errs = vec![];
        sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
        // the file changes, and a program holds it exclusively: copying it fails
        std::thread::sleep(std::time::Duration::from_millis(50));
        put(&src.join("big.bin"), "version two, longer");
        {
            let _hold = fs::OpenOptions::new().read(true).share_mode(0).open(src.join("big.bin")).unwrap();
            let s = sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
            assert_eq!((s.copied, s.versioned, s.errors), (0, 0, 1), "{:?}", errs);
        }
        assert_eq!(fs::read_to_string(dst.join("big.bin")).unwrap(), "version one");
        assert!(!ver.join("big.bin").exists());
        assert!(!dst.join("big.bin.rk-part").exists());
        // the next run goes through, and only now the old version steps aside
        let s = sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        assert_eq!((s.copied, s.versioned, s.errors), (1, 1, 0));
        assert_eq!(fs::read_to_string(dst.join("big.bin")).unwrap(), "version two, longer");
        assert_eq!(fs::read_to_string(ver.join("big.bin")).unwrap(), "version one");
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 1 (stop): a big copy that is cancelled halfway leaves the old version and no leftovers.
    // A browser keeps its cookies open; a program deletes its temporary files while they are copied.
    #[test]
    fn busy_and_vanished_files_are_not_errors() {
        use std::os::windows::fs::OpenOptionsExt;
        let b = base("busy");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("Network/Cookies"), "old");
        sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut vec![]);
        std::thread::sleep(std::time::Duration::from_millis(50));
        put(&src.join("Network/Cookies"), "fresh");
        put(&src.join("tmp/gone.pma"), "x");
        let mut errs = vec![];
        let mut plan = plan_sync(&src, &dst, &ver, None, &[], &[], 2, &mut errs);
        assert_eq!(plan.tasks.len(), 2);
        // after the plan: one file is deleted, the other is held open by its program
        fs::remove_dir_all(src.join("tmp")).unwrap();
        let lock = fs::OpenOptions::new().read(true).share_mode(0).open(src.join("Network/Cookies")).unwrap();

        // where the plan does not allow busy files (not a browser) it stays an error; a vanished file never is
        let st = execute(&plan, false, &ctl(2), &mut errs);
        assert_eq!((st.copied, st.errors, st.busy), (0, 1, 0), "{:?}", errs);
        assert!(errs.iter().all(|e| !e.contains("gone.pma")), "{:?}", errs);
        assert!(!dst.join("tmp").exists(), "no empty folder for a file that is gone");

        // a browser's profile: the busy file is counted apart, the kit keeps its earlier copy
        errs.clear();
        plan.busy_ok = true;
        let st = execute(&plan, false, &ctl(2), &mut errs);
        assert_eq!((st.copied, st.errors, st.busy, st.stopped), (0, 0, 1, false), "{:?}", errs);
        assert_eq!(fs::read_to_string(dst.join("Network/Cookies")).unwrap(), "old");
        assert!(!dst.join("Network/Cookies.rk-part").exists());

        // once the browser is closed the fresh copy goes in, the old one to versions
        drop(lock);
        let st = sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut errs);
        assert_eq!((st.copied, st.versioned, st.errors), (1, 1, 0), "{:?}", errs);
        assert_eq!(fs::read_to_string(dst.join("Network/Cookies")).unwrap(), "fresh");
    }

    #[test]
    fn stopped_big_copy_keeps_the_old_version() {
        let b = base("stop");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("big.bin"), "old");
        let mut c = ctl(1);
        c.big_from = 1; // everything counts as big: copied with CopyFile2
        sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(src.join("big.bin"), vec![7u8; 6 << 20]).unwrap();
        let mut errs = vec![];
        let plan = plan_sync(&src, &dst, &ver, None, &[], &[], 1, &mut errs);
        assert_eq!(plan.tasks.len(), 1);
        c.request_stop(); // the window's Stop button, pressed while the file is being copied
        let o = process(&plan.tasks[0], plan.versions.as_deref(), &c, false);
        assert!(matches!(o, Outcome::Stopped));
        assert_eq!(fs::read_to_string(dst.join("big.bin")).unwrap(), "old");
        assert!(!dst.join("big.bin.rk-part").exists());
        assert!(!ver.join("big.bin").exists());
        // execute() with a stop requested does nothing and says it was stopped
        let st = execute(&plan, false, &c, &mut errs);
        assert!(st.stopped && st.copied == 0 && st.errors == 0);
        // after a stop the next run finishes the job
        let c2 = ctl(1);
        let st = sync(&src, &dst, &ver, &[], &[], false, &c2, &mut errs);
        assert_eq!((st.copied, st.versioned), (1, 1));
        assert_eq!(fs::metadata(dst.join("big.bin")).unwrap().len(), 6 << 20);
        let _ = fs::remove_dir_all(&b);
    }

    // CopyFile2 for big files: same bytes, same time (so the next run copies nothing), progress reaches the total.
    #[test]
    fn big_copy_reports_progress_and_keeps_time() {
        let b = base("big");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        fs::create_dir_all(&src).unwrap();
        let data: Vec<u8> = (0..(5u32 << 20)).map(|i| (i % 251) as u8).collect();
        fs::write(src.join("big.bin"), &data).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut c = Ctl::new(Some(Out::new(tx, None)), 2);
        c.big_from = 1 << 20;
        let s = sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        assert_eq!((s.copied, s.errors), (1, 0));
        assert_eq!(fs::read(dst.join("big.bin")).unwrap(), data);
        assert_eq!((c.done(), c.total()), (data.len() as u64, data.len() as u64));
        c.report(true);
        let last = rx.try_iter().filter_map(|m| if let crate::out::Msg::Bytes(d, t) = m { Some((d, t)) } else { None }).last();
        assert_eq!(last, Some((data.len() as u64, data.len() as u64)));
        let s = sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut vec![]);
        assert_eq!(s.copied, 0, "the copy must keep the modification time");
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 2: leftovers of an interrupted copy are removed from the kit, never copied back, and found by find_parts.
    #[test]
    fn leftover_parts_are_cleaned_and_never_restored() {
        let b = base("parts");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("a.txt"), "a");
        put(&dst.join("a.txt.rk-part"), "half");
        put(&dst.join("sub/old.bin.rk-part"), "half");
        assert_eq!(find_parts(&dst).len(), 2);
        let c = ctl(1);
        let s = sync(&src, &dst, &ver, &[], &[], true, &c, &mut vec![]);
        assert_eq!(s.cleaned, 0); // a dry run removes nothing
        assert!(dst.join("a.txt.rk-part").exists());
        let s = sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        assert_eq!((s.cleaned, s.errors), (2, 0));
        assert!(find_parts(&dst).is_empty());
        assert!(!ver.exists() || tree(&ver).is_empty(), "leftovers are not 'old versions'");
        // restore: a half-copied file in the kit is not a file of the user
        put(&dst.join("z.rk-part"), "half");
        let target = b.join("user");
        let mut errs = vec![];
        let plan = plan_restore(&dst, &target, true, 1, &mut errs);
        assert_eq!(plan.tasks.len(), 1);
        let st = execute(&plan, false, &c, &mut errs);
        assert_eq!(st.copied, 1);
        assert!(target.join("a.txt").exists() && !target.join("z.rk-part").exists());
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 4: the destination may never be the kit itself, the folder of versions, or lie inside the source.
    #[test]
    fn refuses_a_destination_that_would_wreck_the_kit() {
        let b = base("refuse");
        let (src, kit) = (b.join("src"), b.join("kit"));
        put(&src.join("a.txt"), "a");
        put(&kit.join("_kit/ReinstallKit.exe"), "exe");
        put(&kit.join(".reinstallkit-disk"), "marker");
        let ver = kit.join("_versions/2026-01-01");
        let c = ctl(1);
        let mut errs = vec![];
        let plan = plan_sync(&src, &kit, &ver, Some(&kit), &[], &[], 1, &mut errs);
        assert!(plan.refused && errs.len() == 1);
        let st = execute(&plan, false, &c, &mut errs);
        assert_eq!(st.copied + st.versioned, 0);
        assert!(kit.join(".reinstallkit-disk").exists() && kit.join("_kit/ReinstallKit.exe").exists());
        // a folder that contains the versions
        let mut errs = vec![];
        assert!(plan_sync(&src, &kit.join("files"), &kit.join("files/x"), Some(&kit), &[], &[], 1, &mut errs).refused);
        // the destination inside the source, and the other way round
        let mut errs = vec![];
        assert!(plan_sync(&src, &src.join("copy"), &b.join("v"), None, &[], &[], 1, &mut errs).refused);
        assert!(plan_sync(&src.join("deep"), &src, &b.join("v"), None, &[], &[], 1, &mut errs).refused);
        // a sound destination is fine, and paths compare without regard to case or a trailing slash
        let mut errs = vec![];
        assert!(!plan_sync(&src, &kit.join("files").join("x"), &kit.join("_versions").join("d").join("x"), Some(&kit), &[], &[], 1, &mut errs).refused);
        let upper = PathBuf::from(kit.to_string_lossy().to_uppercase() + "\\");
        assert!(refusal(&src, &upper, None, Some(&kit)).is_some());
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 5: "exclude" applies to a list of files too.
    #[test]
    fn exclude_applies_to_a_list_of_files() {
        let b = base("only");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("secret.txt"), "s");
        put(&src.join("plain.txt"), "p");
        put(&src.join("sub/also.txt"), "a");
        let only = vec!["secret.txt".to_string(), "plain.txt".to_string(), "sub\\also.txt".to_string()];
        let ex = vec!["secret.txt".to_string()];
        let s = sync(&src, &dst, &ver, &ex, &only, false, &ctl(1), &mut vec![]);
        assert_eq!(s.copied, 2);
        assert!(!dst.join("secret.txt").exists() && dst.join("plain.txt").exists());
        // Finding 11 (backslashes in "files"): the file is not copied and sent to versions in turn on every run
        let s = sync(&src, &dst, &ver, &ex, &only, false, &ctl(1), &mut vec![]);
        assert_eq!((s.copied, s.versioned), (0, 0));
        assert!(dst.join("sub/also.txt").exists());
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 5: secrets on an unencrypted disk are removed from the kit and from the old versions - only those.
    #[test]
    fn purge_removes_only_the_secret_paths() {
        let b = base("purge");
        put(&b.join("kit/secrets/ssh/id"), "k");
        put(&b.join("kit/secrets/ssh/sub/id2"), "k");
        put(&b.join("kit/files/app/token.json"), "t");
        put(&b.join("kit/files/app/config/token2.json"), "t");
        put(&b.join("kit/files/app/settings.json"), "ok");
        assert_eq!(purge_dir(&b.join("kit/secrets/ssh")).unwrap(), 2);
        assert!(!b.join("kit/secrets/ssh").exists());
        assert_eq!(purge_dir(&b.join("kit/secrets/never-there")).unwrap(), 0);
        let (n, errs) = purge_matching(&b.join("kit/files/app"), &["token*.json".to_string()]);
        assert_eq!((n, errs.len()), (2, 0));
        assert!(b.join("kit/files/app/settings.json").exists());
        assert!(!b.join("kit/files/app/config").exists(), "the emptied folder goes too");
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 9: a file whose state cannot be read is not "deleted": its old copy stays where it is.
    #[test]
    fn unreadable_source_entry_makes_the_list_incomplete() {
        let b = base("incomplete");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("a.txt"), "a");
        put(&dst.join("a.txt"), "a");
        put(&dst.join("elsewhere.txt"), "x"); // not on the list below: would be taken for deleted
        // "*" is not a valid file name: asking about it is an error, not "no such file"
        let only = vec!["a.txt".to_string(), "bad*name.txt".to_string()];
        let mut errs = vec![];
        let s = sync_dir(&src, &dst, &ver, None, &[], &only, false, &ctl(1), &mut errs);
        assert_eq!(errs.len(), 1, "{:?}", errs);
        assert_eq!(s.errors, 1);
        assert!(dst.join("elsewhere.txt").exists(), "nothing is versioned while the list is incomplete");
        assert!(!ver.exists() || tree(&ver).is_empty());
        // a file that is simply absent is not an error, and its old copy does go to versions
        let mut errs = vec![];
        let s = sync_dir(&src, &dst, &ver, None, &[], &["a.txt".to_string(), "missing.txt".to_string()], false, &ctl(1), &mut errs);
        assert!(errs.is_empty());
        assert_eq!(s.versioned, 1);
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 10: several changes in one day keep every earlier version.
    #[test]
    fn same_day_versions_are_all_kept() {
        let b = base("days");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        let c = ctl(1);
        for text in ["v1", "v22", "v333", "v4444"] {
            put(&src.join("one.txt"), text);
            sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        }
        assert_eq!(fs::read_to_string(dst.join("one.txt")).unwrap(), "v4444");
        let mut seen: Vec<String> = tree(&ver).into_iter().map(|(n, d)| format!("{}={}", n, String::from_utf8(d).unwrap())).collect();
        seen.sort();
        assert_eq!(seen, ["one (2).txt=v22", "one (3).txt=v333", "one.txt=v1"]);
        let _ = fs::remove_dir_all(&b);
    }

    // Finding 14: the read-only attribute goes into the kit and comes back; a changed read-only file can be replaced.
    #[test]
    fn read_only_attribute_survives_the_round_trip() {
        let b = base("ro");
        let (src, dst, ver, user) = (b.join("src"), b.join("dst"), b.join("ver"), b.join("user"));
        put(&src.join("ro.txt"), "one");
        let mut perm = fs::metadata(src.join("ro.txt")).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(src.join("ro.txt"), perm).unwrap();
        let c = ctl(1);
        sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        assert!(fs::metadata(dst.join("ro.txt")).unwrap().permissions().readonly());
        // restore brings the attribute back
        let mut errs = vec![];
        let plan = plan_restore(&dst, &user, false, 1, &mut errs);
        assert_eq!(execute(&plan, false, &c, &mut errs).copied, 1);
        assert!(fs::metadata(user.join("ro.txt")).unwrap().permissions().readonly());
        // it changes (read-only is lifted for a moment), and the kit replaces its read-only copy
        std::thread::sleep(std::time::Duration::from_millis(30));
        for p in [src.join("ro.txt")] {
            let mut perm = fs::metadata(&p).unwrap().permissions();
            perm.set_readonly(false);
            fs::set_permissions(&p, perm).unwrap();
        }
        fs::write(src.join("ro.txt"), "two!").unwrap();
        let s = sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
        assert_eq!((s.copied, s.versioned, s.errors), (1, 1, 0), "{:?}", errs);
        assert_eq!(fs::read_to_string(dst.join("ro.txt")).unwrap(), "two!");
        // restore: a read-only file on the computer is replaced by the kit's newer version, and the new file is not read-only
        let plan = plan_restore(&dst, &user, false, 1, &mut errs);
        let st = execute(&plan, false, &c, &mut errs);
        assert_eq!((st.copied, st.errors), (1, 0), "{:?}", errs);
        assert_eq!(fs::read_to_string(user.join("ro.txt")).unwrap(), "two!");
        let _ = fs::remove_dir_all(&b);
    }

    // Speed: the pool of threads gives exactly what one thread gives.
    #[test]
    fn parallel_copy_equals_sequential() {
        let b = base("par");
        let src = b.join("src");
        for i in 0..400 {
            put(&src.join(format!("d{}/e{}/f{}.txt", i % 7, i % 3, i)), &format!("content {} {}", i, "x".repeat(i % 50)));
        }
        fs::write(src.join("mid.bin"), vec![1u8; 3 << 20]).unwrap();
        fs::write(src.join("empty.txt"), b"").unwrap();
        let (d1, d2) = (b.join("d1"), b.join("d2"));
        let s1 = sync(&src, &d1, &b.join("v1"), &[], &[], false, &ctl(1), &mut vec![]);
        let mut c8 = ctl(8);
        c8.big_from = 1 << 20; // the 3 MB file goes the CopyFile2 way here
        let mut errs = vec![];
        let s2 = sync(&src, &d2, &b.join("v2"), &[], &[], false, &c8, &mut errs);
        assert!(errs.is_empty(), "{:?}", errs);
        assert_eq!((s1.copied, s1.bytes, s1.errors), (s2.copied, s2.bytes, s2.errors));
        assert_eq!(s2.copied, 402);
        assert_eq!(tree(&d1), tree(&d2));
        assert_eq!(tree(&d2), tree(&src));
        // change a third of the files, delete some: both give the same result again
        for i in (0..400).step_by(3) {
            put(&src.join(format!("d{}/e{}/f{}.txt", i % 7, i % 3, i)), &format!("changed {}", i));
        }
        fs::remove_dir_all(src.join("d2")).unwrap();
        let s1 = sync(&src, &d1, &b.join("v1"), &[], &[], false, &ctl(1), &mut vec![]);
        let s2 = sync(&src, &d2, &b.join("v2"), &[], &[], false, &ctl(8), &mut vec![]);
        assert_eq!((s1.copied, s1.versioned), (s2.copied, s2.versioned));
        assert_eq!(tree(&d1), tree(&d2));
        assert_eq!(tree(&d2), tree(&src));
        assert_eq!(tree(&b.join("v1")), tree(&b.join("v2")));
        // nothing changed: nothing to do, in either mode
        assert_eq!(sync(&src, &d2, &b.join("v2"), &[], &[], false, &ctl(8), &mut vec![]).copied, 0);
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn dry_run_counts_like_the_real_run() {
        let b = base("dry");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("a.txt"), "a");
        put(&dst.join("old.txt"), "o");
        put(&dst.join("a.txt"), "different");
        let dry = sync(&src, &dst, &ver, &[], &[], true, &ctl(4), &mut vec![]);
        assert!(!ver.exists());
        let real = sync(&src, &dst, &ver, &[], &[], false, &ctl(4), &mut vec![]);
        assert_eq!((dry.copied, dry.bytes, dry.versioned), (real.copied, real.bytes, real.versioned));
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn parallel_listing_equals_sequential() {
        let b = base("listpar");
        for i in 0..300 {
            put(&b.join(format!("a{}/b{}/c{}/f{}.txt", i % 4, i % 5, i % 6, i)), "x");
        }
        put(&b.join("node_modules/x/y.js"), "x");
        let f = Filter::new(&["node_modules/**".to_string(), "*.tmp".to_string()]);
        let (mut e1, mut e2) = (vec![], vec![]);
        let mut seq: Vec<String> = list(&long(&b), &f, &mut e1).into_iter().map(|e| e.rel).collect();
        let mut par: Vec<String> = list_par(&long(&b), &f, 6, &mut e2).into_iter().map(|e| e.rel).collect();
        seq.sort();
        par.sort();
        assert_eq!(seq.len(), 300);
        assert_eq!(seq, par);
        assert!(e1.is_empty() && e2.is_empty());
        // a folder that is not there is an error in both, not a hang
        let (mut e3, mut e4) = (vec![], vec![]);
        assert!(list_par(&long(&b.join("nope")), &f, 6, &mut e3).is_empty() && list(&long(&b.join("nope")), &f, &mut e4).is_empty());
        assert_eq!((e3.len(), e4.len()), (1, 1));
        let _ = fs::remove_dir_all(&b);
    }

    // ---- more of the core: long paths, sizes, progress, links, stop, every thread count ----
    #[test]
    fn paths_longer_than_260_characters_are_copied() {
        let b = base("longpath");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        let mut deep = src.clone();
        while deep.to_string_lossy().len() < 330 {
            deep = deep.join("a-rather-long-folder-name");
        }
        fs::create_dir_all(long(&deep)).unwrap();
        fs::write(long(&deep).join("leaf.txt"), "deep").unwrap();
        fs::write(long(&deep).join("лист с пробелами.txt"), "глубоко").unwrap();
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut errs);
        assert_eq!((st.copied, st.errors), (2, 0), "{:?}", errs);
        assert_eq!(tree(&src), tree(&dst));
        // a second run changes nothing
        assert_eq!(sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut errs).copied, 0);
        // and a deleted file leaves through the old versions, also at this depth
        fs::remove_file(long(&deep).join("leaf.txt")).unwrap();
        let st = sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut errs);
        assert_eq!((st.versioned, st.errors), (1, 0), "{:?}", errs);
        assert_eq!(tree(&ver).len(), 1);
    }

    #[test]
    fn filtered_size_and_unicode_globs() {
        let sb = crate::testkit::Sandbox::new("filtered");
        let root = sb.src.join("data");
        for file in ["src/ok", "src/Node_Modules/file", "a/Я.tmp", "a/ab.tmp"] {
            crate::testkit::put(&root.join(file), "xx");
        }
        let filter = f(&["NODE_MODULES/**", "?.TMP", "К?Ш/**"]);
        assert!(filter.excluded("sub/кэш/data"));
        assert!(!filter.excluded("sub/кааш/data"));
        assert_eq!(measure_filtered(&root, Some(&filter), Duration::from_secs(5)), (4, false));
    }

    #[test]
    fn folder_size_is_measured_with_a_limit() {
        let b = base("measure");
        put(&b.join("a/one"), "12345");
        put(&b.join("a/b/two"), "123");
        put(&b.join("three"), "");
        assert_eq!(measure(&b, 10_000), (8, false));
        assert_eq!(measure(&b.join("no-such-folder"), 10_000), (0, false));
        // a limit of 0 ms cuts the walk short instead of stalling
        let (_, cut) = measure(&b, 0);
        let _ = cut; // timing dependent: only that it returns
    }

    #[test]
    fn progress_counts_and_reports_at_most_a_few_times_a_second() {
        let (tx, rx) = std::sync::mpsc::channel();
        let c = Ctl::new(Some(Out::new(tx, None)), 3);
        assert_eq!(c.threads(), 3);
        c.set_threads(0);
        assert_eq!(c.threads(), 1, "never fewer than one thread");
        c.set_threads(1000);
        assert_eq!(c.threads(), 16, "never an absurd number");
        c.plan(1000);
        c.plan(500);
        assert_eq!(c.total(), 1500);
        for _ in 0..1000 {
            c.add(1);
        }
        let n = rx.try_iter().count();
        assert!(n <= 3, "a burst of 1000 steps is reported {} times", n); // about ten a second at most
        c.report(true);
        match rx.try_iter().last() {
            Some(crate::out::Msg::Bytes(d, t)) => assert_eq!((d, t), (1000, 1500)),
            _ => panic!("a forced report is sent"),
        }
        assert_eq!(c.done(), 1000);
        // without a listener nothing happens
        let quiet = Ctl::new(None, 1);
        quiet.add(5);
        quiet.report(true);
        assert!(!quiet.stopped());
    }

    #[test]
    fn the_stop_flag_of_the_out_reaches_the_job() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let out = Out::new(tx, None);
        let c = Ctl::new(Some(out.clone()), 1);
        assert!(!c.stopped());
        out.stop_flag().store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(c.stopped() && out.stopped());
    }

    #[test]
    fn a_stop_request_ends_the_pool_with_whole_files_only() {
        let b = base("stoppool");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        for i in 0..200 {
            put(&src.join(format!("d{}/f{}.txt", i % 10, i)), &format!("content {}", i));
        }
        let c = ctl(4);
        c.request_stop();
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
        assert!(st.stopped);
        assert!(find_parts(&dst).is_empty());
        for (rel, bytes) in tree(&dst) {
            assert_eq!(fs::read(src.join(&rel)).unwrap(), bytes, "{} is whole", rel);
        }
        // the next run completes the set
        let st = sync(&src, &dst, &ver, &[], &[], false, &ctl(4), &mut errs);
        assert!(!st.stopped);
        assert_eq!(tree(&src), tree(&dst));
    }

    // Speed №3: whatever the number of threads, the result is the same.
    #[test]
    fn every_thread_count_gives_the_same_result() {
        let b = base("threads");
        let src = b.join("src");
        for i in 0..120u64 {
            put(&src.join(format!("d{}/f{}.bin", i % 7, i)), &"x".repeat((i * 37 % 500) as usize + 1));
        }
        put(&src.join("big/big.bin"), &"y".repeat(100));
        let want = tree(&src);
        for n in [1usize, 2, 3, 8, 16] {
            let dst = b.join(format!("dst{}", n));
            let mut errs = vec![];
            let st = sync(&src, &dst, &b.join(format!("ver{}", n)), &[], &[], false, &ctl(n), &mut errs);
            assert_eq!((st.copied, st.errors), (121, 0), "{} threads: {:?}", n, errs);
            assert_eq!(tree(&dst), want, "{} threads", n);
        }
    }

    // Speed №2: the kit side is read as one listing and compared by name without regard to case.
    #[test]
    fn comparison_uses_the_listing_and_ignores_case_of_names() {
        let b = base("casemap");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("Report.TXT"), "same");
        put(&src.join("Sub/New.txt"), "new");
        let mut errs = vec![];
        assert_eq!(sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut errs).copied, 2);
        // the kit's copy got renamed in case by something else: still the same file, nothing is copied or moved
        fs::rename(dst.join("Report.TXT"), dst.join("report.txt")).unwrap();
        let plan = plan_sync(&src, &dst, &ver, None, &[], &[], 2, &mut errs);
        assert!(plan.tasks.is_empty() && plan.extras.is_empty(), "{} tasks, {} extras", plan.tasks.len(), plan.extras.len());
        // an extra file in the kit is found as an extra (goes to the old versions), a missing one as a task
        put(&dst.join("only-in-kit.txt"), "x");
        fs::remove_file(src.join("Sub/New.txt")).unwrap();
        put(&src.join("Sub/Other.txt"), "other");
        let plan = plan_sync(&src, &dst, &ver, None, &[], &[], 2, &mut errs);
        assert_eq!(plan.tasks.len(), 1);
        assert_eq!(plan.extras.len(), 2);
    }

    // Finding 15 (kept as it is): links and junctions are not followed, so a loop cannot happen and nothing is copied twice.
    #[test]
    fn junctions_are_skipped_not_followed() {
        let b = base("junction");
        let (src, dst, ver, elsewhere) = (b.join("src"), b.join("dst"), b.join("ver"), b.join("elsewhere"));
        put(&src.join("real.txt"), "real");
        put(&elsewhere.join("secret.txt"), "not part of the set");
        let ok = crate::testkit::cmd("cmd").args(["/c", "mklink", "/J"]).arg(src.join("link")).arg(&elsewhere).output().map(|o| o.status.success()).unwrap_or(false);
        if !ok {
            return; // cannot make a junction here: nothing to test
        }
        // and a loop: a junction back to the parent
        let _ = crate::testkit::cmd("cmd").args(["/c", "mklink", "/J"]).arg(elsewhere.join("loop")).arg(&src).output();
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &ctl(2), &mut errs);
        assert_eq!((st.copied, st.errors, st.links), (1, 0, 1), "{:?}", errs);
        assert_eq!(tree(&dst), vec![("real.txt".to_string(), b"real".to_vec())]);
        // removing the junction does not delete what it pointed to
        let _ = crate::testkit::cmd("cmd").args(["/c", "rmdir"]).arg(src.join("link")).output();
        let _ = crate::testkit::cmd("cmd").args(["/c", "rmdir"]).arg(elsewhere.join("loop")).output();
        assert!(elsewhere.join("secret.txt").is_file());
    }

    // Speed №4: a leftover temp file from a crashed run is simply overwritten.
    #[test]
    fn a_crashed_runs_leftover_is_overwritten_even_when_read_only() {
        let b = base("leftover");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("x.txt"), "fresh");
        put(&dst.join("x.txt.rk-part"), "half of an old copy");
        let mut perm = fs::metadata(dst.join("x.txt.rk-part")).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(dst.join("x.txt.rk-part"), perm).unwrap();
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &ctl(1), &mut errs);
        assert_eq!((st.copied, st.errors), (1, 0), "{:?}", errs);
        assert_eq!(fs::read_to_string(dst.join("x.txt")).unwrap(), "fresh");
        assert!(find_parts(&dst).is_empty());
    }

    #[test]
    fn copy_dir_keeps_newer_files_and_never_deletes() {
        let b = base("copydir");
        let (src, dst) = (b.join("kit"), b.join("pc"));
        put(&src.join("a.txt"), "from the kit");
        put(&src.join("b.txt"), "from the kit");
        put(&src.join("c.txt"), "from the kit");
        put(&dst.join("b.txt"), "newer on the computer, longer");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        fs::OpenOptions::new().write(true).open(dst.join("b.txt")).unwrap().set_modified(later).unwrap();
        put(&dst.join("mine.txt"), "only here");
        let mut errs = vec![];
        let dry = copy_dir(&src, &dst, true, true, &ctl(2), &mut errs);
        assert_eq!(dry.copied, 2);
        assert!(!dst.join("a.txt").exists(), "a dry run writes nothing");
        let st = copy_dir(&src, &dst, true, false, &ctl(2), &mut errs);
        assert_eq!((st.copied, st.errors), (2, 0), "{:?}", errs);
        assert_eq!(fs::read_to_string(dst.join("b.txt")).unwrap(), "newer on the computer, longer");
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "from the kit");
        assert!(dst.join("mine.txt").is_file());
        // without "keep newer" the kit wins
        let st = copy_dir(&src, &dst, false, false, &ctl(2), &mut errs);
        assert_eq!(st.copied, 1);
        assert_eq!(fs::read_to_string(dst.join("b.txt")).unwrap(), "from the kit");
    }

    #[test]
    fn parts_are_found_everywhere_except_in_the_old_versions() {
        let b = base("findparts");
        put(&b.join("files/a/x.txt.rk-part"), "1");
        put(&b.join("files/deep/er/y.rk-part"), "2");
        put(&b.join("_versions/2026-01-01/files/z.rk-part"), "3");
        put(&b.join("files/fine.txt"), "4");
        let mut found: Vec<String> = find_parts(&b).into_iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        found.sort();
        assert_eq!(found, vec!["x.txt.rk-part", "y.rk-part"]);
        assert!(find_parts(&b.join("nothing-here")).is_empty());
    }

    #[test]
    fn purging_what_is_not_there_is_not_an_error() {
        let b = base("purge0");
        assert_eq!(purge_dir(&b.join("missing")).unwrap(), 0);
        let (n, errs) = purge_matching(&b.join("missing"), &["*.pem".to_string()]);
        assert_eq!((n, errs.len()), (0, 0));
        put(&b.join("keys/a.pem"), "1");
        put(&b.join("keys/b.txt"), "2");
        put(&b.join("c.PEM"), "3");
        let (n, errs) = purge_matching(&b, &["*.pem".to_string()]);
        assert_eq!((n, errs.len()), (2, 0));
        assert!(b.join("keys/b.txt").is_file() && !b.join("c.PEM").exists());
    }

    #[test]
    fn patterns_more() {
        let x = f(&["*.TMP", "/Cache/**", "build/**", "a?c", "node_modules/**"]);
        assert!(x.excluded("deep/er/file.tmp"));
        assert!(x.excluded("cache/anything/at/all"));
        assert!(!x.excluded("sub/cache/file"), "a leading slash means the top of the folder");
        assert!(x.excluded("sub/build/out.o"));
        assert!(x.excluded("abc") && x.excluded("AXC") && !x.excluded("ac") && !x.excluded("abbc"));
        assert!(x.dir_excluded("a/node_modules") && !x.dir_excluded("a/src"));
        assert!(f(&[]).is_empty() && !x.is_empty());
        assert!(!f(&[]).excluded("anything"));
        // Cyrillic is compared without regard to case
        assert!(f(&["*.ТМП"]).excluded("файл.тмп"));
    }

    // Review finding: an emptied source folder (fresh Windows, unreachable folder) must not empty the kit.
    #[test]
    fn an_emptied_source_does_not_empty_the_kit() {
        let b = base("massgone");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        for i in 0..80 {
            put(&src.join(format!("f{}.txt", i)), "x");
        }
        let c = ctl(4);
        sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        // a few deleted files are ordinary deletions: they go to versions
        for i in 0..3 {
            fs::remove_file(src.join(format!("f{}.txt", i))).unwrap();
        }
        let st = sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        assert_eq!((st.versioned, st.held, st.errors), (3, 0, 0));
        // most of a large folder gone at once: kept, reported, counted as a problem
        for i in 3..63 {
            fs::remove_file(src.join(format!("f{}.txt", i))).unwrap();
        }
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
        assert_eq!((st.versioned, st.held), (0, 60));
        assert!(st.errors >= 1 && errs.iter().any(|e| e.contains("gone from the source")));
        assert!(dst.join("f10.txt").is_file());
        // an empty source keeps even a small kit folder
        let (s2, d2, v2) = (b.join("s2"), b.join("d2"), b.join("v2"));
        put(&s2.join("settings.json"), "{}");
        sync(&s2, &d2, &v2, &[], &[], false, &c, &mut vec![]);
        fs::remove_file(s2.join("settings.json")).unwrap();
        let st = sync(&s2, &d2, &v2, &[], &[], false, &c, &mut vec![]);
        assert_eq!((st.versioned, st.held), (0, 1));
        assert!(d2.join("settings.json").is_file());
    }

    // Review finding: a saved version is never replaced, even when the name is taken in between.
    #[test]
    fn versions_are_never_overwritten() {
        let b = base("noreplace");
        let ver = b.join("ver");
        put(&ver.join("a.txt"), "first");
        put(&ver.join("a (2).txt"), "second");
        let f = b.join("kit").join("a.txt");
        put(&f, "third");
        let went = move_to_versions(&long(&f), &long(&ver), "a.txt").unwrap();
        assert!(went.to_string_lossy().ends_with("a (3).txt"), "{}", went.display());
        assert_eq!(fs::read_to_string(ver.join("a.txt")).unwrap(), "first");
        assert_eq!(fs::read_to_string(ver.join("a (2).txt")).unwrap(), "second");
        assert_eq!(fs::read_to_string(ver.join("a (3).txt")).unwrap(), "third");
        // the plain rename never replaces
        put(&f, "fourth");
        assert!(move_no_replace(&long(&f), &long(&ver.join("a.txt"))).is_err());
        assert_eq!(fs::read_to_string(ver.join("a.txt")).unwrap(), "first");
        // a folder that does not exist yet is made
        let went = move_to_versions(&long(&f), &long(&ver), "deep/er/b.txt").unwrap();
        assert!(went.is_file());
    }

    // Review finding: when the marker disappears (the disk was unplugged and another took its letter) the job stops.
    #[test]
    fn a_job_stops_when_its_disk_goes_away() {
        let b = base("guard");
        let kit = b.join("place").join(crate::settings::KIT_FOLDER);
        put(&kit.join(crate::disk::MARKER), "");
        let c = ctl(2);
        c.watch_place(&kit);
        assert!(c.place_ok() && !c.place_lost() && !c.stopped());
        fs::remove_file(kit.join(crate::disk::MARKER)).unwrap();
        assert!(!c.place_ok());
        assert!(c.place_lost() && c.stopped());
        // the next place starts clean
        let kit2 = b.join("place2").join(crate::settings::KIT_FOLDER);
        put(&kit2.join(crate::disk::MARKER), "");
        c.watch_place(&kit2);
        assert!(c.place_ok() && !c.stopped());
    }

    // Review finding: one update of a kit at a time, whichever copy of the program runs it.
    #[test]
    fn a_kit_is_locked_while_it_is_updated() {
        let b = base("kitlock");
        let kit = b.join("kit");
        fs::create_dir_all(&kit).unwrap();
        let first = crate::sys::lock_kit(&kit).expect("free kit");
        assert!(first.is_some());
        assert!(crate::sys::lock_kit(&kit).is_none(), "a second run is refused");
        drop(first);
        assert!(!kit.join(".rk-lock").exists(), "the lock file goes away with the run");
        assert!(crate::sys::lock_kit(&kit).is_some());
    }

    fn attrib(args: &[&str], p: &Path) {
        let ok = crate::testkit::cmd("attrib").args(args).arg(p).output().map(|o| o.status.success()).unwrap_or(false);
        assert!(ok, "attrib {:?} {}", args, p.display());
    }

    // Finding 15: a cloud file that is not on this computer (OneDrive "Files On-Demand") is not downloaded,
    // and its copy in the kit is not taken for deleted.
    #[test]
    fn cloud_only_files_are_not_downloaded_and_their_copies_stay() {
        let b = base("cloud");
        let (src, dst, ver) = (b.join("src"), b.join("dst"), b.join("ver"));
        put(&src.join("here.txt"), "here");
        put(&src.join("was here.txt"), "copied while it was on the computer");
        let c = ctl(2);
        sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        // OneDrive freed the space: the file is only in the cloud now; a new one never was downloaded
        put(&src.join("new in cloud.txt"), "cloud");
        attrib(&["+O"], &src.join("was here.txt"));
        attrib(&["+O"], &src.join("new in cloud.txt"));
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
        attrib(&["-O"], &src.join("was here.txt"));
        attrib(&["-O"], &src.join("new in cloud.txt"));
        assert_eq!((st.copied, st.versioned, st.errors, st.cloud), (0, 0, 0, 2), "{:?}", errs);
        assert_eq!(fs::read_to_string(dst.join("was here.txt")).unwrap(), "copied while it was on the computer");
        assert!(!dst.join("new in cloud.txt").exists());
        assert!(!ver.exists(), "nothing went to versions");
    }

    // A folder that was copied before and is now a junction: its copy in the kit stays, the link is reported.
    #[test]
    fn a_folder_that_became_a_link_keeps_its_copy() {
        let b = base("becamelink");
        let (src, dst, ver, elsewhere) = (b.join("src"), b.join("dst"), b.join("ver"), b.join("elsewhere"));
        put(&src.join("docs").join("a.txt"), "a");
        put(&src.join("top.txt"), "top");
        let c = ctl(2);
        sync(&src, &dst, &ver, &[], &[], false, &c, &mut vec![]);
        fs::rename(src.join("docs"), &elsewhere).unwrap();
        let ok = crate::testkit::cmd("cmd").args(["/c", "mklink", "/J"]).arg(src.join("docs")).arg(&elsewhere).output().map(|o| o.status.success()).unwrap_or(false);
        if !ok {
            return;
        }
        let mut errs = vec![];
        let st = sync(&src, &dst, &ver, &[], &[], false, &c, &mut errs);
        let _ = crate::testkit::cmd("cmd").args(["/c", "rmdir"]).arg(src.join("docs")).output();
        assert_eq!((st.links, st.versioned, st.errors), (1, 0, 0), "{:?}", errs);
        assert!(dst.join("docs").join("a.txt").is_file());
        assert!(elsewhere.join("a.txt").is_file());
    }
}
