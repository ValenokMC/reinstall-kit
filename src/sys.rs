//! Everything that talks to Windows: folders, drives, BitLocker, Task Scheduler, notifications, other programs.
use crate::settings::Item;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::{w, BSTR, HSTRING, PCWSTR, VARIANT};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetUserDefaultLCID, GetUserDefaultUILanguage};
use windows::Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Shell::PropertiesSystem::{PSGetPropertyKeyFromName, PROPERTYKEY};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TASK_NAME: &str = "Reinstall Kit";
const NO_WINDOW: u32 = 0x0800_0000;

// ---- Language ------------------------------------------------------------------
pub fn system_is_russian() -> bool {
    unsafe { (GetUserDefaultUILanguage() & 0x3ff) == 0x19 || (GetUserDefaultLCID() & 0x3ff) == 0x19 }
}

// ---- Paths ---------------------------------------------------------------------
fn shell_folder(value: &str) -> Option<String> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        .ok()?;
    let v: String = key.get_value(value).ok()?;
    if v.is_empty() {
        None
    } else {
        Some(expand_env(&v))
    }
}

/// Real current location of a personal folder ("Desktop", "MyDocuments", "MyPictures", "MyVideos", "MyMusic", "Downloads").
pub fn known_folder(name: &str) -> Option<String> {
    let (value, fallback) = match name {
        "Desktop" => ("Desktop", "Desktop"),
        "MyDocuments" => ("Personal", "Documents"),
        "MyPictures" => ("My Pictures", "Pictures"),
        "MyVideos" => ("My Video", "Videos"),
        "MyMusic" => ("My Music", "Music"),
        "Downloads" => ("{374DE290-123F-4565-9164-39C4925E467B}", "Downloads"),
        "Startup" => ("Startup", r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup"),
        _ => return None,
    };
    shell_folder(value).or_else(|| std::env::var("USERPROFILE").ok().map(|u| format!(r"{}\{}", u, fallback)))
}

fn expand_env(p: &str) -> String {
    let mut out = String::new();
    let mut rest = p;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Expands %NAME% variables and the special %DOCUMENTS%.
pub fn expand(p: &str) -> String {
    let docs = known_folder("MyDocuments").unwrap_or_default();
    expand_env(&p.replace("%DOCUMENTS%", &docs))
}

/// Replaces the beginning of a path with %LOCALAPPDATA%, %APPDATA% or %USERPROFILE%, so the
/// settings still make sense on a new Windows with another user name.
pub fn tokenize(p: &str) -> String {
    for v in ["LOCALAPPDATA", "APPDATA", "USERPROFILE"] {
        if let Ok(base) = std::env::var(v) {
            if base.is_empty() {
                continue;
            }
            let (pl, bl) = (p.to_lowercase(), base.to_lowercase());
            if pl == bl {
                return format!("%{}%", v);
            }
            if pl.starts_with(&(bl + "\\")) {
                return format!("%{}%{}", v, &p[base.len()..]);
            }
        }
    }
    p.to_string()
}

/// Where an item lives on THIS computer.
#[cfg(test)]
static PROFILE_FOR_TESTS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Tests only: this folder is the user profile.
#[cfg(test)]
pub fn set_profile_for_tests(v: Option<String>) {
    *PROFILE_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()) = v;
}
/// The user profile folder.
pub fn user_profile() -> String {
    #[cfg(test)]
    if let Some(v) = PROFILE_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return v;
    }
    std::env::var("USERPROFILE").unwrap_or_default()
}

pub fn item_path(m: &Item) -> String {
    if !m.known.is_empty() {
        if let Some(k) = known_folder(&m.known) {
            return k;
        }
    }
    expand(&m.path)
}

pub fn root_of(path: &str) -> Option<String> {
    let b = path.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        Some(format!("{}:\\", (b[0] as char).to_ascii_uppercase()))
    } else if path.starts_with(r"\\") {
        let parts: Vec<&str> = path[2..].split('\\').collect();
        if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            Some(format!(r"\\{}\{}\", parts[0], parts[1]))
        } else {
            None
        }
    } else {
        None
    }
}
pub fn drive_there(path: &str) -> bool {
    root_of(path).map(|r| Path::new(&r).exists()).unwrap_or(false)
}

// ---- Kind of disk ----
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Media {
    /// A network share.
    Network,
    /// A USB stick, a card, a drive Windows calls removable.
    Removable,
    /// Fixed disk without a seek penalty (an SSD).
    Ssd,
    /// Fixed disk that moves heads (an HDD, also most external USB hard disks).
    Hdd,
    /// Fixed disk that did not say.
    Unknown,
}

/// How many files may be copied side by side onto this kind of disk, when the settings allow `wanted`.
/// An SSD takes what the settings say; anything that is slow to seek, or unknown, gets at most 2; a network share 1.
/// In the scheduled run the load is lower still.
pub fn threads_for(media: Media, wanted: usize, auto: bool) -> usize {
    let n = match media {
        Media::Ssd => wanted,
        Media::Network => 1,
        Media::Removable | Media::Hdd | Media::Unknown => wanted.min(2),
    };
    let n = n.max(1);
    if auto {
        n.min(2)
    } else {
        n
    }
}

/// Does the disk with this drive letter move heads when it seeks? None when Windows does not say.
fn seek_penalty(letter: char) -> Option<bool> {
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows::Win32::System::Ioctl::{PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY};
    use windows::Win32::System::IO::DeviceIoControl;
    unsafe {
        let h = CreateFileW(&HSTRING::from(format!(r"\\.\{}:", letter)), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let mut d = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
        let mut got = 0u32;
        let r = DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(&q as *const _ as *const c_void),
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(&mut d as *mut _ as *mut c_void),
            std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            Some(&mut got),
            None,
        );
        let _ = CloseHandle(h);
        if r.is_ok() && got as usize >= std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() {
            Some(d.IncursSeekPenalty.as_bool())
        } else {
            None
        }
    }
}

/// The kind of disk the path is on (asked without administrator rights and without touching the disk's data).
pub fn media_of(path: &str) -> Media {
    let Some(root) = root_of(path) else { return Media::Unknown };
    if root.starts_with(r"\\") {
        return Media::Network;
    }
    match unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } {
        4 => Media::Network,
        2 => Media::Removable,
        3 => match seek_penalty(root.chars().next().unwrap_or('C')) {
            Some(false) => Media::Ssd,
            Some(true) => Media::Hdd,
            None => Media::Unknown,
        },
        _ => Media::Unknown,
    }
}

// ---- Drives --------------------------------------------------------------------
#[derive(Clone, Debug, serde::Serialize)]
pub struct Drive {
    pub root: String,
    pub label: String,
    pub free: u64,
    pub total: u64,
    pub removable: bool,
    pub enc: bool,
    pub system: bool,
}

pub fn free_space(root: &str) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(root), Some(&mut free), Some(&mut total), None).ok()? };
    Some((free, total))
}

pub fn drives() -> Vec<Drive> {
    let sys = std::env::var("SystemRoot").ok().and_then(|s| root_of(&s)).unwrap_or_else(|| "C:\\".into());
    let mut v = vec![];
    for c in b'A'..=b'Z' {
        let root = format!("{}:\\", c as char);
        let kind = unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) };
        if kind != 2 && kind != 3 {
            continue; // only removable and fixed drives
        }
        let Some((free, total)) = free_space(&root) else { continue };
        let mut name = [0u16; 261];
        let label = unsafe {
            if GetVolumeInformationW(&HSTRING::from(root.as_str()), Some(&mut name), None, None, None, None).is_ok() {
                String::from_utf16_lossy(&name[..name.iter().position(|&x| x == 0).unwrap_or(0)])
            } else {
                String::new()
            }
        };
        v.push(Drive { enc: bitlocker_on(&root), system: root.eq_ignore_ascii_case(&sys), root, label, free, total, removable: kind == 2 });
    }
    v
}

pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

/// BitLocker state of a volume without administrator rights - the same value Explorer shows:
/// 1 protection on, 2 off (a plain disk), other values (suspended, encrypting, decrypting, locked) or None
/// when Windows does not say.
fn bitlocker_value(root: &str) -> Option<i32> {
    com_init();
    unsafe {
        let mut key = PROPERTYKEY::default();
        if PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut key).is_err() {
            return None;
        }
        let item: windows::core::Result<IShellItem2> = SHCreateItemFromParsingName(&HSTRING::from(root), None);
        item.ok()?.GetInt32(&key).ok()
    }
}
/// Only "protection on" (1) counts; off, suspended, still encrypting or unknown are NOT encrypted.
pub fn bitlocker_on(root: &str) -> bool {
    bitlocker_value(root) == Some(1)
}
/// Secrets are deleted from a kit only when Windows says plainly that its disk has no BitLocker at all:
/// suspended (for example by Windows Update until the next restart), still encrypting, a network
/// share or "cannot tell" are never a reason to delete anything.
pub fn surely_not_encrypted(path: &str) -> bool {
    #[cfg(test)]
    if let Some(v) = *ENCRYPTED_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()) {
        return !v;
    }
    match root_of(path) {
        Some(r) if !r.starts_with(r"\\") => bitlocker_value(&r) == Some(2),
        _ => false,
    }
}

/// Serial number of the volume that holds `path` (it changes when another disk takes the same letter).
pub fn volume_serial(path: &str) -> Option<u32> {
    let root = root_of(path)?;
    let mut serial = 0u32;
    unsafe { windows::Win32::Storage::FileSystem::GetVolumeInformationW(&HSTRING::from(root.as_str()), None, Some(&mut serial), None, None, None).ok()? };
    Some(serial)
}

/// One update of a kit at a time, whichever copy of the program runs it (the installed one, the copy in the
/// kit, an old version elsewhere): an exclusive, self-deleting lock file inside the kit folder. None when
/// another run holds it; a kit where the file cannot be made at all is not refused here (its copies would
/// fail with their own errors).
pub fn lock_kit(kit: &std::path::Path) -> Option<Option<std::fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const ERROR_SHARING_VIOLATION: i32 = 32;
    match std::fs::OpenOptions::new().write(true).create(true).share_mode(0).attributes(FILE_ATTRIBUTE_HIDDEN).custom_flags(FILE_FLAG_DELETE_ON_CLOSE).open(kit.join(".rk-lock")) {
        Ok(f) => Some(Some(f)),
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => None,
        Err(_) => Some(None),
    }
}
#[cfg(test)]
static ENCRYPTED_FOR_TESTS: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);
/// Tests only: every disk is (or is not) encrypted, whatever it really is.
#[cfg(test)]
pub fn set_encrypted_for_tests(v: Option<bool>) {
    *ENCRYPTED_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()) = v;
}
pub fn is_encrypted(path: &str) -> bool {
    #[cfg(test)]
    if let Some(v) = *ENCRYPTED_FOR_TESTS.lock().unwrap_or_else(|e| e.into_inner()) {
        return v;
    }
    match root_of(path) {
        Some(r) if !r.starts_with(r"\\") => bitlocker_on(&r),
        _ => false,
    }
}

pub fn is_elevated() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

// ---- Being gentle with the computer ---------------------------------------------
/// The whole process (all its threads, present and future) goes to the background: low CPU, disk and memory priority.
/// Used by the scheduled run, which must never get in the way of the user's work.
pub fn low_priority_process() {
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        let _ = SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN);
    }
}
static CTRL_C_FLAG: std::sync::OnceLock<std::sync::Arc<std::sync::atomic::AtomicBool>> = std::sync::OnceLock::new();
static CTRL_C_HITS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
unsafe extern "system" fn ctrl_handler(kind: u32) -> BOOL {
    use std::sync::atomic::Ordering;
    // Ctrl+C / Ctrl+Break: the first one asks the job to stop cleanly; a second one ends the program as usual.
    if (kind == 0 || kind == 1) && CTRL_C_HITS.fetch_add(1, Ordering::SeqCst) == 0 {
        if let Some(f) = CTRL_C_FLAG.get() {
            f.store(true, Ordering::SeqCst);
            return BOOL(1);
        }
    }
    BOOL(0)
}
/// In a console, Ctrl+C stops a running job the clean way (the file being copied is finished or dropped, nothing is left half-way).
pub fn stop_on_ctrl_c(flag: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    if CTRL_C_FLAG.set(flag).is_ok() {
        unsafe {
            let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(Some(ctrl_handler), true);
        }
    }
}
/// Lowers CPU, disk and memory priority of the calling (working) thread.
pub fn background_thread() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

/// Only one update at a time (the window and the scheduled run could collide). Keep the returned value alive.
/// The lock belongs to THIS installation (the folder of the exe): another copy of the program elsewhere,
/// for example a test copy, does not block the real one.
pub struct Single(HANDLE);
impl Drop for Single {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Short stable name of a path (case and a `\?\` prefix do not matter), for names of locks and tasks.
pub fn path_hash(p: &str) -> String {
    let s = p.replace('/', "\\").to_lowercase();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.trim_end_matches('\\').bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (h ^ (h >> 32)) as u32)
}
pub fn mutex_name_for(app_dir: &str) -> String {
    format!("ReinstallKitUpdate-{}", path_hash(app_dir))
}
pub fn single_instance() -> Option<Single> {
    let name = HSTRING::from(mutex_name_for(&crate::settings::app_dir().to_string_lossy()));
    unsafe {
        let h = CreateMutexW(None, true, &name).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(Single(h))
    }
}

// ---- Other programs (winget, code, pip, npm, git, wsl, netsh, ...) ---------------
pub fn find_in_path(prog: &str) -> Option<PathBuf> {
    static CACHE: std::sync::Mutex<Option<std::collections::HashMap<String, Option<PathBuf>>>> = std::sync::Mutex::new(None);
    if let Some(hit) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(prog).cloned())) {
        return hit;
    }
    let found = search_path(prog);
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(Default::default).insert(prog.to_string(), found.clone());
    }
    found
}
fn search_path(prog: &str) -> Option<PathBuf> {
    if prog.contains('\\') {
        return Some(PathBuf::from(prog));
    }
    let has_ext = Path::new(prog).extension().is_some();
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if has_ext {
            let c = dir.join(prog);
            if std::fs::symlink_metadata(&c).is_ok() {
                return Some(c);
            }
        } else {
            for ext in ["exe", "cmd", "bat", "com"] {
                let c = dir.join(format!("{}.{}", prog, ext));
                if std::fs::symlink_metadata(&c).is_ok() {
                    return Some(c);
                }
            }
        }
    }
    None
}
pub fn has_tool(prog: &str) -> bool {
    find_in_path(prog).is_some()
}

/// At most this many external programs (winget, git, pip...) run at the same time. Waiting for a free place
/// sleeps on a condition variable: nothing spins.
static PROC_GATE: (std::sync::Mutex<(usize, usize)>, std::sync::Condvar) = (std::sync::Mutex::new((0, 3)), std::sync::Condvar::new());
pub fn set_process_limit(n: usize) {
    if let Ok(mut g) = PROC_GATE.0.lock() {
        g.1 = n.max(1);
    }
    PROC_GATE.1.notify_all();
}
struct Slot;
impl Slot {
    fn take() -> Slot {
        if let Ok(mut g) = PROC_GATE.0.lock() {
            while g.0 >= g.1 {
                match PROC_GATE.1.wait(g) {
                    Ok(x) => g = x,
                    Err(_) => return Slot,
                }
            }
            g.0 += 1;
        }
        Slot
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut g) = PROC_GATE.0.lock() {
            g.0 = g.0.saturating_sub(1);
        }
        PROC_GATE.1.notify_one();
    }
}

/// Runs a program with no visible window; returns its exit code and what it printed.
pub fn run(prog: &str, args: &[&str]) -> Option<(i32, String)> {
    let import = prog == "winget" && args.first() == Some(&"import");
    let path = find_in_path(prog)?;
    let _slot = Slot::take();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut cmd = if ext == "cmd" || ext == "bat" {
        let mut c = Command::new("cmd.exe");
        c.arg("/c").arg(&path);
        c
    } else {
        Command::new(&path)
    };
    cmd.args(args).creation_flags(NO_WINDOW).stdin(Stdio::null()).stderr(if import { Stdio::piped() } else { Stdio::null() });
    let out = cmd.output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if import {
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    Some((out.status.code().unwrap_or(-1), text))
}
pub fn run_ok(prog: &str, args: &[&str]) -> bool {
    matches!(run(prog, args), Some((0, _)))
}

pub fn wsl_distros() -> Vec<String> {
    let mut v = vec![];
    if let Ok(k) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Lxss") {
        for name in k.enum_keys().flatten() {
            if let Ok(sub) = k.open_subkey(&name) {
                if let Ok(d) = sub.get_value::<String, _>("DistributionName") {
                    if !d.is_empty() && !d.starts_with("docker-desktop") {
                        v.push(d);
                    }
                }
            }
        }
    }
    v
}

// ---- Task Scheduler -------------------------------------------------------------
unsafe fn task_root() -> windows::core::Result<ITaskFolder> {
    com_init();
    let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
    let e = VARIANT::default();
    svc.Connect(&e, &e, &e, &e)?;
    svc.GetFolder(&BSTR::from("\\"))
}

fn tag<'a>(xml: &'a str, name: &str) -> &'a str {
    let (open, close) = (format!("<{}>", name), format!("</{}>", name));
    match (xml.find(&open), xml.find(&close)) {
        (Some(a), Some(b)) if b > a => &xml[a + open.len()..b],
        _ => "",
    }
}

fn my_sid() -> String {
    run("whoami", &["/user", "/fo", "csv", "/nh"])
        .map(|(_, o)| o.trim().rsplit(',').next().unwrap_or("").trim_matches('"').to_string())
        .unwrap_or_default()
}

const MAX_TASK_DEPTH: usize = 16;

fn valid_task(name: &str) -> bool {
    let mut parts = name.split('\\');
    if parts.clone().count() > MAX_TASK_DEPTH + 1
        || (name.contains('\\') && parts.clone().next().unwrap().eq_ignore_ascii_case("Microsoft"))
    {
        return false;
    }
    parts.all(|s| !s.is_empty() && !s.ends_with(['.', ' ']) && !s.chars().any(|c| c.is_control() || "/:*?\"<>|".contains(c)))
}

// Prefix components to avoid device names (CON etc.) and file/folder collisions.
// Old root-level XML files have no prefix and are read literally.
pub fn task_file(name: &str) -> Option<std::path::PathBuf> {
    if !valid_task(name) {
        return None;
    }
    let mut path = std::path::PathBuf::from("paths");
    let mut parts = name.rsplitn(2, '\\');
    let leaf = parts.next()?;
    if let Some(parent) = parts.next() {
        for part in parent.split('\\') {
            path.push(format!("d-{part}"));
        }
    }
    path.push(format!("t-{leaf}.xml"));
    Some(path)
}

fn task_from_file(file: &str) -> Option<String> {
    let bare = file.strip_suffix(".xml")?;
    if !bare.contains('\\') {
        return valid_task(bare).then(|| bare.to_owned());
    }
    let mut parts = bare.strip_prefix("paths\\")?.split('\\');
    let leaf = parts.next_back()?.strip_prefix("t-")?;
    let mut decoded = parts.map(|s| s.strip_prefix("d-")).collect::<Option<Vec<_>>>()?;
    decoded.push(leaf);
    let name = decoded.join("\\");
    valid_task(&name).then_some(name)
}

pub fn task_files(root: &std::path::Path) -> Vec<(String, std::path::PathBuf)> {
    use std::os::windows::fs::MetadataExt;
    let mut result = vec![];
    let mut stack = vec![(root.to_owned(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(meta) = dir.symlink_metadata() else { continue };
        if meta.file_attributes() & 0x400 != 0 {
            continue;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() && depth <= MAX_TASK_DEPTH && (depth > 0 || e.file_name() == "paths") {
                stack.push((path, depth + 1));
            } else if kind.is_file() {
                if let Some(name) = path.strip_prefix(root).ok().and_then(|p| p.to_str()).and_then(task_from_file) {
                    result.push((name, path));
                }
            }
        }
    }
    result
}

#[test]
fn scheduler_paths_round_trip() {
    for name in [r"Tools\Ещё\Task", "CON", r"Backup\Daily"] {
        assert_eq!(task_from_file(task_file(name).unwrap().to_str().unwrap()).as_deref(), Some(name));
    }
    assert_eq!(task_from_file("daily.xml").as_deref(), Some("daily"));
    for bad in [r"..\escape", r"a\..\b", r"\root", r"Microsoft\Windows\Task", "a:b", "a/b", "a*"] {
        assert!(task_file(bad).is_none());
    }
    assert!(task_from_file(r"paths\d-..\t-escape.xml").is_none());
}

#[test]
fn mixed_task_inventory() {
    let tmp = crate::testkit::Tmp::new("mixed-tasks");
    let root = tmp.join("tasks");
    crate::testkit::put(&root.join("daily.xml"), "legacy");
    crate::testkit::put(&root.join(task_file(r"Tools\daily").unwrap()), "nested");
    crate::testkit::put(&root.join("paths/d-Microsoft/t-invalid.xml"), "invalid");
    let mut names: Vec<_> = task_files(&root).into_iter().map(|(name, _)| name).collect();
    names.sort();
    assert_eq!(names, [r"Tools\daily", "daily"]);
}

/// Tasks in user folders that the user made (run as this user), without well-known updaters. Returns (name, xml).
pub fn user_tasks() -> Vec<(String, String)> {
    let user = std::env::var("USERNAME").unwrap_or_default().to_lowercase();
    let sid = my_sid().to_lowercase();
    let skip = [
        "onedrive",
        "microsoftedgeupdate",
        "googleupdate",
        "googleupdater",
        "user_feed_synchronization",
        "opera ",
        "brave",
        "adobe",
        "dropbox",
        "zoom",
        "ccleaner",
        "npcap",
        "createexplorershellunelevatedtask",
        "optimize start menu",
    ];
    let mut v = vec![];
    unsafe {
        let Ok(folder) = task_root() else { return v };
        let mut seen = std::collections::HashSet::new();
        let mut pending = vec![(folder, 0)];
        while let Some((folder, depth)) = pending.pop() {
            let Ok(path) = folder.Path() else { continue };
            let path = path.to_string().to_lowercase();
            if path == r"\microsoft" || path.starts_with(r"\microsoft\") || !seen.insert(path) {
                continue;
            }
            if depth < MAX_TASK_DEPTH {
                if let Ok(children) = folder.GetFolders(0) {
                    for i in 1..=children.Count().unwrap_or(0) {
                        if let Ok(child) = children.get_Item(&VARIANT::from(i)) {
                            pending.push((child, depth + 1));
                        }
                    }
                }
            }
            let Ok(tasks) = folder.GetTasks(0) else { continue };
            let n = tasks.Count().unwrap_or(0);
            for i in 1..=n {
                let Ok(t) = tasks.get_Item(&VARIANT::from(i)) else { continue };
                let name = t.Name().map(|b| b.to_string()).unwrap_or_default();
                let lname = name.to_lowercase();
                if name.is_empty() || lname.starts_with("reinstall kit") || skip.iter().any(|s| lname.starts_with(s)) {
                    continue;
                }
                let xml = t.Xml().map(|b| b.to_string()).unwrap_or_default();
                let uid = tag(&xml, "UserId").to_lowercase();
                let author = tag(&xml, "Author").to_lowercase();
                let mine = !uid.is_empty() && (uid == sid || uid == user || uid.ends_with(&format!("\\{}", user)));
                let by_me = author.is_empty() || author == user || author.ends_with(&format!("\\{}", user));
                if mine && by_me {
                    if let Ok(full) = t.Path() {
                        v.push((full.to_string().trim_start_matches('\\').to_owned(), xml));
                    }
                }
            }
        }
    }
    v
}

/// Some(enabled) when the task exists.
pub fn task_state(name: &str) -> Option<bool> {
    unsafe {
        let folder = task_root().ok()?;
        let t = folder.GetTask(&BSTR::from(name)).ok()?;
        Some(t.Enabled().map(|b| b.as_bool()).unwrap_or(false))
    }
}

/// Creates or replaces a task for the current user from its XML definition.
pub fn task_register(name: &str, xml: &str) -> Result<(), String> {
    register_task(name, xml, TASK_CREATE_OR_UPDATE.0)
}

pub fn restore_task(name: &str, xml: &str) -> Result<(), String> {
    register_task(name, xml, TASK_CREATE.0)
}

fn register_task(name: &str, xml: &str, flags: i32) -> Result<(), String> {
    unsafe {
        let mut folder = task_root().map_err(|e| e.message().to_string())?;
        let e = VARIANT::default();
        let mut parts = name.rsplitn(2, '\\');
        let name = parts.next().unwrap();
        if let Some(parent) = parts.next() {
            for component in parent.split('\\') {
                let child = BSTR::from(component);
                folder = folder
                    .GetFolder(&child)
                    .or_else(|_| folder.CreateFolder(&child, &e))
                    .map_err(|e| e.message().to_string())?;
            }
        }
        folder
            .RegisterTask(
                &BSTR::from(name),
                &BSTR::from(xml),
                flags,
                &e,
                &e,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &e,
            )
            .map(|_| ())
            .map_err(|e| e.message().to_string())
    }
}

fn task_delete_raw(name: &str) {
    unsafe {
        if let Ok(folder) = task_root() {
            let _ = folder.DeleteTask(&BSTR::from(name), 0);
        }
    }
}
/// Deletes a task by name. The old shared name `TASK_NAME` means "the task of this program": it removes this
/// installation's own task (and the old shared task only if it points at this very exe), never another
/// installation's.
pub fn task_delete(name: &str) {
    if name == TASK_NAME {
        unschedule();
    } else {
        task_delete_raw(name);
    }
}

/// XML definition of a task, if it exists.
fn task_xml(name: &str) -> Option<String> {
    unsafe {
        let folder = task_root().ok()?;
        let t = folder.GetTask(&BSTR::from(name)).ok()?;
        t.Xml().ok().map(|b| b.to_string())
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The program a task starts (first <Command>).
pub fn task_command(xml: &str) -> String {
    xml_unescape(tag(xml, "Command").trim()).trim_matches('"').to_string()
}

/// Both paths are the same program (case, slashes and the `\\?\` prefix do not matter).
pub fn same_exe(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        let s = s.trim().trim_matches('"').replace('/', "\\").to_lowercase();
        s.strip_prefix(r"\\?\").map(|x| x.to_string()).unwrap_or(s)
    };
    !a.trim().is_empty() && n(a) == n(b)
}

/// Name of the daily task of the program installed at `exe`: every installation has its own.
pub fn task_name_for(exe: &str) -> String {
    format!("{} [{}]", TASK_NAME, path_hash(exe))
}
pub fn task_name() -> String {
    task_name_for(&std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
}

/// The old shared task "Reinstall Kit" (given by its XML, None = there is none) belongs to the program at `exe`
/// only when it starts that very exe. A task of another installation is never ours to touch.
pub fn legacy_belongs_to(legacy_xml: Option<&str>, exe: &str) -> bool {
    legacy_xml.map(|x| same_exe(&task_command(x), exe)).unwrap_or(false)
}

/// The old shared task "Reinstall Kit", when it exists AND starts this very exe.
fn legacy_task_is_mine() -> bool {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    legacy_belongs_to(task_xml(TASK_NAME).as_deref(), &exe)
}

/// Names of the tasks that "remove the daily task" deletes for the program at `exe`.
pub fn tasks_to_remove(exe: &str, legacy_xml: Option<&str>) -> Vec<String> {
    let mut v = vec![task_name_for(exe)];
    if legacy_belongs_to(legacy_xml, exe) {
        v.push(TASK_NAME.to_string());
    }
    v
}

/// Removes this installation's daily task (and the old shared one if it is ours). Other installations' tasks stay.
pub fn unschedule() {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    for name in tasks_to_remove(&exe, task_xml(TASK_NAME).as_deref()) {
        task_delete_raw(&name);
    }
}

/// Some(enabled) when this installation has a daily task (its own, or the old shared one that points here).
pub fn scheduled_state() -> Option<bool> {
    task_state(&task_name()).or_else(|| if legacy_task_is_mine() { task_state(TASK_NAME) } else { None })
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The daily task: runs "ReinstallKit.exe --auto" as the current user, no administrator rights needed.
/// StartWhenAvailable: if the computer was off at that time, the copy is made after it is switched on.
pub fn schedule_daily(time: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    task_register(&task_name(), &task_definition(&exe.to_string_lossy(), time))?;
    // Migration: the old shared task is replaced by this installation's own, but only when it started this very exe.
    if legacy_task_is_mine() {
        task_delete_raw(TASK_NAME);
    }
    Ok(())
}

/// The XML of the daily task for the program at `exe`, starting at `time` ("H:MM" or "HH:MM").
pub fn task_definition(exe: &str, time: &str) -> String {
    let t = if time.len() == 4 { format!("0{}", time) } else { time.to_string() };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Reinstall Kit: daily update of the backup kit</Description></RegistrationInfo>
  <Triggers><CalendarTrigger><StartBoundary>2024-01-01T{t}:00</StartBoundary><Enabled>true</Enabled><ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay></CalendarTrigger></Triggers>
  <Principals><Principal id="Author"><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT8H</ExecutionTimeLimit>
    <Priority>7</Priority>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--auto</Arguments></Exec></Actions>
</Task>"#,
        t = t,
        exe = xml_escape(exe)
    )
}

// ---- Notification ---------------------------------------------------------------
fn put(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().collect();
    let n = w.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&w[..n]);
    dst[n] = 0;
}

unsafe extern "system" fn notify_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

/// A plain Windows notification ("copy is made") from the notification area; stays for a few seconds.
pub fn balloon(title: &str, text: &str) {
    unsafe {
        let Ok(hmod) = GetModuleHandleW(None) else { return };
        let hinst: HINSTANCE = hmod.into();
        let cls = w!("ReinstallKitNotify");
        let wc = WNDCLASSW { lpfnWndProc: Some(notify_proc), hInstance: hinst, lpszClassName: cls, ..Default::default() };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(WINDOW_EX_STYLE(0), cls, w!("Reinstall Kit"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, hinst, None) else { return };
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
        // icon number 1 is written into the exe by the build (src/bin/stamp.rs)
        nid.hIcon = LoadIconW(hinst, PCWSTR(1 as *const u16)).or_else(|_| LoadIconW(None, IDI_INFORMATION)).unwrap_or_default();
        put(&mut nid.szTip, "Reinstall Kit");
        put(&mut nid.szInfoTitle, title);
        put(&mut nid.szInfo, text);
        nid.dwInfoFlags = NIIF_INFO;
        if Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(9);
            let mut msg = MSG::default();
            while std::time::Instant::now() < end {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        let _ = DestroyWindow(hwnd);
    }
}

// ---- Window theme -----------------------------------------------------------------
fn personalize(value: &str) -> Option<u32> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()?;
    key.get_value(value).ok()
}
/// Settings > Personalization > Colors: whether apps use the light mode (None when Windows does not say).
pub fn apps_use_light_theme() -> Option<bool> {
    personalize("AppsUseLightTheme").map(|v| v != 0)
}
/// Settings > Personalization > Colors > Transparency effects (on unless switched off).
pub fn transparency_on() -> bool {
    personalize("EnableTransparency").map(|v| v != 0).unwrap_or(true)
}
/// Paints the title bar dark or light. In a window made transparent (`glass_window`) it also puts the
/// Windows 11 Acrylic backdrop under the whole window when `glass` is asked for. Returns whether the backdrop
/// is on (false on Windows 10, or when `glass` is false). An ordinary window gets the title bar only.
pub fn set_window_theme(hwnd: isize, dark: bool, glass_window: bool, glass: bool) -> bool {
    unsafe {
        let h = HWND(hwnd as *mut c_void);
        let d: i32 = dark as i32;
        let _ = DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(20), &d as *const i32 as *const c_void, 4);
        if !glass_window {
            return false;
        }
        let kind: i32 = if glass { 3 } else { 1 };
        let on = DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(38), &kind as *const i32 as *const c_void, 4).is_ok() && glass;
        let edge = if on { -1 } else { 0 };
        let m = MARGINS { cxLeftWidth: edge, cxRightWidth: edge, cyTopHeight: edge, cyBottomHeight: edge };
        let _ = DwmExtendFrameIntoClientArea(h, &m);
        on
    }
}

/// The Windows build number (22621 and later have the Acrylic backdrop); 0 when Windows does not say.
pub fn windows_build() -> u32 {
    winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// Whether a process with this id is still running.
pub fn process_alive(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code).is_ok();
        let _ = CloseHandle(h);
        ok && code == STILL_ACTIVE.0 as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The copy goes side by side only as far as the disk can bear; the scheduled run is gentler still.
    #[test]
    fn threads_follow_the_kind_of_disk() {
        assert_eq!(threads_for(Media::Ssd, 4, false), 4);
        assert_eq!(threads_for(Media::Ssd, 4, true), 2);
        assert_eq!(threads_for(Media::Hdd, 4, false), 2);
        assert_eq!(threads_for(Media::Removable, 8, false), 2);
        assert_eq!(threads_for(Media::Unknown, 4, false), 2);
        assert_eq!(threads_for(Media::Network, 4, false), 1);
        assert_eq!(threads_for(Media::Ssd, 1, true), 1);
        assert_eq!(threads_for(Media::Hdd, 0, false), 1);
        // The question can be asked of this very machine without failing.
        let _ = media_of(&std::env::temp_dir().to_string_lossy());
        assert_eq!(media_of(r"\\host\share\x"), Media::Network);
    }

    // At most the allowed number of programs run at once, all of them get their turn, and the limit can be changed.
    #[test]
    fn process_gate_limits_and_releases() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let one_round = |limit: usize| {
            set_process_limit(limit);
            let (now, peak) = (AtomicUsize::new(0), AtomicUsize::new(0));
            std::thread::scope(|s| {
                for _ in 0..10 {
                    s.spawn(|| {
                        let _slot = Slot::take();
                        let n = now.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(n, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(15));
                        now.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
            peak.load(Ordering::SeqCst)
        };
        assert!(one_round(3) <= 3);
        assert_eq!(one_round(1), 1, "one at a time");
        assert!(one_round(0) == 1, "a limit of zero is read as one, not as a deadlock");
        set_process_limit(3);
        assert_eq!(PROC_GATE.0.lock().unwrap().0, 0, "every place was given back");
    }

    #[test]
    fn lock_and_task_names_are_per_installation() {
        let (a, b) = (r"C:\Users\me\AppData\Local\Programs\ReinstallKit", r"C:\rk-test\core\app");
        assert_ne!(mutex_name_for(a), mutex_name_for(b));
        assert_eq!(mutex_name_for(a), mutex_name_for(&a.to_uppercase()));
        assert_eq!(mutex_name_for(a), mutex_name_for(&format!("{}\\", a)));
        assert_eq!(path_hash(a), path_hash(&format!(r"\\?\{}", a)));
        let (ta, tb) = (task_name_for(&format!(r"{}\ReinstallKit.exe", a)), task_name_for(&format!(r"{}\ReinstallKit.exe", b)));
        assert_ne!(ta, tb);
        assert!(ta.starts_with("Reinstall Kit ["), "{}", ta);
        assert_ne!(ta, TASK_NAME);
        assert_eq!(ta, task_name_for(&format!(r"{}\reinstallkit.exe", a.to_lowercase())));
        assert!(mutex_name_for(a).starts_with("ReinstallKitUpdate-"));
    }

    // Finding 7: the old shared task is touched only when it starts THIS exe.
    #[test]
    fn old_task_is_recognized_only_by_its_exe() {
        let xml = r#"<Task><Actions Context="Author"><Exec><Command>C:\Users\me &amp; co\AppData\Local\Programs\ReinstallKit\ReinstallKit.exe</Command><Arguments>--auto</Arguments></Exec></Actions></Task>"#;
        let cmd = task_command(xml);
        assert_eq!(cmd, r"C:\Users\me & co\AppData\Local\Programs\ReinstallKit\ReinstallKit.exe");
        assert!(same_exe(&cmd, r"c:\users\me & co\appdata\local\programs\reinstallkit\reinstallkit.exe"));
        assert!(same_exe(&format!("\"{}\"", cmd), &cmd));
        assert!(!same_exe(&cmd, r"C:\rk-test\core\app\ReinstallKit.exe"));
        assert!(!same_exe("", ""));
        assert!(!same_exe(&task_command("<Task/>"), r"C:\x\ReinstallKit.exe"));
    }

    #[test]
    fn program_lookup_is_cached_and_remembers_misses() {
        assert!(find_in_path("cmd").is_some());
        assert!(find_in_path("cmd").is_some());
        assert!(find_in_path("rk-no-such-program-xyz").is_none());
        assert!(find_in_path("rk-no-such-program-xyz").is_none());
        assert!(!has_tool("rk-no-such-program-xyz"));
    }

    // Finding 7: removing and migrating the daily task never touches another installation's task. Pure functions, no Scheduler.
    #[test]
    fn removal_and_migration_of_the_old_shared_task() {
        let mine = r"C:\Users\me\AppData\Local\Programs\ReinstallKit\ReinstallKit.exe";
        let theirs = r"C:\rk-test\core\app\ReinstallKit.exe";
        let legacy_of = |exe: &str| format!("<Task><Actions><Exec><Command>\"{}\"</Command><Arguments>--auto</Arguments></Exec></Actions></Task>", exe);
        // no old task: only this installation's own task is removed
        assert_eq!(tasks_to_remove(mine, None), vec![task_name_for(mine)]);
        // the old shared task starts this exe: it goes too
        assert_eq!(tasks_to_remove(mine, Some(&legacy_of(mine))), vec![task_name_for(mine), TASK_NAME.to_string()]);
        // the old shared task starts another copy: it stays, whoever asks
        assert_eq!(tasks_to_remove(theirs, Some(&legacy_of(mine))), vec![task_name_for(theirs)]);
        assert_eq!(tasks_to_remove(mine, Some(&legacy_of(theirs))), vec![task_name_for(mine)]);
        // same program written differently (case, slashes) is the same program
        assert!(legacy_belongs_to(Some(&legacy_of(&mine.to_uppercase().replace('\\', "/"))), mine));
        // an old task with no command, or a broken one, is nobody's
        assert!(!legacy_belongs_to(Some("<Task/>"), mine));
        assert!(!legacy_belongs_to(Some("garbage <Command>"), mine));
        assert!(!legacy_belongs_to(None, mine));
        // two installations never share a name, and neither uses the old shared name
        assert_ne!(task_name_for(mine), task_name_for(theirs));
        assert!(![task_name_for(mine), task_name_for(theirs)].contains(&TASK_NAME.to_string()));
    }

    #[test]
    fn the_daily_task_definition() {
        let exe = r"C:\Users\Tom & Jerry\<apps>\ReinstallKit.exe";
        let x = task_definition(exe, "3:30");
        assert!(x.contains("<StartBoundary>2024-01-01T03:30:00</StartBoundary>"), "a single-digit hour is padded");
        assert!(task_definition(exe, "13:00").contains("T13:00:00"));
        assert!(x.contains("<Arguments>--auto</Arguments>"));
        assert!(x.contains("<StartWhenAvailable>true</StartWhenAvailable>"), "a missed run is made up for");
        assert!(x.contains("<RunLevel>LeastPrivilege</RunLevel>"), "no administrator rights");
        assert!(x.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        // the path is escaped, so the XML stays valid, and reads back as the same path
        assert!(x.contains("Tom &amp; Jerry") && x.contains("&lt;apps&gt;"));
        assert_eq!(task_command(&x), exe);
        assert!(same_exe(&task_command(&x), exe));
    }

    #[test]
    fn xml_helpers_read_what_they_should() {
        assert_eq!(tag("<a><b>x</b></a>", "b"), "x");
        assert_eq!(tag("<a></a>", "b"), "");
        assert_eq!(tag("<b>no end", "b"), "");
        assert_eq!(tag("</b>x<b>", "b"), "", "an end before the start is nothing");
        assert_eq!(xml_unescape("a &lt;b&gt; &amp;amp; &quot;c&quot; &apos;d&apos;"), "a <b> &amp; \"c\" 'd'");
        assert_eq!(xml_escape("a&b<c>\"d\""), "a&amp;b&lt;c&gt;&quot;d&quot;");
        assert_eq!(xml_unescape(&xml_escape("x & <y> \"z\"")), "x & <y> \"z\"");
    }

    // Environment variables in paths from settings.
    #[test]
    fn paths_expand_and_tokenize() {
        std::env::set_var("RK_TEST_VAR", r"C:\Some Dir");
        assert_eq!(expand_env(r"%RK_TEST_VAR%\x"), r"C:\Some Dir\x");
        assert_eq!(expand_env(r"%RK_NO_SUCH_VAR_XYZ%\x"), r"%RK_NO_SUCH_VAR_XYZ%\x", "an unknown variable is left as written");
        assert_eq!(expand_env("100%"), "100%");
        assert_eq!(expand_env("plain"), "plain");
        assert_eq!(root_of(r"c:\x\y").as_deref(), Some(r"C:\"));
        assert_eq!(root_of(r"\\srv\share\x").as_deref(), Some(r"\\srv\share\"));
        assert_eq!(root_of("relative"), None);
        // an item without a known folder uses its path; a profile token comes back after tokenize
        let prof = std::env::var("USERPROFILE").unwrap();
        assert_eq!(tokenize(&format!(r"{}\Documents\a", prof)), r"%USERPROFILE%\Documents\a");
        assert!(drive_there(r"C:\Windows"));
        assert!(!drive_there("relative"));
    }

    // Speed №9 and the load: media is asked cheaply and never fails; free space of a real place is positive.
    #[test]
    fn disks_can_be_described() {
        let tmp = std::env::temp_dir().to_string_lossy().into_owned();
        let root = root_of(&tmp).unwrap();
        let (free, total) = free_space(&root).unwrap();
        assert!(total >= free && total > 0);
        assert!(matches!(media_of(&tmp), Media::Ssd | Media::Hdd | Media::Unknown | Media::Removable | Media::Network));
        assert_eq!(media_of("relative"), Media::Unknown);
    }
}
