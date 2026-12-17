//! Update notice under the top bar and the "Updates" card in Settings.

use super::theme::{icon, p, Weight};
use super::widgets::*;
use super::*;
use crate::update::{self, Release};

pub(super) enum UpdateState {
    /// Nothing to show.
    Idle,
    /// A newer release exists.
    Available(Release),
    /// The release is being downloaded and put in place.
    Installing(Release),
    /// The new version is in place; it runs after a restart.
    Installed(String),
}

impl LoaderApp {
    /// Look for a newer release in the background. `manual` checks report
    /// failures to the user; the automatic one at startup only logs them.
    pub(super) fn start_update_check(&mut self, manual: bool) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.update_note = None;
        let tx = self.event_tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let result = update::check();
            let _ = tx.send(UiEvent::UpdateChecked { manual, result });
            ctx.request_repaint();
        });
    }

    fn start_update_install(&mut self, release: Release) {
        self.add_log(format!("Downloading libdock {}...", release.version));
        self.update = UpdateState::Installing(release.clone());
        let tx = self.event_tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let result = update::install(&release);
            let _ = tx.send(UiEvent::UpdateInstalled { release, result });
            ctx.request_repaint();
        });
    }

    fn restart_into_update(&mut self) {
        match update::relaunch() {
            Ok(()) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(error) => {
                let ctx = self.ctx.clone();
                self.toasts.push(
                    &ctx,
                    ToastKind::Error,
                    "Could not restart libdock",
                    format!("{} Close and open it again.", error),
                    None,
                );
            }
        }
    }

    pub(super) fn ui_update_banner(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let mut install: Option<Release> = None;
        let mut open_page: Option<String> = None;
        let mut dismiss = false;
        let mut restart = false;

        ui.add_space(4.0);
        egui::Frame::new()
            .fill(pal.surface)
            .stroke(Stroke::new(1.0, pal.accent))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    bubble(ui, icon::DOWNLOAD, 30.0, pal.accent_text, pal.accent_soft);
                    let (title, detail) = match &self.update {
                        UpdateState::Available(release) => (
                            format!("libdock {} is available", release.version),
                            format!(
                                "You have {}. {}",
                                update::CURRENT,
                                if release.installable() {
                                    "Update now to download and install it."
                                } else {
                                    "Download it from the release page."
                                }
                            ),
                        ),
                        UpdateState::Installing(release) => (
                            format!("Updating to libdock {}...", release.version),
                            "Downloading the new version.".to_string(),
                        ),
                        UpdateState::Installed(version) => (
                            format!("libdock {} is installed", version),
                            "Restart libdock to start using it.".to_string(),
                        ),
                        UpdateState::Idle => (String::new(), String::new()),
                    };
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(title).semibold().color(pal.text));
                        ui.label(small_muted(detail));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match &self.update {
                            UpdateState::Available(release) => {
                                if ui.add(ghost_button("Later")).clicked() {
                                    dismiss = true;
                                }
                                if ui.add(ghost_button("What's new")).clicked() {
                                    open_page = Some(release.page_url.clone());
                                }
                                if release.installable() {
                                    if ui.add(primary_button("Update now")).clicked() {
                                        install = Some(release.clone());
                                    }
                                } else if ui.add(primary_button("Open release page")).clicked() {
                                    open_page = Some(release.page_url.clone());
                                }
                            }
                            UpdateState::Installing(_) => ring(ui, 20.0, pal.accent),
                            UpdateState::Installed(_) => {
                                if ui.add(ghost_button("Later")).clicked() {
                                    dismiss = true;
                                }
                                if ui.add(primary_button("Restart now")).clicked() {
                                    restart = true;
                                }
                            }
                            UpdateState::Idle => {}
                        }
                    });
                });
            });
        ui.add_space(4.0);

        if let Some(url) = open_page {
            open_url(&url);
        }
        if let Some(release) = install {
            self.start_update_install(release);
        }
        if dismiss {
            self.update = UpdateState::Idle;
        }
        if restart {
            self.restart_into_update();
        }
    }

    pub(super) fn section_updates(&mut self, ui: &mut egui::Ui) {
        let pal = p();
        let mut check = false;
        section(
            ui,
            icon::DOWNLOAD,
            "Updates",
            "New versions are published on GitHub; libdock can install them for you.",
            |ui| {
                ui.checkbox(
                    &mut self.check_updates,
                    "Look for a new version when libdock starts",
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.update_checking,
                            secondary_button("Check now").icon(icon::RETRY),
                        )
                        .clicked()
                    {
                        check = true;
                    }
                    if self.update_checking {
                        ring(ui, 18.0, pal.accent);
                    }
                    if let Some((note, is_error)) = &self.update_note {
                        ui.label(RichText::new(note).small().color(if *is_error {
                            pal.error
                        } else {
                            pal.muted
                        }));
                    }
                });
                ui.add_space(4.0);
                ui.label(small_muted(format!(
                    "Installed version: {}",
                    update::CURRENT
                )));
            },
        );
        if check {
            self.start_update_check(true);
        }
    }
}

/// Open a web page in the default browser.
fn open_url(url: &str) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(url).spawn();
}
