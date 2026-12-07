//! Colours, fonts and the egui style for the light and the dark theme.
use eframe::egui::{self, Color32, FontFamily, FontId, Rounding, Stroke, TextStyle};
use std::path::Path;

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
/// A translucent colour blended the way CSS does it (in sRGB). egui's `from_rgba_unmultiplied` blends in
/// linear light, which makes translucent white several times brighter than the mockup.
fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let m = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(m(r), m(g), m(b), a)
}

/// Every colour of one theme. Text colours keep a contrast of at least 4.5:1 on the panels and on the
/// plain Windows 10 background (see design/mockup.html for the numbers).
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// Laid over the Acrylic backdrop, so the text never sits on raw wallpaper.
    pub tint: Color32,
    /// The background without a backdrop (Windows 10, transparency effects off).
    pub solid: Color32,
    pub t: Color32,
    pub t2: Color32,
    pub acc: Color32,
    pub acct: Color32,
    pub onacc: Color32,
    pub dan: Color32,
    pub ondan: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub okbg: Color32,
    pub warnbg: Color32,
    pub errbg: Color32,
    pub selbg: Color32,
    pub g1: Color32,
    pub g2: Color32,
    pub gs: Color32,
    pub hi: Color32,
    pub shadow: Color32,
    pub card: Color32,
    pub cardh: Color32,
    pub ctl: Color32,
    pub ctlh: Color32,
    pub ctls: Color32,
    pub track: Color32,
    pub modal: Color32,
    pub footbg: Color32,
    pub logbg: Color32,
    pub navsel: Color32,
    pub scrim: Color32,
}

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            dark: true,
            tint: rgba(24, 28, 35, 168),
            solid: rgb(28, 32, 39),
            t: rgb(243, 245, 247),
            t2: rgb(174, 183, 195),
            acc: rgb(76, 194, 255),
            acct: rgb(127, 212, 255),
            onacc: rgb(5, 18, 27),
            dan: rgb(255, 143, 134),
            ondan: rgb(43, 10, 6),
            ok: rgb(108, 203, 138),
            warn: rgb(242, 198, 97),
            err: rgb(255, 156, 148),
            okbg: rgba(108, 203, 138, 38),
            warnbg: rgba(242, 198, 97, 36),
            errbg: rgba(255, 143, 134, 38),
            selbg: rgba(76, 194, 255, 31),
            g1: rgba(255, 255, 255, 22),
            g2: rgba(255, 255, 255, 9),
            gs: rgba(255, 255, 255, 26),
            hi: rgba(255, 255, 255, 36),
            shadow: rgba(0, 0, 0, 71),
            card: rgba(255, 255, 255, 13),
            cardh: rgba(255, 255, 255, 23),
            ctl: rgba(255, 255, 255, 18),
            ctlh: rgba(255, 255, 255, 31),
            ctls: rgba(255, 255, 255, 36),
            track: rgba(255, 255, 255, 36),
            modal: rgb(35, 40, 47),
            footbg: rgba(0, 0, 0, 46),
            logbg: rgba(0, 0, 0, 71),
            navsel: rgba(255, 255, 255, 20),
            scrim: rgba(0, 0, 0, 90),
        }
    }
    pub fn light() -> Theme {
        Theme {
            dark: false,
            tint: rgba(243, 245, 248, 158),
            solid: rgb(238, 241, 244),
            t: rgb(20, 24, 31),
            t2: rgb(79, 90, 104),
            acc: rgb(0, 103, 192),
            acct: rgb(0, 90, 158),
            onacc: rgb(255, 255, 255),
            dan: rgb(180, 35, 24),
            ondan: rgb(255, 255, 255),
            ok: rgb(11, 110, 53),
            warn: rgb(122, 79, 0),
            err: rgb(180, 35, 24),
            okbg: rgba(11, 110, 53, 26),
            warnbg: rgba(224, 160, 20, 43),
            errbg: rgba(180, 35, 24, 26),
            selbg: rgba(0, 103, 192, 20),
            g1: rgba(255, 255, 255, 204),
            g2: rgba(255, 255, 255, 143),
            gs: rgba(0, 0, 0, 20),
            hi: rgb(255, 255, 255),
            shadow: rgba(30, 40, 60, 26),
            card: rgba(255, 255, 255, 140),
            cardh: rgba(255, 255, 255, 224),
            ctl: rgba(255, 255, 255, 184),
            ctlh: rgb(255, 255, 255),
            ctls: rgba(0, 0, 0, 36),
            track: rgba(0, 0, 0, 26),
            modal: rgb(251, 252, 253),
            footbg: rgba(0, 0, 0, 8),
            logbg: rgba(255, 255, 255, 204),
            navsel: rgba(0, 0, 0, 14),
            scrim: rgba(20, 25, 35, 50),
        }
    }

    /// Foreground and background of a state colour.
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
    pub const SMALL: f32 = 12.0;
    pub const MONO: f32 = 13.0;
    pub const BODY: f32 = 14.0;
    pub const LEAD: f32 = 16.0;
    pub const H2: f32 = 20.0;
    pub const H1: f32 = 28.0;

    pub const ICON_DOT: f32 = 11.0;
    pub const ICON_XS: f32 = 12.0;
    pub const ICON_SM: f32 = 14.0;
    pub const ICON: f32 = 16.0;
    pub const ICON_ROW: f32 = 18.0;
    pub const ICON_LG: f32 = 20.0;
    pub const ICON_BADGE: f32 = 26.0;

    /// Check box.
    pub const R_CHECK: f32 = 5.0;
    /// A control inside a group with a 2 px inset (segments, icon buttons): R_GROUP − 2.
    pub const R_INNER: f32 = 7.0;
    /// Buttons, fields, rows, menu items.
    pub const R_CONTROL: f32 = 8.0;
    /// A group of controls (segmented choice).
    pub const R_GROUP: f32 = 9.0;
    /// Switch track (half its height).
    pub const R_SWITCH: f32 = 10.0;
    /// Chip (half its height).
    pub const R_CHIP: f32 = 11.0;
    /// Cards, tiles, banners.
    pub const R_CARD: f32 = 12.0;
    /// Glass panels and dialogs.
    pub const R_PANEL: f32 = 16.0;
}

// ---- Fonts ------------------------------------------------------------------------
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
    style.text_styles = [
        (TextStyle::Heading, semi(sz::H1)),
        (TextStyle::Body, font(sz::BODY)),
        (TextStyle::Button, font(sz::BODY)),
        (TextStyle::Monospace, mono(sz::MONO)),
        (TextStyle::Small, font(sz::SMALL)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.floating = true;
    let mut v = if th.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.override_text_color = Some(th.t);
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = th.modal;
    v.window_rounding = Rounding::same(sz::R_PANEL);
    v.window_stroke = Stroke::new(1.0_f32, th.gs);
    v.extreme_bg_color = if th.dark { rgb(20, 24, 30) } else { rgb(255, 255, 255) };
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
    v.widgets.inactive.bg_fill = th.ctl;
    v.widgets.inactive.weak_bg_fill = th.ctl;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, th.ctls);
    v.widgets.hovered.bg_fill = th.ctlh;
    v.widgets.hovered.weak_bg_fill = th.ctlh;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, th.ctls);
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
            let surfaces = [
                ("background", base),
                ("panel", over(th.g1, base)),
                ("panel (lower edge)", over(th.g2, base)),
                ("card", over(th.card, base)),
                ("card on a panel", over(th.card, over(th.g1, base))),
                ("hovered row", over(th.cardh, over(th.g1, base))),
                ("selected nav item", over(th.navsel, base)),
                ("control", over(th.ctl, over(th.g1, base))),
                ("footer", over(th.footbg, base)),
                ("log", over(th.logbg, over(th.g1, base))),
                ("dialog", th.modal),
                ("dialog footer", over(th.footbg, th.modal)),
            ];
            for (what, bg) in surfaces {
                for (text, fg) in [("text", th.t), ("secondary text", th.t2)] {
                    let c = contrast(fg, bg);
                    assert!(c >= 4.5, "{name}: {text} on {what}: {c:.2}:1");
                }
            }
            // State colours on their own tinted background, and text on filled buttons.
            for tone in [Tone::Ok, Tone::Warn, Tone::Err, Tone::Acc] {
                let (fg, bg) = th.tone(tone);
                let c = contrast(fg, over(bg, over(th.g1, base)));
                assert!(c >= 4.5, "{name}: {tone:?} on its background: {c:.2}:1");
            }
            assert!(contrast(th.onacc, th.acc) >= 4.5, "{name}: text on the accent button");
            assert!(contrast(th.ondan, th.dan) >= 4.5, "{name}: text on the danger button");
        }
    }
}
