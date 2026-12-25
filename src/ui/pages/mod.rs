//! The pages of the window. Each one is a group of `impl App` methods; the state lives in `App`.
pub(super) mod home;
mod restore;
mod settings;
mod setup;
#[cfg(test)]
pub(super) use setup::step_days as step_days_for_test;

use super::theme::sz;
use super::theme::{font, mono, semi, Theme, Tone};
use super::widgets::{self, Kind};
use super::App;
use crate::tr;
use eframe::egui::{self, Margin, Rounding, Stroke};

/// The big title of a page and the grey line under it.
pub fn head(ui: &mut egui::Ui, th: &Theme, title: &str, sub: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = sz::S4;
        widgets::text(ui, title, semi(sz::H1), th.t);
        if !sub.is_empty() {
            widgets::para(ui, sub, th.t2);
        }
    });
}

/// A heading inside a page.
pub fn section(ui: &mut egui::Ui, th: &Theme, title: &str) {
    ui.add_space(sz::S4);
    widgets::text(ui, title, semi(sz::LEAD), th.t);
}

/// "12,4 ГБ из 54,3 ГБ · 290 МБ/с · осталось около 2 мин".
fn speed_line(done: u64, total: u64, from: Option<(std::time::Instant, u64)>) -> (String, String) {
    let left = tr!("ui.run.bytes", crate::lang::fmt_size(done), crate::lang::fmt_size(total));
    let Some((t0, d0)) = from else { return (left, String::new()) };
    let secs = t0.elapsed().as_secs_f64();
    if secs < 2.0 || done <= d0 {
        return (left, String::new());
    }
    let rate = (done - d0) as f64 / secs;
    let rest = (total.saturating_sub(done)) as f64 / rate.max(1.0);
    let eta = if rest < 60.0 { tr!("ui.run.eta.s", rest.ceil() as u64) } else { tr!("ui.run.eta.m", (rest / 60.0).ceil() as u64) };
    (left, format!("{}/{}  ·  {}", crate::lang::fmt_size(rate as u64), tr!("ui.run.sec"), eta))
}

impl App {
    /// The progress block of a running job: what is being done, a bar (by bytes when the job reports
    /// them, otherwise by steps) and, for updating, the "Stop" button.
    fn run_block(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let Some(job) = &self.job else { return };
        let (i, n, label) = self.prog.clone();
        let (done, total) = self.bytes;
        ui.horizontal(|ui| {
            widgets::text(ui, if label.is_empty() { "…" } else { &label }, semi(sz::BODY), th.t);
            if n > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::text(ui, &tr!("ui.run.step", i.min(n), n), font(sz::BODY), th.t2);
                });
            }
        });
        let frac = if total > 0 {
            Some(done as f32 / total as f32)
        } else if n > 0 && i > 0 {
            Some((i - 1) as f32 / n as f32)
        } else {
            None
        };
        widgets::progress(ui, &th, frac, sz::S8);
        if total > 0 {
            let (left, right) = speed_line(done, total, job.bytes_from);
            ui.horizontal(|ui| {
                widgets::text(ui, &left, font(sz::BODY), th.t2);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| widgets::text(ui, &right, font(sz::BODY), th.t2));
            });
        }
        let can_stop = job.kind != super::JobKind::Check;
        let stopping = job.stopping;
        if can_stop {
            let label = if stopping { tr!("ui.run.stopping") } else { tr!("ui.run.stop") };
            if widgets::button(ui, &th, Kind::Secondary, Some(widgets::I_STOP), &label, !stopping).clicked() {
                self.stop_job();
            }
        }
    }

    /// "Details": the report as selectable text, with "Copy report".
    fn details(&mut self, ui: &mut egui::Ui) {
        let th = self.th;
        let open = self.details;
        let label = tr!("ui.details");
        if widgets::button(ui, &th, Kind::Link, Some(if open { widgets::I_DOWN } else { widgets::I_RIGHT }), &label, true).clicked() {
            self.details = !open;
        }
        if self.details {
            self.log_view(ui, sz::REPORT_H);
            if self.job.is_some() {
                self.copy_button(ui);
            }
        }
    }

    pub(super) fn log_view(&mut self, ui: &mut egui::Ui, h: f32) {
        let th = self.th;
        egui::Frame::none().fill(th.logbg).stroke(Stroke::new(sz::STROKE_HAIRLINE, th.gs)).rounding(Rounding::same(sz::R_CONTROL)).inner_margin(Margin::same(sz::S12)).show(
            ui,
            |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::both().max_height(h).auto_shrink([false, true]).stick_to_bottom(self.job.is_some()).show(ui, |ui| {
                    ui.style_mut().interaction.selectable_labels = true;
                    let mut text = self.log.as_str();
                    ui.add(egui::TextEdit::multiline(&mut text).font(mono(sz::MONO)).text_color(th.t).frame(false).desired_width(f32::INFINITY).desired_rows(1));
                });
            },
        );
    }

    fn copy_button(&mut self, ui: &mut egui::Ui) {
        if widgets::small_button(ui, &self.th, Kind::Secondary, Some(widgets::I_COPY), &tr!("ui.copy"), !self.log.is_empty()).clicked() {
            ui.ctx().copy_text(self.log.clone());
            self.toast(tr!("ui.copied"));
        }
    }

    /// The lines of the report that start with "ИТОГ:", without that word.
    fn summary_lines(&self) -> Vec<String> {
        let total = tr!("upd.total");
        self.log.lines().filter_map(|l| l.trim().strip_prefix(total.as_str()).map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect()
    }
}

/// A heading of a report: a line at the left edge written in capitals ("ПАПКИ", "АВТОМАТИКА").
pub fn is_heading(line: &str) -> bool {
    let t = line.trim();
    !line.starts_with(' ') && t.chars().any(|c| c.is_alphabetic()) && t == t.to_uppercase()
}

/// Opens a folder in Explorer.
pub fn open_folder(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

/// Tone of a check line: "  [ок]  ...", "  [!!]  ...", "        note".
pub fn check_line(line: &str) -> Option<(Tone, String)> {
    let (ok, bad) = (tr!("chk.mark.ok"), tr!("chk.mark.bad"));
    let t = line.trim_start();
    if let Some(r) = t.strip_prefix(ok.as_str()) {
        Some((Tone::Ok, r.trim().to_string()))
    } else if let Some(r) = t.strip_prefix(bad.as_str()) {
        Some((Tone::Warn, r.trim().to_string()))
    } else if line.starts_with("  ") && !t.is_empty() {
        Some((Tone::Neutral, t.to_string()))
    } else {
        None
    }
}
