//! The Library screen: the parts already imported into the library folder,
//! with the footprint of any of them one click away.

use std::time::SystemTime;

use super::theme::{icon, p};
use super::widgets::*;
use super::*;
use crate::library::{self, LibraryPart};

/// The footprint drawing of the part that is expanded in the list.
pub(super) struct LibraryPreview {
    name: String,
    footprint: Result<Footprint, String>,
    view: FootprintView,
}

impl LoaderApp {
    /// Read the library folder again.
    pub(super) fn refresh_library(&mut self) {
        let dir = self.current_settings().library_dir();
        self.library = library::scan(&dir);
        self.library_names = self
            .library
            .iter()
            .map(|part| part.name.to_ascii_lowercase())
            .collect();
        self.library_dir_seen = dir;
        if let Some(open) = &self.library_open {
            if !self.library.iter().any(|part| &part.name == open) {
                self.library_open = None;
                self.library_preview = None;
            }
        }
    }

    pub(super) fn ui_library_view(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let dir = self.current_settings().library_dir();
        let mut refresh = false;
        let mut open_dir = false;
        let mut find_parts = false;

        ui.horizontal(|ui| {
            ui.label(heading("Your library", 22.0));
            pill(
                ui,
                &format!("{} parts", self.library.len()),
                pal.accent_text,
                pal.accent_soft,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(secondary_button("Open folder").icon(icon::FOLDER))
                    .clicked()
                {
                    open_dir = true;
                }
                if ui
                    .add(ghost_button("Refresh").icon(icon::RETRY))
                    .on_hover_text("Read the library folder again")
                    .clicked()
                {
                    refresh = true;
                }
            });
        });
        ui.label(small_muted(format!("{}", dir.display())));
        ui.add_space(10.0);

        if self.library.is_empty() {
            card(
                ui,
                "library-empty",
                false,
                egui::Margin::symmetric(20, 10),
                |ui| {
                    ui.set_width(ui.available_width());
                    empty_state(
                    ui,
                    icon::LIBRARY,
                    "Nothing in your library yet",
                    "Parts you download are listed here with their footprint, so you can check them before opening KiCad.",
                );
                    ui.vertical_centered(|ui| {
                        if ui
                            .add(
                                primary_button("Find parts")
                                    .icon(icon::SEARCH)
                                    .min_size(Vec2::new(150.0, 40.0)),
                            )
                            .clicked()
                        {
                            find_parts = true;
                        }
                        ui.add_space(20.0);
                    });
                },
            );
        } else {
            ui.add_sized(
                Vec2::new(320.0, 34.0),
                egui::TextEdit::singleline(&mut self.library_filter)
                    .margin(egui::Margin::symmetric(12, 8))
                    .hint_text("Filter your parts"),
            );
            ui.add_space(10.0);
            self.ui_library_list(ui);
        }

        if refresh {
            self.refresh_library();
        }
        if open_dir {
            open_folder(&dir);
        }
        if find_parts {
            self.go(View::Search);
            self.focus_search = true;
        }
    }

    fn ui_library_list(&mut self, ui: &mut egui::Ui) {
        let needle = self.library_filter.trim().to_ascii_lowercase();
        let parts: Vec<LibraryPart> = self
            .library
            .iter()
            .filter(|part| {
                needle.is_empty()
                    || format!("{} {} {}", part.name, part.manufacturer, part.description)
                        .to_ascii_lowercase()
                        .contains(&needle)
            })
            .cloned()
            .collect();
        let mut toggle: Option<LibraryPart> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if parts.is_empty() {
                    empty_state(
                        ui,
                        icon::FILE_SEARCH,
                        "No part matches",
                        "Check the spelling or clear the filter.",
                    );
                }
                for part in &parts {
                    if self.ui_library_row(ui, part) {
                        toggle = Some(part.clone());
                    }
                    ui.add_space(8.0);
                }
            });

        if let Some(part) = toggle {
            if self.library_open.as_deref() == Some(part.name.as_str()) {
                self.library_open = None;
                self.library_preview = None;
            } else {
                self.library_preview = Some(LibraryPreview {
                    name: part.name.clone(),
                    footprint: match &part.footprint_file {
                        Some(file) => std::fs::read_to_string(file)
                            .map_err(|error| format!("cannot read {}: {}", file.display(), error))
                            .and_then(|text| footprint::parse(&text)),
                        None => Err("The library has no footprint file for this part.".to_string()),
                    },
                    view: FootprintView::default(),
                });
                self.library_open = Some(part.name);
            }
        }
    }

    /// One row; returns true when the user asked to expand or collapse it.
    fn ui_library_row(&mut self, ui: &mut egui::Ui, part: &LibraryPart) -> bool {
        let pal = p();
        let expanded = self.library_open.as_deref() == Some(part.name.as_str());
        let mut clicked = false;

        card(
            ui,
            ("library", &part.name),
            true,
            egui::Margin::same(14),
            |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(10), pal.accent_soft);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        icon::CHIP,
                        FontId::proportional(22.0),
                        pal.accent_text,
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let title = ui.add(
                            egui::Label::new(heading(&part.name, 15.5)).sense(egui::Sense::click()),
                        );
                        if title
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            clicked = true;
                        }
                        let meta = match (part.manufacturer.is_empty(), part.description.is_empty())
                        {
                            (false, false) => {
                                format!("{}  ·  {}", part.manufacturer, part.description)
                            }
                            (false, true) => part.manufacturer.clone(),
                            (true, false) => part.description.clone(),
                            (true, true) => String::new(),
                        };
                        if !meta.is_empty() {
                            ui.add(egui::Label::new(small_muted(clip_text(&meta, 90))).truncate());
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let caret = if expanded {
                            icon::CARET_DOWN
                        } else {
                            icon::CARET_RIGHT
                        };
                        if ui
                            .add(ghost_button("").icon(caret))
                            .on_hover_text(if expanded {
                                "Hide footprint"
                            } else {
                                "Show footprint"
                            })
                            .clicked()
                        {
                            clicked = true;
                        }
                        ui.spacing_mut().item_spacing.x = 6.0;
                        badge(ui, icon::CUBE, "3D model", part.has_3d);
                        badge(
                            ui,
                            icon::CIRCUIT,
                            "Footprint",
                            part.footprint_file.is_some(),
                        );
                    });
                });

                if expanded {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    self.ui_library_preview(ui, part);
                }
            },
        );
        clicked
    }

    fn ui_library_preview(&mut self, ui: &mut egui::Ui, part: &LibraryPart) {
        let pal = p();
        let Some(preview) = self
            .library_preview
            .as_mut()
            .filter(|p| p.name == part.name)
        else {
            return;
        };
        let side = 280.0_f32.min(ui.available_width() - 20.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| match &preview.footprint {
                Ok(footprint) => {
                    preview::paint_footprint(ui, footprint, &mut preview.view, side);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                secondary_button("+")
                                    .small()
                                    .min_size(Vec2::new(30.0, 28.0)),
                            )
                            .clicked()
                        {
                            preview.view.zoom_by(1.25);
                        }
                        if ui
                            .add(
                                secondary_button("−")
                                    .small()
                                    .min_size(Vec2::new(30.0, 28.0)),
                            )
                            .clicked()
                        {
                            preview.view.zoom_by(1.0 / 1.25);
                        }
                        if ui
                            .add(ghost_button("Reset").icon(icon::RETRY).small())
                            .clicked()
                        {
                            preview.view.reset();
                        }
                    });
                }
                Err(message) => {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(12), pal.raised);
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(20.0)), |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(side / 2.0 - 34.0);
                            ui.label(
                                RichText::new(icon::WARNING_CIRCLE)
                                    .size(28.0)
                                    .color(pal.error),
                            );
                            ui.label(RichText::new(message).size(13.0).color(pal.muted));
                        });
                    });
                }
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                fact(
                    ui,
                    "Footprint",
                    if part.footprint.is_empty() {
                        "–"
                    } else {
                        &part.footprint
                    },
                );
                if let Ok(footprint) = &preview.footprint {
                    fact(ui, "Pads", &footprint.pads.len().to_string());
                }
                if let Some(file) = &part.footprint_file {
                    fact(ui, "File", &file.display().to_string());
                }
                if let Some(time) = part.modified {
                    fact(ui, "Imported", &ago(time));
                }
            });
        });
    }
}

fn fact(ui: &mut egui::Ui, name: &str, value: &str) {
    ui.label(small_muted(name));
    ui.add(egui::Label::new(RichText::new(value).size(13.0).color(p().text)).wrap());
}

/// "today", "3 days ago", … for a file time.
fn ago(time: SystemTime) -> String {
    let Ok(elapsed) = SystemTime::now().duration_since(time) else {
        return "just now".to_string();
    };
    let days = elapsed.as_secs() / 86_400;
    match days {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        2..=59 => format!("{} days ago", days),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}
