//! The window. A side menu (Home · Restore · Settings), the first-run wizard (Where → What → When)
//! and the kit mode, where only "Restore on this computer" is left. What / Where / When are cards on
//! Home; "Change" opens their pages, which lead back to Home.
//! Nothing here touches the disks on the window's own thread: the places for copies are looked up in the
//! background and kept in `places`, and saving checks the disks in the background before it asks anything.
mod modal;
mod releases;
mod pages;
#[cfg(test)]
mod tests;
mod theme;
mod widgets;

use self::theme::sz;
use crate::disk::{self, Place};
use crate::out::{Msg, Out};
use crate::scan::{self, ScanResult};
use crate::settings::{app_dir, item_title, settings_path, Dest, Item, Settings, KIT_FOLDER};
use crate::{check, lang, restore, sys, tr, update};
use chrono::{DateTime, Local};
use eframe::egui::{self, Align, Layout, Margin, Stroke};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::mpsc::Sender;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use theme::{Theme, Tone};
use widgets::Kind;

#[derive(Clone, Copy, PartialEq, Hash)]
enum Page {
    Home,
    What,
    Where,
    When,
    Restore,
    Settings,
}
impl Page {
    /// The pages that "Change" on a Home card opens: they belong to Home.
    fn of_home(self) -> bool {
        matches!(self, Page::What | Page::Where | Page::When)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum JobKind {
    Update,
    Check,
    RestoreDry,
    Restore,
}
impl JobKind {
    fn on_home(self) -> bool {
        matches!(self, JobKind::Update | JobKind::Check)
    }
}

struct Job {
    kind: JobKind,
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    stopping: bool,
    /// When the first byte count came, for the speed.
    bytes_from: Option<(Instant, u64)>,
}

struct Finished {
    kind: JobKind,
    code: i32,
}

/// A configured place for copies as it was found in the background.
struct PlaceInfo {
    configured: String,
    place: Place,
    updated: Option<SystemTime>,
    drive: Option<sys::Drive>,
    /// The last update there had errors: when (as written in the kit's note).
    errors: Option<String>,
}

struct Places {
    list: Vec<PlaceInfo>,
    drives: Vec<sys::Drive>,
    /// Roots of the disks that carry the "disk for copies" marker.
    marked: Vec<String>,
    /// The first place that holds a kit (for Restore).
    kit: Option<(String, Option<SystemTime>)>,
    /// The daily task in Task Scheduler: Some(true) there and on, Some(false) missing or off,
    /// None not looked at (test runs with RK_NO_SCHEDULER=1).
    task: Option<bool>,
}

struct Row {
    group: String,
    item: Option<Item>,
    inv_id: Option<String>,
    title: String,
    sub: String,
    on: bool,
    def: bool,
    enabled: bool,
    bytes: u64,
    partial: bool,
    secret: bool,
    gone: bool,
    /// The personal folder (item id) this project lies in: while that folder is ticked, the project is
    /// saved with it, so it is neither shown nor saved on its own.
    inside: Option<String>,
    /// How many projects the row stands for (a folder of several is one row).
    projects: usize,
}

/// True if row `i` lies inside a personal folder that is ticked, and so is covered by it.
fn covered(rows: &[Row], i: usize) -> bool {
    let Some(pid) = &rows[i].inside else { return false };
    rows.iter().any(|r| r.on && r.item.as_ref().map(|it| it.id.eq_ignore_ascii_case(pid)).unwrap_or(false))
}

/// The settings being edited on What / Where / When (and in the wizard), saved together.
struct Draft {
    rows: Vec<Row>,
    ready: bool,
    dest1: String,
    dest2: String,
    show2: bool,
    secrets_enc: bool,
    minutes: u32,
    schedule: bool,
    /// How long old versions of files are kept, days.
    days: u32,
    /// What the draft was when it was made, and its rows when they were filled: a change undone is no change.
    clean: (String, String),
}
impl Draft {
    fn fields(&self) -> String {
        format!("{}|{}|{}|{}|{}|{}", self.dest1.trim(), self.dest2.trim(), self.secrets_enc, self.minutes, self.schedule, self.days)
    }
    fn ticks(&self) -> String {
        self.rows.iter().map(|r| if r.on { '1' } else { '0' }).collect()
    }
    fn unchanged(&self) -> bool {
        self.fields() == self.clean.0 && (!self.ready || self.ticks() == self.clean.1)
    }
}

enum Modal {
    Mark { place: String, info: String, found: Vec<String> },
    Error { title: String, text: String },
    Restore { ack: bool },
    Close,
}

struct Saving {
    checks: Vec<(String, Place)>,
    done: Vec<Dest>,
}

/// What the window may touch outside itself. The real window touches all of it; the tests (`headless`)
/// none of it: no disk checks or jobs in the background, no Windows theme polling, no marker files, no
/// Task Scheduler, and settings in a file of their own.
struct Env {
    headless: bool,
    settings_file: PathBuf,
    /// Task Scheduler may be changed when settings are saved (not with RK_NO_SCHEDULER=1).
    scheduler: bool,
    /// How a place for copies is looked up (disk::resolve in the real window).
    resolve: fn(&str) -> Place,
}
impl Env {
    fn real() -> Env {
        Env { headless: false, settings_file: settings_path(), scheduler: scheduler_allowed(std::env::var("RK_NO_SCHEDULER").ok().as_deref()), resolve: disk::resolve }
    }
}

/// What the window starts with.
struct Start {
    args: Vec<String>,
    gfx: Gfx,
    hwnd: Option<isize>,
    settings: Result<Option<Settings>, String>,
    own_kit: Option<String>,
    light_sys: bool,
    transparency: bool,
    env: Env,
}

pub struct App {
    ctx: egui::Context,
    env: Env,
    /// In the tests: the job's channel, to feed it messages.
    #[cfg(test)]
    fake_tx: Option<Sender<Msg>>,
    settings: Option<Settings>,
    /// settings.json is there but could not be read: shown, and never overwritten.
    settings_err: Option<String>,
    own_kit: Option<String>,
    hwnd: Option<isize>,
    gfx: Gfx,
    /// The Acrylic backdrop is on right now (only ever in a glass window).
    glass: bool,
    th: Theme,
    theme_pref: String,
    lang_pref: String,
    light_sys: bool,
    transparency: bool,
    theme_checked: Instant,
    page: Page,
    wizard: Option<u8>,
    reveal_destination: bool,
    places: Option<Places>,
    places_rx: Option<Receiver<Places>>,
    places_at: Instant,
    focused: bool,
    job: Option<Job>,
    done: Option<Finished>,
    log: String,
    prog: (usize, usize, String),
    bytes: (u64, u64),
    details: bool,
    scan_rx: Option<Receiver<Msg>>,
    scan_status: String,
    scan_failed: bool,
    last_scan: Option<ScanResult>,
    draft: Option<Draft>,
    dirty: bool,
    open: HashSet<String>,
    home_open: HashSet<String>,
    save_rx: Option<Receiver<Vec<(String, Place)>>>,
    saving: Option<Saving>,
    rst_kit: Option<String>,
    rst_on: [bool; restore::STEPS.len()],
    about_open: bool,
    release: releases::Release,
    modal: Option<Modal>,
    modal_fresh: bool,
    toast: Option<(String, Instant)>,
    page_arg: String,
    selftest: Option<String>,
    selftest_close: bool,
    first_frame: bool,
    closing: bool,
}

/// How the window is drawn, decided once before it opens.
#[derive(Clone, Copy)]
struct Gfx {
    /// A transparent window with the Acrylic backdrop ("Transparency effects" in Settings, Windows 11 only).
    glass: bool,
    /// Safe graphics: an ordinary window and no window effects at all (not even the dark title bar).
    safe: bool,
    /// The window did not close properly last time, so this start is in safe graphics.
    after_crash: bool,
}

/// Lies in the temp folder while a window is open; left behind, it means the last window did not close
/// properly (a crash, a frozen video driver, the power went off). Holds the process id.
fn window_flag() -> std::path::PathBuf {
    std::env::temp_dir().join("ReinstallKit-window.flag")
}

/// What the system says when the window is about to open.
struct GfxInput<'a> {
    args: &'a [String],
    /// RK_SAFE_GFX
    env_safe: Option<&'a str>,
    settings: Option<&'a Settings>,
    /// The text of the window flag, when the flag file is there.
    flag: Option<&'a str>,
    my_pid: u32,
    windows_build: u32,
    transparency: bool,
}

/// Decides how the window is drawn. `alive` tells whether a process id is still running.
fn gfx_decide(i: &GfxInput, alive: impl Fn(u32) -> bool) -> Gfx {
    // A flag left by a window that is still open (another copy of the program) is not a crash.
    let after_crash = i.flag.map_or(false, |t| t.trim().parse::<u32>().map_or(true, |pid| pid != i.my_pid && !alive(pid)));
    let asked = i.args.iter().any(|a| a == "--safe-gfx") || i.env_safe.map_or(false, |v| v.trim() == "1") || i.settings.is_some_and(|s| s.safe_graphics);
    let safe = asked || after_crash;
    let glass = !safe && i.settings.is_some_and(|s| s.glass) && i.windows_build >= 22621 && i.transparency;
    Gfx { glass, safe, after_crash }
}

/// After a crash the frosted glass, the first suspect, stays off until it is switched on again.
/// Returns whether the settings were changed (and so have to be saved).
fn glass_off_after_crash(gfx: &Gfx, s: Option<&mut Settings>) -> bool {
    match s {
        Some(s) if gfx.after_crash && s.glass => {
            s.glass = false;
            true
        }
        _ => false,
    }
}

/// Task Scheduler may be changed unless RK_NO_SCHEDULER=1 (test runs next to a real install).
fn scheduler_allowed(no_scheduler: Option<&str>) -> bool {
    no_scheduler.map_or(true, |v| v.trim() != "1")
}

/// "auto" follows Windows; anything else unknown is treated as "auto" too.
fn is_dark(pref: &str, windows_light: bool) -> bool {
    match pref {
        "light" => false,
        "dark" => true,
        _ => !windows_light,
    }
}

pub fn run(args: Vec<String>) {
    let mut s = Settings::load(&settings_path());
    let flag = std::fs::read_to_string(window_flag()).ok();
    let env_safe = std::env::var("RK_SAFE_GFX").ok();
    let gfx = gfx_decide(
        &GfxInput {
            args: &args,
            env_safe: env_safe.as_deref(),
            settings: s.as_ref(),
            flag: flag.as_deref(),
            my_pid: std::process::id(),
            windows_build: sys::windows_build(),
            transparency: sys::transparency_on(),
        },
        sys::process_alive,
    );
    if glass_off_after_crash(&gfx, s.as_mut()) {
        if let Some(s) = &s {
            let _ = s.save(&settings_path());
        }
    }
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Reinstall Kit")
        .with_inner_size([sz::WIN_W, sz::WIN_H])
        .with_min_inner_size([sz::WIN_MIN_W, sz::WIN_MIN_H])
        .with_transparent(gfx.glass);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png")) {
        vp = vp.with_icon(icon);
    }
    let opts = eframe::NativeOptions { viewport: vp, centered: true, ..Default::default() };
    let _ = std::fs::write(window_flag(), std::process::id().to_string());
    let _ = eframe::run_native("Reinstall Kit", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, args, gfx)))));
    let _ = std::fs::remove_file(window_flag());
}

/// Reads settings.json. Ok(None) when there is no file yet; Err (with the place of the mistake) when it
/// is there but unreadable, so the window never overwrites it with defaults.
fn load_settings() -> Result<Option<Settings>, String> {
    Settings::load_checked(&settings_path())
}

/// "сегодня в 13:02", "вчера в 13:02", "02.12.2026 в 13:02".
fn when(t: SystemTime) -> String {
    let d = DateTime::<Local>::from(t);
    let hm = d.format("%H:%M").to_string();
    match (Local::now().date_naive() - d.date_naive()).num_days() {
        0 => tr!("ui.today", hm),
        1 => tr!("ui.yesterday", hm),
        _ => tr!("ui.ondate", d.format("%d.%m.%Y"), hm),
    }
}

/// Russian or English plural from "один|два|пять".
fn plural(n: usize, key: &str) -> String {
    lang::plural(n, key)
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// "Backup (H:)" for a disk with a label, otherwise the path itself.
fn place_name(path: &str, drive: Option<&sys::Drive>) -> String {
    let short = path.trim_end_matches('\\');
    match drive {
        Some(d) if !d.label.is_empty() => format!("{} ({})", d.label, short),
        _ => short.to_string(),
    }
}

fn row_sub(full: &str, files: &[String], count: usize) -> String {
    let mut parts = vec![if files.is_empty() { full.to_string() } else { format!("{}  ·  {}", full, tr!("ui.only", files.join(", "))) }];
    if count > 1 {
        parts.push(tr!("wiz.projects.count", count));
    }
    parts.join("  ·  ")
}

/// The list of things to save: what the scan found, plus items from the settings it did not find again.
fn build_rows(scan: &ScanResult, settings: Option<&Settings>) -> Vec<Row> {
    let mut rows = vec![];
    let first = settings.is_none();
    let have: HashMap<String, Item> = settings.map(|s| s.items.iter().filter(|i| i.enabled).map(|i| (i.id.to_lowercase(), i.clone())).collect()).unwrap_or_default();
    let found_ids: Vec<String> = scan.items.iter().map(|f| f.item.id.to_lowercase()).collect();
    for f in &scan.items {
        let saved = have.get(&f.item.id.to_lowercase());
        let item = saved.cloned().unwrap_or_else(|| f.item.clone());
        let inside = Some(f.inside.clone()).filter(|s| !s.is_empty());
        // A project inside a personal folder that was ticked had no state of its own: it gets the default.
        let parent_on = inside.as_ref().map(|p| have.contains_key(&p.to_lowercase())).unwrap_or(false);
        rows.push(Row {
            group: f.item.group.clone(),
            title: item_title(&item),
            sub: row_sub(&f.full, &item.files, f.count),
            on: if first { f.def } else { saved.is_some() || (parent_on && f.def) },
            def: f.def,
            enabled: true,
            bytes: f.bytes,
            partial: f.partial,
            secret: item.secret,
            gone: false,
            item: Some(item),
            inv_id: None,
            inside,
            projects: f.count.max(1),
        });
    }
    if let Some(s) = settings {
        for it in s.items.iter().filter(|i| i.enabled && !found_ids.contains(&i.id.to_lowercase())) {
            let full = sys::item_path(it);
            let gone = !Path::new(&full).is_dir();
            rows.push(Row {
                group: if it.group == "discovered" { it.group.clone() } else { "custom".into() },
                title: item_title(it),
                sub: row_sub(&full, &it.files, 0),
                on: true,
                def: true,
                enabled: true,
                bytes: 0,
                partial: false,
                secret: it.secret,
                gone,
                item: Some(it.clone()),
                inv_id: None,
                inside: None,
                projects: 1,
            });
        }
    }
    for i in &scan.inventory {
        let on = if first { i.def } else { settings.map(|s| s.inventory.get(&i.id)).unwrap_or(false) };
        let mut sub = tr!(&format!("inv.desc.{}", i.id));
        if !i.note.is_empty() {
            sub = format!("{}  ·  {}", sub, i.note);
        }
        rows.push(Row {
            group: "system".into(),
            item: None,
            inv_id: Some(i.id.clone()),
            title: cap(&tr!(&format!("inv.{}", i.id))),
            sub,
            on: on && i.available,
            def: i.def && i.available,
            enabled: i.available,
            bytes: 0,
            partial: false,
            secret: false,
            gone: false,
            inside: None,
            projects: 1,
        });
    }
    rows
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, args: Vec<String>, gfx: Gfx) -> App {
        theme::setup_fonts(&cc.egui_ctx);
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
            _ => None,
        };
        let dir = app_dir();
        let own_kit = match (dir.file_name().map(|n| n.to_string_lossy().to_lowercase()), dir.parent()) {
            (Some(n), Some(up)) if n == "_kit" && up.join("files").is_dir() => Some(up.to_string_lossy().into_owned()),
            _ => None,
        };
        let start = Start {
            args,
            gfx,
            hwnd,
            settings: load_settings(),
            own_kit,
            light_sys: sys::apps_use_light_theme().unwrap_or(true),
            transparency: sys::transparency_on(),
            env: Env::real(),
        };
        App::with(cc.egui_ctx.clone(), start)
    }

    fn with(ctx: egui::Context, st: Start) -> App {
        let Start { args, gfx, hwnd, settings, own_kit, light_sys, transparency, env } = st;
        let (settings, settings_err) = match settings {
            Ok(s) => (s, None),
            Err(e) => (None, Some(e)),
        };
        let get = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let theme_pref = settings.as_ref().map(|s| s.theme.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "auto".into());
        let lang_pref = settings.as_ref().map(|s| s.language.clone()).unwrap_or_else(|| "auto".into());
        let mut rst_on = [true; restore::STEPS.len()];
        rst_on[9] = false; // Wi-Fi and drivers are optional: off unless asked for
        rst_on[10] = false;
        let mut app = App {
            ctx,
            env,
            #[cfg(test)]
            fake_tx: None,
            settings,
            settings_err,
            own_kit,
            hwnd,
            gfx,
            glass: false,
            th: Theme::dark(),
            theme_pref,
            lang_pref,
            light_sys,
            transparency,
            theme_checked: Instant::now(),
            page: Page::Home,
            wizard: None,
            reveal_destination: true,
            places: None,
            places_rx: None,
            places_at: Instant::now(),
            focused: true,
            job: None,
            done: None,
            log: String::new(),
            prog: (0, 0, String::new()),
            bytes: (0, 0),
            details: false,
            scan_rx: None,
            scan_status: String::new(),
            scan_failed: false,
            last_scan: None,
            draft: None,
            dirty: false,
            open: ["personal", "projects", "custom"].iter().map(|s| s.to_string()).collect(),
            home_open: HashSet::new(),
            save_rx: None,
            saving: None,
            rst_kit: None,
            rst_on,
            about_open: false,
            release: releases::Release::Idle,
            modal: None,
            modal_fresh: false,
            toast: None,
            page_arg: get("--page").unwrap_or_default(),
            selftest: get("--selftest"),
            selftest_close: false,
            first_frame: true,
            closing: false,
        };
        app.apply_theme();
        if app.own_kit.is_some() {
            app.page = Page::Restore;
        } else {
            app.refresh_places();
        }
        app
    }

    // ---- Theme ------------------------------------------------------------------------
    fn apply_theme(&mut self) {
        let dark = is_dark(&self.theme_pref, self.light_sys);
        self.th = if dark { Theme::dark() } else { Theme::light() };
        theme::apply(&self.ctx, &self.th);
        // Window effects are set here only: at the start and when the theme really changes.
        if let Some(h) = self.hwnd {
            self.glass = sys::set_window_theme(h, dark, self.gfx.glass && !self.gfx.safe, self.transparency);
        }
    }
    /// Follows the Windows theme and the transparency switch while the window is open.
    fn watch_windows_theme(&mut self) {
        if self.env.headless || self.theme_checked.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.theme_checked = Instant::now();
        let light = sys::apps_use_light_theme().unwrap_or(true);
        let tr_on = sys::transparency_on();
        if light != self.light_sys || tr_on != self.transparency {
            self.light_sys = light;
            self.transparency = tr_on;
            self.apply_theme();
        }
    }

    // ---- Places for copies (in the background) -----------------------------------------
    fn refresh_places(&mut self) {
        if self.places_rx.is_some() || self.env.headless {
            return;
        }
        let dests = self.settings.as_ref().map(|s| s.dests()).unwrap_or_default();
        let look_at_task = self.env.scheduler && self.settings.as_ref().map_or(false, |s| s.schedule.enabled);
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        self.places_rx = Some(rx);
        self.places_at = Instant::now();
        std::thread::spawn(move || {
            let drives = sys::drives();
            let marked = drives.iter().filter(|d| Path::new(&d.root).join(KIT_FOLDER).join(disk::MARKER).is_file()).map(|d| d.root.clone()).collect();
            let mut kit = None;
            let list = dests
                .into_iter()
                .map(|c| {
                    let place = disk::resolve(&c);
                    let mut updated = None;
                    let mut errors = None;
                    let path = match &place {
                        Place::Ready(p) => {
                            let k = Path::new(p).join(KIT_FOLDER);
                            updated = std::fs::metadata(k.join("_updated.txt")).and_then(|m| m.modified()).ok();
                            errors = crate::update::last_errors(&k).map(|(when, _)| when);
                            if kit.is_none() && k.join("files").is_dir() {
                                kit = Some((k.to_string_lossy().into_owned(), updated));
                            }
                            p.clone()
                        }
                        _ => c.clone(),
                    };
                    let drive = sys::root_of(&path).and_then(|r| drives.iter().find(|d| d.root.eq_ignore_ascii_case(&r)).cloned());
                    PlaceInfo { configured: c, place, updated, drive, errors }
                })
                .collect();
            let task = if look_at_task { Some(sys::scheduled_state() == Some(true)) } else { None };
            let _ = tx.send(Places { list, drives, marked, kit, task });
            ctx.request_repaint();
        });
    }
    fn drive_of(&self, path: &str) -> Option<&sys::Drive> {
        let root = sys::root_of(path.trim())?;
        self.places.as_ref()?.drives.iter().find(|d| d.root.eq_ignore_ascii_case(&root))
    }
    /// The place as it is spelled now, when the background check found it by its marker.
    fn current_place(&self, configured: &str) -> String {
        self.places
            .as_ref()
            .and_then(|p| p.list.iter().find(|i| i.configured == configured))
            .and_then(|i| if let Place::Ready(p) = &i.place { Some(p.clone()) } else { None })
            .unwrap_or_else(|| configured.to_string())
    }

    // ---- Jobs --------------------------------------------------------------------------
    fn start_job(&mut self, kind: JobKind, job: impl FnOnce(Out) + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = channel();
        #[cfg(test)]
        {
            self.fake_tx = Some(tx.clone());
        }
        // No repaint per message: while a job runs the window looks in ten times a second (see update).
        let out = Out::new(tx, None);
        self.log.clear();
        self.prog = (0, 0, String::new());
        self.bytes = (0, 0);
        self.details = false;
        self.done = None;
        self.job = Some(Job { kind, rx, stop: out.stop_flag(), stopping: false, bytes_from: None });
        if self.env.headless {
            return; // the tests send the messages themselves
        }
        // The user is waiting: normal priority (the scheduled run in --auto stays gentle).
        std::thread::spawn(move || job(out));
    }
    fn start_update(&mut self) {
        self.start_job(JobKind::Update, |o| {
            update::run(false, false, o);
        });
    }
    fn start_check(&mut self) {
        self.start_job(JobKind::Check, |o| {
            check::run(o);
        });
    }
    fn stop_job(&mut self) {
        if let Some(j) = &mut self.job {
            j.stop.store(true, Ordering::Relaxed);
            j.stopping = true;
        }
    }

    fn start_scan(&mut self) {
        if self.scan_rx.is_some() || self.env.headless {
            return;
        }
        let (tx, rx) = channel();
        let out = Out::new(tx, None);
        let s = self.settings.clone();
        self.scan_rx = Some(rx);
        self.scan_failed = false;
        self.scan_status = tr!("wiz.scanning");
        std::thread::spawn(move || {
            sys::background_thread();
            scan::run(s, out);
        });
    }

    fn poll(&mut self) {
        if let Some(rx) = &self.places_rx {
            if let Ok(p) = rx.try_recv() {
                self.places = Some(p);
                self.places_rx = None;
            }
        }
        if let Some(rx) = &self.save_rx {
            if let Ok(checks) = rx.try_recv() {
                self.save_rx = None;
                self.saving = Some(Saving { checks, done: vec![] });
                self.continue_save();
            }
        }
        let scan_msgs: Vec<Msg> = self.scan_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for m in scan_msgs {
            match m {
                Msg::Status(s) => self.scan_status = format!("{}  {}", tr!("wiz.scanning"), s),
                Msg::Scan(r) => {
                    self.last_scan = Some(*r);
                    self.fill_rows();
                }
                Msg::Done(_) => {
                    self.scan_rx = None;
                    if self.last_scan.is_none() {
                        self.scan_failed = true;
                    }
                    if let Some(spec) = self.selftest.take() {
                        self.apply_selftest(&spec);
                    }
                }
                _ => {}
            }
        }
        let msgs: Vec<Msg> = self.job.as_ref().map(|j| j.rx.try_iter().collect()).unwrap_or_default();
        for m in msgs {
            match m {
                Msg::Line(s) => {
                    self.log.push_str(&s);
                    self.log.push('\n');
                }
                Msg::Progress(i, n, label) => self.prog = (i, n, label),
                Msg::Bytes(d, t) => {
                    self.bytes = (d, t);
                    if let Some(j) = &mut self.job {
                        if j.bytes_from.is_none() && t > 0 {
                            j.bytes_from = Some((Instant::now(), d));
                        }
                    }
                }
                Msg::Done(code) => {
                    let kind = self.job.take().map(|j| j.kind).unwrap_or(JobKind::Check);
                    self.done = Some(Finished { kind, code });
                    if kind == JobKind::RestoreDry {
                        self.details = true;
                    }
                    self.refresh_places();
                    break;
                }
                _ => {}
            }
        }
    }

    // ---- Setup draft ---------------------------------------------------------------------
    fn ensure_draft(&mut self) {
        if self.draft.is_some() || self.own_kit.is_some() {
            return;
        }
        let s = self.settings.clone().unwrap_or_default();
        let dests: Vec<String> = if self.settings.is_some() { s.dests().iter().map(|d| self.current_place(d)).collect() } else { vec![] };
        let (h, m) = s.schedule.time.split_once(':').map(|(h, m)| (h.trim().parse::<u32>().unwrap_or(13), m.trim().parse::<u32>().unwrap_or(0))).unwrap_or((13, 0));
        self.draft = Some(Draft {
            rows: vec![],
            ready: false,
            dest1: dests.first().cloned().unwrap_or_default(),
            dest2: dests.get(1).cloned().unwrap_or_default(),
            show2: dests.len() > 1,
            secrets_enc: s.secrets_only_encrypted,
            minutes: (h.min(23) * 60 + m.min(59)) / 30 * 30,
            schedule: s.schedule.enabled,
            days: s.keep_versions_days,
            clean: (String::new(), String::new()),
        });
        if let Some(d) = &mut self.draft {
            d.clean.0 = d.fields();
        }
        if self.last_scan.is_some() {
            self.fill_rows();
        } else {
            self.start_scan();
        }
    }
    fn fill_rows(&mut self) {
        let (Some(scan), Some(d)) = (&self.last_scan, &mut self.draft) else { return };
        if d.ready {
            return;
        }
        d.rows = build_rows(scan, self.settings.as_ref());
        d.ready = true;
        if !self.dirty {
            d.clean.1 = d.ticks();
        }
    }
    fn revert(&mut self) {
        self.draft = None;
        self.dirty = false;
        self.ensure_draft();
    }
    fn add_custom(&mut self, path: &str, installers: bool) {
        let Some(d) = &mut self.draft else { return };
        let path = path.trim_end_matches('\\').to_string();
        if path.len() < 3 {
            return; // a whole drive is not a folder to back up
        }
        let id = format!("custom:{}", path);
        self.dirty = true;
        if let Some(r) = d.rows.iter_mut().find(|r| r.item.as_ref().map(|i| i.id.eq_ignore_ascii_case(&id)).unwrap_or(false)) {
            r.on = true;
            return;
        }
        let leaf = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "folder".into());
        let used: Vec<String> = d.rows.iter().filter_map(|r| r.item.as_ref().map(|i| i.dest.to_lowercase())).collect();
        let mut dn = leaf.clone();
        let mut n = 2;
        while used.contains(&format!("files\\folders\\{}", dn).to_lowercase()) {
            dn = format!("{} ({})", leaf, n);
            n += 1;
        }
        let title = if installers { format!("{}: {}", tr!("item.installers"), leaf) } else { leaf };
        let item =
            Item { id, group: "custom".into(), title: title.clone(), path: sys::tokenize(&path), dest: format!("files\\folders\\{}", dn), enabled: true, ..Default::default() };
        d.rows.push(Row {
            group: "custom".into(),
            title,
            sub: row_sub(&path, &[], 0),
            on: true,
            def: true,
            enabled: true,
            bytes: 0,
            partial: false,
            secret: false,
            gone: false,
            item: Some(item),
            inv_id: None,
            inside: None,
            projects: 1,
        });
        self.open.insert("custom".into());
    }

    // ---- Saving --------------------------------------------------------------------------
    fn error(&mut self, title: String, text: String) {
        self.open_modal(Modal::Error { title, text });
    }
    fn open_modal(&mut self, m: Modal) {
        self.modal = Some(m);
        self.modal_fresh = true;
    }
    fn busy_saving(&self) -> bool {
        self.save_rx.is_some() || self.saving.is_some()
    }
    /// Checks the places in the background, then asks about unmarked disks, then writes settings.json.
    fn save(&mut self) {
        if self.busy_saving() || self.settings_err.is_some() {
            return;
        }
        let Some(d) = &self.draft else { return };
        let written = [d.dest1.clone(), d.dest2.clone()];
        let mut list = vec![];
        for p in written {
            let mut p = p.trim().trim_end_matches('\\').to_string();
            if p.is_empty() {
                continue;
            }
            if p.len() == 2 && p.ends_with(':') {
                p.push('\\');
            }
            if sys::root_of(&p).is_none() {
                self.error(tr!("ui.err.save.t"), tr!("wiz.err.badpath", p));
                return;
            }
            list.push(p);
        }
        if list.is_empty() {
            self.error(tr!("ui.err.save.t"), tr!("wiz.err.nodest"));
            return;
        }
        let (tx, rx) = channel();
        let resolve = self.env.resolve;
        let check = move || {
            list.into_iter()
                .map(|p| {
                    let r = resolve(&p);
                    (p, r)
                })
                .collect::<Vec<(String, Place)>>()
        };
        if self.env.headless {
            let _ = tx.send(check());
        } else {
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(check());
                ctx.request_repaint();
            });
        }
        self.save_rx = Some(rx);
    }
    fn continue_save(&mut self) {
        loop {
            let Some(sv) = &mut self.saving else { return };
            if sv.checks.is_empty() {
                let dests = std::mem::take(&mut sv.done);
                self.saving = None;
                self.write_settings(dests);
                return;
            }
            let (p, place) = sv.checks.remove(0);
            match place {
                Place::Ready(found) => sv.done.push(Dest { path: found }),
                Place::Offline => sv.done.push(Dest { path: p }), // saved as written, marked when saved with it connected
                Place::Many(found) => {
                    self.saving = None;
                    self.error(tr!("ui.err.save.t"), tr!("wiz.err.many", p, found.join(", ")));
                    return;
                }
                Place::Unmarked(found) => {
                    sv.checks.insert(0, (p.clone(), Place::Unmarked(found.clone())));
                    let info = self.drive_info(&p);
                    self.open_modal(Modal::Mark { place: p, info, found });
                    return;
                }
            }
        }
    }
    fn drive_info(&self, p: &str) -> String {
        match self.drive_of(p) {
            Some(d) => format!(
                "{}  ·  {}  ·  {}",
                fmt_total(d.total),
                if d.removable { tr!("ui.disk.ext") } else { tr!("ui.disk.int") },
                if d.enc { tr!("ui.disk.enc") } else { tr!("ui.disk.noenc") }
            ),
            None => String::new(),
        }
    }
    fn mark_confirmed(&mut self, place: String) {
        let marked = if self.env.headless { Ok(()) } else { disk::mark(&place) };
        if let Err(e) = marked {
            self.saving = None;
            self.error(tr!("ui.err.mark.t"), tr!("wiz.err.mark", place, e));
            return;
        }
        if let Some(sv) = &mut self.saving {
            sv.checks.remove(0);
            sv.done.push(Dest { path: place });
            self.continue_save();
        } else {
            self.refresh_places();
            self.toast(tr!("ui.marked"));
        }
    }
    fn write_settings(&mut self, dests: Vec<Dest>) {
        let Some(d) = &self.draft else { return };
        let mut s = self.settings.clone().unwrap_or_default();
        s.help = Settings::default().help;
        s.version = 1;
        s.language = self.lang_pref.clone();
        s.theme = self.theme_pref.clone();
        s.destinations = dests;
        s.secrets_only_encrypted = d.secrets_enc;
        s.schedule.time = format!("{:02}:{:02}", d.minutes / 60, d.minutes % 60);
        s.schedule.enabled = d.schedule;
        s.keep_versions_days = d.days;
        if d.ready {
            s.items = d
                .rows
                .iter()
                .enumerate()
                .filter(|(i, r)| r.on && !covered(&d.rows, *i))
                .filter_map(|(_, r)| r.item.clone())
                .map(|mut i| {
                    i.enabled = true;
                    i
                })
                .collect();
            for r in d.rows.iter().filter(|r| r.inv_id.is_some()) {
                s.inventory.set(r.inv_id.as_deref().unwrap_or_default(), r.on);
            }
        }
        if let Err(e) = s.save(&self.env.settings_file) {
            self.error(tr!("ui.err.save.t"), tr!("wiz.err.save", e));
            return;
        }
        lang::init(&s.language);
        // Task Scheduler: never from a self-test, never when RK_NO_SCHEDULER=1 (test runs next to a real install).
        let mut task_err = None;
        if !self.selftest_close && self.env.scheduler {
            if s.schedule.enabled {
                if let Err(e) = sys::schedule_daily(&s.schedule.time) {
                    task_err = Some(e);
                }
            } else {
                sys::task_delete(sys::TASK_NAME);
            }
        }
        self.settings = Some(s);
        self.dirty = false;
        self.draft = None;
        if self.wizard.is_some() {
            self.wizard = None;
            self.page = Page::Home;
        }
        self.places = None;
        self.refresh_places();
        if self.selftest_close {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        match task_err {
            Some(e) => self.error(tr!("ui.err.task.t"), tr!("ui.err.task", e)),
            None => self.toast(tr!("ui.saved")),
        }
    }
    /// Saves one preference right away (Settings page). Only when settings.json was read fine.
    fn save_pref(&mut self, f: impl FnOnce(&mut Settings)) {
        if let Some(s) = &mut self.settings {
            f(s);
            if let Err(e) = s.save(&self.env.settings_file) {
                self.error(tr!("ui.err.save.t"), tr!("wiz.err.save", e));
            }
        }
    }

    /// Automated test of the setup: "<destination>|<own folder>|<id>,<id>,..." - keeps only the listed
    /// items ticked, adds the folder and saves. Never touches Task Scheduler.
    fn apply_selftest(&mut self, spec: &str) {
        self.ensure_draft();
        self.fill_rows();
        let p: Vec<&str> = spec.split('|').collect();
        let keep: Vec<&str> = p.get(2).map(|s| s.split(',').collect()).unwrap_or_default();
        if let Some(d) = &mut self.draft {
            for r in &mut d.rows {
                let id = r.inv_id.clone().or_else(|| r.item.as_ref().map(|i| i.id.clone())).unwrap_or_default();
                r.on = keep.contains(&id.as_str());
            }
        }
        if let Some(f) = p.get(1).filter(|f| !f.is_empty()) {
            self.add_custom(f, false);
        }
        if let Some(d) = &mut self.draft {
            d.dest1 = p.first().unwrap_or(&"").to_string();
            d.dest2.clear();
        }
        self.selftest_close = true;
        let dest = p.first().unwrap_or(&"").to_string();
        let place = disk::resolve(&dest);
        self.saving = Some(Saving { checks: vec![(dest, place)], done: vec![] });
        self.continue_save();
    }

    fn toast(&mut self, t: String) {
        self.toast = Some((t, Instant::now()));
    }
    fn go(&mut self, p: Page) {
        self.reveal_destination = p == Page::Where;
        self.page = p;
        if p.of_home() {
            self.ensure_draft();
        }
    }
    /// Puts the daily task back into Task Scheduler when it went missing or was switched off.
    fn retask(&mut self) {
        let Some(time) = self.settings.as_ref().map(|s| s.schedule.time.clone()) else { return };
        if self.selftest_close || !self.env.scheduler {
            return;
        }
        match sys::schedule_daily(&time) {
            Ok(()) => {
                self.places = None;
                self.refresh_places();
                self.toast(tr!("ui.v.retask.ok"));
            }
            Err(e) => self.error(tr!("ui.err.task.t"), tr!("sched.err", e)),
        }
    }

    // ---- Restore -------------------------------------------------------------------------
    fn kit(&self) -> Option<String> {
        self.rst_kit.clone().or_else(|| self.own_kit.clone()).or_else(|| self.places.as_ref().and_then(|p| p.kit.as_ref().map(|k| k.0.clone())))
    }
    fn pick_kit(&mut self) {
        let Some(mut p) = rfd::FileDialog::new().set_title(tr!("rst.pick.kit")).pick_folder() else { return };
        if !p.join("files").is_dir() && p.join(KIT_FOLDER).join("files").is_dir() {
            p = p.join(KIT_FOLDER);
        }
        if p.join("files").is_dir() {
            self.rst_kit = Some(p.to_string_lossy().into_owned());
        } else {
            self.error(tr!("ui.rst.nokit.t"), tr!("rst.err.nokit", p.display()));
        }
    }
    fn start_restore(&mut self, dry: bool) {
        let Some(kit) = self.kit() else { return };
        let steps: Vec<String> = restore::STEPS.iter().enumerate().filter(|(i, _)| self.rst_on[*i]).map(|(_, s)| s.to_string()).collect();
        self.start_job(if dry { JobKind::RestoreDry } else { JobKind::Restore }, move |o| {
            restore::run(kit, dry, steps, o);
        });
    }

    // ---- Frame -----------------------------------------------------------------------------
    fn nav(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        ui.spacing_mut().item_spacing.y = sz::S2;
        let home_busy = self.job.as_ref().map(|j| j.kind.on_home()).unwrap_or(false);
        let rst_busy = self.job.as_ref().map(|j| !j.kind.on_home()).unwrap_or(false);
        let mark = match self.verdict().tone {
            Tone::Warn => Some(Tone::Warn),
            Tone::Err => Some(Tone::Err),
            _ => None,
        };
        let items = [(Page::Home, widgets::I_HOME, tr!("ui.nav.home"), mark, home_busy), (Page::Restore, widgets::I_RESTORE, tr!("ui.nav.restore"), None, rst_busy)];
        for (p, icon, label, mark, busy) in items {
            // What / Where / When are pages of Home.
            let on = self.page == p || (p == Page::Home && self.page.of_home());
            if widgets::nav_item(ui, &th, icon, &label, on, mark, busy).clicked() {
                self.go(p);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::nav_item(ui, &th, widgets::I_GEAR, &tr!("ui.nav.settings"), self.page == Page::Settings, None, false).clicked() {
                self.go(Page::Settings);
            }
        });
    }

    fn body(&mut self, ui: &mut egui::Ui) {
        if let Some(e) = self.settings_err.clone() {
            if self.page != Page::Home {
                widgets::banner(ui, &self.th, Tone::Err, &tr!("ui.bad.banner", settings_path().display(), e));
            }
        }
        if let Some(step) = self.wizard {
            self.wizard_body(ui, step);
            return;
        }
        if self.page.of_home() {
            self.ensure_draft();
            if widgets::button(ui, &self.th, Kind::Link, Some(widgets::I_BACK), &tr!("ui.nav.home"), true).clicked() {
                self.go(Page::Home);
            }
        }
        match self.page {
            Page::Home => self.home(ui),
            Page::What => self.what_page(ui),
            Page::Where => self.where_page(ui),
            Page::When => self.when_page(ui),
            Page::Restore => self.restore_page(ui),
            Page::Settings => self.settings_page(ui),
        }
    }

    fn draw_modal(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.modal.take() else { return };
        let th = self.th;
        let fresh = std::mem::replace(&mut self.modal_fresh, false);
        let mut close = false;
        match &mut m {
            Modal::Mark { place, info, found } => {
                let bs = [modal::btn(Kind::Secondary, tr!("wiz.cancel")), modal::btn(Kind::Primary, tr!("ui.mark.do"))];
                let name = place_name(place, self.drive_of(place));
                let r = modal::show(ctx, &th, &tr!("ui.mark.t"), fresh, 0, &bs, |ui| {
                    widgets::card(ui, &th, sz::S16, |ui| {
                        ui.horizontal(|ui| {
                            widgets::glyph(ui, widgets::I_DISK, theme::icons(sz::ICON_LG), th.t2);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                widgets::text(ui, &name, theme::semi(sz::BODY), th.t);
                                if !info.is_empty() {
                                    widgets::text(ui, info, theme::font(sz::BODY), th.t2);
                                }
                            });
                        });
                    });
                    widgets::para(ui, &tr!("ui.mark.why"), th.t);
                    widgets::para(ui, &tr!("ui.mark.what"), th.t2);
                    widgets::text(ui, &Path::new(place.as_str()).join(KIT_FOLDER).join(disk::MARKER).display().to_string(), theme::mono(sz::MONO), th.t);
                    if !found.is_empty() {
                        widgets::para(ui, &tr!("upd.dest.unmarked", found.join(", ")), th.t2);
                    }
                    widgets::para(ui, &tr!("ui.mark.notyours"), th.t2);
                });
                match r {
                    Some(0) => {
                        self.saving = None;
                        close = true;
                    }
                    Some(_) => {
                        let p = place.clone();
                        self.modal = None;
                        self.mark_confirmed(p);
                        return;
                    }
                    None => {}
                }
            }
            Modal::Error { title, text } => {
                let bs = [modal::btn(Kind::Primary, tr!("ui.ok"))];
                if modal::show(ctx, &th, title, fresh, 0, &bs, |ui| widgets::para(ui, text, th.t)).is_some() {
                    close = true;
                }
            }
            Modal::Restore { ack } => {
                let mut bs = vec![modal::btn(Kind::Secondary, tr!("wiz.cancel")), modal::btn(Kind::Danger, tr!("rst.dlg.real"))];
                bs[1].enabled = *ack;
                let on = self.rst_on;
                let r = modal::show(ctx, &th, &tr!("ui.rst.confirm.t"), fresh, 0, &bs, |ui| {
                    widgets::para(ui, &tr!("ui.rst.confirm.s"), th.t);
                    let mut lines = vec![];
                    if on[0] {
                        lines.push(tr!("ui.rst.c.folders"));
                    }
                    if on[1] || on[2] {
                        lines.push(tr!("ui.rst.c.apps"));
                    }
                    if on[3] {
                        lines.push(tr!("ui.rst.c.programs"));
                    }
                    if on[4] || on[5] {
                        lines.push(tr!("ui.rst.c.ext"));
                    }
                    if on[6] || on[7] {
                        lines.push(tr!("ui.rst.c.tasks"));
                    }
                    if on[8] {
                        lines.push(tr!("ui.rst.c.env"));
                    }
                    if on[9] || on[10] {
                        lines.push(tr!("ui.rst.c.optional"));
                    }
                    for l in lines {
                        ui.horizontal_top(|ui| {
                            widgets::glyph(ui, '•', theme::font(sz::BODY), th.t);
                            widgets::para(ui, &l, th.t);
                        });
                    }
                    let ack_title = tr!("ui.rst.ack");
                    let mut row = widgets::Row::new(&ack_title, "");
                    row.lead = widgets::Lead::Check((*ack).into());
                    row.clickable = true;
                    row.wrap = true;
                    if widgets::row(ui, &th, row).clicked() {
                        *ack = !*ack;
                    }
                });
                match r {
                    Some(0) => close = true,
                    Some(_) => {
                        self.modal = None;
                        self.start_restore(false);
                        return;
                    }
                    None => {}
                }
            }
            Modal::Close => {
                let bs = [modal::btn(Kind::Primary, tr!("ui.close.keep")), modal::btn(Kind::DangerOutline, tr!("ui.close.stop"))];
                match modal::show(ctx, &th, &tr!("ui.close.t"), fresh, 0, &bs, |ui| widgets::para(ui, &tr!("ui.close.s"), th.t)) {
                    Some(0) => close = true,
                    Some(_) => {
                        self.stop_job();
                        self.closing = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        close = true;
                    }
                    None => {}
                }
            }
        }
        if !close && self.modal.is_none() {
            self.modal = Some(m);
        }
    }
}

/// "7,3 ТБ" for a disk size.
fn fmt_total(b: u64) -> String {
    crate::lang::fmt_size(b)
}

/// Content column: at most `max` wide, in the middle.
fn column(ui: &mut egui::Ui, max: f32, add: impl FnOnce(&mut egui::Ui)) {
    let w = ui.available_width();
    let cw = (w - sz::S24 * 2.0).min(max).max(sz::COLUMN_MIN);
    let side = ((w - cw) / 2.0).max(0.0);
    ui.horizontal_top(|ui| {
        ui.add_space(side);
        ui.vertical(|ui| {
            ui.set_width(cw);
            ui.spacing_mut().item_spacing.y = sz::S16;
            add(ui);
        });
    });
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = std::fs::remove_file(window_flag());
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.glass {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            self.th.solid.to_normalized_gamma_f32()
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl App {
    /// One frame of the whole window (the tests call it without a window).
    fn frame(&mut self, ctx: &egui::Context) {
        self.poll();
        self.watch_windows_theme();
        // At rest one frame in 1.5 s (to follow the Windows theme); while work runs, ten frames a second
        // for its messages. Animations ask for at most 30 frames a second themselves (widgets::tick).
        let busy = self.job.is_some() || self.scan_rx.is_some();
        ctx.request_repaint_after(Duration::from_millis(if busy { 100 } else { 1500 }));
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused && self.places_at.elapsed() > Duration::from_secs(10) && self.own_kit.is_none() {
            self.refresh_places(); // a disk may have been plugged in meanwhile
        }
        self.focused = focused;
        if self.first_frame {
            self.first_frame = false;
            if self.gfx.after_crash {
                self.toast(tr!("ui.gfx.crash"));
            }
            let page = self.page_arg.clone();
            let fresh_install = self.settings.is_none() && self.settings_err.is_none() && self.own_kit.is_none();
            if self.selftest.is_some() || (fresh_install && (page.is_empty() || page == "wizard")) {
                self.wizard = Some(1);
                self.ensure_draft();
            } else if page == "wizard" {
                self.go(Page::What);
            } else if page == "update" {
                self.start_update();
            } else if page == "check" {
                self.start_check();
            } else if page == "restore" {
                self.go(Page::Restore);
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.job.is_some() && !self.closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.modal.is_none() {
                self.open_modal(Modal::Close);
            }
        }

        let th = self.th;
        if self.glass {
            ctx.layer_painter(egui::LayerId::background()).rect_filled(ctx.screen_rect(), 0.0, th.tint);
        }
        let enabled = self.modal.is_none();
        let bare = self.own_kit.is_some() || self.wizard.is_some();
        if !bare {
            if enabled && self.page.of_home() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.go(Page::Home);
            }
            egui::TopBottomPanel::top("nav")
                .exact_height(sz::NAV_H)
                .show_separator_line(false)
                .frame(egui::Frame::none().fill(th.card).inner_margin(Margin::symmetric(sz::S24, sz::ZERO)))
                .show(ctx, |ui| {
                    let rect = ui.max_rect();
                    ui.painter().hline(rect.x_range().expand(sz::S24), rect.bottom(), Stroke::new(sz::STROKE_HAIRLINE, th.gs));
                    ui.add_enabled_ui(enabled, |ui| ui.horizontal_centered(|ui| self.nav(ui)));
                });
        }
        if self.dirty && self.wizard.is_none() && self.draft.as_ref().is_some_and(|d| d.unchanged()) {
            self.dirty = false;
        }
        let restore_bar = self.wizard.is_none() && self.page == Page::Restore;
        let mut restore_actions = None;
        if self.wizard.is_some() || restore_bar || (self.dirty && (self.page == Page::Home || self.page.of_home())) {
            egui::TopBottomPanel::bottom("foot").show_separator_line(false).frame(egui::Frame::none().fill(th.footbg).inner_margin(Margin::symmetric(sz::S24, sz::S12))).show(
                ctx,
                |ui| {
                    let r = ui.max_rect();
                    ui.painter().hline(r.x_range().expand(sz::S24), r.top() - sz::S12, Stroke::new(sz::STROKE_HAIRLINE, th.gs));
                    if restore_bar {
                        widgets::para(ui, &tr!("ui.rst.safe"), th.t2);
                        // Reserve space now, register the buttons after the steps in Tab order.
                        let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), sz::BTN_H));
                        restore_actions = Some(ui.new_child(egui::UiBuilder::new().max_rect(rect)));
                    } else {
                        ui.add_enabled_ui(enabled, |ui| self.footer(ui));
                    }
                },
            );
        }
        egui::CentralPanel::default().frame(egui::Frame::none()).show(ctx, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                // egui's drag surface is a focusable widget. Keep it for touch scrolling only.
                egui::ScrollArea::vertical().drag_to_scroll(ui.input(|i| i.any_touches())).id_salt((self.page, self.wizard)).auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(sz::S20);
                    let max = sz::CONTENT_MAX_W;
                    column(ui, max, |ui| self.body(ui));
                    ui.add_space(sz::S24);
                });
            });
        });
        if let Some(mut ui) = restore_actions {
            if !enabled {
                ui.disable();
            }
            self.restore_footer(&mut ui);
        }
        self.draw_modal(ctx);
        if let Some((t, at)) = &self.toast {
            // A long notice stays longer.
            if at.elapsed() < Duration::from_millis(if t.chars().count() > 60 { 7000 } else { 2600 }) {
                modal::toast(ctx, &th, t);
                ctx.request_repaint_after(Duration::from_millis(200));
            } else {
                self.toast = None;
            }
        }
    }
}
