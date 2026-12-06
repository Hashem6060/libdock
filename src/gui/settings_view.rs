//! The Settings page: where parts are saved (one global library, or inside a
//! single KiCad project), how KiCad finds them, how downloads behave, the
//! optional account, and appearance.

use super::*;

/// Width of the field labels, so every row lines up.
const LABEL_WIDTH: f32 = 130.0;

impl LoaderApp {
    pub(super) fn ui_settings_view(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.section_destination(ui);
                ui.add_space(12.0);
                self.section_downloads(ui);
                ui.add_space(12.0);
                self.section_account(ui);
                ui.add_space(12.0);
                self.section_appearance(ui);
                ui.add_space(12.0);
            });
    }

    fn section_destination(&mut self, ui: &mut egui::Ui) {
        section(
            ui,
            "Where to save parts",
            "Keep one library for all your KiCad projects, or keep the parts inside a single project.",
            |ui| {
                ui.columns(2, |columns| {
                    if option_card(
                        &mut columns[0],
                        self.destination == Destination::Global,
                        "Global library",
                        "One library shared by every KiCad project: parts you download are available everywhere. It is listed in KiCad's own library tables.",
                    )
                    .clicked()
                    {
                        self.destination = Destination::Global;
                    }
                    if option_card(
                        &mut columns[1],
                        self.destination == Destination::Project,
                        "Project library",
                        "Parts are saved inside one KiCad project and listed in that project's tables. 3D models use ${KIPRJMOD}, so the project can be moved or shared.",
                    )
                    .clicked()
                    {
                        self.destination = Destination::Project;
                    }
                });
                ui.add_space(14.0);

                match self.destination {
                    Destination::Global => self.global_fields(ui),
                    Destination::Project => self.project_fields(ui),
                }
                ui.add_space(10.0);
                self.registration_block(ui);
            },
        );
    }

    fn global_fields(&mut self, ui: &mut egui::Ui) {
        path_row(
            ui,
            "Library folder",
            &mut self.global_dir,
            "Where the Libdock_Parts files are written",
        );
        let detected = kicad::detect_config_dirs();
        let hint = match detected.first() {
            Some(dir) => format!("Detected automatically: {}", dir.display()),
            None => "KiCad's settings folder was not found; choose it here".to_string(),
        };
        path_row(ui, "KiCad settings", &mut self.kicad_config, &hint);
        ui.label(
            RichText::new(
                "The KiCad settings folder holds sym-lib-table and fp-lib-table. Leave it empty to use the newest KiCad found.",
            )
            .small()
            .color(ui.visuals().weak_text_color()),
        );
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.register_in_kicad,
            "List the library in KiCad's global tables after every import",
        );
    }

    fn project_fields(&mut self, ui: &mut egui::Ui) {
        path_row(
            ui,
            "Project folder",
            &mut self.project_dir,
            "The folder that contains your .kicad_pro file",
        );
        let (message, color) = self.project_check();
        ui.horizontal(|ui| {
            ui.add_space(LABEL_WIDTH + 8.0);
            ui.label(RichText::new(message).small().color(color));
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            field_label(ui, "Library subfolder", 34.0);
            ui.add_sized(
                Vec2::new(300.0, 34.0),
                egui::TextEdit::singleline(&mut self.project_subdir)
                    .hint_text(DEFAULT_PROJECT_SUBDIR),
            );
        });
        ui.horizontal(|ui| {
            ui.add_space(LABEL_WIDTH + 8.0);
            ui.label(
                RichText::new(format!(
                    "Parts will be saved in {}",
                    self.current_settings().library_dir().display()
                ))
                .small()
                .color(ui.visuals().weak_text_color()),
            );
        });
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.register_in_kicad,
            "List the library in the project's sym-lib-table and fp-lib-table after every import",
        );
    }

    /// Say whether the chosen project folder looks like a KiCad project.
    fn project_check(&self) -> (String, Color32) {
        let dir = self.project_dir.trim();
        if dir.is_empty() {
            return (
                "Choose the folder that contains your KiCad project.".to_string(),
                MUTED,
            );
        }
        let path = Path::new(dir);
        if !path.is_dir() {
            return ("This folder does not exist.".to_string(), ERROR);
        }
        match project_file_name(path) {
            Some(name) => (format!("✓ KiCad project found: {}", name), SUCCESS),
            None => (
                "No .kicad_pro file in this folder. Is this the project folder?".to_string(),
                WARNING,
            ),
        }
    }

    /// Whether KiCad's tables list the library, with a button to fix it.
    fn registration_block(&mut self, ui: &mut egui::Ui) {
        let settings = self.current_settings();
        let target = kicad::target(&settings);
        let registration = self.registration.clone();
        let mut register = false;
        let mut open = false;

        CardFrame::new()
            .fill(FIELD)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("KiCad library tables")
                        .strong()
                        .color(ui.visuals().text_color()),
                );
                let weak = ui.visuals().weak_text_color();
                match (&registration, &target) {
                    (Some(Ok(status)), Ok(target)) => {
                        status_line(ui, "Symbols", status.symbols);
                        status_line(ui, "Footprints", status.footprints);
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                target.label,
                                target.symbol_table.display()
                            ))
                            .small()
                            .color(weak),
                        );
                    }
                    (_, Err(error)) | (Some(Err(error)), _) => {
                        ui.label(RichText::new(error).small().color(WARNING));
                    }
                    _ => {}
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let complete = matches!(&registration, Some(Ok(status)) if status.complete());
                    let button = if complete {
                        secondary_button("Register again")
                    } else {
                        primary_button("Register in KiCad now")
                    };
                    if ui.add_enabled(target.is_ok(), button.min_size(Vec2::new(170.0, 34.0))).clicked() {
                        register = true;
                    }
                    if ui
                        .add(secondary_button("Open library folder").min_size(Vec2::new(150.0, 34.0)))
                        .clicked()
                    {
                        open = true;
                    }
                });
                ui.label(
                    RichText::new("Restart KiCad, or reopen the project, to see changes made to its library tables.")
                        .small()
                        .color(weak),
                );
            });

        if register {
            self.register_now();
        }
        if open {
            open_folder(&settings.library_dir());
        }
    }

    fn section_downloads(&mut self, ui: &mut egui::Ui) {
        section(ui, "Downloads", "How downloaded parts are handled.", |ui| {
            path_row(
                ui,
                "ZIP folder",
                &mut self.downloads_dir,
                "Where the downloaded LIB_*.zip files are saved",
            );
            ui.add_space(6.0);
            ui.checkbox(
                &mut self.keep_zip,
                "Keep the downloaded ZIP after importing it",
            );
            ui.checkbox(
                &mut self.overwrite,
                "Replace parts that are already in the library",
            );
            ui.checkbox(
                &mut self.no_import,
                "Download only: save the ZIP but do not import it into KiCad",
            );
        });
    }

    fn section_account(&mut self, ui: &mut egui::Ui) {
        let mut test = false;
        section(
            ui,
            "Component Search Engine account (optional)",
            "Searching and downloading work without an account. Enter one only if the site starts requiring it.",
            |ui| {
                ui.horizontal(|ui| {
                    field_label(ui, "Email", 34.0);
                    ui.add_sized(
                        Vec2::new(340.0, 34.0),
                        egui::TextEdit::singleline(&mut self.email).hint_text("you@example.com"),
                    );
                });
                ui.horizontal(|ui| {
                    field_label(ui, "Password", 34.0);
                    ui.add_sized(
                        Vec2::new(340.0, 34.0),
                        egui::TextEdit::singleline(&mut self.password)
                            .password(true)
                            .hint_text("Kept in memory for this session"),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(LABEL_WIDTH + 8.0);
                    let ready =
                        !self.signing_in && !self.email.trim().is_empty() && !self.password.is_empty();
                    if ui.add_enabled(ready, secondary_button("Test sign-in")).clicked() {
                        test = true;
                    }
                    if self.signing_in {
                        ui.spinner();
                    }
                    if let Some((note, is_error)) = &self.account_note {
                        ui.label(RichText::new(note).small().color(if *is_error {
                            ERROR
                        } else {
                            ui.visuals().weak_text_color()
                        }));
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "The email is saved with your settings. The password is never written to disk: it stays in memory until you close the program. When an account is entered it is used to sign in before each download; if the site's sign-in is offline the download continues without it.",
                    )
                    .small()
                    .color(ui.visuals().weak_text_color()),
                );
            },
        );
        if test {
            self.test_sign_in();
        }
    }

    fn section_appearance(&mut self, ui: &mut egui::Ui) {
        section(
            ui,
            "Appearance and tools",
            "Theme and the optional folder watcher.",
            |ui| {
                ui.horizontal(|ui| {
                    field_label(ui, "Theme", 30.0);
                    if ui.selectable_label(self.dark_mode, "  Dark  ").clicked() && !self.dark_mode
                    {
                        self.dark_mode = true;
                        apply_theme(ui.ctx(), true);
                    }
                    if ui.selectable_label(!self.dark_mode, "  Light  ").clicked() && self.dark_mode
                    {
                        self.dark_mode = false;
                        apply_theme(ui.ctx(), false);
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    field_label(ui, "Folder watcher", 34.0);
                    let label = if self.watcher.is_some() {
                        "Stop watching"
                    } else {
                        "Start watching"
                    };
                    if ui.add(secondary_button(label).min_size(Vec2::new(130.0, 34.0))).clicked() {
                        self.toggle_watcher();
                    }
                    ui.label(
                        RichText::new("Imports LIB_*.zip files you download in a browser into the same library.")
                            .small()
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            },
        );
    }

    /// Sticky bar with Save and Revert; shows when something is unsaved.
    pub(super) fn ui_settings_save_bar(&mut self, ui: &mut egui::Ui) {
        let dirty = format!("{:?}", self.current_settings()) != self.saved_snapshot;
        let mut save = false;
        let mut revert = false;
        ui.horizontal(|ui| {
            if dirty {
                ui.colored_label(WARNING, "●");
                ui.label(RichText::new("Unsaved changes").color(ui.visuals().text_color()));
                ui.label(
                    RichText::new("They apply now; Save keeps them for next time.")
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
            } else {
                ui.colored_label(SUCCESS, "●");
                ui.label(RichText::new("All changes saved").color(ui.visuals().weak_text_color()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(dirty, primary_button("Save settings"))
                    .clicked()
                {
                    save = true;
                }
                if ui.add_enabled(dirty, secondary_button("Revert")).clicked() {
                    revert = true;
                }
            });
        });
        if save {
            self.save_settings();
        }
        if revert {
            let saved = self.settings.clone();
            self.fill_form(&saved);
            self.set_status("Reverted to the saved settings.", false);
        }
    }

    pub(super) fn save_settings(&mut self) {
        let settings = self.current_settings();
        match settings.save(&self.config_dir) {
            Ok(()) => {
                self.saved_snapshot = format!("{:?}", settings);
                self.settings = settings;
                self.set_status("Settings saved.", false);
                self.add_log(format!("Saved settings in {}", self.config_dir.display()));
            }
            Err(error) => self.set_status(format!("Could not save settings: {}", error), true),
        }
    }

    /// List the library in KiCad's tables now (creating it first if needed).
    pub(super) fn register_now(&mut self) {
        match kicad::register(&self.current_settings()) {
            Ok(done) => {
                let message = done.summary();
                self.add_log(message.clone());
                self.set_status(message, false);
            }
            Err(error) => {
                let message = format!("Could not register the library in KiCad: {}", error);
                self.add_log(message.clone());
                self.set_status(message, true);
            }
        }
        self.registration_key.clear();
    }

    fn test_sign_in(&mut self) {
        self.signing_in = true;
        self.account_note = None;
        let email = self.email.trim().to_string();
        let password = self.password.clone();
        let tx = self.event_tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let result = Client::new().and_then(|client| client.sign_in(&email, &password));
            let _ = tx.send(UiEvent::SignInDone { result });
            ctx.request_repaint();
        });
    }
}

/// A selectable card with a radio dot, a title and a description.
fn option_card(ui: &mut egui::Ui, selected: bool, title: &str, body: &str) -> egui::Response {
    let (fill, border) = if selected {
        (Color32::from_rgb(46, 34, 12), ACCENT)
    } else {
        (FIELD, CARD_BORDER)
    };
    let width = ui.available_width();
    let inner = CardFrame::new()
        .fill(fill)
        .stroke(Stroke::new(if selected { 2.0 } else { 1.0 }, border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(width - 32.0);
            ui.set_min_height(96.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::hover());
                ui.painter().circle_stroke(
                    rect.center(),
                    8.0,
                    Stroke::new(2.0, if selected { ACCENT } else { MUTED }),
                );
                if selected {
                    ui.painter().circle_filled(rect.center(), 4.0, ACCENT);
                }
                ui.label(
                    RichText::new(title)
                        .strong()
                        .size(15.0)
                        .color(ui.visuals().text_color()),
                );
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(body)
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
        });
    inner
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A labelled path box with a Browse button.
fn path_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        field_label(ui, label, 34.0);
        let width = (ui.available_width() - 92.0).max(200.0);
        ui.add_sized(
            Vec2::new(width, 34.0),
            egui::TextEdit::singleline(value).hint_text(hint),
        );
        if ui
            .add(secondary_button("Browse").min_size(Vec2::new(80.0, 34.0)))
            .clicked()
        {
            let current = PathBuf::from(&*value);
            let dialog = if current.is_dir() {
                rfd::FileDialog::new().set_directory(current)
            } else {
                rfd::FileDialog::new()
            };
            if let Some(path) = dialog.pick_folder() {
                *value = path.to_string_lossy().into_owned();
            }
        }
    });
}

fn status_line(ui: &mut egui::Ui, name: &str, ok: bool) {
    ui.horizontal(|ui| {
        ui.colored_label(
            if ok { SUCCESS } else { WARNING },
            if ok { "✓" } else { "✗" },
        );
        ui.label(
            RichText::new(format!(
                "{}  {}",
                name,
                if ok { "listed" } else { "not listed yet" }
            ))
            .color(ui.visuals().text_color()),
        );
    });
}

/// The name of the first `.kicad_pro` file in `dir`.
fn project_file_name(dir: &Path) -> Option<String> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .map(|ext| ext.eq_ignore_ascii_case("kicad_pro"))
                .unwrap_or(false)
        })
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
}

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let program = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// A left-aligned field label that always takes `LABEL_WIDTH`, so the boxes
/// after it line up.
fn field_label(ui: &mut egui::Ui, text: &str, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_WIDTH, height), egui::Sense::hover());
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        ui.visuals().weak_text_color(),
    );
}
