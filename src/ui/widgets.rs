//! Shared controls, all painted by hand so both themes look the same: flat sections, buttons, check boxes,
//! switches, segmented choices, steppers, chips, banners, rows, disk cards and the side menu.
//! Every clickable control can be reached with Tab, pressed with Space or Enter and shows a focus ring.
use super::theme::sz;
use super::theme::{font, icons, mono, semi, Theme, Tone};
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align2, Color32, CursorIcon, FontId, Galley, Margin, Pos2, Rect, Response, Rounding, Sense, Stroke, Ui, WidgetInfo, WidgetType,
};
use std::sync::Arc;

// ---- Icons (Segoe Fluent Icons / Segoe MDL2 Assets) ---------------------------------
pub const I_HOME: char = '\u{E80F}';
pub const I_BACK: char = '\u{E72B}';
pub const I_LIST: char = '\u{E8FD}';
pub const I_DISK: char = '\u{EDA2}';
pub const I_CLOCK: char = '\u{E823}';
pub const I_RESTORE: char = '\u{E777}';
pub const I_GEAR: char = '\u{E713}';
pub const I_CHECK: char = '\u{E73E}';
pub const I_WARN: char = '\u{E7BA}';
pub const I_ERR: char = '\u{E711}';
pub const I_INFO: char = '\u{E946}';
pub const I_SYNC: char = '\u{E895}';
pub const I_STOP: char = '\u{E71A}';
pub const I_DOWN: char = '\u{E70D}';
pub const I_RIGHT: char = '\u{E76C}';
pub const I_LOCK: char = '\u{E72E}';
pub const I_COPY: char = '\u{E8C8}';
pub const I_FOLDER: char = '\u{E8B7}';
pub const I_HISTORY: char = '\u{E81C}';
pub const I_ADD: char = '\u{E710}';
pub const I_MINUS: char = '\u{E738}';
pub const I_LAYERS: char = '\u{E81E}';
pub const I_BELL: char = '\u{EA8F}';
pub const I_COLOR: char = '\u{E790}';
pub const I_GLOBE: char = '\u{E774}';
pub const I_KEY: char = '\u{E8D7}';

/// The icon of a group of things to save.
pub fn group_icon(g: &str) -> char {
    match g {
        "personal" => '\u{E77B}',
        "projects" => '\u{E943}',
        "custom" => I_FOLDER,
        "editors" => '\u{E70F}',
        "ai" => '\u{EA80}',
        "make" => '\u{E749}',
        "dev" => '\u{E756}',
        "gaming" => '\u{E7FC}',
        "browsers" => I_GLOBE,
        "secrets" => I_KEY,
        "system" => I_LIST,
        _ => '\u{E71D}',
    }
}

pub fn tone_icon(t: Tone) -> char {
    match t {
        Tone::Ok => I_CHECK,
        Tone::Warn => I_WARN,
        Tone::Err => I_ERR,
        Tone::Acc => I_INFO,
        Tone::Neutral => I_MINUS,
    }
}

// ---- Small helpers ------------------------------------------------------------------
use super::theme::mix;

pub fn galley(ui: &Ui, text: &str, f: FontId, c: Color32) -> Arc<Galley> {
    ui.painter().layout_no_wrap(text.to_owned(), f, c)
}
pub fn galley_wrap(ui: &Ui, text: &str, f: FontId, c: Color32, w: f32) -> Arc<Galley> {
    ui.painter().layout(text.to_owned(), f, c, w.max(sz::S10))
}
/// One line, cut with "…" when longer than `w`.
pub fn galley_cut(ui: &Ui, text: &str, f: FontId, c: Color32, w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), f, c);
    job.wrap.max_width = w.max(sz::S10);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.fonts(|fo| fo.layout_job(job))
}

pub fn focus_ring(ui: &Ui, th: &Theme, resp: &Response, rect: Rect, r: f32) {
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(sz::S3), Rounding::same(r + sz::S3), Stroke::new(sz::STROKE_FOCUS, th.acct));
    }
}
fn hand(ui: &Ui, resp: &Response) {
    if resp.hovered() && resp.sense.click && ui.is_enabled() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}
fn hover_anim(ui: &Ui, resp: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() && resp.sense.click, ui.style().animation_time)
}

/// A label in one of the scale's sizes.
pub fn text(ui: &mut Ui, s: &str, f: FontId, c: Color32) {
    if s.is_empty() {
        return;
    }
    ui.label(egui::RichText::new(s).font(f).color(c));
}
/// An icon that is only a picture: painted, not a label, so the screen reader does not read it.
pub fn glyph(ui: &mut Ui, c: char, f: FontId, color: Color32) {
    let g = ui.painter().layout_no_wrap(c.to_string(), f, color);
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, color);
}
/// A wrapped paragraph.
pub fn para(ui: &mut Ui, s: &str, c: Color32) {
    if s.is_empty() {
        return;
    }
    ui.add(egui::Label::new(egui::RichText::new(s).font(font(sz::BODY)).color(c)).wrap());
}

// ---- Glass ----------------------------------------------------------------------------
/// A flat card (no shadow) for groups of rows.
fn card_frame(th: &Theme, margin: f32) -> egui::Frame {
    egui::Frame::none()
        .fill(th.card)
        .shadow(sz::SHADOW_NONE)
        .stroke(Stroke::new(sz::STROKE_HAIRLINE, th.gs))
        .rounding(Rounding::same(sz::R_CARD))
        .inner_margin(Margin::same(margin))
}

pub fn card<R>(ui: &mut Ui, th: &Theme, margin: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame(th, margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

// ---- Buttons --------------------------------------------------------------------------
/// Measure both sides before painting either frame, including wrapped text.
pub fn paired_cards(ui: &mut Ui, th: &Theme, gap: f32, add: impl FnOnce(&mut Ui, &mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.columns(2, |cols| {
            let mut left = card_frame(th, sz::S12).begin(&mut cols[0]);
            let mut right = card_frame(th, sz::S12).begin(&mut cols[1]);
            for side in [&mut left.content_ui, &mut right.content_ui] {
                side.set_width(side.available_width());
                side.spacing_mut().item_spacing.x = sz::S8;
            }
            add(&mut left.content_ui, &mut right.content_ui);
            let bottom = left.content_ui.min_rect().bottom().max(right.content_ui.min_rect().bottom());
            left.content_ui.expand_to_include_y(bottom);
            right.content_ui.expand_to_include_y(bottom);
            left.end(&mut cols[0]);
            right.end(&mut cols[1]);
        });
    });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    DangerOutline,
    Danger,
    Link,
}

pub fn button(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool) -> Response {
    button_h(ui, th, kind, icon, label, enabled, sz::BTN_H)
}
pub fn small_button(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool) -> Response {
    button_h(ui, th, kind, icon, label, enabled, sz::BTN_SM_H)
}
pub fn button_h(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool, h: f32) -> Response {
    button_sized(ui, th, kind, icon, label, enabled, h, label)
}

/// Reserve space for the longer caption when a button changes state.
pub fn button_sized(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool, h: f32, reserve: &str) -> Response {
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.42 };
    let fg = match kind {
        Kind::Primary => th.onacc,
        Kind::Danger => th.ondan,
        Kind::DangerOutline => th.err,
        Kind::Link => th.acct,
        Kind::Secondary => th.t,
    }
    .gamma_multiply(fade);
    let g = galley(ui, label, semi(sz::BODY), fg);
    let ig = icon.map(|c| galley(ui, &c.to_string(), icons(sz::ICON), fg));
    let pad = if kind == Kind::Link {
        sz::S4
    } else if h < sz::BTN_H {
        sz::S12
    } else {
        sz::S16
    };
    let iw = ig.as_ref().map(|g| g.size().x + sz::S8).unwrap_or(0.0);
    let width = if reserve == label { g.size().x } else { g.size().x.max(galley(ui, reserve, semi(sz::BODY), fg).size().x) };
    let size = vec2(pad * 2.0 + iw + width, h);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let typ = if kind == Kind::Link { WidgetType::Link } else { WidgetType::Button };
    resp.widget_info(|| WidgetInfo::labeled(typ, enabled, label));
    if ui.is_rect_visible(rect) || resp.has_focus() {
        let hov = hover_anim(ui, &resp);
        let press = if resp.is_pointer_button_down_on() { 0.08 } else { 0.0 };
        let p = ui.painter();
        let rr = Rounding::same(sz::R_CONTROL);
        match kind {
            Kind::Primary => {
                p.rect_filled(rect, rr, mix(th.acc, th.t, hov * 0.12 + press).gamma_multiply(fade));
            }
            Kind::Danger => {
                p.rect_filled(rect, rr, mix(th.dan, th.t, hov * 0.12 + press).gamma_multiply(fade));
            }
            Kind::Secondary | Kind::DangerOutline => {
                let to = if kind == Kind::DangerOutline { th.errbg } else { th.ctlh };
                p.rect(rect, rr, mix(th.ctl, to, hov).gamma_multiply(fade), Stroke::new(sz::STROKE_HAIRLINE, mix(th.ctls, th.hover_border, hov).gamma_multiply(fade)));
            }
            Kind::Link => {}
        }
        let mut x = rect.left() + pad + (width - g.size().x) / 2.0;
        if let Some(ig) = ig {
            p.galley(pos2(x, rect.center().y - ig.size().y / 2.0), ig, fg);
            x += iw;
        }
        let ty = rect.center().y - g.size().y / 2.0;
        if kind == Kind::Link && hov > 0.5 {
            p.line_segment([pos2(x, ty + g.size().y - sz::STROKE_HAIRLINE), pos2(x + g.size().x, ty + g.size().y - sz::STROKE_HAIRLINE)], Stroke::new(sz::STROKE_HAIRLINE, fg));
        }
        p.galley(pos2(x, ty), g, fg);
        focus_ring(ui, th, &resp, rect, sz::R_CONTROL);
    }
    hand(ui, &resp);
    resp
}

/// A square icon-only button (used by steppers). `label` is its name for screen readers and its tooltip.
pub fn icon_button(ui: &mut Ui, th: &Theme, icon: char, label: &str, size: f32, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let resp = resp.on_hover_text(label);
    let color = if enabled && ui.is_enabled() { th.t } else { th.disabled };
    let hov = hover_anim(ui, &resp);
    ui.painter().rect_filled(rect.shrink(sz::STROKE_HAIRLINE), Rounding::same(sz::R_INNER), Color32::TRANSPARENT.lerp_to_gamma(th.ctlh, hov));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, icons(sz::ICON_SM), color);
    focus_ring(ui, th, &resp, rect, sz::R_INNER);
    hand(ui, &resp);
    resp
}

// ---- Check box, switch, segmented choice, stepper -------------------------------------------
#[derive(Clone, Copy, PartialEq)]
pub enum Tri {
    Off,
    On,
    Mixed,
}
impl From<bool> for Tri {
    fn from(b: bool) -> Tri {
        if b {
            Tri::On
        } else {
            Tri::Off
        }
    }
}

/// Paints a check box in `rect` (20×20).
pub fn paint_check(ui: &Ui, th: &Theme, rect: Rect, state: Tri, hovered: bool, fade: f32) {
    let p = ui.painter();
    let r = Rounding::same(sz::R_CHECK);
    match state {
        Tri::Off => {
            p.rect_stroke(rect.shrink(sz::STROKE_ICON / 2.0), r, Stroke::new(sz::STROKE_ICON, if hovered { th.t } else { th.t2 }.gamma_multiply(fade)));
        }
        Tri::On | Tri::Mixed => {
            p.rect_filled(rect, r, th.acc.gamma_multiply(fade));
            let c = rect.center();
            let s = Stroke::new(sz::STROKE_FOCUS, th.onacc.gamma_multiply(fade));
            if state == Tri::On {
                p.line_segment([pos2(c.x - sz::S5, c.y + 0.5), pos2(c.x - sz::STROKE_ICON, c.y + sz::S4)], s);
                p.line_segment([pos2(c.x - sz::STROKE_ICON, c.y + sz::S4), pos2(c.x + sz::S5, c.y - sz::CHECK_RISE)], s);
            } else {
                p.line_segment([pos2(c.x - sz::S5, c.y), pos2(c.x + sz::S5, c.y)], s);
            }
        }
    }
}

/// A check box on its own (for "all in this group"). The box is 20×20, the area that takes the click 24×24.
pub fn checkbox(ui: &mut Ui, th: &Theme, label: &str, state: Tri, enabled: bool) -> Response {
    let (hit, resp) = ui.allocate_exact_size(vec2(sz::S24, sz::S24), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, state == Tri::On, label));
    let rect = Rect::from_center_size(hit.center(), vec2(sz::S20, sz::S20));
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.4 };
    paint_check(ui, th, rect, state, resp.hovered(), fade);
    focus_ring(ui, th, &resp, rect, sz::R_CHECK);
    hand(ui, &resp);
    resp
}

/// An on/off switch. The track is 40×20, the area that takes the click 44×28.
pub fn switch(ui: &mut Ui, th: &Theme, label: &str, on: bool, enabled: bool) -> Response {
    let (hit, resp) = ui.allocate_exact_size(vec2(sz::S44, sz::S28), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));
    let rect = Rect::from_center_size(hit.center(), vec2(sz::S40, sz::S20));
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.42 };
    let t = ui.ctx().animate_bool_with_time(resp.id.with("sw"), on, ui.style().animation_time);
    let p = ui.painter();
    let r = Rounding::same(sz::R_SWITCH);
    if on {
        p.rect_filled(rect, r, th.acc.gamma_multiply(fade));
    } else {
        p.rect_stroke(rect.shrink(sz::STROKE_ICON / 2.0), r, Stroke::new(sz::STROKE_ICON, if resp.hovered() { th.t } else { th.t2 }.gamma_multiply(fade)));
    }
    let x = rect.left() + sz::S10 + t * sz::S20;
    p.circle_filled(pos2(x, rect.center().y), sz::DOT_RADIUS, mix(th.t2, th.onacc, t).gamma_multiply(fade));
    focus_ring(ui, th, &resp, rect, sz::R_SWITCH);
    hand(ui, &resp);
    resp
}

/// Options side by side, the chosen one filled. Returns the index clicked.
pub fn segmented(ui: &mut Ui, th: &Theme, options: &[String], chosen: usize) -> Option<usize> {
    let gs: Vec<Arc<Galley>> =
        options.iter().enumerate().map(|(i, o)| galley(ui, o, if i == chosen { semi(sz::BODY) } else { font(sz::BODY) }, if i == chosen { th.onacc } else { th.t })).collect();
    let w: f32 = gs.iter().map(|g| g.size().x + sz::S24).sum::<f32>() + sz::S4;
    // The segments take their ids from this control's own: two controls may offer the same word
    // ("As in Windows" for the theme and for the language).
    let (rect, base) = ui.allocate_exact_size(vec2(w, sz::BTN_H), Sense::hover());
    ui.painter().rect(rect, Rounding::same(sz::R_GROUP), th.ctl, Stroke::new(sz::STROKE_HAIRLINE, th.ctls));
    let mut x = rect.left() + sz::S2;
    let mut out = None;
    for (i, g) in gs.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + sz::S2), vec2(g.size().x + sz::S24, sz::BTN_SM_H));
        let resp = ui.interact(r, base.id.with(("seg", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, i == chosen, &options[i]));
        if i == chosen {
            ui.painter().rect_filled(r, Rounding::same(sz::R_INNER), th.acc);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::same(sz::R_INNER), th.ctlh);
        }
        ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0), g, th.t);
        focus_ring(ui, th, &resp, r, sz::R_INNER);
        hand(ui, &resp);
        if resp.clicked() {
            out = Some(i);
        }
        x += r.width();
    }
    out
}

/// [−] value [+]. Returns −1, 0 or +1. `what` names the setting for the screen reader.
pub fn stepper(ui: &mut Ui, th: &Theme, what: &str, value: &str, enabled: bool) -> i32 {
    let (less, more) = (crate::tr!("ui.step.less", what, value), crate::tr!("ui.step.more", what, value));
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.42 };
    let g = galley(ui, value, semi(sz::BODY), th.t.gamma_multiply(fade));
    let w = sz::S34 * 2.0 + g.size().x.max(sz::S48) + sz::S20;
    let (rect, _) = ui.allocate_exact_size(vec2(w, sz::BTN_H), Sense::hover());
    ui.painter().rect(rect, Rounding::same(sz::R_CONTROL), th.ctl.gamma_multiply(fade), Stroke::new(sz::STROKE_HAIRLINE, th.ctls.gamma_multiply(fade)));
    ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, rect.center().y - g.size().y / 2.0), g, th.t);
    let mut d = 0;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(sz::STROKE_HAIRLINE)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    if icon_button(&mut child, th, I_MINUS, &less, sz::S34, enabled).clicked() {
        d = -1;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(sz::STROKE_HAIRLINE)).layout(egui::Layout::right_to_left(egui::Align::Center)));
    if icon_button(&mut child, th, I_ADD, &more, sz::S34, enabled).clicked() {
        d = 1;
    }
    d
}

// ---- Chips, banners, progress, badges -------------------------------------------------------
#[derive(Clone)]
pub struct Chip {
    pub icon: Option<char>,
    pub text: String,
    pub tone: Tone,
}
pub fn chip(text: impl Into<String>, tone: Tone) -> Chip {
    Chip { icon: None, text: text.into(), tone }
}
pub fn chip_i(icon: char, text: impl Into<String>, tone: Tone) -> Chip {
    Chip { icon: Some(icon), text: text.into(), tone }
}
pub fn chip_width(ui: &Ui, c: &Chip) -> f32 {
    galley(ui, &c.text, font(sz::SMALL), ui.visuals().text_color()).size().x + sz::S16 + if c.icon.is_some() { sz::S16 } else { 0.0 }
}
/// Paints a chip whose top-left corner is `at`; returns its width.
pub fn paint_chip(ui: &Ui, th: &Theme, c: &Chip, at: Pos2) -> f32 {
    let (fg, bg) = th.tone(c.tone);
    let w = chip_width(ui, c);
    let r = Rect::from_min_size(at, vec2(w, sz::S22));
    let p = ui.painter();
    if c.tone == Tone::Neutral {
        p.rect(r, Rounding::same(sz::R_CHIP), th.ctl, Stroke::new(sz::STROKE_HAIRLINE, th.gs));
    } else {
        p.rect_filled(r, Rounding::same(sz::R_CHIP), bg);
    }
    let mut x = r.left() + sz::S8;
    if let Some(i) = c.icon {
        p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, i, icons(sz::ICON_XS), fg);
        x += sz::S16;
    }
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, &c.text, font(sz::SMALL), fg);
    w
}
/// A coloured note: what happened, what it means, what to do.
pub fn banner(ui: &mut Ui, th: &Theme, tone: Tone, text_s: &str) {
    let (fg, bg) = th.tone(tone);
    egui::Frame::none().fill(bg).rounding(Rounding::same(sz::R_CARD)).inner_margin(Margin::symmetric(sz::S16, sz::S12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = sz::S12;
            glyph(ui, tone_icon(tone), icons(sz::ICON), fg);
            para(ui, text_s, th.t);
        });
    });
}

/// `frac` None = not known yet (a moving stripe).
pub fn progress(ui: &mut Ui, th: &Theme, frac: Option<f32>, h: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let p = ui.painter();
    let r = Rounding::same(h / 2.0);
    p.rect_filled(rect, r, th.track);
    match frac {
        Some(f) => {
            let f = ui.ctx().animate_value_with_time(ui.id().with(("bar", rect.top() as i32)), f.clamp(0.0, 1.0), ui.style().animation_time);
            if f > 0.0 {
                p.rect_filled(Rect::from_min_size(rect.min, vec2((rect.width() * f).max(h), h)), r, th.acc);
            }
        }
        None => {
            let t = if ui.style().animation_time == 0.0 { 0.5 } else { (ui.input(|i| i.time) * 0.6).fract() as f32 };
            let w = rect.width() * 0.3;
            let x = rect.left() - w + (rect.width() + w) * t;
            let seg = Rect::from_min_max(pos2(x.max(rect.left()), rect.top()), pos2((x + w).min(rect.right()), rect.bottom()));
            p.rect_filled(seg, r, th.acc);
            tick(ui);
        }
    }
}

/// Asks for the next frame of an animation: at most 30 frames a second, and only while something moves.
pub fn tick(ui: &Ui) {
    if ui.style().animation_time == 0.0 {
        return;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// A turning arc, like egui's spinner but at 30 frames a second.
pub fn spinner(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    spinner_at(ui, rect, color);
}
pub fn spinner_at(ui: &Ui, rect: Rect, color: Color32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    tick(ui);
    let radius = rect.height() / 2.0 - sz::S2;
    let time = if ui.style().animation_time == 0.0 { 1.0 } else { ui.input(|i| i.time) };
    let start = time * std::f64::consts::TAU;
    let end = start + 240f64.to_radians() * time.sin();
    let points: Vec<Pos2> = (0..20)
        .map(|i| {
            let a = start + (end - start) * i as f64 / 20.0;
            rect.center() + radius * vec2(a.cos() as f32, a.sin() as f32)
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(sz::SPINNER_STROKE, color)));
}

/// The round status sign of the status card (56 px): an icon, or a spinner while something runs.
pub fn badge(ui: &mut Ui, th: &Theme, tone: Tone, icon: Option<char>) {
    let (rect, _) = ui.allocate_exact_size(vec2(sz::ICON_LG, sz::BTN_SM_H), Sense::hover());
    let fg = th.tone(tone).0;
    match icon {
        Some(i) => {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, i, icons(sz::ICON_BADGE), if tone == Tone::Neutral { th.t2 } else { fg });
        }
        None => {
            spinner_at(ui, Rect::from_center_size(rect.center(), egui::Vec2::splat(sz::ICON_LG)), fg);
        }
    }
}

/// A small round state sign (22 px) for lists.
pub fn status_dot(ui: &mut Ui, th: &Theme, tone: Tone) {
    let (rect, _) = ui.allocate_exact_size(vec2(sz::S22, sz::S22), Sense::hover());
    paint_status(ui, th, tone, rect.center());
}
pub fn paint_status(ui: &Ui, th: &Theme, tone: Tone, c: Pos2) {
    let (fg, bg) = th.tone(tone);
    let (fg, bg) = if tone == Tone::Neutral { (th.t2, th.ctl) } else { (fg, bg) };
    ui.painter().circle_filled(c, sz::S11, bg);
    ui.painter().text(c, Align2::CENTER_CENTER, tone_icon(tone), icons(sz::ICON_DOT), fg);
}

// ---- Rows -------------------------------------------------------------------------------
pub enum Lead {
    None,
    Check(Tri),
    Icon(char),
}

/// One line of a list: an optional check box / icon / state sign, a title, a grey second line,
/// chips and a right-aligned figure. The whole row is one control.
pub struct Row<'a> {
    pub lead: Lead,
    pub title: &'a str,
    pub sub: &'a str,
    pub chips: Vec<Chip>,
    pub right: String,
    pub enabled: bool,
    pub clickable: bool,
    pub sep: bool,
    pub semi: bool,
    pub wrap: bool,
    pub mono_details: bool,
    pub chevron: Option<bool>,
}
impl<'a> Row<'a> {
    pub fn new(title: &'a str, sub: &'a str) -> Row<'a> {
        Row { lead: Lead::None, title, sub, chips: vec![], right: String::new(), enabled: true, clickable: false, sep: false, semi: false, wrap: false, mono_details: false, chevron: None }
    }
}

pub fn row(ui: &mut Ui, th: &Theme, r: Row) -> Response {
    let w = ui.available_width();
    let fade = if r.enabled { 1.0 } else { 0.55 };
    let lead_w = match r.lead {
        Lead::None => 0.0,
        _ => sz::BTN_SM_H,
    };
    let detail_font = || if r.mono_details { mono(sz::MONO) } else { font(sz::BODY) };
    let right_g = (!r.right.is_empty()).then(|| galley(ui, &r.right, detail_font(), th.t2));
    let chips_w: f32 = r.chips.iter().map(|c| chip_width(ui, c) + sz::S6).sum();
    let chev_w = if r.chevron.is_some() { sz::S24 } else { 0.0 };
    let right_w = right_g.as_ref().map(|g| g.size().x + sz::S12).unwrap_or(0.0) + chips_w + chev_w;
    let text_w = (w - sz::S24 - lead_w - right_w).max(sz::S60);
    let tf = if r.semi { semi(sz::BODY) } else { font(sz::BODY) };
    let tg = if r.wrap { galley_wrap(ui, r.title, tf, th.t.gamma_multiply(fade), text_w) } else { galley_cut(ui, r.title, tf, th.t.gamma_multiply(fade), text_w) };
    let sg = (!r.sub.is_empty()).then(|| {
        if r.wrap {
            galley_wrap(ui, r.sub, detail_font(), th.t2.gamma_multiply(fade), text_w)
        } else {
            galley_cut(ui, r.sub, detail_font(), th.t2.gamma_multiply(fade), text_w)
        }
    });
    let h = (sz::S16 + tg.size().y + sg.as_ref().map(|g| g.size().y).unwrap_or(0.0)).max(sz::S40);
    let sense = if r.clickable && r.enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    if r.clickable {
        let name = if r.sub.is_empty() { r.title.to_string() } else { format!("{}, {}", r.title, r.sub) };
        match &r.lead {
            Lead::Check(st) => resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, r.enabled, *st == Tri::On, &name)),
            _ => resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, r.enabled, &name)),
        }
    }
    if !ui.is_rect_visible(rect) && !resp.has_focus() {
        return resp;
    }
    let hov = hover_anim(ui, &resp);
    let p = ui.painter();
    if r.sep {
        p.line_segment([pos2(rect.left() + sz::S12, rect.top()), pos2(rect.right() - sz::S12, rect.top())], Stroke::new(sz::STROKE_HAIRLINE, th.gs));
    }
    if hov > 0.0 {
        p.rect_filled(rect.shrink2(vec2(sz::ZERO, sz::STROKE_HAIRLINE)), Rounding::same(sz::R_CONTROL), Color32::TRANSPARENT.lerp_to_gamma(th.cardh, hov));
    }
    let mut x = rect.left() + sz::S12;
    let top_line = if r.chevron.is_some() { rect.center().y } else { rect.top() + sz::S8 + tg.size().y / 2.0 };
    match r.lead {
        Lead::None => {}
        Lead::Check(st) => {
            paint_check(ui, th, Rect::from_center_size(pos2(x + sz::S10, top_line), vec2(sz::S20, sz::S20)), st, resp.hovered(), fade);
        }
        Lead::Icon(i) => {
            p.text(pos2(x + sz::S10, top_line), Align2::CENTER_CENTER, i, icons(sz::ICON_ROW), th.t2.gamma_multiply(fade));
        }
    }
    x += lead_w;
    let mut y = rect.top() + sz::S8;
    p.galley(pos2(x, y), tg.clone(), th.t);
    y += tg.size().y;
    if let Some(sg) = sg {
        p.galley(pos2(x, y), sg, th.t2);
    }
    let mut rx = rect.right() - sz::S12;
    if let Some(open) = r.chevron {
        p.text(pos2(rx - sz::S6, top_line), Align2::CENTER_CENTER, if open { I_DOWN } else { I_RIGHT }, icons(sz::ICON_XS), th.t2);
        rx -= chev_w;
    }
    if let Some(g) = right_g {
        rx -= g.size().x;
        p.galley(pos2(rx, top_line - g.size().y / 2.0), g, th.t2);
        rx -= sz::S12;
    }
    for c in r.chips.iter().rev() {
        let cw = chip_width(ui, c);
        rx -= cw;
        paint_chip(ui, th, c, pos2(rx, top_line - sz::S11));
        rx -= sz::S6;
    }
    focus_ring(ui, th, &resp, rect.shrink(sz::S2), sz::R_CONTROL);
    hand(ui, &resp);
    resp
}

/// A wide row with an icon, a title, an explanation and controls on the right (like Windows Settings).
pub fn setting_row(ui: &mut Ui, th: &Theme, icon: char, title: &str, sub: &str, controls: impl FnOnce(&mut Ui)) {
    card(ui, th, sz::S14, |ui| {
        // The height of the text is known only after it is laid out: the last frame's value centres
        // the icon and the controls.
        let id = ui.id().with(("setting_row", title));
        let h = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(sz::BTN_H);
        let mut text_h = 0.0;
        ui.horizontal(|ui| {
            ui.set_min_height(h);
            ui.spacing_mut().item_spacing.x = sz::S12;
            glyph(ui, icon, icons(sz::ICON_LG), th.t2);
            let right = ui.available_width();
            ui.allocate_ui_with_layout(vec2(right, h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = sz::S12;
                controls(ui);
                if sub.is_empty() {
                    let label = egui::RichText::new(title).font(semi(sz::BODY)).color(th.t);
                    text_h = ui
                        .allocate_ui_with_layout(vec2(ui.available_width(), h), egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(label).wrap()))
                        .inner
                        .rect
                        .height();
                    return;
                }
                text_h = ui
                    .with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(egui::RichText::new(title).font(semi(sz::BODY)).color(th.t)).wrap());
                        ui.add(egui::Label::new(egui::RichText::new(sub).font(font(sz::BODY)).color(th.t2)).wrap());
                    })
                    .response
                    .rect
                    .height();
            });
        });
        let want = text_h.max(sz::BTN_H);
        if (want - h).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(id, want));
            ui.ctx().request_repaint();
        }
    });
}

// ---- Side menu, tiles, disk cards --------------------------------------------------------
pub fn nav_item(ui: &mut Ui, th: &Theme, icon: char, label: &str, selected: bool, mark: Option<Tone>, busy: bool) -> Response {
    let fg = if selected { th.acc } else { th.t };
    let g = galley(ui, label, semi(sz::BODY), fg);
    let width = g.size().x + sz::S24 * 2.0 + if busy || mark.is_some() { sz::S20 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, sz::BTN_H), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, label));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect.shrink(sz::S4), sz::R_CONTROL, th.cardh);
    }
    if selected {
        p.hline(rect.x_range(), rect.bottom() - sz::STROKE_TAB / 2.0, Stroke::new(sz::STROKE_TAB, th.acc));
    }
    p.text(pos2(rect.left() + sz::S12, rect.center().y), Align2::LEFT_CENTER, icon, icons(sz::ICON), fg);
    p.galley(pos2(rect.left() + sz::S12 + sz::ICON + sz::S8, rect.center().y - g.size().y / 2.0), g, fg);
    if busy {
        spinner_at(ui, Rect::from_center_size(pos2(rect.right() - sz::S18, rect.center().y), vec2(sz::S14, sz::S14)), th.acc);
    } else if let Some(t) = mark {
        p.circle_filled(pos2(rect.right() - sz::S18, rect.center().y), sz::S4, th.tone(t).0);
    }
    focus_ring(ui, th, &resp, rect, sz::R_CONTROL);
    hand(ui, &resp);
    resp
}

pub struct DiskCard {
    pub title: String,
    pub sub: String,
    pub used: Option<f32>,
    pub chips: Vec<Chip>,
    pub note: Option<(String, Tone)>,
}
fn disk_card_layout(ui: &Ui, c: &DiskCard, w: f32) -> (f32, Vec<(usize, Pos2)>) {
    // Chips flow into lines inside the card.
    let mut pos = vec![];
    let (mut x, mut y) = (0.0, 0.0);
    for (i, ch) in c.chips.iter().enumerate() {
        let cw = galley(ui, &ch.text, font(sz::SMALL), ui.visuals().text_color()).size().x;
        if x > 0.0 && x + cw > w - sz::S16 * 2.0 {
            x = 0.0;
            y += sz::S20;
        }
        pos.push((i, pos2(x, y)));
        x += cw + sz::S12;
    }
    let chips_h = if c.chips.is_empty() { 0.0 } else { y + sz::S22 };
    let note_h = c.note.as_ref().map(|(n, _)| sz::S8 + galley_wrap(ui, n, font(sz::BODY), ui.visuals().text_color(), w - sz::S50).size().y.max(sz::S20)).unwrap_or(0.0);
    (sz::S14 + sz::S40 + sz::S10 + sz::S4 + sz::S12 + chips_h + note_h + sz::S14, pos)
}
pub fn disk_card_height(ui: &Ui, c: &DiskCard, w: f32) -> f32 {
    disk_card_layout(ui, c, w).0
}
pub fn disk_card(ui: &mut Ui, th: &Theme, c: &DiskCard, w: f32, h: f32, selected: bool, enabled: bool) -> Response {
    let (_, chip_pos) = disk_card_layout(ui, c, w);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::RadioButton,
            enabled,
            selected,
            format!("{}, {}, {}", c.title, c.sub, c.chips.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(", ")),
        )
    });
    let fade = if enabled { 1.0 } else { 0.55 };
    let hov = hover_anim(ui, &resp);
    let p = ui.painter();
    let bg = if selected { th.selbg } else { mix(th.card, th.cardh, hov) };
    p.rect(rect, Rounding::same(sz::R_CARD), bg, Stroke::new(if selected { sz::S2 } else { sz::STROKE_HAIRLINE }, if selected { th.acc } else { th.gs }));
    let x = rect.left() + sz::S16;
    let mut y = rect.top() + sz::S14;
    p.text(pos2(x, y + sz::S2), Align2::LEFT_TOP, I_DISK, icons(sz::ICON_LG), th.t2.gamma_multiply(fade));
    let tw = w - sz::S16 * 2.0 - sz::S34 - sz::S28;
    p.galley(pos2(x + sz::S34, y), galley_cut(ui, &c.title, semi(sz::BODY), th.t.gamma_multiply(fade), tw), th.t);
    p.galley(pos2(x + sz::S34, y + sz::S20), galley_cut(ui, &c.sub, font(sz::BODY), th.t2.gamma_multiply(fade), tw), th.t2);
    // radio
    let rc = pos2(rect.right() - sz::S26, y + sz::S10);
    if selected {
        p.circle_filled(rc, sz::S10, th.acc);
        p.circle_filled(rc, sz::S4, th.onacc);
    } else {
        p.circle_stroke(rc, sz::RADIO_RADIUS, Stroke::new(sz::STROKE_ICON, if resp.hovered() { th.t } else { th.t2 }.gamma_multiply(fade)));
    }
    y += sz::S40 + sz::S10;
    let bar = Rect::from_min_size(pos2(x, y), vec2(w - sz::S16 * 2.0, sz::S4));
    p.rect_filled(bar, Rounding::same(sz::S2), th.track);
    if let Some(u) = c.used {
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * u.clamp(0.0, 1.0), sz::S4)), Rounding::same(sz::S2), th.acc.gamma_multiply(fade));
    }
    y += sz::S4 + sz::S12;
    let mut last = y;
    for (i, at) in chip_pos {
        p.text(pos2(x + at.x, y + at.y + sz::S2), Align2::LEFT_TOP, &c.chips[i].text, font(sz::SMALL), th.t2);
        last = y + at.y + sz::S22;
    }
    if let Some((note, tone)) = &c.note {
        let col = if *tone == Tone::Neutral { th.t2 } else { th.tone(*tone).0 };
        let ny = last + sz::S8;
        p.text(pos2(x, ny + sz::S10), Align2::LEFT_CENTER, tone_icon(*tone), icons(sz::ICON_XS), col);
        p.galley(pos2(x + sz::S18, ny), galley_wrap(ui, note, font(sz::BODY), col, w - sz::S50), col);
    }
    focus_ring(ui, th, &resp, rect, sz::R_CARD);
    hand(ui, &resp);
    resp
}

/// Lays out equal cards in as many columns as fit (min width `min_w`).
pub fn columns(w: f32, min_w: f32, gap: f32, n: usize) -> (usize, f32) {
    let cols = (((w + gap) / (min_w + gap)).floor() as usize).clamp(1, n.max(1));
    (cols, (w - gap * (cols as f32 - 1.0)) / cols as f32)
}
