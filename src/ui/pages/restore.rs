//! Restore: which kit, what to bring back, "Only show" first, the real thing behind a confirmation.
use super::super::theme::sz;
use super::super::theme::{font, mono, semi, Tone};
use super::super::widgets::{self, Kind, Lead, Row};
use super::super::{place_name, when, App, JobKind, Modal};
use crate::{restore, tr};
use eframe::egui::{self, Align, Layout};
use std::path::Path;

/// The four groups of steps (indexes into `restore::STEPS`).
const GROUPS: [(&str, &[usize]); 4] = [("ui.rst.g.mine", &[0, 1, 2]), ("ui.rst.g.programs", &[3, 4, 5]), ("ui.rst.g.system", &[6, 7]), ("ui.rst.g.extra", &[8, 9])];

impl App {
    pub(in super::super) fn restore_page(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let kit = self.kit();
        if self.own_kit.is_some() {
            let k = kit.clone().unwrap_or_default();
            let updated = std::fs::metadata(Path::new(&k).join("_updated.txt")).and_then(|m| m.modified()).ok();
            let sub = match updated {
                Some(t) => tr!("ui.rst.kit.s", k, when(t)),
                None => tr!("ui.rst.kit.s0", k),
            };
            super::head(ui, &th, &tr!("ui.rst.kit.t"), &sub);
        } else {
            super::head(ui, &th, &tr!("ui.rst.t"), &tr!("ui.rst.s"));
            self.kit_card(ui, kit.as_deref());
        }
        let busy = self.job.is_some();
        // What is going on comes first, so it is in view without scrolling.
        let running = self.job.as_ref().map(|j| !j.kind.on_home()).unwrap_or(false);
        let finished = self.done.as_ref().map(|d| !d.kind.on_home()).unwrap_or(false);
        if running {
            widgets::glass(ui, &th, 16.0, 20.0, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.horizontal(|ui| {
                    widgets::spinner(ui, 18.0, th.acc);
                    let t = if self.job.as_ref().map(|j| j.kind == JobKind::RestoreDry).unwrap_or(false) { tr!("ui.rst.run.dry") } else { tr!("ui.rst.run") };
                    widgets::text(ui, &t, semi(sz::LEAD), th.t);
                });
                self.run_block(ui);
                self.log_view(ui, 260.0);
            });
        } else if finished {
            self.restore_result(ui);
        }
        // Steps.
        let (cols, w) = widgets::columns(ui.available_width(), 300.0, 12.0, GROUPS.len());
        for chunk in GROUPS.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (h, steps) in chunk {
                    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(w);
                        widgets::glass(ui, &th, 16.0, 16.0, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            widgets::text(ui, &tr!(h), semi(sz::LEAD), th.t);
                            ui.add_space(4.0);
                            for &i in steps.iter() {
                                let title = tr!(&format!("ui.rst.step.{}", restore::STEPS[i]));
                                let sub = tr!(&format!("ui.rst.step.{}.s", restore::STEPS[i]));
                                let mut r = Row::new(&title, &sub);
                                r.lead = Lead::Check(self.rst_on[i].into());
                                r.clickable = !busy;
                                r.enabled = !busy;
                                r.wrap = true;
                                if widgets::row(ui, &th, r).clicked() {
                                    self.rst_on[i] = !self.rst_on[i];
                                }
                            }
                        });
                    });
                }
            });
        }
        widgets::banner(ui, &th, Tone::Acc, &tr!("ui.rst.safe"));
        if self.own_kit.is_some() {
            widgets::para(ui, &tr!("ui.rst.kit.note"), th.t2);
        }
    }

    /// The bar at the bottom of the window: how many steps, "Only show" and "Restore…" (always in view).
    pub(in super::super) fn restore_footer(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let n = self.rst_on.iter().filter(|b| **b).count();
        let can = self.kit().is_some() && n > 0 && self.job.is_none();
        ui.horizontal(|ui| {
            widgets::text(ui, &tr!("ui.rst.count", n, restore::STEPS.len()), font(sz::BODY), th.t2);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if widgets::button(ui, &th, Kind::Primary, Some(widgets::I_VIEW), &tr!("rst.dlg.dry"), can).clicked() {
                    self.start_restore(true);
                }
                if widgets::button(ui, &th, Kind::DangerOutline, None, &tr!("ui.rst.real"), can).clicked() {
                    self.open_modal(Modal::Restore { ack: false });
                }
            });
        });
    }

    fn kit_card(&mut self, ui: &mut egui::Ui, kit: Option<&str>) {
        let th = self.th;
        let mut pick = false;
        widgets::card(ui, &th, 4.0, |ui| {
            ui.horizontal(|ui| {
                let w = ui.available_width() - 150.0;
                let (title, sub) = match kit {
                    Some(k) => {
                        let place = Path::new(k).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                        let updated = self.places.as_ref().and_then(|p| p.kit.as_ref()).filter(|x| x.0 == k).and_then(|x| x.1);
                        let name = place_name(&place, self.drive_of(&place));
                        (tr!("ui.rst.kit.on", name), updated.map(|t| tr!("ui.place.updated", when(t))).unwrap_or_else(|| k.to_string()))
                    }
                    None if self.places.is_none() => (tr!("ui.v.checking"), String::new()),
                    None => (tr!("ui.rst.nokit.t"), tr!("ui.rst.nokit.s")),
                };
                ui.allocate_ui_with_layout(egui::vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                    let mut r = Row::new(&title, &sub);
                    r.lead = Lead::Icon(widgets::I_DISK);
                    r.semi = true;
                    widgets::row(ui, &th, r);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    if widgets::small_button(ui, &th, Kind::Secondary, None, &tr!("ui.rst.other"), self.job.is_none()).clicked() {
                        pick = true;
                    }
                });
            });
        });
        if pick {
            self.pick_kit();
        }
    }

    /// After "Only show": the plan, by headings, as the restore reported it. After restoring: the result.
    fn restore_result(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let Some(d) = &self.done else { return };
        let (dry, code) = (d.kind == JobKind::RestoreDry, d.code);
        let sums = self.summary_lines();
        let mut close = false;
        widgets::glass(ui, &th, 16.0, 20.0, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.horizontal_top(|ui| {
                let (title, sub) = if dry {
                    (tr!("ui.rst.plan"), tr!("ui.rst.plan.s"))
                } else if code == 4 {
                    (tr!("ui.rst.stopped"), tr!("ui.rst.stopped.s"))
                } else if code == 0 {
                    (tr!("ui.rst.done"), sums.join("\n"))
                } else {
                    (tr!("ui.rst.done.warn"), sums.join("\n"))
                };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    widgets::text(ui, &title, semi(sz::LEAD), th.t);
                    widgets::para(ui, &sub, th.t2);
                });
            });
            if dry {
                // The page itself scrolls, so the plan is laid out in full.
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let total = tr!("upd.total");
                    for l in self.log.lines() {
                        let t = l.trim();
                        if t.is_empty() || t.starts_with(total.as_str()) {
                            continue;
                        }
                        if super::is_heading(l) {
                            ui.add_space(8.0);
                            widgets::text(ui, &super::super::cap(&t.to_lowercase()), semi(sz::BODY), th.t);
                        } else if !l.starts_with(' ') {
                            ui.add(egui::Label::new(egui::RichText::new(t).font(font(sz::BODY)).color(th.t2)).wrap());
                        } else {
                            ui.horizontal_top(|ui| {
                                ui.add_space(12.0);
                                ui.add(egui::Label::new(egui::RichText::new(t).font(mono(sz::MONO)).color(th.t)).wrap());
                            });
                        }
                    }
                });
            } else {
                self.log_view(ui, 260.0);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                self.copy_button(ui);
                if widgets::small_button(ui, &th, Kind::Secondary, None, &tr!("ui.close"), true).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.done = None;
        }
    }
}
