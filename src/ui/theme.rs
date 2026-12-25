//! Colours, fonts and the egui style for the light and the dark theme.
use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle};
use std::path::Path;

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let m = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(r), m(g), m(b), a)
}

/// Every colour of one theme. Text colours keep a contrast of at least 4.5:1 on the panels and on the
/// plain Windows 10 background (see design/mockup.html for the numbers).
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub solid: Color32,
    pub card: Color32,
    pub logbg: Color32,
    pub t: Color32,
    pub t2: Color32,
    pub gs: Color32,
    pub ctls: Color32,
    pub hover_border: Color32,
    pub disabled: Color32,
    pub acc: Color32,
    pub onacc: Color32,
    pub ok: Color32,
    pub okbg: Color32,
    pub warn: Color32,
    pub warnbg: Color32,
    pub err: Color32,
    pub errbg: Color32,
    pub ondan: Color32,
    pub acct: Color32,
    pub dan: Color32,
    pub selbg: Color32,
    pub cardh: Color32,
    pub ctl: Color32,
    pub ctlh: Color32,
    pub track: Color32,
    pub modal: Color32,
    pub footbg: Color32,
    pub scrim: Color32,
    pub tint: Color32,
}

impl Theme {
    pub fn light() -> Self {
        Self::palette(false)
    }
    pub fn dark() -> Self {
        Self::palette(true)
    }
    fn palette(dark: bool) -> Self {
        let pair = |light: u32, night: u32| {
            let [_, r, g, b] = if dark { night } else { light }.to_be_bytes();
            Color32::from_rgb(r, g, b)
        };
        let solid = pair(0xF3F5F8, 0x14171C);
        let card = pair(0xFCFDFE, 0x1C2027);
        let logbg = pair(0xEBEEF3, 0x242933);
        let t = pair(0x181C22, 0xEEF1F6);
        let t2 = pair(0x525B68, 0x9AA4B2);
        let gs = pair(0xD8DEE7, 0x2E3542);
        let ctls = pair(0x778394, 0x727D8D);
        let acc = pair(0x0F5CA8, 0x4DA3FF);
        let onacc = pair(0xFCFDFE, 0x0B1220);
        let ok = pair(0x157347, 0x4ADE80);
        let okbg = pair(0xE7F4ED, 0x142B20);
        let warn = pair(0x9A4D00, 0xFBBF24);
        let warnbg = pair(0xFDF3E3, 0x2E2311);
        let err = pair(0xB42318, 0xF87171);
        let errbg = pair(0xFDECEC, 0x33171A);
        let ondan = pair(0xFCFDFE, 0x1C090A);
        Self {
            dark,
            solid,
            card,
            logbg,
            t,
            t2,
            gs,
            ctls,
            acc,
            onacc,
            ok,
            okbg,
            warn,
            warnbg,
            err,
            errbg,
            ondan,
            disabled: pair(0x6E7785, 0x7B8594),
            hover_border: mix(ctls, t2, if dark { 0.24 } else { 0.16 }),
            acct: acc,
            dan: err,
            selbg: logbg,
            cardh: logbg,
            ctl: card,
            ctlh: logbg,
            track: gs,
            modal: card,
            footbg: card,
            scrim: rgba(11, 18, 32, 125),
            tint: rgba(solid.r(), solid.g(), solid.b(), 214),
        }
    }

    pub fn tone(&self, t: Tone) -> (Color32, Color32) {
        match t {
            Tone::Ok => (self.ok, self.okbg),
            Tone::Warn => (self.warn, self.warnbg),
            Tone::Err => (self.err, self.errbg),
            Tone::Acc => (self.acct, self.selbg),
            Tone::Neutral => (self.t, self.ctl),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Ok,
    Warn,
    Err,
    Acc,
    Neutral,
}

/// The type scale, icon sizes and corner radii (px). Widgets and pages take sizes from here, not literals.
pub mod sz {
    use super::egui;
    pub const ZERO: f32 = 0.;
    pub const SUMMARY_BREAKPOINT: f32 = 800.;
    pub const STROKE_ICON: f32 = 1.5;
    pub const S2: f32 = 2.0;
    pub const SPINNER_STROKE: f32 = 2.5;
    pub const S3: f32 = 3.0;
    pub const CHECK_RISE: f32 = 3.5;
    pub const S4: f32 = 4.0;
    pub const S5: f32 = 5.0;
    pub const DOT_RADIUS: f32 = 5.5;
    pub const S6: f32 = 6.0;
    pub const S8: f32 = 8.0;
    pub const RADIO_RADIUS: f32 = 9.25;
    pub const S10: f32 = 10.0;
    pub const S11: f32 = 11.0;
    pub const S12: f32 = 12.0;
    pub const S14: f32 = 14.0;
    pub const S16: f32 = 16.0;
    pub const S18: f32 = 18.0;
    pub const S20: f32 = 20.0;
    pub const S22: f32 = 22.0;
    pub const S24: f32 = 24.0;
    pub const S26: f32 = 26.0;
    pub const S28: f32 = 28.0;
    pub const S34: f32 = 34.0;
    pub const S40: f32 = 40.0;
    pub const S44: f32 = 44.0;
    pub const S48: f32 = 48.0;
    pub const S50: f32 = 50.0;
    pub const S52: f32 = 52.0;
    pub const S60: f32 = 60.0;
    pub const MIN_FIELD: f32 = 120.0;
    pub const VALUE_W: f32 = 150.0;
    pub const COLUMN_MIN: f32 = 200.0;
    pub const DIALOG_CHROME: f32 = 220.0;
    pub const CHECK_COLUMN_MIN: f32 = 260.0;
    pub const RESTORE_LOG_H: f32 = 260.0;
    pub const DISK_MIN_W: f32 = 240.;
    pub const REPORT_H: f32 = 280.0;
    pub const ROW_MIN: f32 = 300.0;
    pub const DIALOG_W: f32 = 500.0;

    pub const SMALL: f32 = 12.0;
    pub const MONO: f32 = 13.0;
    pub const BODY: f32 = 14.0;
    pub const LEAD: f32 = H2;
    pub const H2: f32 = 16.;
    pub const H1: f32 = 22.;
    pub const ICON_XS: f32 = 12.;
    pub const ICON_DOT: f32 = ICON_XS;
    pub const ICON_SM: f32 = 14.;
    pub const ICON: f32 = 16.;
    pub const ICON_ROW: f32 = ICON;
    pub const ICON_LG: f32 = 20.;
    pub const ICON_BADGE: f32 = ICON_LG;
    pub const R_CHECK: f32 = 4.;
    pub const R_CONTROL: f32 = 6.;
    pub const R_CARD: f32 = 8.;
    pub const R_PILL: f32 = 9999.;
    pub const R_INNER: f32 = R_CHECK;
    pub const R_GROUP: f32 = R_CONTROL;
    pub const R_SWITCH: f32 = R_PILL;
    pub const R_CHIP: f32 = R_CONTROL;
    pub const R_PANEL: f32 = R_CARD;
    pub const NAV_H: f32 = 48.;
    pub const BTN_H: f32 = 36.;
    pub const BTN_SM_H: f32 = 32.;
    pub const STROKE_TAB: f32 = 2.;
    pub const STROKE_FOCUS: f32 = 2.;
    pub const STROKE_HAIRLINE: f32 = 1.;
    pub const WIN_W: f32 = 1040.;
    pub const WIN_H: f32 = 700.;
    pub const WIN_MIN_W: f32 = 820.;
    pub const WIN_MIN_H: f32 = 600.;
    pub const CONTENT_MAX_W: f32 = 980.;
    pub const ANIM_TIME: f32 = 0.12;
    pub const SHADOW_NONE: egui::epaint::Shadow = egui::epaint::Shadow::NONE;
    pub const SHADOW_MODAL: egui::epaint::Shadow =
        egui::epaint::Shadow { offset: egui::vec2(0., 12.), blur: 32., spread: 0., color: egui::Color32::from_rgba_premultiplied(3, 5, 9, 80) };
    pub const SHADOW_TOAST: egui::epaint::Shadow =
        egui::epaint::Shadow { offset: egui::vec2(0., 4.), blur: 12., spread: 0., color: egui::Color32::from_rgba_premultiplied(2, 4, 7, 56) };
}

fn animation_time() -> f32 {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut enabled = 1i32;
    // SPI_GETCLIENTAREAANIMATION writes one BOOL and uses no update flags.
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(std::ptr::addr_of_mut!(enabled).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    if enabled == 0 {
        0.
    } else {
        sz::ANIM_TIME
    }
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// The fonts Windows itself uses: Segoe UI Variable (Windows 11) or Segoe UI, Segoe Fluent Icons
/// (or Segoe MDL2 Assets on Windows 10) and Cascadia Mono / Consolas.
pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let dir = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("Fonts");
    let mut load = |name: &str, files: &[&str]| -> bool {
        for f in files {
            if let Ok(bytes) = std::fs::read(dir.join(f)) {
                fonts.font_data.insert(name.to_string(), egui::FontData::from_owned(bytes));
                return true;
            }
        }
        false
    };
    let ui_font = load("ui", &["SegUIVar.ttf", "segoeui.ttf"]);
    let semi_font = load("semi", &["seguisb.ttf", "segoeuib.ttf"]);
    let icon_font = load("icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);
    let mono_font = load("mono", &["CascadiaMono.ttf", "consola.ttf"]);
    let fallback: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |first: Option<&str>| {
        let mut v: Vec<String> = first.map(|s| vec![s.to_string()]).unwrap_or_default();
        if ui_font {
            v.push("ui".into());
        }
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, with(None));
    fonts.families.insert(FontFamily::Name("semi".into()), with(if semi_font { Some("semi") } else { None }));
    fonts.families.insert(FontFamily::Name("icons".into()), with(if icon_font { Some("icons") } else { None }));
    let mut m = with(if mono_font { Some("mono") } else { None });
    m.extend(fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Monospace, m);
    ctx.set_fonts(fonts);
}

/// Puts the theme into egui's own style (text edits, scroll bars, selection, the fade of disabled parts).
pub fn apply(ctx: &egui::Context, th: &Theme) {
    let mut style = (*ctx.style()).clone();
    style.interaction.selectable_labels = false;
    style.animation_time = animation_time();
    style.scroll_animation = egui::style::ScrollAnimation::none();
    style.text_styles = [
        (TextStyle::Heading, semi(sz::H1)),
        (TextStyle::Body, font(sz::BODY)),
        (TextStyle::Button, font(sz::BODY)),
        (TextStyle::Monospace, mono(sz::MONO)),
        (TextStyle::Small, font(sz::SMALL)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(sz::S16, sz::S8);
    style.spacing.scroll = egui::style::ScrollStyle { bar_width: sz::S8, foreground_color: true, ..egui::style::ScrollStyle::solid() };
    let mut v = if th.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(th.t);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = th.modal;
    v.window_rounding = Rounding::same(sz::R_PANEL);
    v.window_stroke = Stroke::new(1.0_f32, th.gs);
    v.extreme_bg_color = th.logbg;
    v.code_bg_color = th.logbg;
    v.hyperlink_color = th.acct;
    v.selection.bg_fill = th.acc.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0_f32, th.t);
    v.text_cursor.stroke = Stroke::new(2.0_f32, th.acct);
    v.text_cursor.blink = false; // a blinking cursor would wake the window twice a second
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive, &mut v.widgets.open] {
        w.rounding = Rounding::same(sz::R_CONTROL);
        w.fg_stroke = Stroke::new(1.0_f32, th.t);
    }
    // Solid scrollbar handles use the inactive foreground when idle.
    v.widgets.inactive.fg_stroke.color = th.t2;
    v.widgets.inactive.bg_fill = th.ctl;
    v.widgets.inactive.weak_bg_fill = th.ctl;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, th.ctls);
    v.widgets.hovered.bg_fill = th.ctlh;
    v.widgets.hovered.weak_bg_fill = th.ctlh;
    v.widgets.hovered.bg_stroke = Stroke::new(sz::STROKE_HAIRLINE, th.hover_border);
    v.widgets.active.bg_fill = th.ctlh;
    v.widgets.active.weak_bg_fill = th.ctlh;
    v.widgets.active.bg_stroke = Stroke::new(2.0_f32, th.acct);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, th.gs);
    // Disabled parts (under a dialog) fade towards the window colour.
    v.widgets.noninteractive.weak_bg_fill = th.solid;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, th.t2);
    style.visuals = v;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::{Theme, Tone};
    use eframe::egui::Color32;

    /// A translucent (premultiplied) colour laid over an opaque one, the way egui blends.
    fn over(top: Color32, under: Color32) -> Color32 {
        let k = 1.0 - top.a() as f32 / 255.0;
        let c = |t: u8, u: u8| (t as f32 + u as f32 * k).round().min(255.0) as u8;
        Color32::from_rgb(c(top.r(), under.r()), c(top.g(), under.g()), c(top.b(), under.b()))
    }
    /// WCAG 2 relative luminance and contrast ratio.
    fn lum(c: Color32) -> f64 {
        let ch = |v: u8| {
            let s = v as f64 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn text_contrast_is_at_least_4_5_to_1() {
        for th in [Theme::dark(), Theme::light()] {
            let name = if th.dark { "dark" } else { "light" };
            let base = th.solid;
            // Every surface text sits on, as it ends up on screen over the plain background.
            for bg in [base, th.card, th.logbg, th.okbg, th.warnbg, th.errbg] {
                for fg in [th.t, th.t2, th.acc, th.err, th.warn, th.ok] {
                    assert!(contrast(fg, bg) >= 4.5, "{name} {fg:?} on {bg:?}");
                }
                assert!(contrast(th.acc, bg) >= 3.);
            }
            assert!(contrast(th.hover_border, th.ctlh) >= 3., "{name} hovered control border");
            for bg in [th.card, th.solid, th.ctl, th.logbg, th.okbg, th.warnbg, th.errbg] {
                for border in [th.ctls, th.hover_border] {
                    assert!(contrast(border, bg) >= 3., "{name} control border {border:?} on {bg:?}");
                }
            }
            for tone in [Tone::Ok, Tone::Warn, Tone::Err, Tone::Acc] {
                let (fg, bg) = th.tone(tone);
                let c = contrast(fg, over(bg, th.card));
                assert!(c >= 4.5, "{name}: {tone:?} on its background: {c:.2}:1");
            }
            assert!(contrast(th.onacc, th.acc) >= 4.5, "{name}: text on the accent button");
            assert!(contrast(th.ondan, th.dan) >= 4.5, "{name}: text on the danger button");
        }
    }
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}
