//! Search-first egui/eframe GUI.
//!
//! This file holds the application state and everything that talks to the
//! outside world on background threads (search, download, previews). The
//! screens live in the modules below; `theme` and `widgets` are the design
//! system they share.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use eframe::egui;
use egui::{Color32, Context, CornerRadius, FontId, RichText, Stroke, Vec2};

use crate::config::{Destination, Settings, DEFAULT_PROJECT_SUBDIR};
use crate::footprint::{self, Footprint};
use crate::kicad;
use crate::library::LibraryPart;
use crate::pipeline;
use crate::preview::{self, FootprintView, RENDER_BACKGROUND};
use crate::watcher::{self, LogSink, WatcherHandle};
use crate::web::{Client, ModelZip, SearchPage, SearchResult, SignIn, SEARCH_PAGE_SIZE};
use crate::zipio;

mod chrome;
mod detail_view;
mod library_view;
mod search_view;
mod settings_view;
mod theme;
mod update_view;
mod widgets;

use library_view::LibraryPreview;
use theme::p;
use update_view::UpdateState;
use widgets::{ToastAction, ToastKind, Toasts};

/// Widest the content column grows to, in points.
const MAX_CONTENT_WIDTH: f32 = 1120.0;
const MAX_LOG_LINES: usize = 300;
/// Side of the preview tiles in the result cards, in points.
const THUMB: f32 = 88.0;
/// Longest side, in pixels, of the 3D picture kept for a card.
const THUMB_PIXELS: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Search,
    Library,
    Settings,
    Detail,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    ECad,
    Models3d,
    Complete,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::ECad => "Symbols + footprints",
            Self::Models3d => "3D models",
            Self::Complete => "Complete set",
        }
    }

    fn matches(self, result: &SearchResult) -> bool {
        match self {
            Self::All => true,
            Self::ECad => result.ecad_model,
            Self::Models3d => result.model3d,
            Self::Complete => result.ecad_model && result.model3d,
        }
    }
}

/// Client-side ordering of the loaded page. The website's own order is its
/// relevance ranking.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Relevance,
    PartNumber,
    Manufacturer,
    Package,
    ModelsFirst,
}

impl Sort {
    const ALL: [Sort; 5] = [
        Self::Relevance,
        Self::PartNumber,
        Self::Manufacturer,
        Self::Package,
        Self::ModelsFirst,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Relevance => "Relevance",
            Self::PartNumber => "Part number",
            Self::Manufacturer => "Manufacturer",
            Self::Package => "Package",
            Self::ModelsFirst => "Most models first",
        }
    }
}

#[derive(Clone)]
enum RowState {
    Idle,
    Downloading,
    Done,
    Failed(String),
}

struct ResultRow {
    result: SearchResult,
    state: RowState,
}

/// Small preview pictures for a result card.
struct Thumb {
    render: Option<egui::TextureHandle>,
    footprint: Option<egui::TextureHandle>,
}

enum Slot<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// The click-through view of one search result.
struct Detail {
    result: SearchResult,
    generation: u64,
    render: Slot<egui::TextureHandle>,
    footprint: Slot<Footprint>,
    step_bytes: Option<u64>,
    /// The model archive fetched for the preview; Download reuses it.
    model: Option<Arc<ModelZip>>,
    view: FootprintView,
    state: RowState,
}

/// Everything the detail view reads out of the fetched model archive.
struct ModelPreview {
    zip: ModelZip,
    footprint: Result<Footprint, String>,
    step_bytes: Option<u64>,
}

enum UiEvent {
    SearchDone {
        generation: u64,
        result: Result<SearchPage, String>,
    },
    Thumb {
        generation: u64,
        uid: String,
        render: Option<egui::ColorImage>,
        footprint: Option<egui::ColorImage>,
    },
    DetailImage {
        generation: u64,
        result: Result<egui::ColorImage, String>,
    },
    DetailModel {
        generation: u64,
        result: Result<ModelPreview, String>,
    },
    DownloadDone {
        uid: String,
        result: Result<String, String>,
    },
    SignInDone {
        result: Result<SignIn, String>,
    },
    UpdateChecked {
        manual: bool,
        result: Result<Option<crate::update::Release>, String>,
    },
    UpdateInstalled {
        release: crate::update::Release,
        result: Result<(), String>,
    },
}

/// The window icon, decoded from the embedded PNG.
fn window_icon() -> Option<egui::IconData> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(
        include_bytes!("../assets/icon-256.png").as_slice(),
    ));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    buffer.truncate(info.buffer_size());
    Some(egui::IconData {
        rgba: buffer,
        width: info.width,
        height: info.height,
    })
}

/// Open the egui application.
pub fn run(config_dir: &Path, settings: Settings) -> ExitCode {
    let config_dir = config_dir.to_path_buf();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(window_icon().unwrap_or_default())
            .with_title("libdock")
            .with_app_id("libdock")
            .with_inner_size(Vec2::new(1120.0, 880.0))
            .with_min_inner_size(Vec2::new(860.0, 660.0)),
        centered: true,
        run_and_return: false,
        ..Default::default()
    };

    let result = eframe::run_native(
        "libdock",
        options,
        Box::new(move |cc: &eframe::CreationContext<'_>| {
            let app = LoaderApp::new(config_dir.clone(), settings.clone(), cc.egui_ctx.clone());
            Ok::<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>>(Box::new(app))
        }),
    );

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: cannot start GUI: {}", error);
            ExitCode::FAILURE
        }
    }
}

struct LoaderApp {
    ctx: Context,
    config_dir: PathBuf,
    settings: Settings,
    // The settings form: text boxes keep the raw text until it is used.
    destination: Destination,
    global_dir: String,
    project_dir: String,
    project_subdir: String,
    kicad_config: String,
    downloads_dir: String,
    register_in_kicad: bool,
    keep_zip: bool,
    check_updates: bool,
    overwrite: bool,
    no_import: bool,
    email: String,
    password: String,
    account_note: Option<(String, bool)>,
    signing_in: bool,
    update: UpdateState,
    update_checking: bool,
    update_note: Option<(String, bool)>,
    /// Whether KiCad's library tables list the library, for the current
    /// destination; refreshed when the destination changes.
    registration: Option<Result<kicad::Status, String>>,
    registration_key: String,
    /// The settings as last saved or loaded, to show "unsaved changes".
    saved_snapshot: String,
    dark_mode: bool,
    grid_view: bool,
    first_run: bool,
    focus_search: bool,
    show_shortcuts: bool,
    toasts: Toasts,
    /// Time the current result page arrived, for the entrance animation.
    results_at: f64,
    search_error: Option<String>,
    view_since: f64,
    shown_view: View,
    library: Vec<LibraryPart>,
    library_names: HashSet<String>,
    library_dir_seen: PathBuf,
    library_filter: String,
    library_open: Option<String>,
    library_preview: Option<LibraryPreview>,
    view: View,
    query: String,
    filter: Filter,
    text_filter: String,
    sort: Sort,
    manufacturer: String,
    manufacturer_filter: String,
    manufacturers: Vec<String>,
    last_term: String,
    page: usize,
    pages: usize,
    total: usize,
    thumbs: HashMap<String, Thumb>,
    detail: Option<Detail>,
    detail_generation: u64,
    rows: Vec<ResultRow>,
    searching: bool,
    search_generation: u64,
    status: String,
    status_error: bool,
    logs: Vec<String>,
    log_open: bool,
    log_sink: LogSink,
    watcher: Option<WatcherHandle>,
    event_tx: Sender<UiEvent>,
    event_rx: Receiver<UiEvent>,
}

impl LoaderApp {
    fn new(config_dir: PathBuf, settings: Settings, ctx: Context) -> Self {
        theme::install(&ctx, settings.dark_mode);
        let first_run = !config_dir.join("libraries.xml").exists();

        let log_sink: LogSink = watcher::new_log_sink();
        let (event_tx, event_rx) = mpsc::channel();

        let mut app = Self {
            ctx,
            config_dir,
            destination: Destination::Global,
            global_dir: String::new(),
            project_dir: String::new(),
            project_subdir: String::new(),
            kicad_config: String::new(),
            downloads_dir: String::new(),
            register_in_kicad: true,
            keep_zip: true,
            check_updates: true,
            overwrite: false,
            no_import: false,
            email: String::new(),
            password: String::new(),
            account_note: None,
            signing_in: false,
            update: UpdateState::Idle,
            update_checking: false,
            update_note: None,
            registration: None,
            registration_key: String::new(),
            saved_snapshot: String::new(),
            dark_mode: true,
            grid_view: false,
            first_run,
            focus_search: false,
            show_shortcuts: false,
            toasts: Toasts::default(),
            results_at: 0.0,
            search_error: None,
            view_since: 0.0,
            shown_view: View::Search,
            library: Vec::new(),
            library_names: HashSet::new(),
            library_dir_seen: PathBuf::new(),
            library_filter: String::new(),
            library_open: None,
            library_preview: None,
            view: View::Search,
            query: String::new(),
            filter: Filter::All,
            text_filter: String::new(),
            sort: Sort::Relevance,
            manufacturer: String::new(),
            manufacturer_filter: String::new(),
            manufacturers: Vec::new(),
            last_term: String::new(),
            page: 1,
            pages: 0,
            total: 0,
            thumbs: HashMap::new(),
            detail: None,
            detail_generation: 0,
            rows: Vec::new(),
            searching: false,
            search_generation: 0,
            status: "Search for a part to see its symbols, footprints, and 3D models.".to_string(),
            status_error: false,
            logs: Vec::new(),
            log_open: false,
            log_sink,
            watcher: None,
            event_tx,
            event_rx,
            settings,
        };
        app.add_log("libdock ready.");
        let loaded = app.settings.clone();
        app.fill_form(&loaded);
        app.saved_snapshot = format!("{:?}", app.current_settings());
        app.refresh_library();
        if app.check_updates {
            app.start_update_check(false);
        }
        app
    }

    fn current_settings(&self) -> Settings {
        let mut settings = self.settings.clone();
        settings.destination = self.destination;
        settings.global_library_dir = PathBuf::from(self.global_dir.trim());
        settings.project_dir = PathBuf::from(self.project_dir.trim());
        let subdir = self.project_subdir.trim();
        settings.project_library_subdir = if subdir.is_empty() {
            DEFAULT_PROJECT_SUBDIR.to_string()
        } else {
            subdir.to_string()
        };
        settings.kicad_config_dir = Some(self.kicad_config.trim())
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from);
        settings.register_in_kicad = self.register_in_kicad;
        settings.downloads_dir = PathBuf::from(self.downloads_dir.trim());
        settings.keep_zip = self.keep_zip;
        settings.check_updates = self.check_updates;
        settings.overwrite = self.overwrite;
        settings.dark_mode = self.dark_mode;
        settings.grid_view = self.grid_view;
        settings.email = self.email.trim().to_string();
        settings.ecad_tool = "KiCad EDA".to_string();
        settings
    }

    /// Load the settings form from `settings`.
    fn fill_form(&mut self, settings: &Settings) {
        let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
        self.destination = settings.destination;
        self.global_dir = text(&settings.global_library_dir);
        self.project_dir = text(&settings.project_dir);
        self.project_subdir = settings.project_library_subdir.clone();
        self.kicad_config = settings
            .kicad_config_dir
            .as_deref()
            .map(text)
            .unwrap_or_default();
        self.downloads_dir = text(&settings.downloads_dir);
        self.register_in_kicad = settings.register_in_kicad;
        self.keep_zip = settings.keep_zip;
        self.check_updates = settings.check_updates;
        self.overwrite = settings.overwrite;
        self.dark_mode = settings.dark_mode;
        self.grid_view = settings.grid_view;
        self.email = settings.email.clone();
        self.registration_key.clear();
    }

    fn set_status(&mut self, message: impl Into<String>, error: bool) {
        self.status = message.into();
        self.status_error = error;
    }

    fn add_log(&mut self, message: impl Into<String>) {
        let message = message.into();
        for line in message.lines() {
            if !line.trim().is_empty() {
                self.logs.push(line.to_string());
            }
        }
        if self.logs.len() > MAX_LOG_LINES {
            let excess = self.logs.len() - MAX_LOG_LINES;
            self.logs.drain(..excess);
        }
    }

    fn drain_logs(&mut self) {
        let messages = match self.log_sink.lock() {
            Ok(mut sink) => sink.drain(..).collect::<Vec<_>>(),
            Err(_) => return,
        };
        for message in messages {
            self.add_log(message);
        }
    }

    /// Start a new search from the query box. The manufacturer list belongs to
    /// the term, so it is reset and reloaded with the first page.
    fn start_search(&mut self) {
        let term = self.query.trim().to_string();
        if term.is_empty() {
            self.set_status("Enter a part number, for example STM32F4.", true);
            return;
        }
        self.last_term = term;
        self.manufacturer.clear();
        self.manufacturer_filter.clear();
        self.manufacturers.clear();
        self.load_page(1);
    }

    /// Load one page of the current search with the selected manufacturer.
    fn load_page(&mut self, page: usize) {
        let term = self.last_term.clone();
        let manufacturer = self.manufacturer.clone();
        self.searching = true;
        self.search_generation = self.search_generation.wrapping_add(1);
        let generation = self.search_generation;
        self.set_status(format!("Searching for {}...", term), false);

        let tx = self.event_tx.clone();
        let ctx = self.ctx.clone();
        let sink = self.log_sink.clone();
        thread::spawn(move || {
            watcher::push_log(&sink, format!("Searching for {} (page {})...", term, page));
            let result =
                Client::new().and_then(|client| client.search(&term, page, Some(&manufacturer)));
            match &result {
                Ok(found) => watcher::push_log(
                    &sink,
                    format!(
                        "Found {} result(s) for {}; page {} has {}.",
                        found.total,
                        term,
                        found.page,
                        found.results.len()
                    ),
                ),
                Err(error) => watcher::push_log(&sink, format!("Search failed: {}", error)),
            }
            let _ = tx.send(UiEvent::SearchDone { generation, result });
            ctx.request_repaint();
        });
    }

    fn start_download(&mut self, index: usize) {
        let (uid, label, reference) = match self.rows.get(index) {
            Some(row) => (
                row.result.uid.clone(),
                row.result.part_number.clone(),
                row.result.reference(),
            ),
            None => return,
        };
        if matches!(self.rows[index].state, RowState::Downloading) {
            return;
        }
        self.begin_download(uid, label, reference, None);
    }

    /// Download a part and import it into KiCad on a background thread. A
    /// model archive already fetched for the preview is saved as it is, so
    /// nothing is downloaded twice.
    fn begin_download(
        &mut self,
        uid: String,
        label: String,
        reference: String,
        cached: Option<Arc<ModelZip>>,
    ) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.result.uid == uid) {
            row.state = RowState::Downloading;
        }
        if let Some(detail) = self
            .detail
            .as_mut()
            .filter(|detail| detail.result.uid == uid)
        {
            detail.state = RowState::Downloading;
        }
        self.set_status(format!("Downloading {} into KiCad...", label), false);

        let settings = self.current_settings();
        let no_import = self.no_import;
        // Sign in first when an account was entered; the site serves model downloads only to accounts.
        let account = (!settings.email.is_empty() && !self.password.is_empty())
            .then(|| (settings.email.clone(), self.password.clone()));
        let tx = self.event_tx.clone();
        let ctx = self.ctx.clone();
        let sink = self.log_sink.clone();

        thread::spawn(move || {
            watcher::push_log(&sink, format!("Downloading {}...", reference));
            let outcome = (|| {
                let download = match &cached {
                    Some(model) => Client::save_model(model, &settings.downloads_dir)?,
                    None => {
                        let client = Client::new()?;
                        if let Some((email, password)) = &account {
                            match client.sign_in(email, password)? {
                                SignIn::SignedIn => {
                                    watcher::push_log(&sink, format!("Signed in as {}.", email))
                                }
                                SignIn::Unavailable(reason) => watcher::push_log(
                                    &sink,
                                    format!("Continuing without signing in: {}.", reason),
                                ),
                            }
                        }
                        client.download(&reference, &settings.downloads_dir)?
                    }
                };
                let mut message = format!(
                    "Downloaded {} ({} bytes) to {}",
                    download.part_number,
                    download.bytes,
                    download.path.display()
                );
                if no_import {
                    message.push_str("\nImport skipped.");
                } else {
                    let report = pipeline::process_download(&download.path, &settings)?;
                    if !settings.keep_zip {
                        let _ = std::fs::remove_file(&download.path);
                    }
                    message.push('\n');
                    message.push_str(&report.summary());
                }
                Ok(message)
            })();
            match &outcome {
                Ok(message) => watcher::push_log(&sink, message.clone()),
                Err(error) => watcher::push_log(&sink, format!("Download failed: {}", error)),
            }
            let _ = tx.send(UiEvent::DownloadDone {
                uid,
                result: outcome,
            });
            ctx.request_repaint();
        });
    }

    /// Fetch the small 3D and footprint pictures of the rows on this page in
    /// the background; the cards show them as they arrive. Rows whose own
    /// thumbnail on the website is a product photo carry no part ID, so for
    /// those the ID is read from the part page first.
    fn load_thumbnails(&mut self) {
        let jobs: Vec<(String, String, String)> = self
            .rows
            .iter()
            .filter(|row| {
                !row.result.samac_id.is_empty() || row.result.ecad_model || row.result.model3d
            })
            .map(|row| {
                (
                    row.result.uid.clone(),
                    row.result.samac_id.clone(),
                    row.result.reference(),
                )
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        let generation = self.search_generation;
        let workers = 3.min(jobs.len());
        for worker in 0..workers {
            let mine: Vec<(String, String, String)> =
                jobs.iter().skip(worker).step_by(workers).cloned().collect();
            let tx = self.event_tx.clone();
            let ctx = self.ctx.clone();
            thread::spawn(move || {
                let client = match Client::new() {
                    Ok(client) => client,
                    Err(_) => return,
                };
                for (uid, mut samac_id, reference) in mine {
                    if samac_id.is_empty() {
                        samac_id = client
                            .part_detail(&reference)
                            .map(|part| part.samac_id)
                            .unwrap_or_default();
                    }
                    let (render, footprint) = if samac_id.is_empty() {
                        (None, None)
                    } else {
                        let render = client
                            .fetch_image(&client.model_image_url(&samac_id))
                            .ok()
                            .and_then(|bytes| {
                                preview::decode_png(&bytes, RENDER_BACKGROUND, Some(THUMB_PIXELS))
                                    .ok()
                            });
                        let footprint = client
                            .fetch_image(&client.footprint_image_url(&samac_id))
                            .ok()
                            .and_then(|bytes| {
                                preview::decode_png(&bytes, [255, 255, 255], Some(THUMB_PIXELS))
                                    .ok()
                            });
                        (render, footprint)
                    };
                    let event = UiEvent::Thumb {
                        generation,
                        uid,
                        render,
                        footprint,
                    };
                    if tx.send(event).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
    }

    /// Open the click-through view of a result. The 3D picture and the model
    /// archive (which holds the real footprint) load in the background.
    fn open_detail(&mut self, index: usize) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let result = row.result.clone();
        let state = row.state.clone();
        self.detail_generation = self.detail_generation.wrapping_add(1);
        let generation = self.detail_generation;
        let has_picture = !result.samac_id.is_empty();
        let has_model = result.ecad_model || result.model3d;
        // Without a preview URL in the row, the part ID (and so the picture)
        // is only known once the model archive has been fetched.
        let picture_after_model = !has_picture && has_model;

        self.detail = Some(Detail {
            generation,
            render: if has_picture || has_model {
                Slot::Loading
            } else {
                Slot::Failed("The website has no 3D picture for this part.".to_string())
            },
            footprint: if has_model {
                Slot::Loading
            } else {
                Slot::Failed("This part has no downloadable footprint.".to_string())
            },
            step_bytes: None,
            model: None,
            view: FootprintView::default(),
            state,
            result: result.clone(),
        });
        self.view = View::Detail;

        if has_picture {
            let tx = self.event_tx.clone();
            let ctx = self.ctx.clone();
            let samac_id = result.samac_id.clone();
            thread::spawn(move || {
                let outcome = Client::new().and_then(|client| {
                    let bytes = client.fetch_image(&client.model_image_url(&samac_id))?;
                    preview::decode_png(&bytes, RENDER_BACKGROUND, None)
                });
                let _ = tx.send(UiEvent::DetailImage {
                    generation,
                    result: outcome,
                });
                ctx.request_repaint();
            });
        }
        if has_model {
            let tx = self.event_tx.clone();
            let ctx = self.ctx.clone();
            let sink = self.log_sink.clone();
            let reference = result.reference();
            let email = self.current_settings().email;
            let account = (!email.is_empty() && !self.password.is_empty())
                .then(|| (email, self.password.clone()));
            thread::spawn(move || {
                watcher::push_log(
                    &sink,
                    format!("Fetching the model archive for {}...", reference),
                );
                let client = match Client::new() {
                    Ok(client) => client,
                    Err(error) => {
                        let _ = tx.send(UiEvent::DetailModel {
                            generation,
                            result: Err(error.clone()),
                        });
                        if picture_after_model {
                            let _ = tx.send(UiEvent::DetailImage {
                                generation,
                                result: Err(error),
                            });
                        }
                        ctx.request_repaint();
                        return;
                    }
                };
                if let Some((email, password)) = &account {
                    if let Err(error) = client.sign_in(email, password) {
                        watcher::push_log(&sink, format!("Sign-in failed: {}", error));
                    }
                }
                let outcome = client.fetch_model(&reference).map(|zip| {
                    let (footprint, step_bytes) = match zipio::preview_zip(&zip.bytes) {
                        Ok(archive) => (
                            match archive.footprint {
                                Some(text) => footprint::parse(&text),
                                None => Err("The archive has no KiCad footprint.".to_string()),
                            },
                            archive.step_bytes,
                        ),
                        Err(error) => (Err(error), None),
                    };
                    ModelPreview {
                        zip,
                        footprint,
                        step_bytes,
                    }
                });
                let samac_id = outcome
                    .as_ref()
                    .ok()
                    .map(|preview| preview.zip.samac_id.clone());
                let _ = tx.send(UiEvent::DetailModel {
                    generation,
                    result: outcome,
                });
                ctx.request_repaint();

                if picture_after_model {
                    let picture = match samac_id {
                        Some(id) => client
                            .fetch_image(&client.model_image_url(&id))
                            .and_then(|bytes| preview::decode_png(&bytes, RENDER_BACKGROUND, None)),
                        None => Err("the model archive could not be fetched".to_string()),
                    };
                    let _ = tx.send(UiEvent::DetailImage {
                        generation,
                        result: picture,
                    });
                    ctx.request_repaint();
                }
            });
        }
    }

    fn close_detail(&mut self) {
        // Late results of the closed view are ignored by their generation.
        self.detail_generation = self.detail_generation.wrapping_add(1);
        self.detail = None;
        self.view = View::Search;
    }

    fn download_from_detail(&mut self) {
        let Some(detail) = &self.detail else {
            return;
        };
        let uid = detail.result.uid.clone();
        let label = detail.result.part_number.clone();
        let reference = detail.result.reference();
        let cached = detail.model.clone();
        self.begin_download(uid, label, reference, cached);
    }

    fn toggle_watcher(&mut self) {
        if let Some(mut handle) = self.watcher.take() {
            handle.stop();
            self.set_status("Watcher stopped.", false);
        } else {
            let settings = self.current_settings();
            self.watcher = Some(WatcherHandle::start(
                settings,
                Duration::from_secs(2),
                self.log_sink.clone(),
            ));
            self.set_status("Watcher started.", false);
        }
    }

    /// Recheck the KiCad library tables when the destination changed.
    fn refresh_registration(&mut self) {
        let settings = self.current_settings();
        let key = format!(
            "{:?}",
            (
                settings.destination,
                settings.library_dir(),
                &settings.project_dir,
                &settings.kicad_config_dir
            )
        );
        if key != self.registration_key {
            self.registration = Some(kicad::target(&settings).map(|target| kicad::status(&target)));
            self.registration_key = key;
        }
    }

    /// Switch screens.
    fn go(&mut self, view: View) {
        if view == View::Library {
            self.refresh_library();
        }
        self.view = view;
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let command = Modifiers::COMMAND;
        let pressed = |modifiers: Modifiers, key: Key| {
            ctx.input_mut(|input| input.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };

        if pressed(command, Key::K) {
            self.go(View::Search);
            self.focus_search = true;
        }
        if pressed(command, Key::Num1) {
            self.go(View::Search);
        }
        if pressed(command, Key::Num2) {
            self.go(View::Library);
        }
        if pressed(command, Key::Num3) || pressed(command, Key::Comma) {
            self.go(View::Settings);
        }
        if pressed(Modifiers::NONE, Key::F1) {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if self.view == View::Detail && pressed(command, Key::Enter) {
            self.download_from_detail();
        }
        if self.view == View::Search && !self.searching && self.pages > 1 {
            if pressed(Modifiers::ALT, Key::ArrowLeft) && self.page > 1 {
                self.load_page(self.page - 1);
            }
            if pressed(Modifiers::ALT, Key::ArrowRight) && self.page < self.pages {
                self.load_page(self.page + 1);
            }
        }
        if pressed(Modifiers::NONE, Key::Escape) {
            if self.show_shortcuts {
                self.show_shortcuts = false;
            } else if self.view == View::Detail {
                self.close_detail();
            } else if self.view == View::Library && self.library_open.is_some() {
                self.library_open = None;
                self.library_preview = None;
            }
        }
    }

    /// Part number of a result row or of the open detail, for messages.
    fn part_label(&self, uid: &str) -> String {
        self.rows
            .iter()
            .find(|row| row.result.uid == uid)
            .map(|row| row.result.part_number.clone())
            .or_else(|| {
                self.detail
                    .as_ref()
                    .filter(|detail| detail.result.uid == uid)
                    .map(|detail| detail.result.part_number.clone())
            })
            .unwrap_or_else(|| uid.to_string())
    }
}

impl eframe::App for LoaderApp {
    fn on_exit(&mut self) {
        crate::browser::shutdown();
    }

    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.event_rx.try_recv() {
            match event {
                UiEvent::SearchDone { generation, result } => {
                    if generation != self.search_generation {
                        continue;
                    }
                    self.searching = false;
                    match result {
                        Ok(page) => {
                            // The unfiltered search carries the full manufacturer
                            // list; keep it while a filter is applied.
                            if self.manufacturer.is_empty() || self.manufacturers.is_empty() {
                                self.manufacturers = page.manufacturers.clone();
                            }
                            self.page = page.page;
                            self.pages = page.pages;
                            self.total = page.total;
                            let count = page.results.len();
                            self.rows = page
                                .results
                                .into_iter()
                                .map(|result| ResultRow {
                                    result,
                                    state: RowState::Idle,
                                })
                                .collect();
                            self.search_error = None;
                            self.results_at = ctx.input(|input| input.time);
                            self.thumbs.clear();
                            self.load_thumbnails();
                            self.set_status(
                                format!(
                                    "{} result(s) on this page, {} in total.",
                                    count,
                                    format_count(page.total)
                                ),
                                false,
                            );
                        }
                        Err(error) => {
                            self.set_status(format!("Search failed: {}", error), true);
                            self.rows.clear();
                            self.search_error = Some(error);
                        }
                    }
                }
                UiEvent::Thumb {
                    generation,
                    uid,
                    render,
                    footprint,
                } => {
                    if generation != self.search_generation {
                        continue;
                    }
                    let make = |kind: &str, image: Option<egui::ColorImage>| {
                        image.map(|image| {
                            ctx.load_texture(
                                format!("thumb-{}-{}", uid, kind),
                                image,
                                egui::TextureOptions::LINEAR,
                            )
                        })
                    };
                    let thumb = Thumb {
                        render: make("3d", render),
                        footprint: make("fp", footprint),
                    };
                    self.thumbs.insert(uid, thumb);
                }
                UiEvent::DetailImage { generation, result } => {
                    if let Some(detail) =
                        self.detail.as_mut().filter(|d| d.generation == generation)
                    {
                        detail.render = match result {
                            Ok(image) => Slot::Ready(ctx.load_texture(
                                format!("detail-{}", generation),
                                image,
                                egui::TextureOptions::LINEAR,
                            )),
                            Err(error) => Slot::Failed(format!("No 3D picture: {}", error)),
                        };
                    }
                }
                UiEvent::DetailModel { generation, result } => {
                    if let Some(detail) =
                        self.detail.as_mut().filter(|d| d.generation == generation)
                    {
                        match result {
                            Ok(preview) => {
                                detail.footprint = match preview.footprint {
                                    Ok(footprint) => Slot::Ready(footprint),
                                    Err(error) => Slot::Failed(error),
                                };
                                detail.step_bytes = preview.step_bytes;
                                detail.model = Some(Arc::new(preview.zip));
                            }
                            Err(error) => detail.footprint = Slot::Failed(error),
                        }
                    }
                }
                UiEvent::DownloadDone { uid, result } => {
                    let state = match &result {
                        Ok(_) => RowState::Done,
                        Err(error) => RowState::Failed(error.clone()),
                    };
                    let label = self.part_label(&uid);
                    if let Some(row) = self.rows.iter_mut().find(|row| row.result.uid == uid) {
                        row.state = state.clone();
                    }
                    if let Some(detail) = self.detail.as_mut().filter(|d| d.result.uid == uid) {
                        detail.state = state;
                    }
                    let library_dir = self.current_settings().library_dir();
                    match result {
                        Ok(_) if self.no_import => {
                            self.set_status("Downloaded (import skipped).", false);
                            self.toasts.push(
                                ctx,
                                ToastKind::Info,
                                format!("{} downloaded", label),
                                "The ZIP was saved. Import is switched off in Settings.",
                                None,
                            );
                        }
                        Ok(_) => {
                            self.set_status("Downloaded and imported into KiCad.", false);
                            self.toasts.push(
                                ctx,
                                ToastKind::Success,
                                format!("{} imported", label),
                                format!(
                                    "Symbol, footprint and 3D model are in {}.",
                                    kicad::LIBRARY_NAME
                                ),
                                Some((
                                    "Open library folder".to_string(),
                                    ToastAction::OpenFolder(library_dir),
                                )),
                            );
                        }
                        Err(error) => {
                            self.set_status(format!("Download failed: {}", error), true);
                            self.toasts.push(
                                ctx,
                                ToastKind::Error,
                                format!("{} was not imported", label),
                                error,
                                Some(("Show log".to_string(), ToastAction::ShowLog)),
                            );
                        }
                    }
                    // An import may have registered the library in KiCad's tables
                    // and has added a part to the library folder.
                    self.registration_key.clear();
                    self.refresh_library();
                }
                UiEvent::SignInDone { result } => {
                    self.signing_in = false;
                    self.account_note = Some(match result {
                        Ok(SignIn::SignedIn) => ("Signed in.".to_string(), false),
                        Ok(SignIn::Unavailable(reason)) => {
                            (format!("{}. Try again later.", reason), false)
                        }
                        Err(error) => (error, true),
                    });
                }
                UiEvent::UpdateChecked { manual, result } => {
                    self.update_checking = false;
                    match result {
                        Ok(Some(release)) => {
                            self.add_log(format!("libdock {} is available.", release.version));
                            self.update_note =
                                Some((format!("libdock {} is available.", release.version), false));
                            if matches!(self.update, UpdateState::Idle) {
                                self.update = UpdateState::Available(release);
                            }
                        }
                        Ok(None) => {
                            self.update_note = Some((
                                format!("libdock {} is up to date.", crate::update::CURRENT),
                                false,
                            ));
                        }
                        Err(error) => {
                            self.add_log(format!("Update check failed: {}", error));
                            if manual {
                                self.update_note = Some((error, true));
                            }
                        }
                    }
                }
                UiEvent::UpdateInstalled { release, result } => match result {
                    Ok(()) => {
                        self.add_log(format!("Updated to libdock {}.", release.version));
                        self.update = UpdateState::Installed(release.version);
                    }
                    Err(error) => {
                        self.add_log(format!("Update failed: {}", error));
                        self.update = UpdateState::Available(release);
                        self.toasts.push(
                            ctx,
                            ToastKind::Error,
                            "The update did not install",
                            error,
                            Some(("Show log".to_string(), ToastAction::ShowLog)),
                        );
                    }
                },
            }
            ctx.request_repaint();
        }
        self.drain_logs();
        let working = self.searching
            || self
                .rows
                .iter()
                .any(|row| matches!(row.state, RowState::Downloading))
            || self.watcher.is_some();
        if working {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.refresh_registration();
        if self.current_settings().library_dir() != self.library_dir_seen {
            self.refresh_library();
        }
        let ctx = ui.ctx().clone();
        self.handle_shortcuts(&ctx);

        let pal = p();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, pal.bg);
        widgets::paint_glow(ui.painter(), full);
        let side = egui::Margin::symmetric(16, 0);
        let clear = egui::Frame::new().inner_margin(side);
        let solid = egui::Frame::new().fill(pal.bg).inner_margin(side);

        // Panels stack inwards: the status bar is outermost.
        egui::Panel::bottom("status-bar")
            .frame(solid)
            .show(ui, |ui| {
                centered(ui, MAX_CONTENT_WIDTH, |ui| self.ui_status_bar(ui))
            });
        if self.view == View::Settings {
            egui::Panel::bottom("settings-save")
                .frame(egui::Frame::new().fill(pal.surface).inner_margin(side))
                .show(ui, |ui| {
                    centered(ui, MAX_CONTENT_WIDTH, |ui| self.ui_settings_save_bar(ui))
                });
        }
        if self.log_open {
            egui::Panel::bottom("activity-log")
                .frame(
                    egui::Frame::new()
                        .fill(pal.surface)
                        .inner_margin(egui::Margin::same(12)),
                )
                .resizable(true)
                .default_size(170.0)
                .min_size(80.0)
                .show(ui, |ui| self.ui_activity(ui));
        }
        egui::Panel::top("top-bar").frame(clear).show(ui, |ui| {
            centered(ui, MAX_CONTENT_WIDTH, |ui| self.ui_top_bar(ui))
        });
        if !matches!(self.update, UpdateState::Idle) {
            egui::Panel::top("update-banner")
                .frame(egui::Frame::new().inner_margin(side))
                .show(ui, |ui| {
                    centered(ui, MAX_CONTENT_WIDTH, |ui| self.ui_update_banner(ui))
                });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 14)))
            .show(ui, |ui| {
                centered(ui, MAX_CONTENT_WIDTH, |ui| {
                    // Each screen fades and rises into place when it opens.
                    let now = ui.input(|input| input.time);
                    if self.shown_view != self.view {
                        self.shown_view = self.view;
                        self.view_since = now;
                    }
                    let age = now - self.view_since;
                    let opacity = widgets::fade_in(age, 0.22);
                    if age < 0.25 {
                        ui.ctx().request_repaint();
                    }
                    ui.set_opacity(opacity);
                    ui.add_space((1.0 - opacity) * 10.0);
                    match self.view {
                        View::Search => self.ui_search_view(ui),
                        View::Detail => self.ui_detail_view(ui),
                        View::Library => self.ui_library_view(ui),
                        View::Settings => self.ui_settings_view(ui),
                    }
                });
            });

        self.ui_shortcuts_window(&ctx);
        if let Some(action) = self.toasts.show(&ctx) {
            match action {
                ToastAction::OpenFolder(path) => open_folder(&path),
                ToastAction::ShowLog => self.log_open = true,
            }
        }
    }
}

/// Lay `add` out in a column at most `max_width` wide, centered.
fn centered<R>(ui: &mut egui::Ui, max_width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let available = ui.available_rect_before_wrap();
    let width = available.width().min(max_width);
    let rect = egui::Rect::from_min_max(
        egui::pos2(available.center().x - width / 2.0, available.min.y),
        egui::pos2(available.center().x + width / 2.0, available.max.y),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add)
        .inner
}

/// Open a folder in the system file manager, creating it first.
fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// `path` shortened from the left to at most `max` characters.
fn short_path(path: &Path, max: usize) -> String {
    let text = path.to_string_lossy().into_owned();
    let count = text.chars().count();
    if count <= max {
        return text;
    }
    let tail: String = text.chars().skip(count - (max - 1)).collect();
    format!("…{}", tail)
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn format_count(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
