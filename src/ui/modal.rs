//! Our own dialog: the window darkens, the dialog sits in the middle, Esc means the first button
//! ("Cancel" by convention), Enter presses the focused button, and the focus starts where the caller says.
use super::theme::sz;
use super::theme::{semi, Theme};
use super::widgets::{button, Kind};
use eframe::egui::{self, Align, Align2, Id, LayerId, Layout, Margin, Order, Rounding, Stroke};

pub struct Btn {
    pub kind: Kind,
    pub label: String,
    pub enabled: bool,
}
pub fn btn(kind: Kind, label: impl Into<String>) -> Btn {
    Btn { kind, label: label.into(), enabled: true }
}

/// Draws the dialog. `fresh` is true on the first frame, when the focus goes to `buttons[focus]`.
/// Returns the index of the pressed button; Esc gives 0.
pub fn show(ctx: &egui::Context, th: &Theme, title: &str, fresh: bool, focus: usize, buttons: &[Btn], body: impl FnOnce(&mut egui::Ui)) -> Option<usize> {
    let screen = ctx.screen_rect();
    ctx.layer_painter(LayerId::new(Order::Middle, Id::new("rk-scrim"))).rect_filled(screen, 0.0, th.scrim);
    let width = (screen.width() - 48.0).min(500.0);
    let mut out = None;
    egui::Area::new(Id::new("rk-modal"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .movable(false)
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(th.modal)
                .stroke(Stroke::new(1.0_f32, th.gs))
                .rounding(Rounding::same(sz::R_PANEL))
                .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 24.0), blur: 64.0, spread: 0.0, color: egui::Color32::from_black_alpha(90) })
                .show(ui, |ui| {
                    ui.set_width(width);
                    egui::Frame::none().inner_margin(Margin::same(24.0)).show(ui, |ui| {
                        ui.set_width(width - 48.0);
                        ui.spacing_mut().item_spacing.y = 12.0;
                        ui.label(egui::RichText::new(title).font(semi(sz::H2)).color(th.t));
                        egui::ScrollArea::vertical().max_height((screen.height() - 220.0).max(120.0)).show(ui, body);
                    });
                    egui::Frame::none()
                        .fill(th.footbg)
                        .rounding(Rounding { nw: 0.0, ne: 0.0, sw: 16.0, se: 16.0 })
                        .inner_margin(Margin::symmetric(24.0, 16.0))
                        .show(ui, |ui| {
                            ui.set_width(width - 48.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                for (i, b) in buttons.iter().enumerate().rev() {
                                    let r = button(ui, th, b.kind, None, &b.label, b.enabled);
                                    if fresh && i == focus {
                                        r.request_focus();
                                    }
                                    // The first frame belongs to the click that opened the dialog (egui lays a new
                                    // area out once before it knows its size), so it never presses anything here.
                                    if r.clicked() && !fresh {
                                        out = Some(i);
                                    }
                                }
                            });
                        });
                });
        });
    if out.is_none() && !fresh && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        out = Some(0);
    }
    out
}

/// A short message shown on the toast at the bottom of the window.
pub fn toast(ctx: &egui::Context, th: &Theme, text: &str) {
    egui::Area::new(Id::new("rk-toast")).order(Order::Tooltip).anchor(Align2::CENTER_BOTTOM, [0.0, -24.0]).interactable(false).show(ctx, |ui| {
        egui::Frame::none()
            .fill(th.modal)
            .stroke(Stroke::new(1.0_f32, th.gs))
            .rounding(Rounding::same(sz::R_CARD))
            .inner_margin(Margin::symmetric(16.0, 10.0))
            .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 8.0), blur: 24.0, spread: 0.0, color: th.shadow })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    super::widgets::glyph(ui, super::widgets::I_CHECK, super::theme::icons(sz::ICON), th.ok);
                    ui.label(egui::RichText::new(text).color(th.t));
                });
            });
    });
}
