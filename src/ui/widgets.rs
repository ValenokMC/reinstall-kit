//! Shared controls, all painted by hand so both themes look the same: glass panels, buttons, check boxes,
//! switches, segmented choices, steppers, chips, banners, rows, disk cards and the side menu.
//! Every clickable control can be reached with Tab, pressed with Space or Enter and shows a focus ring.
use super::theme::sz;
use super::theme::{font, icons, semi, Theme, Tone};
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align2, Color32, CursorIcon, FontId, Galley, Margin, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke, Ui, WidgetInfo,
    WidgetType,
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
pub const I_VIEW: char = '\u{E890}';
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
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

pub fn galley(ui: &Ui, text: &str, f: FontId, c: Color32) -> Arc<Galley> {
    ui.painter().layout_no_wrap(text.to_owned(), f, c)
}
pub fn galley_wrap(ui: &Ui, text: &str, f: FontId, c: Color32, w: f32) -> Arc<Galley> {
    ui.painter().layout(text.to_owned(), f, c, w.max(10.0))
}
/// One line, cut with "…" when longer than `w`.
pub fn galley_cut(ui: &Ui, text: &str, f: FontId, c: Color32, w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), f, c);
    job.wrap.max_width = w.max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.fonts(|fo| fo.layout_job(job))
}

pub fn focus_ring(ui: &Ui, th: &Theme, resp: &Response, rect: Rect, r: f32) {
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), Rounding::same(r + 3.0), Stroke::new(2.0_f32, th.acct));
    }
}
fn hand(ui: &Ui, resp: &Response) {
    if resp.hovered() && resp.sense.click && ui.is_enabled() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}
fn hover_anim(ui: &Ui, resp: &Response) -> f32 {
    ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered() && resp.sense.click, 0.12)
}

/// A label in one of the scale's sizes.
pub fn text(ui: &mut Ui, s: &str, f: FontId, c: Color32) {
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
    ui.add(egui::Label::new(egui::RichText::new(s).font(font(sz::BODY)).color(c)).wrap());
}

// ---- Glass ----------------------------------------------------------------------------
/// The rounded surface of a glass panel: soft shadow, a fill that fades from top to bottom, a fine edge
/// and a 1 px highlight along the top.
pub fn glass_shapes(th: &Theme, rect: Rect, r: f32) -> Vec<Shape> {
    let shadow = egui::epaint::Shadow { offset: vec2(0.0, 8.0), blur: 24.0, spread: 0.0, color: th.shadow };
    let mut mesh = egui::Mesh::default();
    let shade = |p: Pos2| {
        let t = ((p.y - rect.top()) / rect.height().max(1.0)) * 0.8 + ((p.x - rect.left()) / rect.width().max(1.0)) * 0.2;
        mix(th.g1, th.g2, t)
    };
    mesh.colored_vertex(rect.center(), shade(rect.center()));
    let r = r.min(rect.height() / 2.0).min(rect.width() / 2.0);
    let corners = [
        (rect.right() - r, rect.top() + r, -90.0_f32),
        (rect.right() - r, rect.bottom() - r, 0.0),
        (rect.left() + r, rect.bottom() - r, 90.0),
        (rect.left() + r, rect.top() + r, 180.0),
    ];
    let mut n = 0u32;
    for (cx, cy, start) in corners {
        for i in 0..=8 {
            let a = (start + 90.0 * i as f32 / 8.0).to_radians();
            let p = pos2(cx + r * a.cos(), cy + r * a.sin());
            mesh.colored_vertex(p, shade(p));
            n += 1;
        }
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    vec![
        Shape::Rect(shadow.as_shape(rect, Rounding::same(r))),
        Shape::mesh(mesh),
        Shape::rect_stroke(rect, Rounding::same(r), Stroke::new(1.0_f32, th.gs)),
        Shape::line_segment([pos2(rect.left() + r, rect.top() + 1.0), pos2(rect.right() - r, rect.top() + 1.0)], Stroke::new(1.0_f32, th.hi)),
    ]
}

/// A glass panel around whatever `add` draws, as wide as the space it is given.
pub fn glass<R>(ui: &mut Ui, th: &Theme, r: f32, margin: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::none().inner_margin(Margin::same(margin)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    ui.painter().set(slot, Shape::Vec(glass_shapes(th, inner.response.rect, r)));
    inner.inner
}

/// A flat card (no shadow) for groups of rows.
pub fn card<R>(ui: &mut Ui, th: &Theme, margin: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::none()
        .fill(th.card)
        .stroke(Stroke::new(1.0_f32, th.gs))
        .rounding(Rounding::same(sz::R_CARD))
        .inner_margin(Margin::same(margin))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

// ---- Buttons --------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Secondary,
    DangerOutline,
    Danger,
    Link,
}

pub fn button(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool) -> Response {
    button_h(ui, th, kind, icon, label, enabled, 36.0)
}
pub fn small_button(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool) -> Response {
    button_h(ui, th, kind, icon, label, enabled, 32.0)
}
pub fn button_h(ui: &mut Ui, th: &Theme, kind: Kind, icon: Option<char>, label: &str, enabled: bool, h: f32) -> Response {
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
    let pad = if kind == Kind::Link { 4.0 } else if h < 36.0 { 12.0 } else { 16.0 };
    let iw = ig.as_ref().map(|g| g.size().x + 8.0).unwrap_or(0.0);
    let size = vec2(pad * 2.0 + iw + g.size().x, h);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let typ = if kind == Kind::Link { WidgetType::Link } else { WidgetType::Button };
    resp.widget_info(|| WidgetInfo::labeled(typ, enabled, label));
    if ui.is_rect_visible(rect) {
        let hov = hover_anim(ui, &resp);
        let press = if resp.is_pointer_button_down_on() { 0.08 } else { 0.0 };
        let p = ui.painter();
        let rr = Rounding::same(if kind == Kind::Link { 6.0 } else { 8.0 });
        match kind {
            Kind::Primary => {
                p.rect_filled(rect, rr, mix(th.acc, if th.dark { Color32::WHITE } else { Color32::BLACK }, hov * 0.12 + press).gamma_multiply(fade));
            }
            Kind::Danger => {
                p.rect_filled(rect, rr, mix(th.dan, if th.dark { Color32::WHITE } else { Color32::BLACK }, hov * 0.12 + press).gamma_multiply(fade));
            }
            Kind::Secondary | Kind::DangerOutline => {
                let to = if kind == Kind::DangerOutline { th.errbg } else { th.ctlh };
                p.rect(rect, rr, mix(th.ctl, to, hov).gamma_multiply(fade), Stroke::new(1.0_f32, th.ctls.gamma_multiply(fade)));
            }
            Kind::Link => {}
        }
        let mut x = rect.left() + pad;
        if let Some(ig) = ig {
            p.galley(pos2(x, rect.center().y - ig.size().y / 2.0), ig, fg);
            x += iw;
        }
        let ty = rect.center().y - g.size().y / 2.0;
        if kind == Kind::Link && hov > 0.5 {
            p.line_segment([pos2(x, ty + g.size().y - 1.0), pos2(x + g.size().x, ty + g.size().y - 1.0)], Stroke::new(1.0_f32, fg));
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
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.42 };
    let hov = hover_anim(ui, &resp);
    ui.painter().rect_filled(rect.shrink(1.0), Rounding::same(sz::R_INNER), Color32::TRANSPARENT.lerp_to_gamma(th.ctlh, hov));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, icons(sz::ICON_SM), th.t.gamma_multiply(fade));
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
            p.rect_stroke(rect.shrink(0.75), r, Stroke::new(1.5_f32, if hovered { th.t } else { th.t2 }.gamma_multiply(fade)));
        }
        Tri::On | Tri::Mixed => {
            p.rect_filled(rect, r, th.acc.gamma_multiply(fade));
            let c = rect.center();
            let s = Stroke::new(2.0_f32, th.onacc.gamma_multiply(fade));
            if state == Tri::On {
                p.line_segment([pos2(c.x - 5.0, c.y + 0.5), pos2(c.x - 1.5, c.y + 4.0)], s);
                p.line_segment([pos2(c.x - 1.5, c.y + 4.0), pos2(c.x + 5.0, c.y - 3.5)], s);
            } else {
                p.line_segment([pos2(c.x - 5.0, c.y), pos2(c.x + 5.0, c.y)], s);
            }
        }
    }
}

/// A check box on its own (for "all in this group"). The box is 20×20, the area that takes the click 24×24.
pub fn checkbox(ui: &mut Ui, th: &Theme, label: &str, state: Tri, enabled: bool) -> Response {
    let (hit, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, state == Tri::On, label));
    let rect = Rect::from_center_size(hit.center(), vec2(20.0, 20.0));
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.4 };
    paint_check(ui, th, rect, state, resp.hovered(), fade);
    focus_ring(ui, th, &resp, rect, sz::R_CHECK);
    hand(ui, &resp);
    resp
}

/// An on/off switch. The track is 40×20, the area that takes the click 44×28.
pub fn switch(ui: &mut Ui, th: &Theme, label: &str, on: bool, enabled: bool) -> Response {
    let (hit, resp) = ui.allocate_exact_size(vec2(44.0, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, label));
    let rect = Rect::from_center_size(hit.center(), vec2(40.0, 20.0));
    let fade = if enabled && ui.is_enabled() { 1.0 } else { 0.42 };
    let t = ui.ctx().animate_bool_with_time(resp.id.with("sw"), on, 0.15);
    let p = ui.painter();
    let r = Rounding::same(sz::R_SWITCH);
    if on {
        p.rect_filled(rect, r, th.acc.gamma_multiply(fade));
    } else {
        p.rect_stroke(rect.shrink(0.75), r, Stroke::new(1.5_f32, if resp.hovered() { th.t } else { th.t2 }.gamma_multiply(fade)));
    }
    let x = rect.left() + 10.0 + t * 20.0;
    p.circle_filled(pos2(x, rect.center().y), 5.5, mix(th.t2, th.onacc, t).gamma_multiply(fade));
    focus_ring(ui, th, &resp, rect, sz::R_SWITCH);
    hand(ui, &resp);
    resp
}

/// Options side by side, the chosen one filled. Returns the index clicked.
pub fn segmented(ui: &mut Ui, th: &Theme, options: &[String], chosen: usize) -> Option<usize> {
    let gs: Vec<Arc<Galley>> =
        options.iter().enumerate().map(|(i, o)| galley(ui, o, if i == chosen { semi(sz::BODY) } else { font(sz::BODY) }, if i == chosen { th.onacc } else { th.t })).collect();
    let w: f32 = gs.iter().map(|g| g.size().x + 24.0).sum::<f32>() + 4.0;
    // The segments take their ids from this control's own: two controls may offer the same word
    // ("As in Windows" for the theme and for the language).
    let (rect, base) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    ui.painter().rect(rect, Rounding::same(sz::R_GROUP), th.ctl, Stroke::new(1.0_f32, th.ctls));
    let mut x = rect.left() + 2.0;
    let mut out = None;
    for (i, g) in gs.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(g.size().x + 24.0, 32.0));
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
    let w = 34.0 * 2.0 + g.size().x.max(48.0) + 20.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    ui.painter().rect(rect, Rounding::same(sz::R_CONTROL), th.ctl.gamma_multiply(fade), Stroke::new(1.0_f32, th.ctls.gamma_multiply(fade)));
    ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, rect.center().y - g.size().y / 2.0), g, th.t);
    let mut d = 0;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(1.0)).layout(egui::Layout::left_to_right(egui::Align::Center)));
    if icon_button(&mut child, th, I_MINUS, &less, 34.0, enabled).clicked() {
        d = -1;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(1.0)).layout(egui::Layout::right_to_left(egui::Align::Center)));
    if icon_button(&mut child, th, I_ADD, &more, 34.0, enabled).clicked() {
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
    galley(ui, &c.text, font(sz::SMALL), Color32::WHITE).size().x + 16.0 + if c.icon.is_some() { 16.0 } else { 0.0 }
}
/// Paints a chip whose top-left corner is `at`; returns its width.
pub fn paint_chip(ui: &Ui, th: &Theme, c: &Chip, at: Pos2) -> f32 {
    let (fg, bg) = th.tone(c.tone);
    let w = chip_width(ui, c);
    let r = Rect::from_min_size(at, vec2(w, 22.0));
    let p = ui.painter();
    if c.tone == Tone::Neutral {
        p.rect(r, Rounding::same(sz::R_CHIP), th.ctl, Stroke::new(1.0_f32, th.gs));
    } else {
        p.rect_filled(r, Rounding::same(sz::R_CHIP), bg);
    }
    let mut x = r.left() + 8.0;
    if let Some(i) = c.icon {
        p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, i, icons(sz::ICON_XS), fg);
        x += 16.0;
    }
    p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, &c.text, font(sz::SMALL), fg);
    w
}
/// A coloured note: what happened, what it means, what to do.
pub fn banner(ui: &mut Ui, th: &Theme, tone: Tone, text_s: &str) {
    let (fg, bg) = th.tone(tone);
    egui::Frame::none().fill(bg).rounding(Rounding::same(sz::R_CARD)).inner_margin(Margin::symmetric(16.0, 12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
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
            let f = ui.ctx().animate_value_with_time(ui.id().with(("bar", rect.top() as i32)), f.clamp(0.0, 1.0), 0.25);
            if f > 0.0 {
                p.rect_filled(Rect::from_min_size(rect.min, vec2((rect.width() * f).max(h), h)), r, th.acc);
            }
        }
        None => {
            let t = (ui.input(|i| i.time) * 0.6).fract() as f32;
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
    let radius = rect.height() / 2.0 - 2.0;
    let time = ui.input(|i| i.time);
    let start = time * std::f64::consts::TAU;
    let end = start + 240f64.to_radians() * time.sin();
    let points: Vec<Pos2> = (0..20)
        .map(|i| {
            let a = start + (end - start) * i as f64 / 20.0;
            rect.center() + radius * vec2(a.cos() as f32, a.sin() as f32)
        })
        .collect();
    ui.painter().add(egui::Shape::line(points, Stroke::new(2.5_f32, color)));
}

/// The round status sign of the status card (56 px): an icon, or a spinner while something runs.
pub fn badge(ui: &mut Ui, th: &Theme, tone: Tone, icon: Option<char>) {
    let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
    let (fg, bg) = th.tone(tone);
    let bg = if tone == Tone::Neutral { th.ctl } else { bg };
    ui.painter().circle_filled(rect.center(), 28.0, bg);
    match icon {
        Some(i) => {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, i, icons(sz::ICON_BADGE), if tone == Tone::Neutral { th.t2 } else { fg });
        }
        None => {
            spinner_at(ui, rect.shrink(14.0), fg);
        }
    }
}

/// A small round state sign (22 px) for lists.
pub fn status_dot(ui: &mut Ui, th: &Theme, tone: Tone) {
    let (rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
    paint_status(ui, th, tone, rect.center());
}
pub fn paint_status(ui: &Ui, th: &Theme, tone: Tone, c: Pos2) {
    let (fg, bg) = th.tone(tone);
    let (fg, bg) = if tone == Tone::Neutral { (th.t2, th.ctl) } else { (fg, bg) };
    ui.painter().circle_filled(c, 11.0, bg);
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
    pub chevron: Option<bool>,
}
impl<'a> Row<'a> {
    pub fn new(title: &'a str, sub: &'a str) -> Row<'a> {
        Row { lead: Lead::None, title, sub, chips: vec![], right: String::new(), enabled: true, clickable: false, sep: false, semi: false, wrap: false, chevron: None }
    }
}

pub fn row(ui: &mut Ui, th: &Theme, r: Row) -> Response {
    let w = ui.available_width();
    let fade = if r.enabled { 1.0 } else { 0.55 };
    let lead_w = match r.lead {
        Lead::None => 0.0,
        _ => 32.0,
    };
    let right_g = (!r.right.is_empty()).then(|| galley(ui, &r.right, font(sz::BODY), th.t2));
    let chips_w: f32 = r.chips.iter().map(|c| chip_width(ui, c) + 6.0).sum();
    let chev_w = if r.chevron.is_some() { 24.0 } else { 0.0 };
    let right_w = right_g.as_ref().map(|g| g.size().x + 12.0).unwrap_or(0.0) + chips_w + chev_w;
    let text_w = (w - 24.0 - lead_w - right_w).max(60.0);
    let tf = if r.semi { semi(sz::BODY) } else { font(sz::BODY) };
    let tg = if r.wrap { galley_wrap(ui, r.title, tf, th.t.gamma_multiply(fade), text_w) } else { galley_cut(ui, r.title, tf, th.t.gamma_multiply(fade), text_w) };
    let sg = (!r.sub.is_empty()).then(|| {
        if r.wrap {
            galley_wrap(ui, r.sub, font(sz::BODY), th.t2.gamma_multiply(fade), text_w)
        } else {
            galley_cut(ui, r.sub, font(sz::BODY), th.t2.gamma_multiply(fade), text_w)
        }
    });
    let h = (16.0 + tg.size().y + sg.as_ref().map(|g| g.size().y).unwrap_or(0.0)).max(40.0);
    let sense = if r.clickable && r.enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    if r.clickable {
        let name = if r.sub.is_empty() { r.title.to_string() } else { format!("{}, {}", r.title, r.sub) };
        match &r.lead {
            Lead::Check(st) => resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, r.enabled, *st == Tri::On, &name)),
            _ => resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, r.enabled, &name)),
        }
    }
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hov = hover_anim(ui, &resp);
    let p = ui.painter();
    if r.sep {
        p.line_segment([pos2(rect.left() + 12.0, rect.top()), pos2(rect.right() - 12.0, rect.top())], Stroke::new(1.0_f32, th.gs));
    }
    if hov > 0.0 {
        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), Rounding::same(sz::R_CONTROL), Color32::TRANSPARENT.lerp_to_gamma(th.cardh, hov));
    }
    let mut x = rect.left() + 12.0;
    let top_line = rect.top() + 8.0 + tg.size().y / 2.0;
    match r.lead {
        Lead::None => {}
        Lead::Check(st) => {
            paint_check(ui, th, Rect::from_center_size(pos2(x + 10.0, top_line), vec2(20.0, 20.0)), st, resp.hovered(), fade);
        }
        Lead::Icon(i) => {
            p.text(pos2(x + 10.0, top_line), Align2::CENTER_CENTER, i, icons(sz::ICON_ROW), th.t2.gamma_multiply(fade));
        }
    }
    x += lead_w;
    let mut y = rect.top() + 8.0;
    p.galley(pos2(x, y), tg.clone(), th.t);
    y += tg.size().y;
    if let Some(sg) = sg {
        p.galley(pos2(x, y), sg, th.t2);
    }
    let mut rx = rect.right() - 12.0;
    if let Some(open) = r.chevron {
        p.text(pos2(rx - 6.0, top_line), Align2::CENTER_CENTER, if open { I_DOWN } else { I_RIGHT }, icons(sz::ICON_XS), th.t2);
        rx -= chev_w;
    }
    if let Some(g) = right_g {
        rx -= g.size().x;
        p.galley(pos2(rx, top_line - g.size().y / 2.0), g, th.t2);
        rx -= 12.0;
    }
    for c in r.chips.iter().rev() {
        let cw = chip_width(ui, c);
        rx -= cw;
        paint_chip(ui, th, c, pos2(rx, top_line - 11.0));
        rx -= 6.0;
    }
    focus_ring(ui, th, &resp, rect.shrink(2.0), sz::R_CONTROL);
    hand(ui, &resp);
    resp
}

/// A wide row with an icon, a title, an explanation and controls on the right (like Windows Settings).
pub fn setting_row(ui: &mut Ui, th: &Theme, icon: char, title: &str, sub: &str, controls: impl FnOnce(&mut Ui)) {
    card(ui, th, 14.0, |ui| {
        // The height of the text is known only after it is laid out: the last frame's value centres
        // the icon and the controls.
        let id = ui.id().with(("setting_row", title));
        let h = ui.ctx().data(|d| d.get_temp::<f32>(id)).unwrap_or(36.0);
        let mut text_h = 0.0;
        ui.horizontal(|ui| {
            ui.set_min_height(h);
            ui.spacing_mut().item_spacing.x = 14.0;
            glyph(ui, icon, icons(sz::ICON_LG), th.t2);
            let right = ui.available_width();
            ui.allocate_ui_with_layout(vec2(right, h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                controls(ui);
                text_h = ui
                    .with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(egui::RichText::new(title).font(semi(sz::BODY)).color(th.t)).wrap());
                        if !sub.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(sub).font(font(sz::BODY)).color(th.t2)).wrap());
                        }
                    })
                    .response
                    .rect
                    .height();
            });
        });
        let want = text_h.max(36.0);
        if (want - h).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(id, want));
            ui.ctx().request_repaint();
        }
    });
}

// ---- Side menu, tiles, disk cards --------------------------------------------------------
pub fn nav_item(ui: &mut Ui, th: &Theme, icon: char, label: &str, selected: bool, mark: Option<Tone>, busy: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, label));
    let hov = hover_anim(ui, &resp);
    let p = ui.painter();
    if selected || hov > 0.0 {
        p.rect_filled(rect, Rounding::same(sz::R_CONTROL), if selected { th.navsel } else { Color32::TRANSPARENT.lerp_to_gamma(th.navsel, hov) });
    }
    if selected {
        p.rect_filled(Rect::from_min_size(pos2(rect.left(), rect.top() + 12.0), vec2(3.0, 16.0)), Rounding::same(1.5), th.acc);
    }
    p.text(pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, icon, icons(sz::ICON), th.t);
    p.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, label, if selected { semi(sz::BODY) } else { font(sz::BODY) }, th.t);
    if busy {
        spinner_at(ui, Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(14.0, 14.0)), th.acc);
    } else if let Some(t) = mark {
        p.circle_filled(pos2(rect.right() - 18.0, rect.center().y), 4.0, th.tone(t).0);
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
        let cw = chip_width(ui, ch);
        if x > 0.0 && x + cw > w - 32.0 {
            x = 0.0;
            y += 28.0;
        }
        pos.push((i, pos2(x, y)));
        x += cw + 6.0;
    }
    let chips_h = if c.chips.is_empty() { 0.0 } else { y + 22.0 };
    let note_h = c.note.as_ref().map(|(n, _)| 8.0 + galley_wrap(ui, n, font(sz::BODY), Color32::WHITE, w - 50.0).size().y.max(20.0)).unwrap_or(0.0);
    (14.0 + 40.0 + 10.0 + 4.0 + 12.0 + chips_h + note_h + 14.0, pos)
}
pub fn disk_card_height(ui: &Ui, c: &DiskCard, w: f32) -> f32 {
    disk_card_layout(ui, c, w).0
}
pub fn disk_card(ui: &mut Ui, th: &Theme, c: &DiskCard, w: f32, h: f32, selected: bool, enabled: bool) -> Response {
    let (_, chip_pos) = disk_card_layout(ui, c, w);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, selected, format!("{}, {}", c.title, c.sub)));
    let fade = if enabled { 1.0 } else { 0.55 };
    let hov = hover_anim(ui, &resp);
    let p = ui.painter();
    let bg = if selected { th.selbg } else { mix(th.card, th.cardh, hov) };
    p.rect(rect, Rounding::same(sz::R_CARD), bg, Stroke::new(if selected { 2.0_f32 } else { 1.0 }, if selected { th.acc } else { th.gs }));
    let x = rect.left() + 16.0;
    let mut y = rect.top() + 14.0;
    p.text(pos2(x, y + 2.0), Align2::LEFT_TOP, I_DISK, icons(sz::ICON_LG), th.t2.gamma_multiply(fade));
    let tw = w - 32.0 - 34.0 - 28.0;
    p.galley(pos2(x + 34.0, y), galley_cut(ui, &c.title, semi(sz::BODY), th.t.gamma_multiply(fade), tw), th.t);
    p.galley(pos2(x + 34.0, y + 20.0), galley_cut(ui, &c.sub, font(sz::BODY), th.t2.gamma_multiply(fade), tw), th.t2);
    // radio
    let rc = pos2(rect.right() - 26.0, y + 10.0);
    if selected {
        p.circle_filled(rc, 10.0, th.acc);
        p.circle_filled(rc, 4.0, th.onacc);
    } else {
        p.circle_stroke(rc, 9.25, Stroke::new(1.5_f32, if resp.hovered() { th.t } else { th.t2 }.gamma_multiply(fade)));
    }
    y += 40.0 + 10.0;
    let bar = Rect::from_min_size(pos2(x, y), vec2(w - 32.0, 4.0));
    p.rect_filled(bar, Rounding::same(2.0), th.track);
    if let Some(u) = c.used {
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * u.clamp(0.0, 1.0), 4.0)), Rounding::same(2.0), th.acc.gamma_multiply(fade));
    }
    y += 4.0 + 12.0;
    let mut last = y;
    for (i, at) in chip_pos {
        paint_chip(ui, th, &c.chips[i], pos2(x + at.x, y + at.y));
        last = y + at.y + 22.0;
    }
    if let Some((note, tone)) = &c.note {
        let col = if *tone == Tone::Neutral { th.t2 } else { th.tone(*tone).0 };
        let ny = last + 8.0;
        p.text(pos2(x, ny + 10.0), Align2::LEFT_CENTER, tone_icon(*tone), icons(sz::ICON_XS), col);
        p.galley(pos2(x + 18.0, ny), galley_wrap(ui, note, font(sz::BODY), col, w - 50.0), col);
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
