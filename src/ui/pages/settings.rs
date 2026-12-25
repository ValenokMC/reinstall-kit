//! Settings: theme, language, transparency, the notification and "About". These are saved at once;
//! they never touch Task Scheduler. What, where and when are on Home, with the kit's other settings.
use super::super::releases::{Release, INSTALLER, PAGE};
use super::super::theme::{icons, sz};
use super::super::theme::{font, mono, semi};
use super::super::widgets::{self, Kind};
use super::super::App;
use crate::settings::{app_dir, settings_path};
use crate::{lang, tr};
use eframe::egui;

impl App {
    pub(in super::super) fn settings_page(&mut self, ui: &mut egui::Ui) {
        let th = self.th;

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
        widgets::setting_row(ui, &th, widgets::I_GLOBE, &tr!("ui.set.lang"), "", |ui| {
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
            widgets::setting_row(ui, &th, widgets::I_LAYERS, &tr!("ui.set.glass"), &sub, |ui| {
                flip = widgets::switch(ui, &th, &tr!("ui.set.glass"), want && can, can).clicked();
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
            let notify = s.notify;
            super::section(ui, &th, &tr!("ui.set.update"));
            let mut flip = false;
            widgets::setting_row(ui, &th, widgets::I_BELL, &tr!("ui.set.notify"), &tr!("ui.set.notify.s"), |ui| {
                flip = widgets::switch(ui, &th, &tr!("ui.set.notify"), notify, true).clicked();
            });
            if flip {
                self.save_pref(|s| s.notify = !notify);
            }
        }

        super::section(ui, &th, &tr!("ui.set.about"));
        let mut open = false;
        let mut toggle = false;
        widgets::card(ui, &th, sz::S16, |ui| {
            ui.spacing_mut().item_spacing.y = sz::S8;
            ui.horizontal(|ui| {
                widgets::text(ui, &format!("Reinstall Kit {}", env!("CARGO_PKG_VERSION")), semi(sz::BODY), th.t);
                widgets::text(ui, &tr!("ui.set.about.s"), font(sz::BODY), th.t2);
            });
            widgets::para(ui, &tr!("ui.set.file"), th.t2);
            ui.add(egui::Label::new(egui::RichText::new(settings_path().display().to_string()).font(mono(sz::MONO)).color(th.t)).wrap());
            self.release.poll();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sz::S8;
                open = widgets::small_button(ui, &th, Kind::Secondary, Some(widgets::I_FOLDER), &tr!("ui.openfolder"), true).clicked();
                let icon = if self.about_open { widgets::I_DOWN } else { widgets::I_RIGHT };
                toggle = widgets::small_button(ui, &th, Kind::Secondary, Some(icon), &tr!("ui.set.notinkit"), true).clicked();
                let check = tr!("ui.release.check");
                let busy = tr!("ui.release.busy");
                let checking = matches!(self.release, Release::Checking(_));
                let label = if checking { &busy } else { &check };
                if widgets::button_sized(ui, &th, Kind::Secondary, Some(widgets::I_SYNC), label, !checking, sz::BTN_SM_H, &check).clicked() {
                    self.release = Release::start(ui.ctx().clone());
                    ui.ctx().request_repaint();
                }
            });
            if !matches!(self.release, Release::Idle) {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = sz::S8;
                    let link = |ui: &mut egui::Ui, kind, label: &str, url: &str| {
                        if widgets::small_button(ui, &th, kind, None, label, true).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                    };
                    match &self.release {
                        Release::Idle => {}
                        Release::Checking(_) => widgets::text(ui, &tr!("ui.release.checking"), font(sz::BODY), th.t2),
                        Release::UpToDate => {
                            widgets::glyph(ui, widgets::I_CHECK, icons(sz::ICON), th.ok);
                            widgets::text(ui, &tr!("ui.release.current"), font(sz::BODY), th.ok);
                        }
                        Release::Available(ver) => {
                            widgets::text(ui, &tr!("ui.release.available", ver), semi(sz::BODY), th.acct);
                            link(ui, Kind::Primary, &tr!("ui.release.download"), INSTALLER);
                            link(ui, Kind::Link, &tr!("ui.release.notes"), PAGE);
                        }
                        Release::Error => {
                            widgets::text(ui, &tr!("ui.release.error"), font(sz::BODY), th.warn);
                            link(ui, Kind::Link, &tr!("ui.release.page"), PAGE);
                        }
                    }
                });
            }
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
