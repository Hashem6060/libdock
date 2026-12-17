//! The Settings page: where parts are saved (one global library, or inside a
//! single KiCad project), how KiCad finds them, how downloads behave, the
//! optional account, and appearance.

use super::theme::{self, icon, mix, p, with_alpha, Weight};
use super::widgets::*;
use super::*;

/// Width of the field labels, so every row lines up.
const LABEL_WIDTH: f32 = 130.0;

impl LoaderApp {
    pub(super) fn ui_settings_view(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(heading("Settings", 22.0));
                ui.add_space(8.0);
                self.section_destination(ui);
                ui.add_space(14.0);
                self.section_downloads(ui);
                ui.add_space(14.0);
                self.section_account(ui);
                ui.add_space(14.0);
                self.section_updates(ui);
                ui.add_space(14.0);
                self.section_appearance(ui);
                ui.add_space(14.0);
            });
    }

    fn section_destination(&mut self, ui: &mut egui::Ui) {
        section(
            ui,
            icon::FOLDER,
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
        ui.label(small_muted(
            "The KiCad settings folder holds sym-lib-table and fp-lib-table. Leave it empty to use the newest KiCad found.",
        ));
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
                    .margin(egui::Margin::symmetric(12, 8))
                    .hint_text(DEFAULT_PROJECT_SUBDIR),
            );
        });
        ui.horizontal(|ui| {
            ui.add_space(LABEL_WIDTH + 8.0);
            ui.label(small_muted(format!(
                "Parts will be saved in {}",
                self.current_settings().library_dir().display()
            )));
        });
        ui.add_space(6.0);
        ui.checkbox(
            &mut self.register_in_kicad,
            "List the library in the project's sym-lib-table and fp-lib-table after every import",
        );
    }

    /// Say whether the chosen project folder looks like a KiCad project.
    fn project_check(&self) -> (String, Color32) {
        let pal = p();
        let dir = self.project_dir.trim();
        if dir.is_empty() {
            return (
                "Choose the folder that contains your KiCad project.".to_string(),
                pal.muted,
            );
        }
        let path = Path::new(dir);
        if !path.is_dir() {
            return ("This folder does not exist.".to_string(), pal.error);
        }
        match project_file_name(path) {
            Some(name) => (
                format!("{}  KiCad project found: {}", icon::CHECK, name),
                pal.success,
            ),
            None => (
                "No .kicad_pro file in this folder. Is this the project folder?".to_string(),
                pal.warning,
            ),
        }
    }

    /// Whether KiCad's tables list the library, with a button to fix it.
    fn registration_block(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let settings = self.current_settings();
        let target = kicad::target(&settings);
        let registration = self.registration.clone();
        let mut register = false;
        let mut open = false;

        egui::Frame::new()
            .fill(pal.raised)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("KiCad library tables").semibold().color(pal.text));
                match (&registration, &target) {
                    (Some(Ok(status)), Ok(target)) => {
                        status_line(ui, "Symbols", status.symbols);
                        status_line(ui, "Footprints", status.footprints);
                        ui.label(small_muted(format!(
                            "{} · {}",
                            target.label,
                            target.symbol_table.display()
                        )));
                    }
                    (_, Err(error)) | (Some(Err(error)), _) => {
                        ui.label(RichText::new(error).small().color(pal.warning));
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
                    if ui
                        .add_enabled(target.is_ok(), button.icon(icon::BOLT).min_size(Vec2::new(170.0, 36.0)))
                        .clicked()
                    {
                        register = true;
                    }
                    if ui
                        .add(secondary_button("Open library folder").icon(icon::FOLDER).min_size(Vec2::new(150.0, 36.0)))
                        .clicked()
                    {
                        open = true;
                    }
                });
                ui.label(small_muted(
                    "Restart KiCad, or reopen the project, to see changes made to its library tables.",
                ));
            });

        if register {
            self.register_now();
        }
        if open {
            open_folder(&settings.library_dir());
        }
    }

    fn section_downloads(&mut self, ui: &mut egui::Ui) {
        section(
            ui,
            icon::DOWNLOAD,
            "Downloads",
            "How downloaded parts are handled.",
            |ui| {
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
            },
        );
    }

    fn section_account(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let mut test = false;
        section(
            ui,
            icon::PACKAGE,
            "Component Search Engine account",
            "Searching works without an account, but the site now serves model downloads only to signed-in accounts. Enter your free account here.",
            |ui| {
                ui.horizontal(|ui| {
                    field_label(ui, "Email", 36.0);
                    ui.add_sized(
                        Vec2::new(340.0, 36.0),
                        egui::TextEdit::singleline(&mut self.email)
                            .margin(egui::Margin::symmetric(12, 9))
                            .hint_text("you@example.com"),
                    );
                });
                ui.horizontal(|ui| {
                    field_label(ui, "Password", 36.0);
                    ui.add_sized(
                        Vec2::new(340.0, 36.0),
                        egui::TextEdit::singleline(&mut self.password)
                            .margin(egui::Margin::symmetric(12, 9))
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
                        ring(ui, 18.0, pal.accent);
                    }
                    if let Some((note, is_error)) = &self.account_note {
                        ui.label(RichText::new(note).small().color(if *is_error {
                            pal.error
                        } else {
                            pal.muted
                        }));
                    }
                });
                ui.add_space(4.0);
                ui.label(small_muted(
                    "The email is saved with your settings. The password is never written to disk: it stays in memory until you close the program. When an account is entered it is used to sign in before each download.",
                ));
            },
        );
        if test {
            self.test_sign_in();
        }
    }

    fn section_appearance(&mut self, ui: &mut egui::Ui) {
        section(
            ui,
            icon::SPARKLE,
            "Appearance and tools",
            "Theme, how results are shown, and the optional folder watcher.",
            |ui| {
                ui.horizontal(|ui| {
                    field_label(ui, "Theme", 32.0);
                    let current = usize::from(!self.dark_mode);
                    if let Some(chosen) =
                        segmented(ui, &[(icon::MOON, "Dark"), (icon::SUN, "Light")], current)
                    {
                        self.dark_mode = chosen == 0;
                        theme::apply(ui.ctx(), self.dark_mode);
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    field_label(ui, "Results", 32.0);
                    let current = usize::from(self.grid_view);
                    if let Some(chosen) =
                        segmented(ui, &[(icon::LIST, "List"), (icon::GRID, "Grid")], current)
                    {
                        self.grid_view = chosen == 1;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    field_label(ui, "Shortcuts", 36.0);
                    if ui
                        .add(secondary_button("Show keyboard shortcuts").icon(icon::KEYBOARD))
                        .clicked()
                    {
                        self.show_shortcuts = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    field_label(ui, "Folder watcher", 36.0);
                    let label = if self.watcher.is_some() {
                        "Stop watching"
                    } else {
                        "Start watching"
                    };
                    if ui
                        .add(secondary_button(label).min_size(Vec2::new(140.0, 36.0)))
                        .clicked()
                    {
                        self.toggle_watcher();
                    }
                    ui.label(small_muted(
                        "Imports LIB_*.zip files you download in a browser into the same library.",
                    ));
                });
            },
        );
    }

    /// Sticky bar with Save and Revert; shows when something is unsaved.
    pub(super) fn ui_settings_save_bar(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let dirty = format!("{:?}", self.current_settings()) != self.saved_snapshot;
        let mut save = false;
        let mut revert = false;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if dirty {
                bubble(ui, icon::WARNING, 24.0, pal.warning, pal.warning_soft);
                ui.label(RichText::new("Unsaved changes").semibold().color(pal.text));
                ui.label(small_muted(
                    "They apply now; Save keeps them for next time.",
                ));
            } else {
                bubble(ui, icon::CHECK, 24.0, pal.success, pal.success_soft);
                ui.label(muted("All changes saved"));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(dirty, primary_button("Save settings").icon(icon::CHECK))
                    .clicked()
                {
                    save = true;
                }
                if ui.add_enabled(dirty, secondary_button("Revert")).clicked() {
                    revert = true;
                }
            });
        });
        ui.add_space(8.0);
        if save {
            self.save_settings();
        }
        if revert {
            let saved = self.settings.clone();
            self.fill_form(&saved);
            theme::apply(ui.ctx(), self.dark_mode);
            self.set_status("Reverted to the saved settings.", false);
        }
    }

    pub(super) fn save_settings(&mut self) {
        let settings = self.current_settings();
        match settings.save(&self.config_dir) {
            Ok(()) => {
                self.saved_snapshot = format!("{:?}", settings);
                self.settings = settings;
                self.first_run = false;
                self.set_status("Settings saved.", false);
                self.add_log(format!("Saved settings in {}", self.config_dir.display()));
                let ctx = self.ctx.clone();
                self.toasts
                    .push(&ctx, ToastKind::Success, "Settings saved", "", None);
            }
            Err(error) => {
                let message = format!("Could not save settings: {}", error);
                self.set_status(message.clone(), true);
                let ctx = self.ctx.clone();
                self.toasts
                    .push(&ctx, ToastKind::Error, "Settings not saved", message, None);
            }
        }
    }

    /// List the library in KiCad's tables now (creating it first if needed).
    pub(super) fn register_now(&mut self) {
        let ctx = self.ctx.clone();
        match kicad::register(&self.current_settings()) {
            Ok(done) => {
                let message = done.summary();
                self.add_log(message.clone());
                self.set_status(message.clone(), false);
                self.toasts.push(
                    &ctx,
                    ToastKind::Success,
                    "Library registered in KiCad",
                    "Restart KiCad, or reopen the project, to see it.",
                    None,
                );
            }
            Err(error) => {
                let message = format!("Could not register the library in KiCad: {}", error);
                self.add_log(message.clone());
                self.set_status(message.clone(), true);
                self.toasts.push(
                    &ctx,
                    ToastKind::Error,
                    "Could not register the library",
                    message,
                    Some(("Show log".to_string(), ToastAction::ShowLog)),
                );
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
    let pal = p();
    let width = ui.available_width();
    let id = ui.make_persistent_id(("option", title));
    let was = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let hover = ui.ctx().animate_bool_with_time(id.with("h"), was, 0.12);
    let sel = ui
        .ctx()
        .animate_bool_with_time(id.with("s"), selected, 0.15);
    let fill = mix(mix(pal.raised, pal.hover, hover), pal.accent_soft, sel);
    let border = mix(mix(pal.border, pal.border_strong, hover), pal.accent, sel);
    let inner = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.5, border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(width - 34.0);
            ui.set_min_height(96.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::hover());
                ui.painter().circle_stroke(
                    rect.center(),
                    8.5,
                    Stroke::new(2.0, mix(pal.subtle, pal.accent, sel)),
                );
                ui.painter()
                    .circle_filled(rect.center(), 4.5 * sel, pal.accent);
                ui.label(RichText::new(title).size(15.0).semibold().color(pal.text));
            });
            ui.add_space(4.0);
            ui.label(small_muted(body));
        });
    let hovered = ui.rect_contains_pointer(inner.response.rect);
    if hovered != was {
        ui.ctx().data_mut(|d| d.insert_temp(id, hovered));
        ui.ctx().request_repaint();
    }
    inner
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A labelled path box with a Browse button.
fn path_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        field_label(ui, label, 36.0);
        let width = (ui.available_width() - 110.0).max(200.0);
        ui.add_sized(
            Vec2::new(width, 36.0),
            egui::TextEdit::singleline(value)
                .margin(egui::Margin::symmetric(12, 9))
                .hint_text(hint),
        );
        if ui
            .add(
                secondary_button("Browse")
                    .icon(icon::FOLDER)
                    .min_size(Vec2::new(96.0, 36.0)),
            )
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
    let pal = p();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(if ok {
                icon::CHECK_CIRCLE
            } else {
                icon::WARNING_CIRCLE
            })
            .size(16.0)
            .color(if ok { pal.success } else { pal.warning }),
        );
        ui.label(
            RichText::new(format!(
                "{}  {}",
                name,
                if ok { "listed" } else { "not listed yet" }
            ))
            .color(pal.text),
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

/// A left-aligned field label that always takes `LABEL_WIDTH`, so the boxes
/// after it line up.
fn field_label(ui: &mut egui::Ui, text: &str, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL_WIDTH, height), egui::Sense::hover());
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        with_alpha(p().muted, 1.0),
    );
}
