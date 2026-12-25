//! Home: one verdict for all places (the worst one wins) and three cards, What / Where / When, each
//! with "Change".
use super::super::theme::sz;
use super::super::theme::{font, icons, mono, semi, Tone};
use super::super::widgets::{self, Kind, Lead, Row};
use super::super::{place_name, plural, when, App, JobKind, Modal, Page};
use crate::disk::Place;
use crate::settings::{item_title, settings_path, GROUPS, INV_IDS};
use crate::{lang, tr};
use eframe::egui;
use std::time::{Duration, SystemTime};

const STALE: Duration = Duration::from_secs(2 * 24 * 3600);

pub struct Verdict {
    pub tone: Tone,
    /// None = a spinner (still checking).
    pub icon: Option<char>,
    pub title: String,
    pub sub: String,
    /// A place without the marker: the main button becomes "Mark the disk…".
    pub fix: Option<String>,
    /// The daily task is missing from Task Scheduler: the main button puts it back.
    pub retask: bool,
}

/// Which verdict the home page shows; the place is the index of the one it is about.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum VerdictKind {
    BadSettings,
    NotSet,
    Checking,
    NoDest,
    Unmarked(usize),
    Many(usize),
    AllOffline,
    Offline(usize),
    Stale(usize),
    New,
    Ok,
}

/// The worst state of all places wins: no marker / several markers, then nothing connected, then one
/// not connected, then a copy older than two days, then never made, otherwise all is well.
/// `places`: None while they are being checked; for each place its state and when it was last updated.
pub fn verdict_kind(bad_settings: bool, have_settings: bool, places: Option<&[(&Place, Option<SystemTime>)]>, now: SystemTime) -> VerdictKind {
    if bad_settings {
        return VerdictKind::BadSettings;
    }
    if !have_settings {
        return VerdictKind::NotSet;
    }
    let Some(list) = places else { return VerdictKind::Checking };
    if list.is_empty() {
        return VerdictKind::NoDest;
    }
    if let Some(i) = list.iter().position(|(p, _)| matches!(p, Place::Unmarked(_))) {
        return VerdictKind::Unmarked(i);
    }
    if let Some(i) = list.iter().position(|(p, _)| matches!(p, Place::Many(_))) {
        return VerdictKind::Many(i);
    }
    let ready = |p: &Place| matches!(p, Place::Ready(_));
    if !list.iter().any(|(p, _)| ready(p)) {
        return VerdictKind::AllOffline;
    }
    if let Some(i) = list.iter().position(|(p, _)| **p == Place::Offline) {
        return VerdictKind::Offline(i);
    }
    let old = |t: &Option<SystemTime>| t.map_or(false, |t| now.duration_since(t).unwrap_or_default() > STALE);
    if let Some(i) = list.iter().position(|(p, t)| ready(p) && old(t)) {
        return VerdictKind::Stale(i);
    }
    if list.iter().any(|(p, t)| ready(p) && t.is_none()) {
        return VerdictKind::New;
    }
    VerdictKind::Ok
}

/// One line per place under the verdict.
struct PlaceLine {
    tone: Tone,
    name: String,
    text: String,
    used: Option<f32>,
}

impl App {
    fn place_lines(&self) -> Vec<PlaceLine> {
        let Some(p) = &self.places else { return vec![] };
        let single = p.list.len() == 1;
        p.list
            .iter()
            .map(|i| {
                let name = match &i.place {
                    Place::Ready(path) => place_name(path, i.drive.as_ref()),
                    _ => place_name(&i.configured, i.drive.as_ref()),
                };
                let (tone, text) = match &i.place {
                    Place::Ready(_) => match i.updated {
                        None => (Tone::Neutral, tr!("ui.place.empty")),
                        Some(t) => {
                            let old = SystemTime::now().duration_since(t).unwrap_or_default() > STALE;
                            // With one place the verdict above already says when the kit was updated.
                            let mut s = if single && !old { String::new() } else { tr!("ui.place.updated", when(t)) };
                            if let Some(d) = &i.drive {
                                let free = if d.total > 0 { tr!("ui.disk.free", lang::fmt_size(d.free), lang::fmt_size(d.total)) } else { tr!("wiz.free", lang::fmt_size(d.free)) };
                                s = if s.is_empty() { free } else { format!("{}  ·  {}", s, free) };
                            }
                            (if old { Tone::Warn } else { Tone::Ok }, s)
                        }
                    },
                    Place::Offline => (Tone::Warn, tr!("ui.place.offline")),
                    Place::Unmarked(_) => (Tone::Err, tr!("ui.place.nomark")),
                    Place::Many(found) => (Tone::Err, tr!("ui.place.many", found.join(", "))),
                };
                let used = i.drive.as_ref().filter(|d| d.total > 0).map(|d| 1.0 - d.free as f32 / d.total as f32);
                PlaceLine { tone, name, text, used }
            })
            .collect()
    }

    /// The state of the kit as one verdict: the worst of all places.
    pub fn verdict(&self) -> Verdict {
        let v = |tone, icon: Option<char>, title: String, sub: String| Verdict { tone, icon, title, sub, fix: None, retask: false };
        let now = SystemTime::now();
        let states: Option<Vec<(&Place, Option<SystemTime>)>> = self.places.as_ref().map(|p| p.list.iter().map(|i| (&i.place, i.updated)).collect());
        let kind = verdict_kind(self.settings_err.is_some(), self.settings.is_some(), states.as_deref(), now);
        let list = self.places.as_ref().map(|p| p.list.as_slice()).unwrap_or_default();
        let name = |n: usize| {
            let i = &list[n];
            match &i.place {
                Place::Ready(path) => place_name(path, i.drive.as_ref()),
                _ => place_name(&i.configured, i.drive.as_ref()),
            }
        };
        match kind {
            VerdictKind::BadSettings => {
                let e = self.settings_err.clone().unwrap_or_default();
                v(Tone::Err, Some(widgets::I_ERR), tr!("ui.bad.t"), tr!("ui.bad.s", settings_path().display(), e))
            }
            VerdictKind::NotSet => v(Tone::Acc, Some(widgets::I_INFO), tr!("st.none.t"), tr!("st.none.s")),
            VerdictKind::Checking => v(Tone::Neutral, None, tr!("ui.v.checking"), tr!("ui.v.checking.s")),
            VerdictKind::NoDest => v(Tone::Acc, Some(widgets::I_INFO), tr!("st.none.t"), tr!("ui.v.nodest")),
            VerdictKind::Unmarked(i) => {
                let mut out = v(Tone::Err, Some(widgets::I_ERR), tr!("ui.v.nomark.t"), tr!("ui.v.nomark.s", name(i)));
                out.fix = Some(list[i].configured.clone());
                out
            }
            VerdictKind::Many(i) => {
                let found = if let Place::Many(f) = &list[i].place { f.join(", ") } else { String::new() };
                v(Tone::Err, Some(widgets::I_ERR), tr!("ui.v.nomark.t"), tr!("ui.v.many.s", name(i), found))
            }
            VerdictKind::AllOffline => v(Tone::Warn, Some(widgets::I_WARN), tr!("ui.v.offline.all.t"), tr!("ui.v.offline.all.s")),
            VerdictKind::Offline(i) => v(Tone::Warn, Some(widgets::I_WARN), tr!("ui.v.attention"), tr!("ui.v.offline.s", name(i))),
            VerdictKind::Stale(i) => v(Tone::Warn, Some(widgets::I_WARN), tr!("st.stale.t"), tr!("ui.v.stale.s", name(i), when(list[i].updated.unwrap_or(now)))),
            VerdictKind::New => v(Tone::Acc, Some(widgets::I_INFO), tr!("ui.v.new.t"), tr!("ui.v.new.s")),
            VerdictKind::Ok => {
                let last = list.iter().filter(|i| matches!(i.place, Place::Ready(_))).filter_map(|i| i.updated).min().unwrap_or(now);
                // The last copy somewhere did not go through completely.
                if let Some(n) = list.iter().position(|i| matches!(i.place, Place::Ready(_)) && i.errors.is_some()) {
                    let at = list[n].errors.clone().unwrap_or_default();
                    return v(Tone::Warn, Some(widgets::I_WARN), tr!("ui.v.attention"), tr!("ui.v.errors.s", name(n), at));
                }
                let scheduled = self.settings.as_ref().map_or(false, |s| s.schedule.enabled);
                // The settings say "every day", but there is no such task in Task Scheduler (or it is off).
                if scheduled && self.places.as_ref().and_then(|p| p.task) == Some(false) {
                    let mut out = v(Tone::Warn, Some(widgets::I_WARN), tr!("ui.v.attention"), format!("{}. {}", tr!("ui.v.ok.s", when(last)), tr!("ui.v.notask")));
                    out.retask = true;
                    return out;
                }
                // The schedule itself is on the When card.
                v(Tone::Ok, Some(widgets::I_CHECK), tr!("ui.v.ok.t"), tr!("ui.v.ok.s", when(last)))
            }
        }
    }

    pub(in super::super) fn home(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let running = self.job.as_ref().map(|j| j.kind.on_home()).unwrap_or(false);
        let finished = self.done.as_ref().map(|d| d.kind.on_home()).unwrap_or(false);
        let tone = if running {
            Tone::Acc
        } else if let Some(done) = self.done.as_ref().filter(|d| d.kind.on_home()) {
            if done.kind == JobKind::Check && done.code != 2 {
                if self.log.lines().any(|l| matches!(super::check_line(l), Some((Tone::Warn, _)))) {
                    Tone::Warn
                } else {
                    Tone::Ok
                }
            } else {
                match done.code {
                    0 => Tone::Ok,
                    4 => Tone::Neutral,
                    _ => Tone::Warn,
                }
            }
        } else {
            self.verdict().tone
        };
        let band = super::super::theme::Theme { card: th.tone(tone).1, ..th };
        widgets::card(ui, &band, sz::S20, |ui| {
            ui.spacing_mut().item_spacing.y = sz::S16;
            if running {
                self.hero_running(ui);
            } else if finished {
                self.hero_result(ui);
            } else {
                self.hero_status(ui);
            }
        });
        if self.settings.is_some() {
            // The short cards first: the list of what is saved can be long.
            let mut edit_drive = false;
            let mut edit_schedule = false;
            if ui.available_width() >= sz::SUMMARY_BREAKPOINT {
                widgets::paired_cards(ui, &th, sz::S12, |left, right| {
                    edit_drive = self.where_card(left);
                    edit_schedule = self.when_card(right);
                    let bottom = left.min_rect().bottom().max(right.min_rect().bottom());
                    for side in [&mut *left, &mut *right] {
                        side.spacing_mut().item_spacing.y = sz::S4;
                        side.add_space(bottom - side.min_rect().bottom());
                    }
                    self.summary_note(left, true);
                    self.summary_note(right, false);
                });
            } else {
                edit_drive = widgets::card(ui, &th, sz::S16, |ui| {
                    let edit = self.where_card(ui);
                    self.summary_note(ui, true);
                    edit
                });
                edit_schedule = widgets::card(ui, &th, sz::S16, |ui| {
                    let edit = self.when_card(ui);
                    self.summary_note(ui, false);
                    edit
                });
            }
            if edit_drive {
                self.go(Page::Where);
            }
            if edit_schedule {
                self.go(Page::When);
            }
            self.saved_panel(ui);
        }
    }

    fn hero_head(&self, ui: &mut egui::Ui, tone: Tone, icon: Option<char>, title: &str, sub: &str) {
        let th = self.th;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S20;
            widgets::badge(ui, &th, tone, icon);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = sz::S4;
                ui.add(egui::Label::new(egui::RichText::new(title).font(semi(sz::H1)).color(th.t)).wrap());
                if !sub.is_empty() {
                    widgets::para(ui, sub, th.t2);
                }
            });
        });
    }

    fn hero_status(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let v = self.verdict();
        let no_dest = self.settings.as_ref().is_some_and(|s| s.dests().is_empty());
        let primary = if no_dest {
            tr!("ui.drive.choose")
        } else if v.retask {
            tr!("ui.v.retask")
        } else if v.fix.is_some() {
            tr!("ui.mark.btn")
        } else if self.settings_err.is_some() {
            tr!("ui.openfolder")
        } else if self.settings.is_none() {
            tr!("main.setup.h")
        } else {
            tr!("ui.update")
        };
        let width = |s: &str| widgets::galley(ui, s, semi(sz::BODY), th.t).size().x + sz::S16 * 2.0 + sz::ICON + sz::S8;
        let actions = width(&primary) + if self.settings.is_some() && !no_dest { sz::S8 + width(&tr!("main.check.h")) } else { 0.0 };
        ui.horizontal(|ui| {
            let w = ui.available_width() - actions - sz::S8;
            ui.vertical(|ui| {
                ui.set_width(w);
                self.hero_head(ui, v.tone, v.icon, &v.title, &v.sub);
            });

            ui.spacing_mut().item_spacing.x = sz::S8;
            if no_dest {
                if widgets::button(ui, &th, Kind::Primary, Some(widgets::I_DISK), &primary, true).clicked() {
                    self.go(Page::Where);
                }
            } else if v.retask {
                if widgets::button(ui, &th, Kind::Primary, Some(widgets::I_CLOCK), &tr!("ui.v.retask"), self.job.is_none()).clicked() {
                    self.retask();
                }
            } else if let Some(place) = v.fix.clone() {
                if widgets::button(ui, &th, Kind::Primary, None, &tr!("ui.mark.btn"), true).clicked() {
                    let info = self.drive_info(&place);
                    self.open_modal(Modal::Mark { place, info, found: vec![] });
                }
            } else if self.settings.is_none() && self.settings_err.is_none() {
                if widgets::button(ui, &th, Kind::Primary, None, &tr!("main.setup.h"), true).clicked() {
                    self.wizard = Some(1);
                    self.ensure_draft();
                }
            } else if self.settings_err.is_some() {
                if widgets::button(ui, &th, Kind::Secondary, Some(widgets::I_FOLDER), &tr!("ui.openfolder"), true).clicked() {
                    super::open_folder(&crate::settings::app_dir());
                }
            } else if widgets::button(ui, &th, Kind::Primary, Some(widgets::I_SYNC), &tr!("ui.update"), self.job.is_none()).clicked() {
                self.start_update();
            }
            if !no_dest && self.settings.is_some() && widgets::button(ui, &th, Kind::Secondary, Some(widgets::I_CHECK), &tr!("main.check.h"), self.job.is_none()).clicked() {
                self.start_check();
            }
        });
    }

    fn hero_running(&mut self, ui: &mut egui::Ui) {
        let Some(job) = &self.job else { return };
        let (title, sub) = match (job.kind, job.stopping) {
            (_, true) => (tr!("ui.run.stopping"), tr!("ui.run.stopping.s")),
            (JobKind::Check, _) => (tr!("ui.run.check"), tr!("ui.run.check.s")),
            _ => (tr!("ui.run.update"), tr!("ui.run.update.s")),
        };
        self.hero_head(ui, Tone::Acc, None, &title, &sub);
        self.run_block(ui);
        self.details(ui);
    }

    fn hero_result(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let Some(d) = &self.done else { return };
        let (kind, code) = (d.kind, d.code);
        let sums = self.summary_lines();
        if kind == JobKind::Check && code != 2 {
            self.check_result(ui);
            return;
        }
        let first_line = self.log.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or_default().to_string();
        let (tone, icon, title, sub) = match code {
            0 => (Tone::Ok, widgets::I_CHECK, tr!("ui.res.ok"), if sums.is_empty() { tr!("ui.res.ok.s") } else { sums.join("\n") }),
            4 => (Tone::Neutral, widgets::I_STOP, tr!("ui.res.stopped"), tr!("ui.res.stopped.s")),
            1 => (Tone::Warn, widgets::I_WARN, tr!("ui.res.warn"), sums.join("\n")),
            _ => (Tone::Warn, widgets::I_WARN, tr!("ui.res.notrun"), first_line),
        };
        self.hero_head(ui, tone, Some(icon), &title, &sub);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S8;
            if widgets::button(ui, &th, Kind::Primary, None, &tr!("ui.done"), true).clicked() {
                self.done = None;
            }
            if code == 4 || code == 1 {
                let again = if code == 4 { tr!("ui.res.continue") } else { tr!("ui.res.again") };
                if widgets::button(ui, &th, Kind::Secondary, Some(widgets::I_SYNC), &again, self.job.is_none()).clicked() {
                    self.start_update();
                }
            }
            self.copy_button(ui);
        });
        if self.done.is_some() {
            self.details(ui);
        }
    }

    /// The result of "Check" as a checklist grouped by its headings.
    fn check_result(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let mut groups: Vec<(String, Vec<(Tone, String)>)> = vec![];
        let total = tr!("upd.total");
        for l in self.log.lines() {
            if l.trim().is_empty() || l.trim().starts_with(total.as_str()) {
                continue;
            }
            match super::check_line(l) {
                Some(item) => {
                    if groups.is_empty() {
                        groups.push((String::new(), vec![]));
                    }
                    if let Some(g) = groups.last_mut() {
                        g.1.push(item);
                    }
                }
                None if super::is_heading(l) => groups.push((super::super::cap(&l.trim().to_lowercase()), vec![])),
                None => {
                    if groups.is_empty() {
                        groups.push((String::new(), vec![]));
                    }
                    if let Some(g) = groups.last_mut() {
                        g.1.push((Tone::Neutral, l.trim().to_string()));
                    }
                }
            }
        }
        let bad = groups.iter().flat_map(|g| g.1.iter()).filter(|i| i.0 == Tone::Warn).count();
        let (tone, icon, title) =
            if bad == 0 { (Tone::Ok, widgets::I_CHECK, tr!("ui.chk.ok")) } else { (Tone::Warn, widgets::I_WARN, tr!("ui.chk.bad", plural(bad, "ui.pl.remark"))) };
        self.hero_head(ui, tone, Some(icon), &title, "");
        let (cols, w) = widgets::columns(ui.available_width(), sz::CHECK_COLUMN_MIN, sz::S24, groups.len().max(1));
        for chunk in groups.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = sz::S24;
                for (h, items) in chunk {
                    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = sz::S8;
                        if !h.is_empty() {
                            widgets::text(ui, h, semi(sz::LEAD), th.t);
                        }
                        for (t, s) in items {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = sz::S8;
                                widgets::status_dot(ui, &th, *t);
                                widgets::para(ui, s, if *t == Tone::Neutral { th.t2 } else { th.t });
                            });
                        }
                    });
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S8;
            if widgets::button(ui, &th, Kind::Primary, None, &tr!("ui.done"), true).clicked() {
                self.done = None;
            }
            self.copy_button(ui);
        });
    }

    /// The head of a Home card: its title and "Change" at the right. True when "Change" is pressed.
    fn card_head(&self, ui: &mut egui::Ui, title: &str, icon: char, meta: Option<&str>) -> bool {
        let th = self.th;
        let mut go = false;
        ui.horizontal(|ui| {
            ui.set_min_height(sz::BTN_SM_H);
            widgets::glyph(ui, icon, icons(sz::ICON), th.t2);
            widgets::text(ui, title, semi(sz::LEAD), th.t);
            if let Some(meta) = meta {
                widgets::text(ui, meta, font(sz::SMALL), th.t2);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = widgets::small_button(ui, &th, Kind::Link, None, &tr!("ui.change"), true);
                // Three "Change" links on one page: the screen reader hears which one.
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, tr!("ui.change.of", title)));
                go = r.clicked();
            });
        });
        go
    }

    /// Where: each place with its state, and where keys and tokens may go.
    fn where_card(&self, ui: &mut egui::Ui) -> bool {
        let th = self.th;
        let Some(s) = &self.settings else { return false };
        let dests = s.dests();
        let lines = self.place_lines();
        let title = tr!("ui.card.where");
        ui.spacing_mut().item_spacing.y = sz::S4;
        let go = self.card_head(ui, &title, widgets::I_DISK, None);
        if dests.is_empty() {
            widgets::text(ui, &tr!("ui.drive.none"), semi(sz::H2), th.t);
        } else if lines.is_empty() {
            for d in &dests {
                widgets::text(ui, d, mono(sz::MONO), th.t);
            }
        }
        for l in lines {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = sz::S8;
                widgets::status_dot(ui, &th, l.tone);
                let name = egui::RichText::new(&l.name).font(semi(sz::BODY)).color(th.t);
                ui.add(egui::Label::new(name).truncate());
            });
            if let Some(used) = l.used {
                let label_w = widgets::galley(ui, &l.text, font(sz::SMALL), th.t2).size().x;
                if label_w + sz::MIN_FIELD < ui.available_width() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = sz::S12;
                        let width = ui.available_width() - label_w - sz::S12;
                        ui.allocate_ui(egui::vec2(width, sz::S6), |ui| widgets::progress(ui, &th, Some(used), sz::S6));
                        widgets::text(ui, &l.text, font(sz::SMALL), th.t2);
                    });
                    continue;
                }
                widgets::progress(ui, &th, Some(used), sz::S6);
            }
            widgets::text(ui, &l.text, font(sz::SMALL), th.t2);
        }
        go
    }

    fn when_card(&self, ui: &mut egui::Ui) -> bool {
        let Some(s) = &self.settings else { return false };
        ui.spacing_mut().item_spacing.y = sz::S4;
        let go = self.card_head(ui, &tr!("ui.card.when"), widgets::I_CLOCK, None);
        let sched = if s.schedule.enabled { tr!("ui.card.when.daily", s.schedule.time) } else { tr!("ui.card.when.manual") };
        widgets::text(ui, &sched, semi(sz::H2), self.th.t);
        go
    }

    fn summary_note(&self, ui: &mut egui::Ui, drive: bool) {
        let Some(s) = &self.settings else { return };
        let (icon, note) = if drive {
            (widgets::I_LOCK, tr!(if s.secrets_only_encrypted { "ui.card.enc.on" } else { "ui.card.enc.off" }))
        } else {
            (widgets::I_HISTORY, tr!("ui.card.when.keep", plural(s.keep_versions_days as usize, "ui.pl.day")))
        };
        ui.separator();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S8;
            widgets::glyph(ui, icon, icons(sz::ICON_SM), self.th.t2);
            widgets::text(ui, &note, font(sz::SMALL), self.th.t2);
        });
    }

    fn saved_panel(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let Some(s) = self.settings.clone() else { return };
        let n = s.active_items().len() + INV_IDS.iter().filter(|i| s.inventory.get(i)).count();
        let size: u64 = self
            .last_scan
            .as_ref()
            .map(|sc| sc.items.iter().filter(|f| s.items.iter().any(|i| i.enabled && i.id.eq_ignore_ascii_case(&f.item.id))).map(|f| f.bytes).sum())
            .unwrap_or(0);
        let count = if size > 0 { tr!("ui.card.what.n", plural(n, "ui.pl.item"), lang::fmt_size(size)) } else { plural(n, "ui.pl.item") };
        let title = tr!("pane.about");
        let mut go = false;
        widgets::card(ui, &th, sz::S16, |ui| {
            ui.spacing_mut().item_spacing.y = sz::S4;
            go = self.card_head(ui, &title, widgets::I_LIST, Some(&count));
            let mut groups: Vec<(String, Vec<(String, String)>)> = vec![];
            for g in GROUPS.iter().chain(["system"].iter()) {
                let items: Vec<(String, String)> = if *g == "system" {
                    INV_IDS.iter().filter(|i| s.inventory.get(i)).map(|i| (super::super::cap(&tr!(&format!("inv.{}", i))), tr!(&format!("inv.desc.{}", i)))).collect()
                } else {
                    s.items.iter().filter(|i| i.enabled && i.group == *g).map(|i| (item_title(i), crate::sys::item_path(i))).collect()
                };
                if !items.is_empty() {
                    groups.push((g.to_string(), items));
                }
            }
            for (g, items) in &groups {
                let open = self.home_open.contains(g);
                let names: Vec<&str> = items.iter().take(3).map(|i| i.0.as_str()).collect();
                let mut sub = names.join(", ");
                if items.len() > 3 {
                    sub = tr!("ui.andmore", sub, items.len() - 3);
                }
                let title = tr!(&format!("grp.{}", g));
                let mut r = Row::new(&title, &sub);
                r.lead = Lead::Icon(widgets::group_icon(g));
                r.right = items.len().to_string();
                r.clickable = true;
                r.semi = true;
                r.sep = true;
                r.chevron = Some(open);
                if (g == "secrets" || g == "browsers") && s.secrets_only_encrypted {
                    r.chips.push(widgets::chip_i(widgets::I_LOCK, tr!("ui.chip.enconly"), Tone::Neutral));
                }
                if widgets::row(ui, &th, r).clicked() {
                    if open {
                        self.home_open.remove(g);
                    } else {
                        self.home_open.insert(g.clone());
                    }
                }
                if open {
                    ui.indent(g, |ui| {
                        for (t, p) in items {
                            let mut r = Row::new(t, p);
                            r.lead = Lead::None;
                            widgets::row(ui, &th, r);
                        }
                    });
                }
            }
        });
        if go {
            self.go(Page::What);
        }
    }
}
