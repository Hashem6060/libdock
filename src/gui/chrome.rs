//! The frame around every screen: top bar with tabs, status bar, the
//! registration notice, the activity log and the shortcut list.

use super::theme::{self, icon, mix, p, with_alpha, Weight};
use super::widgets::*;
use super::*;

impl LoaderApp {
    /// Logo, tabs, destination and quick toggles.
    pub(super) fn ui_top_bar(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), egui::Sense::hover());
            paint_logo(ui.painter(), rect);
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(2.0);
                ui.label(heading("libdock", 19.0));
                ui.label(small_muted("Parts for KiCad"));
            });
            ui.add_space(22.0);

            let on_search = matches!(self.view, View::Search | View::Detail);
            if tab(ui, icon::SEARCH, "Search", on_search).clicked() && !on_search {
                self.go(if self.detail.is_some() {
                    View::Detail
                } else {
                    View::Search
                });
            }
            if tab(ui, icon::LIBRARY, "Library", self.view == View::Library).clicked() {
                self.go(View::Library);
            }
            if tab(ui, icon::SETTINGS, "Settings", self.view == View::Settings).clicked() {
                self.go(View::Settings);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(ghost_button("").icon(icon::KEYBOARD))
                    .on_hover_text("Keyboard shortcuts (F1)")
                    .clicked()
                {
                    self.show_shortcuts = !self.show_shortcuts;
                }
                let toggle = if self.dark_mode {
                    icon::SUN
                } else {
                    icon::MOON
                };
                if ui
                    .add(ghost_button("").icon(toggle))
                    .on_hover_text(if self.dark_mode {
                        "Switch to the light theme"
                    } else {
                        "Switch to the dark theme"
                    })
                    .clicked()
                {
                    self.dark_mode = !self.dark_mode;
                    theme::apply(ui.ctx(), self.dark_mode);
                }
                self.ui_destination_chip(ui);
            });
        });
        ui.add_space(6.0);
        let y = ui.cursor().top();
        let line = ui.available_rect_before_wrap();
        ui.painter().hline(
            line.x_range(),
            y,
            Stroke::new(1.0, with_alpha(pal.border, 0.8)),
        );
        ui.add_space(1.0);
    }

    /// Where parts are saved, and whether KiCad knows the library. Clicking it
    /// opens the Settings.
    fn ui_destination_chip(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let settings = self.current_settings();
        let (dot, state) = match &self.registration {
            Some(Ok(status)) if status.complete() => (pal.success, "Registered in KiCad"),
            Some(Ok(_)) => (pal.warning, "Not registered in KiCad yet"),
            Some(Err(_)) => (pal.warning, "KiCad setup incomplete"),
            None => (pal.subtle, ""),
        };
        let place = match settings.destination {
            Destination::Global => "Global library".to_string(),
            Destination::Project => match settings.project_dir.file_name() {
                Some(name) => format!("Project: {}", name.to_string_lossy()),
                None => "Project: not chosen".to_string(),
            },
        };
        let library = settings.library_dir();
        let text = format!("{}   {}", place, short_path(&library, 34));
        let galley =
            ui.painter()
                .layout_no_wrap(text, FontId::proportional(13.0), Color32::PLACEHOLDER);
        let size = Vec2::new(galley.size().x + 40.0, 32.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let hover =
            ui.ctx()
                .animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(16),
            mix(pal.raised, pal.hover, hover),
            Stroke::new(1.0, mix(pal.border, pal.border_strong, hover)),
            egui::StrokeKind::Inside,
        );
        painter.circle_filled(rect.left_center() + Vec2::new(16.0, 0.0), 4.0, dot);
        painter.galley_with_override_text_color(
            egui::pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0),
            galley,
            mix(pal.muted, pal.text, hover),
        );
        let tip = format!(
            "Parts are saved in\n{}\n{}\n\nClick to change where parts are saved.",
            library.display(),
            state
        );
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip)
            .clicked()
        {
            self.go(View::Settings);
        }
    }

    pub(super) fn ui_status_bar(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let busy = self.searching
            || self.signing_in
            || self
                .rows
                .iter()
                .any(|row| matches!(row.state, RowState::Downloading));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let color = if self.status_error {
                pal.error
            } else {
                pal.success
            };
            if busy {
                ring(ui, 14.0, pal.accent);
            } else {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.5, color);
            }
            ui.label(
                RichText::new(&self.status)
                    .size(12.5)
                    .color(if self.status_error {
                        pal.error
                    } else {
                        pal.muted
                    }),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .size(12.0)
                        .color(pal.subtle),
                );
                let label = if self.log_open {
                    "Hide activity log"
                } else {
                    "Activity log"
                };
                if ui
                    .add(ghost_button(label).icon(icon::TERMINAL).small())
                    .clicked()
                {
                    self.log_open = !self.log_open;
                }
            });
        });
        ui.add_space(6.0);
    }

    /// A notice above the results when KiCad's library tables do not list the
    /// library yet, with a one-click fix.
    pub(super) fn ui_registration_banner(&mut self, ui: &mut egui::Ui) {
        let (message, can_register) = match &self.registration {
            Some(Ok(status)) if !status.complete() => (
                if self.register_in_kicad {
                    "KiCad doesn't list this library yet. It is added automatically with your next download, or you can add it now."
                        .to_string()
                } else {
                    "KiCad doesn't list this library yet, so imported parts won't appear in KiCad."
                        .to_string()
                },
                true,
            ),
            Some(Err(error)) => (format!("{}.", error), false),
            _ => return,
        };
        let mut register = false;
        let mut settings_clicked = false;
        alert(ui, Tone::Warning, &message, |ui| {
            if can_register
                && ui
                    .add(secondary_button("Register in KiCad").small())
                    .clicked()
            {
                register = true;
            }
            if ui.add(ghost_button("Open Settings").small()).clicked() {
                settings_clicked = true;
            }
        });
        ui.add_space(10.0);
        if register {
            self.register_now();
        }
        if settings_clicked {
            self.go(View::Settings);
        }
    }

    pub(super) fn ui_activity(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        egui::ScrollArea::vertical()
            .max_height(180.0)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for line in &self.logs {
                    let lower = line.to_ascii_lowercase();
                    let is_error = lower.contains("fail") || lower.contains("error");
                    ui.label(
                        RichText::new(line)
                            .monospace()
                            .size(12.0)
                            .color(if is_error { pal.error } else { pal.muted }),
                    );
                }
            });
    }

    /// The list of keyboard shortcuts (F1).
    pub(super) fn ui_shortcuts_window(&mut self, ctx: &Context) {
        if !self.show_shortcuts {
            return;
        }
        let pal = p();
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let rows: [(Vec<String>, &str); 8] = [
            (vec![modifier.into(), "K".into()], "Focus the search box"),
            (
                vec![modifier.into(), "1".into(), "2".into(), "3".into()],
                "Search, Library, Settings",
            ),
            (vec![modifier.into(), ",".into()], "Open Settings"),
            (
                vec!["Alt".into(), "←".into(), "→".into()],
                "Previous or next page of results",
            ),
            (vec!["Esc".into()], "Back from the part details"),
            (
                vec![modifier.into(), "Enter".into()],
                "Download the part that is open",
            ),
            (vec!["Enter".into()], "Search, in the search box"),
            (vec!["F1".into()], "Show or hide this list"),
        ];
        let mut open = true;
        egui::Window::new(RichText::new("Keyboard shortcuts").semibold())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(pal.surface)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 12.0);
                egui::Grid::new("shortcut-grid")
                    .num_columns(2)
                    .spacing(Vec2::new(24.0, 12.0))
                    .show(ui, |ui| {
                        for (keys, what) in rows {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                for key in keys.iter() {
                                    key_cap(ui, key);
                                }
                            });
                            ui.label(muted(what));
                            ui.end_row();
                        }
                    });
            });
        if !open {
            self.show_shortcuts = false;
        }
    }
}

/// One keyboard key drawn as a small cap.
fn key_cap(ui: &mut egui::Ui, key: &str) {
    let pal = p();
    let galley = ui.painter().layout_no_wrap(
        key.to_string(),
        FontId::new(12.0, theme::semibold_family()),
        Color32::PLACEHOLDER,
    );
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new((galley.size().x + 14.0).max(26.0), 24.0),
        egui::Sense::hover(),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        pal.raised,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley_with_override_text_color(
        rect.center() - galley.size() / 2.0,
        galley,
        pal.text,
    );
}
