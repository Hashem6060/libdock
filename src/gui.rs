//! Search-first egui/eframe GUI for the KiCad-only clone.
//!
//! The main view is intentionally simple: one search bar, the website's
//! manufacturer filter, paging and sorting, and a scrollable result list
//! showing which models each part includes. Download needs no account; library
//! paths live behind the Settings button. Website work runs on background
//! threads so the window stays responsive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use eframe::egui;
use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Frame as CardFrame, RichText, Stroke,
    TextStyle, Vec2,
};

use crate::config::{Destination, Settings, DEFAULT_PROJECT_SUBDIR};
use crate::footprint::{self, Footprint};
use crate::kicad;
use crate::pipeline;
use crate::preview::{self, FootprintView, RENDER_BACKGROUND};
use crate::watcher::{self, LogSink, WatcherHandle};
use crate::web::{Client, ModelZip, SearchPage, SearchResult, SignIn, SEARCH_PAGE_SIZE};
use crate::zipio;

mod settings_view;

const WARNING: Color32 = Color32::from_rgb(251, 191, 36);
const WARNING_BG: Color32 = Color32::from_rgb(44, 36, 14);
const BG: Color32 = Color32::from_rgb(13, 17, 23);
const CARD: Color32 = Color32::from_rgb(22, 28, 37);
const CARD_BORDER: Color32 = Color32::from_rgb(42, 52, 68);
const FIELD: Color32 = Color32::from_rgb(27, 36, 48);
const SECONDARY: Color32 = Color32::from_rgb(36, 48, 64);
const SECONDARY_HOVER: Color32 = Color32::from_rgb(47, 61, 82);
const TEXT: Color32 = Color32::from_rgb(230, 237, 243);
const MUTED: Color32 = Color32::from_rgb(147, 161, 177);
const ACCENT: Color32 = Color32::from_rgb(245, 158, 11);
const ACCENT_HOVER: Color32 = Color32::from_rgb(251, 191, 36);
const ACCENT_DARK: Color32 = Color32::from_rgb(120, 72, 8);
/// Text and icons drawn on top of a filled `ACCENT` surface.
const ON_ACCENT: Color32 = Color32::from_rgb(18, 21, 28);
/// Dark tile behind the logo mark.
const LOGO_TILE: Color32 = Color32::from_rgb(18, 21, 28);
const WHITE: Color32 = Color32::from_rgb(255, 255, 255);
const SUCCESS: Color32 = Color32::from_rgb(74, 222, 128);
const ERROR: Color32 = Color32::from_rgb(248, 113, 113);

const LIGHT_BG: Color32 = Color32::from_rgb(246, 248, 251);
const LIGHT_CARD: Color32 = Color32::from_rgb(255, 255, 255);
const LIGHT_FIELD: Color32 = Color32::from_rgb(241, 245, 249);
const LIGHT_BORDER: Color32 = Color32::from_rgb(203, 213, 225);
const LIGHT_TEXT: Color32 = Color32::from_rgb(15, 23, 42);
const LIGHT_MUTED: Color32 = Color32::from_rgb(100, 116, 139);

const MAX_LOG_LINES: usize = 300;
/// Side of the preview tiles in the result cards, in points.
const THUMB: f32 = 88.0;
/// Longest side, in pixels, of the 3D picture kept for a card.
const THUMB_PIXELS: usize = 128;
/// The tile colour behind 3D renders; matches `RENDER_BACKGROUND`.
const RENDER_TILE: Color32 = Color32::from_rgb(226, 231, 238);

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Search,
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
    Done(String),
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
}

/// The libdock mark (the letters "l" and "d" drawn as PCB traces with vias),
/// painted in `rect`. Coordinates follow `assets/logo.svg`.
fn paint_logo(painter: &egui::Painter, rect: egui::Rect) {
    let scale = rect.width() / 240.0;
    let at = |x: f32, y: f32| {
        egui::pos2(
            rect.min.x + (x - 8.0) * scale,
            rect.min.y + (y - 8.0) * scale,
        )
    };
    painter.rect_filled(rect, CornerRadius::same((56.0 * scale) as u8), LOGO_TILE);
    let trace = Stroke::new(14.0 * scale, ACCENT);
    let polyline = |points: &[(f32, f32)]| {
        let points: Vec<egui::Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(egui::Shape::line(points.clone(), trace));
        for point in points {
            painter.circle_filled(point, trace.width / 2.0, ACCENT);
        }
    };
    polyline(&[(82.0, 68.0), (82.0, 186.0)]);
    polyline(&[(174.0, 68.0), (174.0, 186.0)]);
    polyline(&[
        (174.0, 120.0),
        (144.0, 120.0),
        (118.0, 146.0),
        (118.0, 160.0),
        (144.0, 186.0),
        (174.0, 186.0),
    ]);
    for x in [82.0, 174.0] {
        painter.circle_filled(at(x, 68.0), 16.0 * scale, ACCENT);
        painter.circle_filled(at(x, 68.0), 6.0 * scale, LOGO_TILE);
    }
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
            .with_inner_size(Vec2::new(1020.0, 880.0))
            .with_min_inner_size(Vec2::new(820.0, 680.0)),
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
    overwrite: bool,
    no_import: bool,
    email: String,
    password: String,
    account_note: Option<(String, bool)>,
    signing_in: bool,
    /// Whether KiCad's library tables list the library, for the current
    /// destination; refreshed when the destination changes.
    registration: Option<Result<kicad::Status, String>>,
    registration_key: String,
    /// The settings as last saved or loaded, to show "unsaved changes".
    saved_snapshot: String,
    dark_mode: bool,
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
        apply_theme(&ctx, true);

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
            overwrite: false,
            no_import: false,
            email: String::new(),
            password: String::new(),
            account_note: None,
            signing_in: false,
            registration: None,
            registration_key: String::new(),
            saved_snapshot: String::new(),
            dark_mode: true,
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
        settings.overwrite = self.overwrite;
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
        self.overwrite = settings.overwrite;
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
        // Sign in first only when an account was entered; downloads work without.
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

    /// Name, tabs and the destination chip.
    fn ui_top_bar(&mut self, ui: &mut egui::Ui) {
        CardFrame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), egui::Sense::hover());
                    paint_logo(ui.painter(), rect);
                    ui.vertical(|ui| {
                        ui.add_space(1.0);
                        ui.label(
                            RichText::new("libdock")
                                .size(17.0)
                                .strong()
                                .color(ui.visuals().text_color()),
                        );
                        ui.label(
                            RichText::new("Component Search Engine for KiCad")
                                .size(11.0)
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                    ui.add_space(18.0);
                    let on_search = matches!(self.view, View::Search | View::Detail);
                    if ui.add(nav_button("Search", on_search)).clicked() && !on_search {
                        self.view = if self.detail.is_some() {
                            View::Detail
                        } else {
                            View::Search
                        };
                    }
                    if ui
                        .add(nav_button("Settings", self.view == View::Settings))
                        .clicked()
                    {
                        self.view = View::Settings;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.ui_destination_chip(ui);
                    });
                });
            });
    }

    /// Where parts are saved, and whether KiCad knows the library. Clicking it
    /// opens the Settings.
    fn ui_destination_chip(&mut self, ui: &mut egui::Ui) {
        let settings = self.current_settings();
        let (dot, state) = match &self.registration {
            Some(Ok(status)) if status.complete() => (SUCCESS, "Registered in KiCad"),
            Some(Ok(_)) => (WARNING, "Not registered in KiCad yet"),
            Some(Err(_)) => (WARNING, "KiCad setup incomplete"),
            None => (MUTED, ""),
        };
        let place = match settings.destination {
            Destination::Global => "Global library".to_string(),
            Destination::Project => match settings.project_dir.file_name() {
                Some(name) => format!("Project: {}", name.to_string_lossy()),
                None => "Project: not chosen".to_string(),
            },
        };
        let library = settings.library_dir();
        let mut job = egui::text::LayoutJob::default();
        job.append(
            "● ",
            0.0,
            egui::TextFormat {
                font_id: FontId::proportional(13.0),
                color: dot,
                ..Default::default()
            },
        );
        job.append(
            &format!("{}  ·  {}", place, short_path(&library, 40)),
            0.0,
            egui::TextFormat {
                font_id: FontId::proportional(13.0),
                color: ui.visuals().text_color(),
                ..Default::default()
            },
        );
        let response = ui.add(
            egui::Button::new(job)
                .fill(SECONDARY)
                .stroke(Stroke::new(1.0, CARD_BORDER))
                .corner_radius(CornerRadius::same(10))
                .min_size(Vec2::new(0.0, 34.0)),
        );
        let tip = format!(
            "Parts are saved in\n{}\n{}\n\nClick to change where parts are saved.",
            library.display(),
            state
        );
        if response.on_hover_text(tip).clicked() {
            self.view = View::Settings;
        }
    }

    fn ui_status_bar(&mut self, ui: &mut egui::Ui) {
        let busy = self.searching
            || self.signing_in
            || self
                .rows
                .iter()
                .any(|row| matches!(row.state, RowState::Downloading));
        ui.horizontal(|ui| {
            ui.colored_label(if self.status_error { ERROR } else { SUCCESS }, "●");
            ui.label(RichText::new(&self.status).color(if self.status_error {
                ERROR
            } else {
                ui.visuals().text_color()
            }));
            if busy {
                ui.spinner();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.log_open {
                    "Hide activity log"
                } else {
                    "Activity log"
                };
                if ui.small_button(label).clicked() {
                    self.log_open = !self.log_open;
                }
            });
        });
    }

    /// A notice above the results when KiCad's library tables do not list the
    /// library yet, with a one-click fix.
    fn ui_registration_banner(&mut self, ui: &mut egui::Ui) {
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
        CardFrame::new()
            .fill(WARNING_BG)
            .stroke(Stroke::new(1.0, WARNING))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(WARNING, "●");
                    ui.label(
                        RichText::new(&message)
                            .small()
                            .color(ui.visuals().text_color()),
                    );
                    if can_register && ui.small_button("Register in KiCad").clicked() {
                        register = true;
                    }
                    if ui.small_button("Open Settings").clicked() {
                        settings_clicked = true;
                    }
                });
            });
        ui.add_space(8.0);
        if register {
            self.register_now();
        }
        if settings_clicked {
            self.view = View::Settings;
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

    fn ui_search_view(&mut self, ui: &mut egui::Ui) {
        self.ui_registration_banner(ui);
        CardFrame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 120.0).max(220.0);
                    let field = ui.add_sized(
                        Vec2::new(width, 40.0),
                        egui::TextEdit::singleline(&mut self.query).hint_text(
                            "Search part numbers, for example STM32F4, NE555DR or LM358",
                        ),
                    );
                    // A single-line TextEdit gives up focus when Enter is pressed,
                    // so has_focus() is already false by the time it is checked.
                    if field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        self.start_search();
                    }
                    if ui
                        .add_enabled(!self.searching, primary_button("Search"))
                        .clicked()
                    {
                        self.start_search();
                    }
                });

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Manufacturer:").color(ui.visuals().weak_text_color()));
                    self.ui_manufacturer_picker(ui);
                    ui.add_space(10.0);
                    ui.label(RichText::new("Sort page by:").color(ui.visuals().weak_text_color()));
                    egui::ComboBox::from_id_salt("sort")
                        .selected_text(self.sort.label())
                        .show_ui(ui, |ui| {
                            for option in Sort::ALL {
                                ui.selectable_value(&mut self.sort, option, option.label());
                            }
                        });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Show:").color(ui.visuals().weak_text_color()));
                    for option in [
                        Filter::All,
                        Filter::ECad,
                        Filter::Models3d,
                        Filter::Complete,
                    ] {
                        if ui
                            .selectable_label(self.filter == option, option.label())
                            .clicked()
                        {
                            self.filter = option;
                        }
                    }
                    ui.add_space(10.0);
                    ui.add_sized(
                        Vec2::new(230.0, 30.0),
                        egui::TextEdit::singleline(&mut self.text_filter)
                            .hint_text("Filter this page by name, maker, package"),
                    );
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                self.ui_results(ui);
            });
    }

    /// The site's "Filter by Manufacturer" list. Picking one reloads page 1.
    fn ui_manufacturer_picker(&mut self, ui: &mut egui::Ui) {
        let shown = if self.manufacturer.is_empty() {
            "All manufacturers".to_string()
        } else {
            self.manufacturer.clone()
        };
        let mut chosen: Option<String> = None;
        ui.add_enabled_ui(!self.searching && !self.last_term.is_empty(), |ui| {
            egui::ComboBox::from_id_salt("manufacturer")
                .width(260.0)
                // The popup holds a text box; the default closes on any click inside.
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.manufacturer_filter)
                            .hint_text("Type to filter"),
                    );
                    let needle = self.manufacturer_filter.trim().to_ascii_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(280.0)
                        .show(ui, |ui| {
                            if needle.is_empty()
                                && ui
                                    .selectable_label(
                                        self.manufacturer.is_empty(),
                                        "All manufacturers",
                                    )
                                    .clicked()
                            {
                                chosen = Some(String::new());
                                ui.close();
                            }
                            for name in &self.manufacturers {
                                if !needle.is_empty()
                                    && !name.to_ascii_lowercase().contains(&needle)
                                {
                                    continue;
                                }
                                if ui
                                    .selectable_label(*name == self.manufacturer, name)
                                    .clicked()
                                {
                                    chosen = Some(name.clone());
                                    ui.close();
                                }
                            }
                        });
                });
        });
        if let Some(name) = chosen {
            self.manufacturer = name;
            self.load_page(1);
        }
    }

    /// Total, current page and First/Prev/Next/Last controls.
    fn ui_pager(&mut self, ui: &mut egui::Ui) {
        let mut go_to: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} results", format_count(self.total)))
                    .strong()
                    .color(ui.visuals().text_color()),
            );
            if self.pages > 1 {
                ui.label(
                    RichText::new(format!("page {} of {}", self.page, self.pages))
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(8.0);
                let idle = !self.searching;
                if ui
                    .add_enabled(idle && self.page > 1, egui::Button::new("<< First"))
                    .clicked()
                {
                    go_to = Some(1);
                }
                if ui
                    .add_enabled(idle && self.page > 1, egui::Button::new("< Prev"))
                    .clicked()
                {
                    go_to = Some(self.page - 1);
                }
                if ui
                    .add_enabled(idle && self.page < self.pages, egui::Button::new("Next >"))
                    .clicked()
                {
                    go_to = Some(self.page + 1);
                }
                if ui
                    .add_enabled(idle && self.page < self.pages, egui::Button::new("Last >>"))
                    .clicked()
                {
                    go_to = Some(self.pages);
                }
            }
        });
        if self.total > self.pages * SEARCH_PAGE_SIZE {
            ui.label(
                RichText::new(format!(
                    "The website serves only the first {} matches; pick a manufacturer or refine the search to narrow it.",
                    format_count(self.pages * SEARCH_PAGE_SIZE)
                ))
                .small()
                .color(ui.visuals().weak_text_color()),
            );
        }
        if let Some(page) = go_to {
            self.load_page(page);
        }
    }

    fn ui_results(&mut self, ui: &mut egui::Ui) {
        if self.rows.is_empty() {
            let (title, hint) = if self.last_term.is_empty() {
                (
                    "No results yet".to_string(),
                    "Type a part number above and press Search.".to_string(),
                )
            } else if self.searching {
                ("Searching...".to_string(), String::new())
            } else {
                (
                    format!("No parts found for {}", self.last_term),
                    "Try a shorter search term or another manufacturer.".to_string(),
                )
            };
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.label(
                    RichText::new(title)
                        .size(16.0)
                        .strong()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.label(
                    RichText::new(hint)
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(60.0);
            });
            return;
        }

        self.ui_pager(ui);
        ui.add_space(6.0);

        let needle = self.text_filter.trim().to_ascii_lowercase();
        let mut visible: Vec<usize> = (0..self.rows.len())
            .filter(|&index| {
                let result = &self.rows[index].result;
                if !self.filter.matches(result) {
                    return false;
                }
                needle.is_empty()
                    || format!(
                        "{} {} {} {}",
                        result.part_number, result.manufacturer, result.description, result.package
                    )
                    .to_ascii_lowercase()
                    .contains(&needle)
            })
            .collect();
        match self.sort {
            Sort::Relevance => {}
            Sort::PartNumber => visible
                .sort_by_cached_key(|&i| self.rows[i].result.part_number.to_ascii_lowercase()),
            Sort::Manufacturer => visible
                .sort_by_cached_key(|&i| self.rows[i].result.manufacturer.to_ascii_lowercase()),
            Sort::Package => {
                visible.sort_by_cached_key(|&i| self.rows[i].result.package.to_ascii_lowercase())
            }
            Sort::ModelsFirst => visible.sort_by_key(|&i| {
                let result = &self.rows[i].result;
                std::cmp::Reverse(result.ecad_model as u8 + result.model3d as u8)
            }),
        }

        ui.label(
            RichText::new(format!(
                "Showing {} of {} on this page",
                visible.len(),
                self.rows.len()
            ))
            .small()
            .color(ui.visuals().weak_text_color()),
        );
        ui.add_space(4.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if visible.is_empty() {
                    ui.label(
                        RichText::new("No results match these filters.")
                            .color(ui.visuals().weak_text_color()),
                    );
                }
                for index in visible {
                    self.ui_result_card(ui, index);
                }
            });
    }

    fn ui_result_card(&mut self, ui: &mut egui::Ui, index: usize) {
        let part_number = self.rows[index].result.part_number.clone();
        let manufacturer = self.rows[index].result.manufacturer.clone();
        let description = self.rows[index].result.description.clone();
        let package = self.rows[index].result.package.clone();
        let uid = self.rows[index].result.uid.clone();
        let ecad_model = self.rows[index].result.ecad_model;
        let model3d = self.rows[index].result.model3d;
        let has_picture = !self.rows[index].result.samac_id.is_empty() || ecad_model || model3d;
        let status = match &self.rows[index].state {
            RowState::Idle => String::new(),
            RowState::Downloading => "Downloading...".to_string(),
            RowState::Done(message) => message.clone(),
            RowState::Failed(message) => message.clone(),
        };
        let is_downloading = matches!(self.rows[index].state, RowState::Downloading);
        let can_download = ecad_model || model3d;
        let (render, footprint) = match self.thumbs.get(&uid) {
            Some(thumb) => (thumb.render.clone(), thumb.footprint.clone()),
            None => (None, None),
        };
        let loading = has_picture && !self.thumbs.contains_key(&uid);
        let mut open = false;

        CardFrame::new()
            .fill(FIELD)
            .stroke(Stroke::new(1.0, CARD_BORDER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Clicking a picture or the part number opens the detail view.
                    if thumb_tile(ui, render.as_ref(), RENDER_TILE, loading, "3D model").clicked() {
                        open = true;
                    }
                    if thumb_tile(ui, footprint.as_ref(), Color32::WHITE, loading, "Footprint")
                        .clicked()
                    {
                        open = true;
                    }
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            let title = ui.add(
                                egui::Label::new(
                                    RichText::new(&part_number)
                                        .size(16.0)
                                        .strong()
                                        .color(ui.visuals().text_color()),
                                )
                                .sense(egui::Sense::click()),
                            );
                            if title
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                open = true;
                            }
                            if is_downloading {
                                ui.spinner();
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let label = if can_download { "Download" } else { "No model" };
                                    if ui
                                        .add_enabled(
                                            can_download && !is_downloading,
                                            primary_button(label),
                                        )
                                        .clicked()
                                    {
                                        self.start_download(index);
                                    }
                                    if ui.add(secondary_button("Details")).clicked() {
                                        open = true;
                                    }
                                },
                            );
                        });
                        ui.label(
                            RichText::new(&manufacturer)
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(&description)
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            badge(ui, "Schematic symbol", ecad_model);
                            badge(ui, "PCB footprint", ecad_model);
                            badge(ui, "3D model", model3d);
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("ID {}", uid))
                                    .small()
                                    .color(ui.visuals().weak_text_color()),
                            );
                            if !package.is_empty() {
                                ui.label(
                                    RichText::new(format!("·  {}", package))
                                        .small()
                                        .color(ui.visuals().weak_text_color()),
                                );
                            }
                        });
                        if !status.is_empty() {
                            ui.add_space(4.0);
                            let failed = matches!(self.rows[index].state, RowState::Failed(_));
                            ui.label(RichText::new(&status).small().color(if failed {
                                ERROR
                            } else {
                                SUCCESS
                            }));
                        }
                    });
                });
            });
        if open {
            self.open_detail(index);
        }
        ui.add_space(8.0);
    }

    /// The click-through view: large footprint and 3D picture, then Download.
    fn ui_detail_view(&mut self, ui: &mut egui::Ui) {
        let Some(mut detail) = self.detail.take() else {
            self.view = View::Search;
            return;
        };
        let mut back = false;
        let mut download = false;
        let viewport_height = ui.available_height();

        egui::ScrollArea::vertical()
            .id_salt(("detail-scroll", detail.generation))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                CardFrame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, CARD_BORDER))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(egui::Margin::symmetric(20, 16))
                    .show(ui, |ui| {
                        let weak = ui.visuals().weak_text_color();
                        ui.horizontal(|ui| {
                            if ui.add(secondary_button("←  Back to results")).clicked() {
                                back = true;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let downloading = matches!(detail.state, RowState::Downloading);
                                    let can = detail.result.ecad_model || detail.result.model3d;
                                    let label = if downloading {
                                        "Downloading..."
                                    } else if can {
                                        "Download to KiCad"
                                    } else {
                                        "No model"
                                    };
                                    if ui
                                        .add_enabled(
                                            can && !downloading,
                                            primary_button(label).min_size(Vec2::new(190.0, 36.0)),
                                        )
                                        .clicked()
                                    {
                                        download = true;
                                    }
                                    if downloading {
                                        ui.spinner();
                                    }
                                },
                            );
                        });

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&detail.result.part_number)
                                    .size(22.0)
                                    .strong()
                                    .color(ui.visuals().text_color()),
                            );
                            ui.label(RichText::new(&detail.result.manufacturer).color(weak));
                        });
                        if !detail.result.description.is_empty() {
                            ui.label(RichText::new(&detail.result.description).small().color(weak));
                        }
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            badge(ui, "Schematic symbol", detail.result.ecad_model);
                            badge(ui, "PCB footprint", detail.result.ecad_model);
                            badge(ui, "3D model", detail.result.model3d);
                            if !detail.result.package.is_empty() {
                                ui.label(
                                    RichText::new(format!("·  {}", detail.result.package))
                                        .small()
                                        .color(weak),
                                );
                            }
                        });
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(10.0);

                        // Leave room for the header block above and the caption below.
                        let side = ((ui.available_width() - 24.0) / 2.0)
                            .min(viewport_height - 410.0)
                            .clamp(220.0, 430.0);
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width(side);
                                ui.label(RichText::new("Footprint").strong().size(15.0));
                                ui.add_space(4.0);
                                match &detail.footprint {
                                    Slot::Loading => placeholder_square(
                                        ui,
                                        side,
                                        "Downloading the model archive to read the real footprint...",
                                        true,
                                        false,
                                    ),
                                    Slot::Failed(message) => {
                                        placeholder_square(ui, side, message, false, true)
                                    }
                                    Slot::Ready(footprint) => {
                                        preview::paint_footprint(ui, footprint, &mut detail.view, side);
                                        ui.horizontal(|ui| {
                                            if ui.small_button(" - ").clicked() {
                                                detail.view.zoom_by(1.0 / 1.25);
                                            }
                                            if ui.small_button(" + ").clicked() {
                                                detail.view.zoom_by(1.25);
                                            }
                                            if ui.small_button("Reset view").clicked() {
                                                detail.view.reset();
                                            }
                                        });
                                        ui.label(
                                            RichText::new(
                                                "Drag to pan, Ctrl+scroll to zoom, double-click to reset.",
                                            )
                                            .small()
                                            .color(weak),
                                        );
                                    }
                                }
                            });
                            ui.add_space(24.0);
                            ui.vertical(|ui| {
                                ui.set_max_width(side);
                                ui.label(RichText::new("3D model").strong().size(15.0));
                                ui.add_space(4.0);
                                match &detail.render {
                                    Slot::Loading => placeholder_square(
                                        ui,
                                        side,
                                        "Loading the 3D picture...",
                                        true,
                                        false,
                                    ),
                                    Slot::Failed(message) => {
                                        placeholder_square(ui, side, message, false, true)
                                    }
                                    Slot::Ready(texture) => {
                                        let (rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(side),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            rect,
                                            CornerRadius::same(10),
                                            RENDER_TILE,
                                        );
                                        let fit = side / texture.size_vec2().max_elem();
                                        let drawn =
                                            egui::Rect::from_center_size(rect.center(), texture.size_vec2() * fit);
                                        ui.painter().image(
                                            texture.id(),
                                            drawn,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                        ui.label(
                                            RichText::new(
                                                "Picture of the part's STEP model, rendered by componentsearchengine.com.",
                                            )
                                            .small()
                                            .color(weak),
                                        );
                                    }
                                }
                            });
                        });

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Slot::Ready(footprint) = &detail.footprint {
                                ui.label(RichText::new(format!("Footprint {}", footprint.name)).color(weak));
                                ui.label(RichText::new(format!("·  {} pads", footprint.pads.len())).color(weak));
                            }
                            if let Some(bytes) = detail.step_bytes {
                                ui.label(
                                    RichText::new(format!("·  STEP model {}", format_size(bytes)))
                                        .color(weak),
                                );
                            }
                        });
                        match &detail.state {
                            RowState::Idle => {}
                            RowState::Downloading => {
                                ui.label(RichText::new("Downloading...").small().color(weak));
                            }
                            RowState::Done(message) => {
                                ui.label(RichText::new(message).small().color(SUCCESS));
                            }
                            RowState::Failed(message) => {
                                ui.label(RichText::new(message).small().color(ERROR));
                            }
                        }
                    });
            });

        self.detail = Some(detail);
        if back {
            self.close_detail();
        } else if download {
            self.download_from_detail();
        }
    }

    fn ui_activity(&mut self, ui: &mut egui::Ui) {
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
                            .color(if is_error {
                                ERROR
                            } else {
                                ui.visuals().text_color()
                            }),
                    );
                }
            });
    }
}

impl eframe::App for LoaderApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if self.view == View::Detail && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.close_detail();
        }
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
                        Err(error) => self.set_status(format!("Search failed: {}", error), true),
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
                        Ok(message) => RowState::Done(message.clone()),
                        Err(error) => RowState::Failed(error.clone()),
                    };
                    if let Some(row) = self.rows.iter_mut().find(|row| row.result.uid == uid) {
                        row.state = state.clone();
                    }
                    if let Some(detail) = self.detail.as_mut().filter(|d| d.result.uid == uid) {
                        detail.state = state;
                    }
                    match result {
                        Ok(_) if self.no_import => {
                            self.set_status("Downloaded (import skipped).", false)
                        }
                        Ok(_) => self.set_status("Downloaded and imported into KiCad.", false),
                        Err(error) => self.set_status(format!("Download failed: {}", error), true),
                    }
                    // An import may have registered the library in KiCad's tables.
                    self.registration_key.clear();
                }
                UiEvent::SignInDone { result } => {
                    self.signing_in = false;
                    self.account_note = Some(match result {
                        Ok(SignIn::SignedIn) => ("Signed in.".to_string(), false),
                        Ok(SignIn::Unavailable(reason)) => (
                            format!(
                                "{}. Downloads work without signing in, so nothing is blocked.",
                                reason
                            ),
                            false,
                        ),
                        Err(error) => (error, true),
                    });
                }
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
        let background = if self.dark_mode { BG } else { LIGHT_BG };
        let frame = CardFrame::new()
            .fill(background)
            .inner_margin(egui::Margin::symmetric(12, 6));

        // Panels stack inwards: the status bar is outermost.
        egui::Panel::bottom("status-bar")
            .frame(frame)
            .show(ui, |ui| self.ui_status_bar(ui));
        if self.view == View::Settings {
            egui::Panel::bottom("settings-save")
                .frame(frame)
                .show(ui, |ui| self.ui_settings_save_bar(ui));
        }
        if self.log_open {
            egui::Panel::bottom("activity-log")
                .frame(frame)
                .resizable(true)
                .default_size(170.0)
                .min_size(80.0)
                .show(ui, |ui| self.ui_activity(ui));
        }
        egui::Panel::top("top-bar")
            .frame(frame)
            .show(ui, |ui| self.ui_top_bar(ui));
        egui::CentralPanel::default()
            .frame(frame)
            .show(ui, |ui| match self.view {
                View::Search => self.ui_search_view(ui),
                View::Detail => self.ui_detail_view(ui),
                View::Settings => self.ui_settings_view(ui),
            });
    }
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

fn section(ui: &mut egui::Ui, title: &str, subtitle: &str, contents: impl FnOnce(&mut egui::Ui)) {
    CardFrame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, CARD_BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.label(
                RichText::new(title)
                    .size(17.0)
                    .strong()
                    .color(ui.visuals().text_color()),
            );
            ui.label(
                RichText::new(subtitle)
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(10.0);
            contents(ui);
        });
}

fn badge(ui: &mut egui::Ui, label: &str, available: bool) {
    let fill = if available { ACCENT_DARK } else { SECONDARY };
    let color = if available { WHITE } else { MUTED };
    let prefix = if available { "✓" } else { "–" };
    CardFrame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("{} {}", prefix, label))
                    .small()
                    .color(color),
            );
        });
}

fn nav_button(label: &str, active: bool) -> egui::Button<'static> {
    let fill = if active { ACCENT } else { SECONDARY };
    let color = if active { ON_ACCENT } else { TEXT };
    egui::Button::new(RichText::new(label).strong().color(color))
        .fill(fill)
        .stroke(Stroke::new(
            1.0,
            if active { ACCENT_HOVER } else { CARD_BORDER },
        ))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(96.0, 34.0))
}

fn primary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label).strong().color(ON_ACCENT))
        .fill(ACCENT)
        .stroke(Stroke::new(1.0, ACCENT_HOVER))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(110.0, 36.0))
}

fn secondary_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label).strong().color(TEXT))
        .fill(SECONDARY)
        .stroke(Stroke::new(1.0, CARD_BORDER))
        .corner_radius(CornerRadius::same(10))
        .min_size(Vec2::new(100.0, 36.0))
}

/// A square preview tile in a result card; clicking it opens the detail view.
fn thumb_tile(
    ui: &mut egui::Ui,
    texture: Option<&egui::TextureHandle>,
    background: Color32,
    loading: bool,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(THUMB), egui::Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(8), background);
    match texture {
        Some(texture) => {
            let fit = (THUMB - 8.0) / texture.size_vec2().max_elem();
            let drawn = egui::Rect::from_center_size(rect.center(), texture.size_vec2() * fit);
            painter.image(
                texture.id(),
                drawn,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if loading { "..." } else { "no preview" },
                FontId::proportional(11.0),
                Color32::from_gray(110),
            );
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{} - click for details", label))
}

/// A square placeholder with a message, shown while a preview loads or when
/// it is not available.
fn placeholder_square(ui: &mut egui::Ui, side: f32, message: &str, busy: bool, error: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), FIELD);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(20.0)), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(side / 2.0 - 40.0);
            if busy {
                ui.spinner();
            }
            ui.label(RichText::new(message).color(if error { ERROR } else { MUTED }));
        });
    });
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

fn apply_theme(ctx: &Context, dark: bool) {
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(25.0, FontFamily::Proportional),
        );
        style
            .text_styles
            .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.0, FontFamily::Monospace),
        );
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.spacing.interact_size = Vec2::new(90.0, 32.0);
        style.visuals.window_corner_radius = CornerRadius::same(16);
        style.visuals.menu_corner_radius = CornerRadius::same(10);
        style.visuals.button_frame = true;
        style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    });

    let (bg, card, field, secondary, border, text, muted) = if dark {
        (BG, CARD, FIELD, SECONDARY, CARD_BORDER, TEXT, MUTED)
    } else {
        (
            LIGHT_BG,
            LIGHT_CARD,
            LIGHT_FIELD,
            LIGHT_FIELD,
            LIGHT_BORDER,
            LIGHT_TEXT,
            LIGHT_MUTED,
        )
    };

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.override_text_color = Some(text);
    visuals.panel_fill = bg;
    visuals.window_fill = bg;
    visuals.faint_bg_color = card;
    visuals.extreme_bg_color = field;
    visuals.text_edit_bg_color = Some(field);
    visuals.code_bg_color = field;
    visuals.hyperlink_color = ACCENT;
    visuals.warn_fg_color = Color32::from_rgb(251, 191, 36);
    visuals.error_fg_color = ERROR;
    visuals.selection.bg_fill = ACCENT_DARK;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_fill = card;
    visuals.widgets.noninteractive.weak_bg_fill = card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, muted);
    visuals.widgets.inactive = widget_visuals(secondary, secondary, border, text);
    visuals.widgets.hovered = widget_visuals(SECONDARY_HOVER, SECONDARY_HOVER, ACCENT, text);
    visuals.widgets.active = widget_visuals(ACCENT_DARK, ACCENT_DARK, ACCENT, WHITE);
    visuals.widgets.open = visuals.widgets.hovered;

    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_visuals_of(theme, visuals.clone());
    ctx.set_visuals(visuals);
}

fn widget_visuals(
    bg: Color32,
    weak_bg: Color32,
    border: Color32,
    foreground: Color32,
) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: weak_bg,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: CornerRadius::same(10),
        fg_stroke: Stroke::new(1.0, foreground),
        expansion: 0.0,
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
