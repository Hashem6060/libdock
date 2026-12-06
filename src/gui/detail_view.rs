//! The detail screen of one search result: the real footprint drawn large, the
//! 3D picture, the facts about the model, and the Download button.

use super::theme::{icon, p, Weight};
use super::widgets::*;
use super::*;

impl LoaderApp {
    pub(super) fn ui_detail_view(&mut self, ui: &mut egui::Ui) {
        let Some(mut detail) = self.detail.take() else {
            self.view = View::Search;
            return;
        };
        let pal = p();
        let in_library = self.in_library(&detail.result.part_number);
        let mut back = false;
        let mut download = false;
        let mut show_folder = false;
        let viewport_height = ui.available_height();

        egui::ScrollArea::vertical()
            .id_salt(("detail-scroll", detail.generation))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Keep clear of the floating scroll bar.
                ui.set_max_width(ui.available_width() - 10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(secondary_button("Back to results").icon(icon::ARROW_LEFT))
                        .on_hover_text("Esc")
                        .clicked()
                    {
                        back = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can = detail.result.ecad_model || detail.result.model3d;
                        match &detail.state {
                            RowState::Downloading => {
                                ui.add_enabled(
                                    false,
                                    primary_button("Importing").min_size(Vec2::new(190.0, 40.0)),
                                );
                                ring(ui, 22.0, pal.accent);
                            }
                            RowState::Done => {
                                if ui
                                    .add(secondary_button("Show folder").icon(icon::FOLDER).min_size(Vec2::new(140.0, 40.0)))
                                    .clicked()
                                {
                                    show_folder = true;
                                }
                                pill(
                                    ui,
                                    &format!("{}  Imported to KiCad", icon::CHECK),
                                    pal.success,
                                    pal.success_soft,
                                );
                            }
                            _ => {
                                let label = if !can {
                                    "No model"
                                } else if in_library {
                                    "Download again"
                                } else {
                                    "Download to KiCad"
                                };
                                let button = if in_library {
                                    secondary_button(label)
                                } else {
                                    primary_button(label)
                                };
                                if ui
                                    .add_enabled(
                                        can,
                                        button.icon(icon::DOWNLOAD).min_size(Vec2::new(200.0, 40.0)),
                                    )
                                    .on_hover_text("Ctrl+Enter")
                                    .clicked()
                                {
                                    download = true;
                                }
                            }
                        }
                    });
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(heading(&detail.result.part_number, 28.0));
                    if in_library {
                        pill(ui, "In library", pal.accent_text, pal.accent_soft);
                    }
                });
                ui.label(
                    RichText::new(&detail.result.manufacturer)
                        .semibold()
                        .color(pal.muted),
                );
                if !detail.result.description.is_empty() {
                    ui.label(muted(&detail.result.description));
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    badge(ui, icon::CHIP, "Symbol", detail.result.ecad_model);
                    badge(ui, icon::CIRCUIT, "Footprint", detail.result.ecad_model);
                    badge(ui, icon::CUBE, "3D model", detail.result.model3d);
                    if !detail.result.package.is_empty() {
                        pill(ui, &detail.result.package, pal.muted, pal.raised);
                    }
                });
                if let RowState::Failed(message) = &detail.state {
                    ui.add_space(6.0);
                    alert(ui, Tone::Error, &clip_text(message, 240), |_| {});
                }
                ui.add_space(14.0);

                // Leave room for the header above and the facts below.
                let gap = 16.0;
                let inner = ((ui.available_width() - gap) / 2.0 - 34.0)
                    .min(viewport_height - 380.0)
                    .clamp(220.0, 440.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    // Center the pair when the window is wider than the cards.
                    let total = 2.0 * (inner + 34.0) + gap;
                    ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                    card(ui, "detail-footprint", false, egui::Margin::same(16), |ui| {
                      ui.vertical(|ui| {
                        ui.set_width(inner);
                        ui.horizontal(|ui| {
                            ui.label(heading("Footprint", 15.0));
                            if let Slot::Ready(_) = &detail.footprint {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(ghost_button("Reset").icon(icon::RETRY).small())
                                            .on_hover_text("Double-click the drawing also resets the view")
                                            .clicked()
                                        {
                                            detail.view.reset();
                                        }
                                        if ui.add(secondary_button("+").small().min_size(Vec2::new(30.0, 28.0))).clicked() {
                                            detail.view.zoom_by(1.25);
                                        }
                                        if ui.add(secondary_button("−").small().min_size(Vec2::new(30.0, 28.0))).clicked() {
                                            detail.view.zoom_by(1.0 / 1.25);
                                        }
                                    },
                                );
                            }
                        });
                        ui.add_space(4.0);
                        match &detail.footprint {
                            Slot::Loading => placeholder_square(
                                ui,
                                inner,
                                "Reading the real footprint from the model archive…",
                                true,
                                false,
                            ),
                            Slot::Failed(message) => {
                                placeholder_square(ui, inner, message, false, true)
                            }
                            Slot::Ready(footprint) => {
                                preview::paint_footprint(ui, footprint, &mut detail.view, inner);
                                ui.label(small_muted(
                                    "Drag to pan, Ctrl+scroll to zoom, double-click to reset.",
                                ));
                            }
                        }
                      });
                    });
                    card(ui, "detail-3d", false, egui::Margin::same(16), |ui| {
                      ui.vertical(|ui| {
                        ui.set_width(inner);
                        ui.horizontal(|ui| {
                            ui.label(heading("3D model", 15.0));
                        });
                        ui.add_space(4.0);
                        match &detail.render {
                            Slot::Loading => {
                                placeholder_square(ui, inner, "Loading the 3D picture…", true, false)
                            }
                            Slot::Failed(message) => {
                                placeholder_square(ui, inner, message, false, true)
                            }
                            Slot::Ready(texture) => {
                                let (rect, _) = ui
                                    .allocate_exact_size(Vec2::splat(inner), egui::Sense::hover());
                                ui.painter()
                                    .rect_filled(rect, CornerRadius::same(12), pal.tile);
                                let fit = (inner - 16.0) / texture.size_vec2().max_elem();
                                let drawn = egui::Rect::from_center_size(
                                    rect.center(),
                                    texture.size_vec2() * fit,
                                );
                                ui.painter().image(
                                    texture.id(),
                                    drawn,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    Color32::WHITE,
                                );
                                ui.label(small_muted(
                                    "Rendered by componentsearchengine.com.",
                                ));
                            }
                        }
                      });
                    });
                });

                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let Slot::Ready(footprint) = &detail.footprint {
                        pill(ui, &format!("Footprint {}", footprint.name), pal.text, pal.raised);
                        pill(ui, &format!("{} pads", footprint.pads.len()), pal.text, pal.raised);
                    }
                    if let Some(bytes) = detail.step_bytes {
                        pill(ui, &format!("STEP {}", format_size(bytes)), pal.text, pal.raised);
                    }
                    pill(ui, &format!("ID {}", detail.result.uid), pal.muted, pal.raised);
                });
                ui.add_space(10.0);
            });

        self.detail = Some(detail);
        if back {
            self.close_detail();
        } else if download {
            self.download_from_detail();
        } else if show_folder {
            open_folder(&self.current_settings().library_dir());
        }
    }
}

/// A square placeholder with a message, shown while a preview loads or when
/// it is not available.
fn placeholder_square(ui: &mut egui::Ui, side: f32, message: &str, busy: bool, error: bool) {
    let pal = p();
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(12), pal.raised);
    let center = rect.center();
    if busy {
        paint_ring(ui, center - Vec2::new(0.0, 22.0), 16.0, 3.0, pal.accent);
    } else {
        ui.painter().text(
            center - Vec2::new(0.0, 22.0),
            egui::Align2::CENTER_CENTER,
            if error {
                icon::WARNING_CIRCLE
            } else {
                icon::INFO
            },
            FontId::proportional(30.0),
            if error { pal.error } else { pal.subtle },
        );
    }
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(egui::Rect::from_center_size(
            center + Vec2::new(0.0, 36.0),
            Vec2::new(side - 40.0, 60.0),
        )),
        |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(message).size(13.0).color(if error {
                    pal.error
                } else {
                    pal.muted
                }));
            });
        },
    );
}
