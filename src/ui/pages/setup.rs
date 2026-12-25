//! What · Where · When: the pages behind the Home cards and the three wizard steps share the same bodies.
use super::super::theme::sz;
use super::super::theme::{font, semi, Tone};
use super::super::widgets::{self, Chip, DiskCard, Kind, Lead, Row, Tri};
use super::super::{place_name, plural, App};
use crate::settings::GROUPS;
use crate::{lang, sys, tr};
use eframe::egui::{self, Align, Layout};

const DAY_MINUTES: u32 = 24 * 60;
/// The steps of "keep old versions of files", days.
const DAYS: [u32; 7] = [7, 14, 30, 60, 90, 180, 365];

/// The next value of `days` up (step > 0) or down: the nearest one in `DAYS`, so a hand-written number
/// in between also works.
pub(in super::super) fn step_days(days: u32, step: i32) -> u32 {
    let i = DAYS.iter().position(|d| *d >= days).unwrap_or(DAYS.len() - 1) as i32;
    let j = if step < 0 {
        i - 1
    } else if DAYS[i as usize] == days {
        i + 1
    } else {
        i
    };
    DAYS[j.clamp(0, DAYS.len() as i32 - 1) as usize]
}

/// The place is the whole disk `root` (not a folder on it).
fn is_disk(place: &str, root: &str) -> bool {
    let p = place.trim();
    p.len() <= 3 && sys::root_of(p).map(|r| r.eq_ignore_ascii_case(root)).unwrap_or(false)
}

impl App {
    fn hhmm(&self) -> String {
        let m = self.draft.as_ref().map(|d| d.minutes).unwrap_or(780);
        format!("{:02}:{:02}", m / 60, m % 60)
    }
    /// How many things are ticked and how big they are.
    fn picked(&self) -> (usize, u64) {
        let Some(d) = &self.draft else { return (0, 0) };
        let on = d.rows.iter().enumerate().filter(|(i, r)| r.on && r.enabled && !super::super::covered(&d.rows, *i)).map(|(_, r)| r);
        on.fold((0, 0), |(n, b), r| (n + 1, b + r.bytes))
    }
    fn picked_text(&self) -> String {
        let (n, b) = self.picked();
        if b == 0 {
            return tr!("ui.picked.n", plural(n, "ui.pl.item"));
        }
        tr!("ui.picked", plural(n, "ui.pl.item"), lang::fmt_size(b))
    }
    fn dest_name(&self, p: &str) -> String {
        let p = p.trim();
        match sys::root_of(p) {
            Some(r) if r.trim_end_matches('\\').eq_ignore_ascii_case(p.trim_end_matches('\\')) => place_name(&r, self.drive_of(&r)),
            _ => p.trim_end_matches('\\').to_string(),
        }
    }

    // ---- Menu pages ----------------------------------------------------------------
    pub(in super::super) fn what_page(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        super::head(ui, &th, &tr!("wiz.what"), &tr!("ui.what.s"));
        self.what_body(ui);
    }
    pub(in super::super) fn where_page(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        super::head(ui, &th, &tr!("wiz.where"), "");
        self.where_body(ui);
    }
    pub(in super::super) fn when_page(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        super::head(ui, &th, &tr!("ui.when.t"), "");
        self.when_body(ui, false);
    }
    fn rescan(&mut self) {
        self.last_scan = None;
        if let Some(d) = &mut self.draft {
            d.ready = false;
        }
        self.start_scan();
    }

    // ---- Wizard ----------------------------------------------------------------------
    pub(in super::super) fn wizard_body(&mut self, ui: &mut egui::Ui, step: u8) {
        let th = self.th;
        let names = [tr!("ui.nav.where"), tr!("ui.nav.what"), tr!("ui.nav.when")];
        // The steps on the right take as much room as their names need (circles 24, joins 20, gaps 8),
        // so a longer name never slides under the heading on the left.
        let steps_w: f32 =
            ui.fonts(|f| names.iter().map(|n| f.layout_no_wrap(n.clone(), semi(sz::BODY), th.t).size().x).sum::<f32>()) + 3.0 * sz::S24 + 2.0 * sz::S20 + 6.0 * sz::S8 + sz::S24;
        ui.horizontal_top(|ui| {
            let w = ui.available_width();
            ui.allocate_ui_with_layout(egui::vec2((w - steps_w).max(sz::ROW_MIN), 0.0), Layout::top_down(Align::Min), |ui| {
                if step == 1 {
                    super::head(ui, &th, &tr!("ui.wiz.hello"), &tr!("ui.wiz.hello.s"));
                } else {
                    super::head(ui, &th, &tr!("wiz.title"), &tr!("ui.wiz.later"));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.add_space(sz::S4);
                ui.spacing_mut().item_spacing.x = sz::S8;
                for (i, n) in names.iter().enumerate().rev() {
                    let k = i as u8 + 1;
                    let (fg, bg) = if k == step {
                        (th.onacc, th.acc)
                    } else if k < step {
                        (th.ok, th.okbg)
                    } else {
                        (th.t2, th.ctl)
                    };
                    widgets::text(ui, n, if k == step { semi(sz::BODY) } else { font(sz::BODY) }, if k == step { th.t } else { th.t2 });
                    let (r, _) = ui.allocate_exact_size(egui::vec2(sz::S24, sz::S24), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), sz::S12, bg);
                    if k < step {
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, widgets::I_CHECK, super::super::theme::icons(sz::ICON_XS), fg);
                    } else {
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, k.to_string(), semi(sz::SMALL), fg);
                    }
                    if i > 0 {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(sz::S20, sz::S24), egui::Sense::hover());
                        ui.painter().hline(r.x_range(), r.center().y, egui::Stroke::new(sz::STROKE_HAIRLINE, th.gs));
                    }
                }
            });
        });
        let (t, s) = match step {
            1 => (tr!("wiz.where"), String::new()),
            2 => (tr!("wiz.what"), tr!("ui.wiz.what.s")),
            _ => (tr!("ui.when.t"), tr!("ui.wiz.when.s")),
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = sz::S4;
            widgets::text(ui, &t, semi(sz::H2), th.t);
            if !s.is_empty() {
                widgets::para(ui, &s, th.t2);
            }
        });
        match step {
            1 => self.where_body(ui),
            2 => self.what_body(ui),
            _ => self.when_body(ui, true),
        }
    }

    /// The bottom bar: the wizard's Back / Next / Save, or "unsaved changes" on the menu pages.
    pub(in super::super) fn footer(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let checking = self.busy_saving();
        let save_label = if checking { tr!("ui.saving") } else { tr!("wiz.save") };
        let can_save = !checking && self.settings_err.is_none();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S8;
            if let Some(step) = self.wizard {
                let dest1 = self.draft.as_ref().map(|d| d.dest1.trim().to_string()).unwrap_or_default();
                let left = match step {
                    1 if dest1.is_empty() => tr!("ui.wiz.pick"),
                    1 => {
                        let d2 = self.draft.as_ref().map(|d| d.dest2.trim().to_string()).unwrap_or_default();
                        let mut s = tr!("ui.wiz.picked", self.dest_name(&dest1));
                        if !d2.is_empty() {
                            s = format!("{} + {}", s, self.dest_name(&d2));
                        }
                        s
                    }
                    2 if self.draft.as_ref().map(|d| d.ready).unwrap_or(false) => self.picked_text(),
                    _ => String::new(),
                };
                widgets::text(ui, &left, font(sz::BODY), th.t2);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if step < 3 {
                        let ok = step != 1 || !dest1.is_empty();
                        if widgets::button(ui, &th, Kind::Primary, None, &tr!("ui.next"), ok).clicked() {
                            self.wizard = Some(step + 1);
                        }
                    } else if widgets::button(ui, &th, Kind::Primary, None, &save_label, can_save).clicked() {
                        self.save();
                    }
                    if step > 1 && widgets::button(ui, &th, Kind::Secondary, None, &tr!("ui.back"), !checking).clicked() {
                        self.wizard = Some(step - 1);
                    }
                });
            } else {
                widgets::glyph(ui, widgets::I_INFO, super::super::theme::icons(sz::ICON), th.acct);
                widgets::text(ui, &tr!("ui.unsaved"), font(sz::BODY), th.t);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, &th, Kind::Primary, None, &save_label, can_save).clicked() {
                        self.save();
                    }
                    if widgets::button(ui, &th, Kind::Secondary, None, &tr!("wiz.cancel"), !checking).clicked() {
                        self.revert();
                    }
                });
            }
        });
    }

    // ---- Where -----------------------------------------------------------------------
    fn where_body(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        widgets::para(ui, &tr!("ui.where.hint", crate::settings::KIT_FOLDER), th.t2);
        let Some(p) = &self.places else {
            ui.horizontal(|ui| {
                widgets::spinner(ui, sz::S16, th.acc);
                widgets::text(ui, &tr!("ui.where.looking"), font(sz::BODY), th.t2);
            });
            return;
        };
        let drives = p.drives.clone();
        let marked = p.marked.clone();
        self.disk_grid(ui, 1, &drives, &marked);
        self.reveal_destination = false;
        let show2 = self.draft.as_ref().map(|d| d.show2 || !d.dest2.trim().is_empty()).unwrap_or(false);
        if show2 {
            ui.horizontal(|ui| {
                widgets::text(ui, &tr!("ui.where.second"), semi(sz::LEAD), th.t);
                widgets::text(ui, &tr!("ui.where.second.s"), font(sz::BODY), th.t2);
            });
            self.disk_grid(ui, 2, &drives, &marked);
        } else if widgets::button(ui, &th, Kind::Secondary, Some(widgets::I_ADD), &tr!("ui.where.add2"), true).clicked() {
            if let Some(d) = &mut self.draft {
                d.show2 = true;
            }
        }
        self.enc_block(ui);
    }

    /// Keys and tokens only to an encrypted disk, and what that means with the disks chosen.
    fn enc_block(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let wizard = self.wizard.is_some();
        let Some(d) = &self.draft else { return };
        let enc_only = d.secrets_enc;
        let mut flip_enc = false;
        widgets::setting_row(ui, &th, widgets::I_LOCK, &tr!("ui.when.enc"), &tr!("ui.when.enc.s"), |ui| {
            if widgets::switch(ui, &th, &tr!("ui.when.enc"), enc_only, true).clicked() {
                flip_enc = true;
            }
        });
        let secret_on = d.rows.iter().any(|r| r.on && r.secret) || (!d.ready && self.settings.as_ref().map(|s| s.items.iter().any(|i| i.enabled && i.secret)).unwrap_or(false));
        let dests: Vec<String> = [&d.dest1, &d.dest2].iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let enc = dests.iter().find(|p| self.drive_of(p).map(|dr| dr.enc).unwrap_or(false)).cloned();
        if secret_on {
            if enc_only {
                match &enc {
                    Some(p) => widgets::banner(ui, &th, Tone::Ok, &tr!("ui.when.enc.ok", self.dest_name(p))),
                    None => {
                        let first = dests.first().map(|p| self.dest_name(p)).unwrap_or_default();
                        widgets::banner(ui, &th, Tone::Warn, &tr!("ui.when.enc.none", first));
                    }
                }
            } else {
                widgets::banner(ui, &th, Tone::Warn, &tr!("ui.when.enc.plain"));
            }
        }
        if flip_enc {
            if let Some(d) = &mut self.draft {
                d.secrets_enc = !d.secrets_enc;
            }
            if !wizard {
                self.dirty = true;
            }
        }
    }

    fn disk_grid(&mut self, ui: &mut egui::Ui, slot: u8, drives: &[sys::Drive], marked: &[String]) {
        let th = self.th;
        let Some(d) = &self.draft else { return };
        let (cur, other) = if slot == 1 { (d.dest1.clone(), d.dest2.clone()) } else { (d.dest2.clone(), d.dest1.clone()) };
        let cards: Vec<(String, DiskCard, bool, bool)> = drives
            .iter()
            .map(|dr| {
                let mut chips: Vec<Chip> = vec![];
                chips.push(widgets::chip(if dr.removable { tr!("ui.disk.ext.c") } else { tr!("ui.disk.int.c") }, Tone::Neutral));
                chips.push(if dr.enc { widgets::chip_i(widgets::I_LOCK, "BitLocker", Tone::Ok) } else { widgets::chip(tr!("ui.disk.noenc.c"), Tone::Neutral) });
                if dr.system {
                    chips.push(widgets::chip(tr!("ui.disk.system"), Tone::Warn));
                }
                if marked.iter().any(|m| m.eq_ignore_ascii_case(&dr.root)) {
                    chips.push(widgets::chip_i(widgets::I_CHECK, tr!("ui.disk.marked"), Tone::Ok));
                }
                let taken = is_disk(&other, &dr.root);
                let note = if taken {
                    Some((tr!("ui.disk.taken"), Tone::Neutral))
                } else if dr.system {
                    Some((tr!("ui.disk.system.note"), Tone::Warn))
                } else {
                    None
                };
                let used = if dr.total > 0 { Some(1.0 - dr.free as f32 / dr.total as f32) } else { None };
                let card = DiskCard { title: place_name(&dr.root, Some(dr)), sub: tr!("ui.disk.free", lang::fmt_size(dr.free), lang::fmt_size(dr.total)), used, chips, note };
                let sel = is_disk(&cur, &dr.root);
                (dr.root.clone(), card, sel, !taken)
            })
            .collect();
        let (cols, w) = widgets::columns(ui.available_width(), sz::DISK_MIN_W, sz::S12, cards.len().max(1));
        let mut clicked: Option<String> = None;
        for chunk in cards.chunks(cols) {
            let h = chunk.iter().map(|c| widgets::disk_card_height(ui, &c.1, w)).fold(0.0, f32::max);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = sz::S12;
                for (root, card, sel, enabled) in chunk {
                    // A click on the chosen disk keeps the folder written in the settings (slot 2: unchoose it).
                    let response = widgets::disk_card(ui, &th, card, w, h, *sel, *enabled);
                    if *sel && slot == 1 && self.reveal_destination {
                        reveal(ui, &response);
                    }
                    if response.clicked() && (slot == 2 || !*sel) {
                        clicked = Some(if *sel { String::new() } else { root.clone() });
                    }
                }
            });
        }
        // A folder chosen with "Other place…" is shown as written (a network place has no card at all).
        let custom = !cur.trim().is_empty() && !cards.iter().any(|c| c.2);
        if custom {
            widgets::card(ui, &th, sz::S4, |ui| {
                let sub = tr!("ui.where.custom");
                let mut r = Row::new(cur.trim(), &sub);
                r.lead = Lead::Icon(widgets::I_FOLDER);
                let free = self.drive_of(&cur).map(|d| tr!("wiz.free", lang::fmt_size(d.free))).unwrap_or_default();
                r.right = free;
                let response = widgets::row(ui, &th, r);
                if slot == 1 && self.reveal_destination {
                    reveal(ui, &response);
                }
            });
        }
        let mut pick = false;
        let mut drop2 = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S16;
            if widgets::button(ui, &th, Kind::Link, Some(widgets::I_FOLDER), &tr!("ui.where.other"), true).clicked() {
                pick = true;
            }
            if slot == 2 && widgets::button(ui, &th, Kind::Link, Some(widgets::I_MINUS), &tr!("ui.where.drop2"), true).clicked() {
                drop2 = true;
            }
        });
        if pick {
            if let Some(f) = rfd::FileDialog::new().set_title(tr!("wiz.pick.dest")).pick_folder() {
                clicked = Some(f.to_string_lossy().into_owned());
            }
        }
        let wizard = self.wizard.is_some();
        let Some(d) = &mut self.draft else { return };
        if drop2 {
            d.dest2.clear();
            d.show2 = false;
            if !wizard {
                self.dirty = true;
            }
            return;
        }
        if let Some(v) = clicked {
            *(if slot == 1 { &mut d.dest1 } else { &mut d.dest2 }) = v;
            if !wizard {
                self.dirty = true;
            }
        }
    }

    // ---- What ------------------------------------------------------------------------
    fn what_body(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let ready = self.draft.as_ref().map(|d| d.ready).unwrap_or(false);
        if !ready {
            if self.scan_failed {
                widgets::banner(ui, &th, Tone::Err, &tr!("wiz.scanfail"));
                if widgets::button(ui, &th, Kind::Secondary, Some(widgets::I_SYNC), &tr!("ui.rescan"), true).clicked() {
                    self.rescan();
                }
                return;
            }
            ui.horizontal(|ui| {
                widgets::spinner(ui, sz::S16, th.acc);
                widgets::text(ui, &self.scan_status, font(sz::BODY), th.t2);
            });
            for _ in 0..5 {
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), sz::S52), egui::Sense::hover());
                let a = if ui.style().animation_time == 0.0 { 0.0 } else { ((ui.input(|i| i.time) * 2.0).sin() * 0.5 + 0.5) as f32 };
                ui.painter().rect_filled(r, egui::Rounding::same(sz::R_CARD), super::super::theme::mix(th.card, th.cardh, a));
            }
            widgets::tick(ui);
            return;
        }
        let wizard = self.wizard.is_some();
        let mut changed = false;
        let mut rescan = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S8;
            let presets = [(0, tr!("ui.what.rec")), (1, tr!("ui.what.all")), (2, tr!("ui.what.none"))];
            for (k, label) in presets {
                if widgets::small_button(ui, &th, Kind::Secondary, None, &label, true).clicked() {
                    if let Some(d) = &mut self.draft {
                        for r in d.rows.iter_mut().filter(|r| r.enabled) {
                            r.on = match k {
                                0 => r.def,
                                1 => true,
                                _ => false,
                            };
                        }
                    }
                    changed = true;
                }
            }
            let txt = self.picked_text();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !wizard && self.scan_rx.is_none() {
                    rescan = widgets::small_button(ui, &th, Kind::Link, Some(widgets::I_SYNC), &tr!("ui.rescan"), true).clicked();
                }
                widgets::text(ui, &txt, font(sz::BODY), th.t2);
            });
        });
        if rescan {
            self.rescan();
            return;
        }
        let mut add: Option<(String, bool)> = None;
        for g in GROUPS.iter().chain(["system"].iter()) {
            let g = g.to_string();
            let Some(d) = &mut self.draft else { return };
            let all: Vec<usize> = d.rows.iter().enumerate().filter(|(_, r)| r.group == g).map(|(i, _)| i).collect();
            // Projects inside ticked personal folders are saved with them: counted in the hint, not listed.
            let idx: Vec<usize> = all.iter().copied().filter(|i| !super::super::covered(&d.rows, *i)).collect();
            let inside: usize = all.iter().filter(|i| !idx.contains(i)).map(|i| d.rows[*i].projects).sum();
            if all.is_empty() && g != "custom" {
                continue;
            }
            let usable: Vec<usize> = idx.iter().copied().filter(|i| d.rows[*i].enabled).collect();
            let on: Vec<usize> = usable.iter().copied().filter(|i| d.rows[*i].on).collect();
            let tri = if on.is_empty() {
                Tri::Off
            } else if on.len() == usable.len() {
                Tri::On
            } else {
                Tri::Mixed
            };
            let size: u64 = on.iter().map(|i| d.rows[*i].bytes).sum();
            let open = self.open.contains(&g);
            let mut toggle_open = false;
            let mut toggle_all = false;
            widgets::card(ui, &th, sz::S4, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.set_min_height(sz::S40);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(sz::S12);
                    if widgets::checkbox(ui, &th, &tr!("ui.what.groupall"), tri, !usable.is_empty()).on_hover_text(tr!("ui.what.groupall")).clicked() {
                        toggle_all = true;
                    }
                    ui.add_space(sz::S4);
                    let title = tr!(&format!("grp.{}", g));
                    let mut right = tr!("ui.what.of", on.len(), idx.len());
                    if size > 0 {
                        right = format!("{}  ·  {}", right, lang::fmt_size(size));
                    }
                    let mut r = Row::new(&title, "");
                    r.lead = Lead::Icon(widgets::group_icon(&g));
                    r.semi = true;
                    r.right = right;
                    r.mono_details = true;
                    r.clickable = true;
                    r.chevron = Some(open);
                    if widgets::row(ui, &th, r).clicked() {
                        toggle_open = true;
                    }
                });
                if open {
                    let hint_key = format!("grp.hint.{}", g);
                    let mut hint = if lang::has(&hint_key) { tr!(&hint_key) } else { String::new() };
                    if inside > 0 {
                        hint = format!("{} {}", hint, tr!("grp.hint.projects.inside", inside)).trim().to_string();
                    }
                    let child_indent = sz::S12 + sz::S24 + sz::S4;
                    if !hint.is_empty() {
                        let area = ui.available_rect_before_wrap();
                        ui.painter().hline((area.left() + child_indent + sz::S12)..=(area.right() - sz::S12), area.top(), egui::Stroke::new(sz::STROKE_HAIRLINE, th.gs));
                        ui.add_space(sz::S4);
                        ui.horizontal(|ui| {
                            ui.add_space(child_indent + sz::S12 + sz::BTN_SM_H);
                            widgets::para(ui, &hint, th.t2);
                        });
                        ui.add_space(sz::S4);
                    }
                    for (index, i) in idx.iter().enumerate() {
                        let row = &d.rows[*i];
                        let mut chips = vec![];
                        if row.secret {
                            chips.push(widgets::chip_i(widgets::I_KEY, tr!("wiz.secret.mark"), Tone::Warn));
                        }
                        if row.gone {
                            chips.push(widgets::chip(tr!("ui.what.gone"), Tone::Warn));
                        }
                        let right = if row.bytes > 0 { format!("{}{}", if row.partial { "≥ " } else { "" }, lang::fmt_size(row.bytes)) } else { String::new() };
                        let mut r = Row::new(&row.title, &row.sub);
                        r.lead = Lead::Check((row.on && row.enabled).into());
                        r.chips = chips;
                        r.right = right;
                        r.mono_details = true;
                        r.enabled = row.enabled;
                        r.clickable = true;
                        r.sep = index > 0 || hint.is_empty();
                        let resp = ui.horizontal(|ui| {
                            ui.add_space(child_indent);
                            widgets::row(ui, &th, r)
                        });
                        if resp.inner.clicked() {
                            d.rows[*i].on = !d.rows[*i].on;
                            changed = true;
                        }
                    }
                    if g == "custom" {
                        ui.add_space(sz::S8);
                        ui.horizontal(|ui| {
                            ui.add_space(child_indent + sz::S12);
                            if widgets::small_button(ui, &th, Kind::Secondary, Some(widgets::I_ADD), &tr!("wiz.add"), true).clicked() {
                                if let Some(f) = rfd::FileDialog::new().set_title(tr!("wiz.pick.folder")).pick_folder() {
                                    add = Some((f.to_string_lossy().into_owned(), false));
                                }
                            }
                            if widgets::small_button(ui, &th, Kind::Secondary, Some(widgets::I_ADD), &tr!("wiz.addinst"), true).clicked() {
                                if let Some(f) = rfd::FileDialog::new().set_title(tr!("wiz.pick.installers")).pick_folder() {
                                    add = Some((f.to_string_lossy().into_owned(), true));
                                }
                            }
                        });
                        ui.add_space(sz::S8);
                    }
                }
            });
            if toggle_all {
                let v = tri != Tri::On;
                for i in &usable {
                    d.rows[*i].on = v;
                }
                changed = true;
            }
            if toggle_open {
                if open {
                    self.open.remove(&g);
                } else {
                    self.open.insert(g.clone());
                }
            }
        }
        if let Some((p, inst)) = add {
            self.add_custom(&p, inst);
            changed = true;
        }
        if changed && !wizard {
            self.dirty = true;
        }
    }

    // ---- When ------------------------------------------------------------------------
    fn when_body(&mut self, ui: &mut egui::Ui, wizard: bool) {
        let th = self.th;
        let Some(d) = &self.draft else { return };
        let (sched, days) = (d.schedule, d.days);
        let hhmm = self.hhmm();
        let mut changed = false;
        let mut step_t = 0;
        let mut flip_sched = false;
        widgets::setting_row(ui, &th, widgets::I_SYNC, &tr!("ui.when.daily"), &tr!("ui.when.daily.s"), |ui| {
            if widgets::switch(ui, &th, &tr!("ui.when.daily"), sched, true).clicked() {
                flip_sched = true;
            }
            step_t = widgets::stepper(ui, &th, &tr!("ui.when.daily"), &hhmm, sched);
        });
        let mut step_d = 0;
        widgets::setting_row(ui, &th, widgets::I_HISTORY, &tr!("ui.set.days"), &tr!("ui.set.days.s"), |ui| {
            step_d = widgets::stepper(ui, &th, &tr!("ui.set.days"), &plural(days as usize, "ui.pl.day"), true);
        });
        let dests: Vec<String> = [&d.dest1, &d.dest2].iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        if wizard && !dests.is_empty() {
            let (n, b) = self.picked();
            let names: Vec<String> = dests.iter().map(|p| self.dest_name(p)).collect();
            let kit = std::path::Path::new(&self.current_place(&dests[0])).join(crate::settings::KIT_FOLDER).display().to_string();
            let lines = [
                (tr!("ui.sum.where"), tr!("ui.sum.where.v", names.join(" + "), kit)),
                (tr!("ui.sum.what"), if b > 0 { tr!("ui.picked", plural(n, "ui.pl.item"), lang::fmt_size(b)) } else { tr!("ui.picked.n", plural(n, "ui.pl.item")) }),
                (tr!("ui.sum.when"), if sched { tr!("ui.sum.when.on", hhmm) } else { tr!("ui.sum.when.off") }),
            ];
            widgets::card(ui, &th, sz::S20, |ui| {
                ui.spacing_mut().item_spacing.y = sz::S8;
                widgets::text(ui, &tr!("ui.sum.t"), semi(sz::LEAD), th.t);
                egui::Grid::new("sum").num_columns(2).spacing([sz::S24, sz::S8]).show(ui, |ui| {
                    for (k, v) in lines {
                        widgets::text(ui, &k, font(sz::BODY), th.t2);
                        ui.add(egui::Label::new(egui::RichText::new(v).font(font(sz::BODY)).color(th.t)).wrap());
                        ui.end_row();
                    }
                });
                widgets::para(ui, &tr!("ui.sum.note", plural(days as usize, "ui.pl.day")), th.t2);
            });
        }
        let Some(d) = &mut self.draft else { return };
        if flip_sched {
            d.schedule = !d.schedule;
            changed = true;
        }
        if step_d != 0 {
            d.days = step_days(d.days, step_d);
            changed = true;
        }
        if step_t != 0 {
            d.minutes = (d.minutes as i32 + step_t * 30).rem_euclid(DAY_MINUTES as i32) as u32;
            changed = true;
        }
        if changed && !wizard {
            self.dirty = true;
        }
    }
}

fn reveal(ui: &egui::Ui, response: &egui::Response) {
    if !ui.clip_rect().contains_rect(response.rect) {
        response.scroll_to_me(Some(egui::Align::Center));
    }
}
