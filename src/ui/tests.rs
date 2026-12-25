//! Tests of the window without a window: egui runs its frames on a bare `Context` (no OpenGL, no video
//! card), and the painted shapes are checked. `Env::headless` keeps every test away from disks, jobs,
//! marker files and Task Scheduler.
use super::pages::home::{verdict_kind, VerdictKind};
use super::*;
use crate::scan::{Found, InvInfo, ScanResult};
use eframe::egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2};
use std::sync::atomic::AtomicUsize;

const SIZES: [Vec2; 3] = [Vec2::new(sz::WIN_MIN_W, sz::WIN_MIN_H), Vec2::new(sz::WIN_W, sz::WIN_H), Vec2::new(1920., 1080.)];
const LANGS: [&str; 2] = ["ru", "en"];

// ---- Setup ------------------------------------------------------------------------------

static RESOLVED: AtomicUsize = AtomicUsize::new(0);

/// Stands in for disk::resolve: the place's name says what it is.
fn fake_resolve(p: &str) -> Place {
    RESOLVED.fetch_add(1, Ordering::SeqCst);
    let l = p.to_lowercase();
    if l.contains("unmarked") {
        Place::Unmarked(vec![])
    } else if l.contains("many") {
        Place::Many(vec![r"E:\".into(), r"F:\".into()])
    } else if l.contains("offline") {
        Place::Offline
    } else {
        Place::Ready(p.to_string())
    }
}

/// A folder of its own in %TEMP%, removed when the test ends.
struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("rk-ui-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settings(dests: &[&str]) -> Settings {
    let mut s = Settings::default();
    s.destinations = dests.iter().map(|d| Dest { path: d.to_string() }).collect();
    s.items = vec![
        Item {
            id: "documents".into(),
            group: "personal".into(),
            title: "Документы".into(),
            path: r"%USERPROFILE%\Documents".into(),
            dest: r"files\documents".into(),
            enabled: true,
            ..Default::default()
        },
        Item {
            id: "custom:C:\\Work\\Проект".into(),
            group: "custom".into(),
            title: "Проект".into(),
            path: r"C:\Work\Проект".into(),
            dest: r"files\folders\Проект".into(),
            enabled: true,
            ..Default::default()
        },
    ];
    s.inventory.programs = true;
    s
}

fn drive(root: &str, label: &str) -> sys::Drive {
    sys::Drive { root: root.into(), label: label.into(), free: 3_200_000_000_000, total: 8_000_000_000_000, removable: true, enc: false, system: false }
}

fn place(configured: &str, place: Place, hours_ago: Option<u64>) -> PlaceInfo {
    let updated = hours_ago.map(|h| SystemTime::now() - Duration::from_secs(h * 3600));
    let root = configured.get(..3).unwrap_or("H:\\").to_string();
    PlaceInfo { configured: configured.into(), place, updated, drive: Some(drive(&root, "Backup")), errors: None }
}

fn places(list: Vec<PlaceInfo>) -> Places {
    Places {
        kit: list.iter().find_map(|p| match &p.place {
            Place::Ready(r) => Some((format!(r"{}\ReinstallKit", r.trim_end_matches('\\')), p.updated)),
            _ => None,
        }),
        list,
        drives: vec![sys::Drive { system: true, enc: true, removable: false, ..drive(r"C:\", "System") }, drive(r"H:\", "Backup"), drive(r"I:\", "Flash")],
        marked: vec![r"H:\".into()],
        task: None,
    }
}

fn scan() -> ScanResult {
    let found = |id: &str, group: &str, title: &str, full: &str, bytes: u64| Found {
        item: Item { id: id.into(), group: group.into(), title: title.into(), path: full.into(), dest: format!(r"files\{}", id), enabled: true, ..Default::default() },
        full: full.into(),
        bytes,
        partial: false,
        def: true,
        count: 1,
        gone: false,
        inside: String::new(),
    };
    ScanResult {
        items: vec![
            found("documents", "personal", "Документы", r"C:\Users\user\Documents", 12_000_000_000),
            found("desktop", "personal", "Рабочий стол", r"C:\Users\user\Desktop", 300_000_000),
            found("vscode", "editors", "Visual Studio Code", r"C:\Users\user\AppData\Roaming\Code\User", 4_000_000),
            found("ssh", "secrets", "SSH keys", r"C:\Users\user\.ssh", 20_000),
        ],
        inventory: vec![
            InvInfo { id: "programs".into(), available: true, def: true, note: String::new() },
            InvInfo { id: "wifi".into(), available: true, def: false, note: String::new() },
            InvInfo { id: "wsl".into(), available: false, def: false, note: "WSL is not installed".into() },
        ],
        drives: vec![],
        elevated: false,
    }
}

fn new_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    theme::setup_fonts(&ctx);
    ctx
}

fn app_with(ctx: &egui::Context, s: Result<Option<Settings>, String>, own_kit: Option<&str>, file: PathBuf) -> App {
    let st = Start {
        args: vec![],
        gfx: Gfx { glass: false, safe: false, after_crash: false },
        hwnd: None,
        settings: s,
        own_kit: own_kit.map(|k| k.to_string()),
        light_sys: true,
        transparency: false,
        env: Env { headless: true, settings_file: file, scheduler: false, resolve: fake_resolve },
    };
    App::with(ctx.clone(), st)
}
fn app(ctx: &egui::Context, s: Option<Settings>) -> App {
    let mut a = app_with(ctx, Ok(s), None, std::env::temp_dir().join("rk-ui-test-never-written.json"));
    a.first_frame = false;
    a
}

// ---- Frames and what they painted --------------------------------------------------------

fn frame(ctx: &egui::Context, a: &mut App, size: Vec2, events: Vec<Event>) -> FullOutput {
    let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, ..Default::default() };
    ctx.run(input, |c| a.frame(c))
}
/// A few frames, so sizes measured in one frame are used in the next.
fn settle(ctx: &egui::Context, a: &mut App, size: Vec2) -> FullOutput {
    frame(ctx, a, size, vec![]);
    frame(ctx, a, size, vec![]);
    frame(ctx, a, size, vec![])
}
fn key(k: Key) -> Vec<Event> {
    vec![
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE },
        Event::Key { key: k, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE },
    ]
}
fn click_at(p: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(p),
        Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
        Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE },
    ]
}

#[derive(Debug, Clone)]
struct Txt {
    text: String,
    rect: Rect,
    clip: Rect,
    elided: bool,
    mono: bool,
}
fn texts(out: &FullOutput) -> Vec<Txt> {
    fn walk(s: &Shape, clip: Rect, v: &mut Vec<Txt>) {
        match s {
            Shape::Vec(list) => list.iter().for_each(|x| walk(x, clip, v)),
            Shape::Text(t) => {
                let mono = t.galley.job.sections.first().map(|s| s.format.font_id.family == egui::FontFamily::Monospace).unwrap_or(false);
                v.push(Txt { text: t.galley.text().to_string(), rect: t.galley.rect.translate(t.pos.to_vec2()), clip, elided: t.galley.elided, mono })
            }
            _ => {}
        }
    }
    let mut v = vec![];
    for c in &out.shapes {
        walk(&c.shape, c.clip_rect, &mut v);
    }
    v
}
fn inside(r: Rect, outer: Rect) -> bool {
    r.min.x >= outer.min.x - 1.0 && r.min.y >= outer.min.y - 1.0 && r.max.x <= outer.max.x + 1.0 && r.max.y <= outer.max.y + 1.0
}
/// The text is painted whole (not cut with "…"), fully visible and inside the window. Returns its rect.
fn visible(out: &FullOutput, screen: Vec2, label: &str, what: &str) -> Rect {
    let all = texts(out);
    let screen = Rect::from_min_size(Pos2::ZERO, screen);
    let found: Vec<&Txt> = all.iter().filter(|t| t.text == label).collect();
    if found.is_empty() {
        let seen: Vec<&str> = all.iter().map(|t| t.text.as_str()).collect();
        panic!("{what}: «{label}» is not painted at {screen:?}; painted: {seen:?}");
    }
    let ok = found.iter().find(|t| !t.elided && inside(t.rect, screen) && inside(t.rect, t.clip));
    assert!(ok.is_some(), "{what}: «{label}» is cut or outside the window at {screen:?}: {found:?}");
    ok.unwrap().rect
}

/// What holds for every screen: egui saw no clashing ids, and no ordinary text runs out of its
/// panel to the right (long paths are cut with "…" on purpose, the log scrolls sideways).
fn general_checks(out: &FullOutput, size: Vec2, what: &str) {
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let all = texts(out);
    assert!(all.len() >= 8, "{what}: almost nothing painted ({} texts)", all.len());
    for t in all {
        assert!(!t.text.contains("Double use of") && !t.text.contains("First use of") && !t.text.contains("Second use of"), "{what}: id clash: {}", t.text);
        let shown = t.rect.intersect(t.clip);
        if t.mono || shown.height() <= 0.0 || shown.width() <= 0.0 {
            continue;
        }
        assert!(
            t.rect.max.x <= t.clip.max.x + 1.0 && t.rect.max.x <= screen.max.x + 1.0,
            "{what} at {size:?}: «{}» runs out to the right ({:?}, clip {:?})",
            t.text,
            t.rect,
            t.clip
        );
    }
}

// ---- Every screen, in both themes, both sizes, both languages ------------------------------

/// One screen: how to get there, then which texts must be visible on it.
struct Screen {
    name: &'static str,
    make: fn(&egui::Context) -> App,
    keys: fn(&App) -> Vec<String>,
}

fn home_with(ctx: &egui::Context, list: Vec<PlaceInfo>) -> App {
    let dests: Vec<String> = list.iter().map(|p| p.configured.clone()).collect();
    let refs: Vec<&str> = dests.iter().map(|s| s.as_str()).collect();
    let mut a = app(ctx, Some(settings(&refs)));
    a.places = Some(places(list));
    a
}
fn home_keys(_: &App) -> Vec<String> {
    vec![tr!("ui.update"), tr!("main.check.h"), tr!("ui.nav.home"), tr!("ui.nav.settings"), tr!("ui.card.where"), tr!("ui.card.when"), tr!("pane.about")]
}
fn running(ctx: &egui::Context, bytes: bool) -> App {
    let mut a = home_with(ctx, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(3))]);
    a.start_update();
    let tx = a.fake_tx.clone().unwrap();
    tx.send(Msg::Line("ПАПКИ".into())).unwrap();
    tx.send(Msg::Line(r"  Документы → H:\ReinstallKit\files\documents".into())).unwrap();
    tx.send(Msg::Progress(2, 5, "Документы".into())).unwrap();
    if bytes {
        tx.send(Msg::Bytes(5_400_000_000, 12_800_000_000)).unwrap();
    }
    a
}
fn finished(ctx: &egui::Context, code: i32) -> App {
    let mut a = running(ctx, true);
    let tx = a.fake_tx.clone().unwrap();
    tx.send(Msg::Line(format!("{} 2", tr!("upd.total")))).unwrap();
    tx.send(Msg::Done(code)).unwrap();
    a.poll();
    a
}
fn wizard(ctx: &egui::Context, step: u8) -> App {
    let mut a = app_with(ctx, Ok(None), None, std::env::temp_dir().join("rk-ui-test-never-written.json"));
    a.last_scan = Some(scan());
    a.places = Some(places(vec![]));
    a.wizard = Some(step);
    a.first_frame = false;
    a.ensure_draft();
    if step > 1 {
        if let Some(d) = &mut a.draft {
            d.dest1 = r"H:\".into();
        }
    }
    a
}
fn editing(ctx: &egui::Context, page: Page) -> App {
    let mut a = home_with(ctx, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(3))]);
    a.last_scan = Some(scan());
    a.go(page);
    a
}
fn restore(ctx: &egui::Context) -> App {
    let mut a = home_with(ctx, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(3))]);
    a.go(Page::Restore);
    a
}
fn restored(ctx: &egui::Context, code: i32) -> App {
    let mut a = restore(ctx);
    a.start_restore(false);
    let tx = a.fake_tx.clone().unwrap();
    for l in ["ПАПКИ", "  [ок]  Документы", "  [!!]  Проект: нет доступа"] {
        tx.send(Msg::Line(l.into())).unwrap();
    }
    tx.send(Msg::Done(code)).unwrap();
    a.poll();
    a
}
fn with_modal(mut a: App, m: Modal) -> App {
    a.open_modal(m);
    a
}

fn screens() -> Vec<Screen> {
    vec![
        Screen {
            name: "home: bad settings",
            make: |c| {
                let mut a = app_with(c, Err("expected value at line 3 column 5".into()), None, std::env::temp_dir().join("x.json"));
                a.first_frame = false;
                a
            },
            keys: |_| vec![tr!("ui.bad.t")],
        },
        Screen { name: "home: not set up", make: |c| app(c, None), keys: |_| vec![tr!("st.none.t"), tr!("main.setup.h")] },
        Screen { name: "home: checking", make: |c| app(c, Some(settings(&[r"H:\"]))), keys: |_| vec![tr!("ui.v.checking")] },
        Screen { name: "home: no places", make: |c| home_with(c, vec![]), keys: |_| vec![tr!("st.none.t")] },
        Screen {
            name: "home: unmarked",
            make: |c| home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(1)), place(r"I:\", Place::Unmarked(vec![]), None)]),
            keys: |_| vec![tr!("ui.v.nomark.t"), tr!("ui.mark.btn")],
        },
        Screen { name: "home: many", make: |c| home_with(c, vec![place(r"H:\", Place::Many(vec![r"E:\".into(), r"F:\".into()]), None)]), keys: |_| vec![tr!("ui.v.nomark.t")] },
        Screen { name: "home: all offline", make: |c| home_with(c, vec![place(r"H:\", Place::Offline, None)]), keys: |_| vec![tr!("ui.v.offline.all.t")] },
        Screen {
            name: "home: one offline",
            make: |c| home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(1)), place(r"I:\", Place::Offline, None)]),
            keys: |_| vec![tr!("ui.v.attention"), tr!("ui.update")],
        },
        Screen { name: "home: stale", make: |c| home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(24 * 5))]), keys: |_| vec![tr!("st.stale.t"), tr!("ui.update")] },
        Screen { name: "home: new", make: |c| home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), None)]), keys: |_| vec![tr!("ui.v.new.t"), tr!("ui.update")] },
        Screen {
            name: "home: last copy had errors",
            make: |c| {
                let mut p = place(r"H:\", Place::Ready(r"H:\".into()), Some(2));
                p.errors = Some("2026-12-05 13:00".into());
                home_with(c, vec![p])
            },
            keys: |_| vec![tr!("ui.v.attention"), tr!("ui.update")],
        },
        Screen {
            name: "home: no task in Task Scheduler",
            make: |c| {
                let mut a = home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]);
                a.places.as_mut().unwrap().task = Some(false);
                a
            },
            keys: |a| {
                // the warning is one painted line: "updated ... But there is no daily task ..."
                let sub = a.verdict().sub;
                assert!(sub.ends_with(&tr!("ui.v.notask")), "{sub}");
                vec![tr!("ui.v.attention"), sub]
            },
        },
        Screen {
            name: "home: ok",
            make: |c| home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2)), place(r"I:\", Place::Ready(r"I:\".into()), Some(3))]),
            keys: home_keys,
        },
        Screen { name: "update running (steps)", make: |c| running(c, false), keys: |_| vec![tr!("ui.run.stop")] },
        Screen { name: "update running (bytes)", make: |c| running(c, true), keys: |_| vec![tr!("ui.run.stop")] },
        Screen {
            name: "update stopping",
            make: |c| {
                let mut a = running(c, true);
                a.stop_job();
                a
            },
            keys: |_| vec![tr!("ui.run.stopping")],
        },
        Screen { name: "update done", make: |c| finished(c, 0), keys: |_| vec![tr!("ui.done")] },
        Screen { name: "update failed", make: |c| finished(c, 1), keys: |_| vec![tr!("ui.done")] },
        Screen { name: "update stopped", make: |c| finished(c, 4), keys: |_| vec![tr!("ui.done")] },
        Screen {
            name: "check result",
            make: |c| {
                let mut a = home_with(c, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]);
                a.start_check();
                let tx = a.fake_tx.clone().unwrap();
                for l in ["ПАПКИ", "  [ок]  Документы", "  [!!]  Проект: папки нет", "        проверьте путь", "АВТОМАТИКА", "  [ок]  Задача в Планировщике"]
                {
                    tx.send(Msg::Line(l.into())).unwrap();
                }
                tx.send(Msg::Done(1)).unwrap();
                a.poll();
                a
            },
            keys: |_| vec![tr!("ui.done")],
        },
        Screen { name: "wizard 1 (where)", make: |c| wizard(c, 1), keys: |_| vec![tr!("ui.next")] },
        Screen { name: "wizard 2 (what)", make: |c| wizard(c, 2), keys: |_| vec![tr!("ui.next"), tr!("ui.back")] },
        Screen { name: "wizard 3 (when)", make: |c| wizard(c, 3), keys: |_| vec![tr!("ui.back")] },
        Screen { name: "what", make: |c| editing(c, Page::What), keys: |_| vec![tr!("wiz.what"), tr!("ui.nav.home")] },
        Screen {
            name: "what (unsaved)",
            make: |c| {
                let mut a = editing(c, Page::What);
                // A real change: the days, so the bar stays whatever rows the screen has.
                let d = a.draft.as_mut().unwrap();
                d.days += 1;
                a.dirty = true;
                a
            },
            keys: |_| vec![tr!("ui.unsaved"), tr!("wiz.cancel")],
        },
        Screen { name: "where", make: |c| editing(c, Page::Where), keys: |_| vec![tr!("wiz.where"), tr!("ui.when.enc")] },
        Screen { name: "when", make: |c| editing(c, Page::When), keys: |_| vec![tr!("ui.when.t"), tr!("ui.set.days")] },
        Screen { name: "restore", make: restore, keys: |_| vec![tr!("rst.dlg.dry"), tr!("ui.rst.real")] },
        Screen {
            name: "restore dry result",
            make: |c| {
                let mut a = restore(c);
                a.start_restore(true);
                let tx = a.fake_tx.clone().unwrap();
                for l in ["Набор: H:\\ReinstallKit", "ПАПКИ", "  Документы → C:\\Users\\user\\Documents", "ПРОГРАММЫ", "  winget install Git.Git"] {
                    tx.send(Msg::Line(l.into())).unwrap();
                }
                tx.send(Msg::Done(0)).unwrap();
                a.poll();
                a
            },
            keys: |_| vec![tr!("ui.close")],
        },
        Screen { name: "restore done", make: |c| restored(c, 0), keys: |_| vec![tr!("ui.rst.done"), tr!("ui.close")] },
        Screen { name: "restore with problems", make: |c| restored(c, 1), keys: |_| vec![tr!("ui.rst.done.warn")] },
        Screen { name: "restore stopped", make: |c| restored(c, 4), keys: |_| vec![tr!("ui.rst.stopped")] },
        Screen {
            name: "restore running",
            make: |c| {
                let mut a = restore(c);
                a.start_restore(false);
                a.fake_tx.clone().unwrap().send(Msg::Progress(1, 4, "Папки".into())).unwrap();
                a
            },
            keys: |_| vec![tr!("ui.run.stop")],
        },
        Screen { name: "kit mode", make: |c| app_with(c, Ok(None), Some(r"H:\ReinstallKit"), std::env::temp_dir().join("x.json")), keys: |_| vec![tr!("rst.dlg.dry")] },
        Screen {
            name: "settings",
            make: |c| {
                let mut a = home_with(c, vec![]);
                a.go(Page::Settings);
                a
            },
            keys: |_| vec![tr!("ui.set.auto"), tr!("ui.set.glass"), "English".into()],
        },
        Screen {
            name: "modal: mark",
            make: |c| with_modal(home_with(c, vec![]), Modal::Mark { place: r"I:\".into(), info: "8 ТБ".into(), found: vec![] }),
            keys: |_| vec![tr!("ui.mark.do"), tr!("wiz.cancel")],
        },
        Screen {
            name: "modal: error",
            make: |c| with_modal(home_with(c, vec![]), Modal::Error { title: tr!("ui.err.save.t"), text: "Access is denied. (os error 5)".into() }),
            keys: |_| vec![tr!("ui.ok")],
        },
        Screen { name: "modal: restore", make: |c| with_modal(restore(c), Modal::Restore { ack: false }), keys: |_| vec![tr!("rst.dlg.real"), tr!("wiz.cancel")] },
        Screen { name: "modal: close", make: |c| with_modal(running(c, true), Modal::Close), keys: |_| vec![tr!("ui.close.keep"), tr!("ui.close.stop")] },
        Screen {
            name: "toast",
            make: |c| {
                let mut a = home_with(c, vec![]);
                a.toast(tr!("ui.gfx.crash"));
                a
            },
            keys: |_| vec![tr!("ui.gfx.crash")],
        },
    ]
}

#[test]
fn every_screen_renders_in_both_themes_sizes_and_languages() {
    let _l = crate::lang::test_lock();
    for lang in LANGS {
        crate::lang::init(lang);
        for sc in screens() {
            let ctx = new_ctx();
            ctx.enable_accesskit();
            let mut a = (sc.make)(&ctx);
            for theme in ["dark", "light"] {
                a.theme_pref = theme.into();
                a.apply_theme();
                assert_eq!(a.th.dark, theme == "dark");
                for size in SIZES {
                    let what = format!("{} [{lang}, {theme}]", sc.name);
                    let out = settle(&ctx, &mut a, size);
                    general_checks(&out, size, &what);
                    for (_, node) in &out.platform_output.accesskit_update.as_ref().unwrap().nodes {
                        if matches!(node.role(), egui::accesskit::Role::Label | egui::accesskit::Role::Button | egui::accesskit::Role::CheckBox | egui::accesskit::Role::Link) {
                            let name = node.name().unwrap_or_default();
                            assert!(!name.trim().is_empty() && !name.chars().any(|c| matches!(c as u32, 0xe000..=0xf8ff)), "{what} {:?} {name:?}", node.role());
                        }
                    }
                    for k in (sc.keys)(&a) {
                        visible(&out, size, &k, &what);
                    }
                }
            }
        }
    }
    crate::lang::init("ru");
}

/// The step names at the top of the wizard (Backup drive, Backup contents, Schedule) sit beside the
/// heading: no other text may be painted over them, whatever their length in either language.
#[test]
fn wizard_steps_do_not_cover_the_heading() {
    let _l = crate::lang::test_lock();
    for lang in LANGS {
        crate::lang::init(lang);
        for step in 1..=3u8 {
            let ctx = new_ctx();
            let mut a = wizard(&ctx, step);
            for size in SIZES {
                let what = format!("wizard {step} [{lang}] at {size:?}");
                let out = settle(&ctx, &mut a, size);
                let all = texts(&out);
                for name in [tr!("ui.nav.where"), tr!("ui.nav.what"), tr!("ui.nav.when")] {
                    let r = visible(&out, size, &name, &what);
                    // the first painting of the name is the step; the same words lower down (the step's title) are not beside it
                    for t in all.iter().filter(|t| t.text != name && t.rect.intersects(r)) {
                        let overlap = t.rect.intersect(r);
                        assert!(overlap.width() < 1.0 || overlap.height() < 1.0, "{what}: «{}» is painted over the step «{name}» ({:?} / {r:?})", t.text, t.rect);
                    }
                }
            }
        }
    }
    crate::lang::init("ru");
}

// ---- Clicks and keys -------------------------------------------------------------------------

#[test]
fn modal_keys_escape_and_enter() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let ctx = new_ctx();
    let size = SIZES[0];

    // Esc closes the error message, but not in the frame that opened it.
    let mut a = with_modal(home_with(&ctx, vec![]), Modal::Error { title: "t".into(), text: "x".into() });
    frame(&ctx, &mut a, size, key(Key::Escape));
    assert!(a.modal.is_some(), "Esc in the opening frame belongs to whatever opened the dialog");
    frame(&ctx, &mut a, size, key(Key::Escape));
    assert!(a.modal.is_none());

    // Enter presses the focused button: OK.
    let mut a = with_modal(home_with(&ctx, vec![]), Modal::Error { title: "t".into(), text: "x".into() });
    frame(&ctx, &mut a, size, vec![]);
    frame(&ctx, &mut a, size, key(Key::Enter));
    assert!(a.modal.is_none(), "Enter closes the message");

    // The marker dialog starts on "Cancel": Enter cancels and marks nothing.
    let mut a = home_with(&ctx, vec![]);
    a.saving = Some(Saving { checks: vec![(r"I:\unmarked".into(), Place::Unmarked(vec![]))], done: vec![] });
    a.open_modal(Modal::Mark { place: r"I:\unmarked".into(), info: String::new(), found: vec![] });
    frame(&ctx, &mut a, size, vec![]);
    frame(&ctx, &mut a, size, key(Key::Enter));
    assert!(a.modal.is_none() && a.saving.is_none(), "Enter on the marker dialog cancels the save");

    // Restore confirmation: Esc and Enter both stay on the safe side; nothing starts.
    let mut a = with_modal(restore(&ctx), Modal::Restore { ack: false });
    frame(&ctx, &mut a, size, vec![]);
    frame(&ctx, &mut a, size, key(Key::Enter));
    assert!(a.modal.is_none() && a.job.is_none(), "Enter = Cancel, no restore");
    let mut a = with_modal(restore(&ctx), Modal::Restore { ack: true });
    frame(&ctx, &mut a, size, vec![]);
    frame(&ctx, &mut a, size, key(Key::Escape));
    assert!(a.modal.is_none() && a.job.is_none(), "Esc = Cancel, no restore");

    // "Restore" is greyed out until "I understand" is ticked.
    let mut a = with_modal(restore(&ctx), Modal::Restore { ack: false });
    let out = settle(&ctx, &mut a, size);
    let r = visible(&out, size, &tr!("rst.dlg.real"), "restore dialog");
    frame(&ctx, &mut a, size, click_at(r.center()));
    frame(&ctx, &mut a, size, vec![]);
    assert!(a.job.is_none(), "a greyed-out Restore does nothing");

    // Closing while a job runs: Esc keeps working, "Stop and close" asks the job to stop.
    let mut a = with_modal(running(&ctx, true), Modal::Close);
    frame(&ctx, &mut a, size, vec![]);
    frame(&ctx, &mut a, size, key(Key::Escape));
    assert!(a.modal.is_none() && a.job.as_ref().map(|j| !j.stopping).unwrap_or(false), "Esc = keep working");
    let mut a = with_modal(running(&ctx, true), Modal::Close);
    let out = settle(&ctx, &mut a, size);
    let r = visible(&out, size, &tr!("ui.close.stop"), "close dialog");
    frame(&ctx, &mut a, size, click_at(r.center()));
    assert!(a.closing && a.job.as_ref().map(|j| j.stopping && j.stop.load(Ordering::Relaxed)).unwrap_or(false));
}

#[test]
fn tab_moves_the_focus_and_space_presses() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let ctx = new_ctx();
    let size = SIZES[1];
    let mut a = home_with(&ctx, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]);
    settle(&ctx, &mut a, size);
    // Tab until the focus reaches "Update now", then Space presses it.
    for _ in 0..30 {
        frame(&ctx, &mut a, size, key(Key::Tab));
        if a.job.is_some() {
            break;
        }
        frame(&ctx, &mut a, size, key(Key::Space));
        if a.job.is_some() {
            break;
        }
        // Space on something else (a nav item) may have changed the page: go back home.
        a.page = Page::Home;
    }
    assert!(a.job.as_ref().map(|j| j.kind == JobKind::Update).unwrap_or(false), "Tab reaches Update now and Space presses it");
}

#[test]
fn save_runs_once_on_a_double_click_and_never_touches_the_scheduler() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let dir = TempDir::new("save");
    let file = dir.0.join("settings.json");
    let ctx = new_ctx();
    let mut s = settings(&[r"H:\"]);
    s.schedule.enabled = true;
    let mut a = app_with(&ctx, Ok(Some(s)), None, file.clone());
    a.first_frame = false;
    a.places = Some(places(vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]));
    a.last_scan = Some(scan());
    a.go(Page::When);
    a.dirty = true;
    RESOLVED.store(0, Ordering::SeqCst);
    a.save();
    a.save(); // the second click while the first is still checking the disks
    assert_eq!(RESOLVED.load(Ordering::SeqCst), 1, "one check per place, not two");
    frame(&ctx, &mut a, SIZES[0], vec![]);
    assert!(!a.busy_saving() && !a.dirty, "saved");
    let back = Settings::load(&file).expect("written to the test file");
    assert_eq!(back.dests(), vec![r"H:\".to_string()]);
    // env.scheduler is false here; with it the real window would have registered the task.
    assert!(!a.env.scheduler);

    // An unmarked disk: the dialog comes, and a save while it is open does nothing more.
    let mut a = app_with(&ctx, Ok(Some(settings(&[r"I:\unmarked"]))), None, file.clone());
    a.first_frame = false;
    a.places = Some(places(vec![]));
    a.last_scan = Some(scan());
    a.go(Page::Where);
    RESOLVED.store(0, Ordering::SeqCst);
    a.save();
    frame(&ctx, &mut a, SIZES[0], vec![]);
    assert!(matches!(a.modal, Some(Modal::Mark { .. })));
    a.save();
    assert_eq!(RESOLVED.load(Ordering::SeqCst), 1);

    // Unreadable settings.json is never overwritten.
    std::fs::write(&file, "{ broken").unwrap();
    let mut a = app_with(&ctx, Err("broken".into()), None, file.clone());
    a.first_frame = false;
    a.draft = None;
    a.ensure_draft();
    a.save();
    a.save_pref(|s| s.notify = false);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ broken");
}

#[test]
fn days_of_old_versions_are_saved_from_the_when_page() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let dir = TempDir::new("days");
    let file = dir.0.join("settings.json");
    let ctx = new_ctx();
    let mut a = app_with(&ctx, Ok(Some(settings(&[r"H:\"]))), None, file.clone());
    a.first_frame = false;
    a.places = Some(places(vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]));
    a.last_scan = Some(scan());
    a.go(Page::When);
    let d = a.draft.as_mut().unwrap();
    assert_eq!(d.days, 30);
    d.days = super::pages::step_days_for_test(d.days, 1);
    a.dirty = true;
    a.save();
    frame(&ctx, &mut a, SIZES[0], vec![]);
    assert_eq!(Settings::load(&file).expect("written").keep_versions_days, 60);
}

#[test]
fn a_change_undone_leaves_nothing_to_save() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let ctx = new_ctx();
    let mut a = app_with(&ctx, Ok(Some(settings(&[r"H:\"]))), None, std::path::PathBuf::from("unused.json"));
    a.first_frame = false;
    a.places = Some(places(vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]));
    a.last_scan = Some(scan());
    a.go(Page::When);
    let d = a.draft.as_mut().unwrap();
    d.days = super::pages::step_days_for_test(d.days, 1);
    a.dirty = true;
    frame(&ctx, &mut a, SIZES[0], vec![]);
    assert!(a.dirty, "60 days is a change");
    let d = a.draft.as_mut().unwrap();
    d.days = super::pages::step_days_for_test(d.days, -1);
    frame(&ctx, &mut a, SIZES[0], vec![]);
    assert!(!a.dirty, "back to 30 days: nothing to save");
}

#[test]
fn a_click_on_a_row_ticks_it_once() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let ctx = new_ctx();
    let mut a = editing(&ctx, Page::What);
    a.first_frame = false;
    let out = settle(&ctx, &mut a, SIZES[0]);
    let at = visible(&out, SIZES[0], "Рабочий стол", "what page").center();
    let state = |a: &App| a.draft.as_ref().unwrap().rows.iter().find(|r| r.title == "Рабочий стол").unwrap().on;
    let before = state(&a);
    frame(&ctx, &mut a, SIZES[0], click_at(at));
    settle(&ctx, &mut a, SIZES[0]);
    assert_eq!(state(&a), !before, "one click flips the row once");
    assert!(a.dirty);
    // As in the real window: the press and the release come in different frames.
    let ev = click_at(at);
    frame(&ctx, &mut a, SIZES[0], ev[..2].to_vec());
    frame(&ctx, &mut a, SIZES[0], vec![]);
    frame(&ctx, &mut a, SIZES[0], ev[2..].to_vec());
    settle(&ctx, &mut a, SIZES[0]);
    assert_eq!(state(&a), before, "the second click flips it back, once");
}

#[test]
fn rk_no_scheduler_switches_the_scheduler_off() {
    assert!(scheduler_allowed(None));
    assert!(scheduler_allowed(Some("0")));
    assert!(scheduler_allowed(Some("")));
    assert!(!scheduler_allowed(Some("1")));
    assert!(!scheduler_allowed(Some(" 1 ")));
}

// ---- Logic -----------------------------------------------------------------------------------

#[test]
fn projects_inside_a_personal_folder_follow_that_folder() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let mut sc = scan();
    let mut p = sc.items[0].clone();
    p.item = Item {
        id: r"proj:C:\Users\user\Documents\Code".into(),
        group: "projects".into(),
        title: "Code".into(),
        path: r"C:\Users\user\Documents\Code".into(),
        dest: r"files\projects\Code".into(),
        enabled: true,
        ..Default::default()
    };
    p.full = r"C:\Users\user\Documents\Code".into();
    p.inside = "documents".into();
    sc.items.push(p);
    let pi = sc.items.len() - 1;
    let docs = 0;

    // First run: Documents is ticked by default, so the project is covered: not listed, not saved twice.
    let mut rows = build_rows(&sc, None);
    assert!(rows[docs].on && rows[pi].on);
    assert!(covered(&rows, pi), "hidden while Documents is ticked");
    // Documents unticked: the project shows up again, still ticked, and is saved on its own.
    rows[docs].on = false;
    assert!(!covered(&rows, pi), "listed once Documents is unticked");

    // Saved settings with Documents on: the project had no state of its own and gets the default.
    let s = settings(&[r"H:\"]);
    let rows = build_rows(&sc, Some(&s));
    assert!(rows[pi].on && covered(&rows, pi));
    // Saved settings without Documents and without the project: the user's choice stays.
    let mut s2 = settings(&[r"H:\"]);
    s2.items.retain(|i| i.id != "documents");
    let rows = build_rows(&sc, Some(&s2));
    assert!(!rows[pi].on && !covered(&rows, pi));
}

#[test]
fn theme_choice() {
    assert!(!is_dark("light", false));
    assert!(is_dark("dark", true));
    assert!(is_dark("auto", false));
    assert!(!is_dark("auto", true));
    assert!(!is_dark("", true), "unknown = auto");
    let ctx = egui::Context::default();
    let mut a = app(&ctx, None);
    for (pref, light, dark) in [("auto", true, false), ("auto", false, true), ("light", false, false), ("dark", true, true)] {
        a.theme_pref = pref.into();
        a.light_sys = light;
        a.apply_theme();
        assert_eq!(a.th.dark, dark, "{pref} with Windows light = {light}");
        assert_eq!(ctx.style().visuals.dark_mode, dark);
    }
}

#[test]
fn verdict_is_the_worst_of_all_places() {
    let now = SystemTime::now();
    let h = |n: u64| Some(now - Duration::from_secs(n * 3600));
    let ready = Place::Ready(r"H:\".into());
    let ready2 = Place::Ready(r"I:\".into());
    let off = Place::Offline;
    let unm = Place::Unmarked(vec![]);
    let many = Place::Many(vec![]);
    let k = |list: &[(&Place, Option<SystemTime>)]| verdict_kind(false, true, Some(list), now);
    assert_eq!(verdict_kind(true, true, Some(&[(&ready, h(1))]), now), VerdictKind::BadSettings);
    assert_eq!(verdict_kind(false, false, None, now), VerdictKind::NotSet);
    assert_eq!(verdict_kind(false, true, None, now), VerdictKind::Checking);
    assert_eq!(k(&[]), VerdictKind::NoDest);
    assert_eq!(k(&[(&ready, h(1))]), VerdictKind::Ok);
    assert_eq!(k(&[(&ready, h(1)), (&ready2, h(5))]), VerdictKind::Ok);
    assert_eq!(k(&[(&ready, None)]), VerdictKind::New);
    assert_eq!(k(&[(&ready, h(1)), (&ready2, h(24 * 3))]), VerdictKind::Stale(1));
    assert_eq!(k(&[(&ready, h(24 * 3)), (&ready2, None)]), VerdictKind::Stale(0), "old beats never made");
    assert_eq!(k(&[(&ready, h(1)), (&off, None)]), VerdictKind::Offline(1));
    assert_eq!(k(&[(&ready, h(24 * 3)), (&off, None)]), VerdictKind::Offline(1), "not connected beats old");
    assert_eq!(k(&[(&off, None), (&off, None)]), VerdictKind::AllOffline);
    assert_eq!(k(&[(&ready, h(1)), (&many, None)]), VerdictKind::Many(1));
    assert_eq!(k(&[(&off, None), (&many, None), (&unm, None)]), VerdictKind::Unmarked(2), "no marker is the worst");
}

#[test]
fn safe_graphics() {
    let s_plain = Settings::default();
    let s_glass = Settings { glass: true, ..Settings::default() };
    let s_safe = Settings { glass: true, safe_graphics: true, ..Settings::default() };
    let args: Vec<String> = vec![];
    let safe_arg = vec!["--safe-gfx".to_string()];
    let input = |args, env_safe, settings, flag| GfxInput { args, env_safe, settings, flag, my_pid: 100, windows_build: 26100, transparency: true };
    let dead = |_| false;
    let alive = |_| true;

    // Default: an ordinary window, no glass, no safe mode.
    let g = gfx_decide(&input(&args, None, Some(&s_plain), None), dead);
    assert!(!g.glass && !g.safe && !g.after_crash);
    // Glass only when asked for, on Windows 11 22H2+, with transparency effects on.
    assert!(gfx_decide(&input(&args, None, Some(&s_glass), None), dead).glass);
    assert!(!gfx_decide(&GfxInput { windows_build: 19045, ..input(&args, None, Some(&s_glass), None) }, dead).glass);
    assert!(!gfx_decide(&GfxInput { transparency: false, ..input(&args, None, Some(&s_glass), None) }, dead).glass);
    // Asked for: the key, the environment variable, the settings field.
    for g in [
        gfx_decide(&input(&safe_arg, None, Some(&s_glass), None), dead),
        gfx_decide(&input(&args, Some("1"), Some(&s_glass), None), dead),
        gfx_decide(&input(&args, None, Some(&s_safe), None), dead),
    ] {
        assert!(g.safe && !g.glass && !g.after_crash);
    }
    assert!(!gfx_decide(&input(&args, Some("0"), Some(&s_glass), None), dead).safe);
    // The window flag left by a process that is gone: the last window did not close properly.
    let g = gfx_decide(&input(&args, None, Some(&s_glass), Some("4242")), dead);
    assert!(g.after_crash && g.safe && !g.glass);
    assert!(gfx_decide(&input(&args, None, None, Some("garbage")), dead).after_crash);
    // ...but not when that window is still open, or when the flag is our own.
    assert!(!gfx_decide(&input(&args, None, Some(&s_glass), Some("4242")), alive).safe);
    assert!(!gfx_decide(&input(&args, None, Some(&s_glass), Some("100")), dead).safe);
    // After a crash the glass setting is switched off for good.
    let mut s = s_glass.clone();
    assert!(glass_off_after_crash(&g, Some(&mut s)) && !s.glass);
    assert!(!glass_off_after_crash(&g, Some(&mut s)), "already off: nothing to save");
    let calm = Gfx { glass: true, safe: false, after_crash: false };
    let mut s = s_glass.clone();
    assert!(!glass_off_after_crash(&calm, Some(&mut s)) && s.glass);
}

#[test]
fn safe_graphics_flag_file_round_trip() {
    // The same steps as run(): the flag is written before the window opens and removed after it closes.
    let dir = TempDir::new("flag");
    let flag = dir.0.join("window.flag");
    let read = || std::fs::read_to_string(&flag).ok();
    let decide = |text: Option<String>| {
        let args: Vec<String> = vec![];
        gfx_decide(&GfxInput { args: &args, env_safe: None, settings: None, flag: text.as_deref(), my_pid: 1, windows_build: 26100, transparency: true }, |_| false)
    };
    assert!(!decide(read()).safe, "first start: no flag");
    std::fs::write(&flag, "777").unwrap(); // a window opened (process 777)...
    assert!(decide(read()).after_crash, "...and was killed: the next start is safe");
    std::fs::remove_file(&flag).unwrap(); // a window that closed properly removes it
    assert!(!decide(read()).safe);
}

#[test]
fn places_names_and_plurals() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    assert_eq!(place_name(r"H:\", Some(&drive(r"H:\", "Backup"))), "Backup (H:)");
    assert_eq!(place_name(r"H:\Copies\", None), r"H:\Copies");
    assert_eq!(plural(1, "ui.pl.day"), format!("1 {}", lang::t("ui.pl.day").split('|').next().unwrap()));
    assert_eq!(plural(22, "ui.pl.day"), format!("22 {}", lang::t("ui.pl.day").split('|').nth(1).unwrap()));
    assert_eq!(plural(11, "ui.pl.day"), format!("11 {}", lang::t("ui.pl.day").split('|').nth(2).unwrap()));
    assert_eq!(cap("ок"), "Ок");
    assert!(pages::is_heading("ПАПКИ") && !pages::is_heading("  [ок]  Документы") && !pages::is_heading("Набор: H:\\"));
}

#[test]
fn escape_leaves_editors_but_dismisses_a_dialog_first() {
    let _l = crate::lang::test_lock();
    for page in [Page::What, Page::When, Page::Where] {
        let ctx = new_ctx();
        let mut a = with_modal(editing(&ctx, page), Modal::Error { title: "Error".into(), text: "Test".into() });
        settle(&ctx, &mut a, SIZES[0]);
        frame(&ctx, &mut a, SIZES[0], key(Key::Escape));
        assert!(a.modal.is_none() && a.page == page);
        frame(&ctx, &mut a, SIZES[0], key(Key::Escape));
        assert!(a.page == Page::Home);
    }
}

#[test]
fn action_references_match_labels() {
    let _l = crate::lang::test_lock();
    for lang in LANGS {
        crate::lang::init(lang);
        for (hint, action) in [
            ("st.none.s", "main.setup.h"),
            ("upd.notconfigured", "main.setup.h"),
            ("upd.dest.nomark", "ui.change"),
            ("chk.dest.nomark", "ui.change"),
            ("ui.v.nodest", "ui.drive.choose"),
            ("chk.task.none", "ui.v.retask"),
            ("ui.rst.safe", "rst.dlg.dry"),
            ("ui.mark.notyours", "wiz.cancel"),
            ("ui.set.theme.s", "ui.set.auto"),
            ("ui.v.errors.s", "main.check.h"),
        ] {
            assert!(tr!(hint).contains(&tr!(action)), "{lang} {hint} {action}");
        }
        for hint in ["ui.v.stale.s", "ui.v.errors.s", "upd.drivers.admin", "chk.dest.never", "ui.sum.when.off", "ui.err.task", "upd.secrets.kept", "ui.card.when.manual"] {
            assert!(tr!(hint).contains(&tr!("ui.update")), "{lang} {hint}");
        }
    }
}

#[test]
fn four_groups_fit_default_window() {
    let _l = crate::lang::test_lock();
    for lang in LANGS {
        crate::lang::init(lang);
        for mode in ["light", "dark"] {
            let ctx = new_ctx();
            let mut a = home_with(&ctx, vec![place(r"H:\", Place::Ready(r"H:\".into()), Some(2))]);
            a.theme_pref = mode.into();
            a.apply_theme();
            a.settings.as_mut().unwrap().items = scan().items.into_iter().map(|f| f.item).collect();
            a.last_scan = Some(scan());
            let out = settle(&ctx, &mut a, SIZES[1]);
            let labels = texts(&out);
            assert!(labels.iter().filter(|t| t.text.contains("Backup (H:)") || t.text.contains(&tr!("ui.v.ok.t"))).all(|t| !t.mono));
            let settings = a.settings.as_ref().unwrap();
            let drive_note = visible(&out, SIZES[1], &tr!(if settings.secrets_only_encrypted { "ui.card.enc.on" } else { "ui.card.enc.off" }), mode);
            let schedule_note = labels.iter().find(|t| t.text == tr!("ui.card.when.keep", plural(settings.keep_versions_days as usize, "ui.pl.day"))).unwrap();
            assert_eq!(drive_note.top(), schedule_note.rect.top());
            for group in ["personal", "editors", "secrets", "system"] {
                visible(&out, SIZES[1], &tr!(&format!("grp.{group}")), mode);
            }
        }
    }
}

#[test]
fn destination_reveal_is_consumed_on_the_first_loaded_frame() {
    let _l = crate::lang::test_lock();
    let ctx = new_ctx();
    let mut a = editing(&ctx, Page::Where);
    a.draft.as_mut().unwrap().dest1.clear();
    settle(&ctx, &mut a, SIZES[0]);
    assert!(!a.reveal_destination);
    a.go(Page::Home);
    a.go(Page::Where);
    assert!(a.reveal_destination);
    a.draft.as_mut().unwrap().dest1 = r"Z:\Archive".into();
    a.places.as_mut().unwrap().drives = ('C'..='T').map(|l| drive(&format!("{l}:\\"), "Backup")).collect();
    let out = settle(&ctx, &mut a, SIZES[0]);
    assert!(!a.reveal_destination);
    visible(&out, SIZES[0], r"Z:\Archive", "custom destination below the fold");
}

#[test]
fn restore_grid_and_contents_toolbar_fit_both_window_sizes() {
    let _l = crate::lang::test_lock();
    for lang in LANGS {
        crate::lang::init(lang);
        assert!(pages::is_heading(&tr!("rst.h.env")));
        for size in &SIZES[..2] {
            let ctx = new_ctx();
            let mut a = restore(&ctx);
            let out = settle(&ctx, &mut a, *size);
            visible(&out, *size, &tr!("ui.rst.safe"), "restore footer");
            let [files, programs, system, extra] = ["mine", "programs", "system", "extra"].map(|key| visible(&out, *size, &tr!(&format!("ui.rst.g.{key}")), "restore grid"));
            assert_eq!(files.top(), programs.top());
            assert_eq!(system.top(), extra.top());
            assert_eq!(files.left(), system.left());
            assert_eq!(programs.left(), extra.left());
            assert!(files.right() < programs.left() && files.bottom() < system.top());
            assert!(!ctx.style().spacing.scroll.floating);
            let mut a = editing(&ctx, Page::What);
            let out = settle(&ctx, &mut a, *size);
            let presets = visible(&out, *size, &tr!("ui.what.rec"), "presets");
            let rescan = visible(&out, *size, &tr!("ui.rescan"), "rescan");
            assert_eq!(presets.center().y, rescan.center().y);
            let parent = visible(&out, *size, &tr!("grp.personal"), "group");
            let child = visible(&out, *size, &tr!("item.documents"), "child");
            assert!(child.left() >= parent.left());
        }
    }
}

#[test]
fn restore_tab_reveals_focused_steps() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    for &size in &SIZES[..2] {
        let ctx = new_ctx();
        ctx.enable_accesskit();
        let mut a = restore(&ctx);
        assert_eq!(crate::restore::STEPS.len(), 11);
        assert!(a.rst_on[..9].iter().all(|x| *x) && !a.rst_on[9] && !a.rst_on[10]);
        settle(&ctx, &mut a, size);
        let mut reached = vec![];
        for i in 0..16 {
            frame(&ctx, &mut a, size, key(Key::Tab));
            for _ in 0..30 {
                frame(&ctx, &mut a, size, vec![]);
            }
            let out = frame(&ctx, &mut a, size, vec![]);
            let tree = out.platform_output.accesskit_update.as_ref().unwrap();
            let node = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
            let name = node.name().unwrap_or_default();
            if i == 2 {
                assert_eq!(name, tr!("ui.nav.settings"));
            }
            if i == 3 {
                assert_eq!(name, tr!("ui.rst.other"));
            }
            for step in crate::restore::STEPS {
                let title = tr!(&format!("ui.rst.step.{step}"));
                if name.starts_with(&title) {
                    visible(&out, size, &title, "Tab focus");
                    let clip = texts(&out).into_iter().find(|t| t.text == title).unwrap().clip;
                    let focused = ctx.memory(|m| m.focused()).unwrap();
                    let rect = ctx.read_response(focused).unwrap().rect;
                    assert!(clip.contains_rect(rect), "{title}: {rect:?} outside {clip:?}");
                    reached.push(step);
                }
            }
        }
        assert_eq!(reached, crate::restore::STEPS);
    }
}

#[test]
fn empty_destinations_offer_drive_selection() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let ctx = new_ctx();
    let mut a = home_with(&ctx, vec![]);
    let size = SIZES[1];
    let out = settle(&ctx, &mut a, size);
    visible(&out, size, &tr!("ui.drive.none"), "empty drive");
    assert!(!texts(&out).iter().any(|t| t.text == tr!("ui.update")));
    let choose = visible(&out, size, &tr!("ui.drive.choose"), "primary action");
    frame(&ctx, &mut a, size, click_at(choose.center()));
    assert!(a.page == Page::Where && a.job.is_none());
}

#[test]
fn settings_release_states_and_links_without_network() {
    use releases::{Release, INSTALLER, PAGE};
    let _lock = crate::lang::test_lock();
    let size = SIZES[1];
    for lang in LANGS {
        crate::lang::init(lang);
        let ctx = new_ctx();
        let mut a = editing(&ctx, Page::Settings);
        let out = settle(&ctx, &mut a, size);
        visible(&out, size, "Русский", "language");
        visible(&out, size, &tr!("ui.release.check"), "idle");
        assert!(matches!(a.release, Release::Idle));

        let (tx, rx) = channel();
        a.release = Release::Checking(rx);
        let out = settle(&ctx, &mut a, size);
        visible(&out, size, &tr!("ui.release.busy"), "disabled");
        visible(&out, size, &tr!("ui.release.checking"), "checking");
        tx.send(Release::UpToDate).unwrap();
        let out = settle(&ctx, &mut a, size);
        visible(&out, size, &tr!("ui.release.current"), "current");

        a.release = Release::Available("1.3.1".into());
        let out = settle(&ctx, &mut a, size);
        visible(&out, size, &tr!("ui.release.available", "1.3.1"), "available");
        let click_link = |a: &mut App, out: &FullOutput, label: &str, url: &str| {
            let pos = visible(out, size, label, "browser action").center();
            let out = frame(&ctx, a, size, click_at(pos));
            assert_eq!(out.platform_output.open_url.unwrap().url, url);
        };
        click_link(&mut a, &out, &tr!("ui.release.download"), INSTALLER);
        click_link(&mut a, &out, &tr!("ui.release.notes"), PAGE);

        a.release = Release::Error;
        let out = settle(&ctx, &mut a, size);
        visible(&out, size, &tr!("ui.release.error"), "error");
        click_link(&mut a, &out, &tr!("ui.release.page"), PAGE);
    }
}

#[test]
fn discovered_is_collapsed_and_opt_in() {
    let _l = crate::lang::test_lock();
    crate::lang::init("ru");
    let ctx = new_ctx();
    let a = app(&ctx, None);
    assert!(!a.open.contains("discovered"));
    assert!(crate::settings::GROUPS.contains(&"discovered"));
    let mut result = scan();
    let f = &mut result.items[0];
    f.item.group = "discovered".into();
    f.item.id = "discovered:sample".into();
    f.def = false;
    f.item.enabled = false;
    assert!(!build_rows(&result, None)[0].on);
    let dir = TempDir::new("discovered");
    let file = dir.0.join("settings.json");
    let mut a = app_with(&ctx, Ok(None), None, file.clone());
    a.last_scan = Some(result.clone());
    a.ensure_draft();
    a.fill_rows();
    a.draft.as_mut().unwrap().rows[0].on = true;
    a.write_settings(vec![]);
    let saved = Settings::load(&file).unwrap();
    let rows = build_rows(&result, Some(&saved));
    assert!(rows[0].on);
    assert_eq!(rows.iter().filter(|r| r.group == "discovered").count(), 1);
    assert_eq!(build_rows(&ScanResult::default(), Some(&saved))[0].group, "discovered");
}
