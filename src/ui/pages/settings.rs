//! Settings: theme, language, the notification, how long old versions are kept, and "About".
//! These are saved at once; they never touch Task Scheduler.
use super::super::theme::{font, mono, semi};
use super::super::widgets::{self, Kind};
use super::super::{plural, App};
use crate::settings::{app_dir, settings_path};
use crate::{lang, tr};
use eframe::egui;

const DAYS: [u32; 7] = [7, 14, 30, 60, 90, 180, 365];

impl App {
    pub(in super::super) fn settings_page(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        super::head(ui, &th, &tr!("ui.nav.settings"), "");

        super::section(ui, &th, &tr!("ui.set.look"));
        let themes = ["auto", "light", "dark"];
        let mut theme_pick = None;
        widgets::setting_row(ui, &th, widgets::I_COLOR, &tr!("ui.set.theme"), &tr!("ui.set.theme.s"), |ui| {
            let opts = [tr!("ui.set.auto"), tr!("ui.set.light"), tr!("ui.set.dark")];
            let cur = themes.iter().position(|t| *t == self.theme_pref).unwrap_or(0);
            theme_pick = widgets::segmented(ui, &th, &opts, cur);
        });
        if let Some(i) = theme_pick {
            self.theme_pref = themes[i].to_string();
            self.apply_theme();
            let v = self.theme_pref.clone();
            self.save_pref(|s| s.theme = v);
        }
        let langs = ["auto", "ru", "en"];
        let mut lang_pick = None;
        widgets::setting_row(ui, &th, widgets::I_GLOBE, &tr!("ui.set.lang"), &tr!("ui.set.lang.s"), |ui| {
            let opts = [tr!("ui.set.auto"), "Русский".to_string(), "English".to_string()];
            let cur = langs.iter().position(|t| *t == self.lang_pref).unwrap_or(0);
            lang_pick = widgets::segmented(ui, &th, &opts, cur);
        });
        // Transparency effects: chosen before the window opens, so a change works at the next start.
        if let Some(s) = &self.settings {
            let want = s.glass;
            let can = !self.gfx.safe && crate::sys::windows_build() >= 22621;
            let sub = if self.gfx.safe {
                tr!("ui.set.glass.safe")
            } else if !can {
                tr!("ui.set.glass.no")
            } else {
                tr!("ui.set.glass.s")
            };
            let mut flip = false;
            widgets::setting_row(ui, &th, widgets::I_COLOR, &tr!("ui.set.glass"), &sub, |ui| {
                flip = widgets::switch(ui, &th, want && can, can).clicked();
            });
            if flip {
                self.save_pref(|s| s.glass = !want);
                self.toast(tr!("ui.set.glass.restart"));
            }
        }
        if let Some(i) = lang_pick {
            self.lang_pref = langs[i].to_string();
            lang::init(&self.lang_pref);
            let v = self.lang_pref.clone();
            self.save_pref(|s| s.language = v);
        }

        if let Some(s) = &self.settings {
            let (notify, days) = (s.notify, s.keep_versions_days);
            super::section(ui, &th, &tr!("ui.set.update"));
            let mut flip = false;
            widgets::setting_row(ui, &th, widgets::I_BELL, &tr!("ui.set.notify"), &tr!("ui.set.notify.s"), |ui| {
                flip = widgets::switch(ui, &th, notify, true).clicked();
            });
            if flip {
                self.save_pref(|s| s.notify = !notify);
            }
            let mut step = 0;
            widgets::setting_row(ui, &th, widgets::I_HISTORY, &tr!("ui.set.days"), &tr!("ui.set.days.s"), |ui| {
                step = widgets::stepper(ui, &th, &plural(days as usize, "ui.pl.day"), true);
            });
            if step != 0 {
                // The nearest value up or down in the list (a hand-written number in between also works).
                let i = DAYS.iter().position(|d| *d >= days).unwrap_or(DAYS.len() - 1) as i32;
                let j = if step < 0 { i - 1 } else if DAYS[i as usize] == days { i + 1 } else { i };
                let v = DAYS[j.clamp(0, DAYS.len() as i32 - 1) as usize];
                self.save_pref(|s| s.keep_versions_days = v);
            }
        }

        super::section(ui, &th, &tr!("ui.set.about"));
        let mut open = false;
        let mut toggle = false;
        widgets::card(ui, &th, 16.0, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                widgets::text(ui, &format!("Reinstall Kit {}", env!("CARGO_PKG_VERSION")), semi(14.0), th.t);
                widgets::text(ui, &tr!("ui.set.about.s"), font(14.0), th.t2);
            });
            widgets::para(ui, &tr!("ui.set.file"), th.t2);
            ui.add(egui::Label::new(egui::RichText::new(settings_path().display().to_string()).font(mono(13.0)).color(th.t)).wrap());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                open = widgets::small_button(ui, &th, Kind::Secondary, Some(widgets::I_FOLDER), &tr!("ui.openfolder"), true).clicked();
                let icon = if self.about_open { widgets::I_DOWN } else { widgets::I_RIGHT };
                toggle = widgets::small_button(ui, &th, Kind::Secondary, Some(icon), &tr!("ui.set.notinkit"), true).clicked();
            });
            if self.about_open {
                widgets::para(ui, &tr!("about.not"), th.t);
            }
        });
        if open {
            super::open_folder(&app_dir());
        }
        if toggle {
            self.about_open = !self.about_open;
        }
    }
}
