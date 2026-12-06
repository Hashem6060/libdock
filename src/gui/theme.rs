//! Colours, fonts and the egui style for the libdock look.
//!
//! The palette is chosen at run time (dark or light); read it with [`p`].
//! Fonts are Inter (text) and Phosphor (icons), embedded in the binary.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke,
    TextStyle, Vec2,
};

/// Colours that carry meaning. Surfaces get lighter (dark theme) or whiter
/// (light theme) the closer they are to the user.
pub struct Palette {
    pub dark: bool,
    /// Window background.
    pub bg: Color32,
    /// Cards and panels.
    pub surface: Color32,
    /// Inputs and nested surfaces.
    pub raised: Color32,
    /// Hover state of raised surfaces.
    pub hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub subtle: Color32,
    /// Fill of primary actions.
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Accent used for text and thin lines on a surface.
    pub accent_text: Color32,
    /// Tinted background for selected or highlighted items.
    pub accent_soft: Color32,
    /// Text on a filled accent surface.
    pub on_accent: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub error: Color32,
    pub error_soft: Color32,
    /// Tile behind pictures of 3D models.
    pub tile: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub const DARK: Palette = Palette {
    dark: true,
    bg: rgb(11, 14, 20),
    surface: rgb(20, 25, 34),
    raised: rgb(27, 33, 44),
    hover: rgb(36, 44, 58),
    border: rgb(40, 49, 64),
    border_strong: rgb(62, 74, 94),
    text: rgb(233, 238, 245),
    muted: rgb(149, 161, 178),
    subtle: rgb(99, 111, 130),
    accent: rgb(245, 158, 11),
    accent_hover: rgb(251, 191, 36),
    accent_text: rgb(251, 191, 36),
    accent_soft: rgb(48, 36, 14),
    on_accent: rgb(18, 21, 28),
    success: rgb(74, 222, 128),
    success_soft: rgb(18, 46, 32),
    warning: rgb(251, 191, 36),
    warning_soft: rgb(44, 36, 14),
    error: rgb(248, 113, 113),
    error_soft: rgb(54, 24, 28),
    tile: rgb(226, 231, 238),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    bg: rgb(243, 245, 249),
    surface: rgb(255, 255, 255),
    raised: rgb(246, 248, 251),
    hover: rgb(236, 240, 246),
    border: rgb(224, 230, 238),
    border_strong: rgb(199, 209, 222),
    text: rgb(17, 24, 39),
    muted: rgb(95, 108, 127),
    subtle: rgb(148, 160, 178),
    accent: rgb(245, 158, 11),
    accent_hover: rgb(251, 176, 36),
    accent_text: rgb(180, 83, 9),
    accent_soft: rgb(254, 243, 199),
    on_accent: rgb(18, 21, 28),
    success: rgb(22, 163, 74),
    success_soft: rgb(220, 252, 231),
    warning: rgb(180, 83, 9),
    warning_soft: rgb(254, 243, 199),
    error: rgb(220, 38, 38),
    error_soft: rgb(254, 226, 226),
    tile: rgb(226, 231, 238),
};

static DARK_MODE: AtomicBool = AtomicBool::new(true);

/// The palette of the current theme.
pub fn p() -> &'static Palette {
    if DARK_MODE.load(Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

/// Name of the semi-bold text family.
pub const SEMIBOLD: &str = "semibold";

pub fn semibold_family() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Weight helpers for [`egui::RichText`]. egui's own `strong()` only changes
/// the colour, so headings use a real semi-bold face instead.
pub trait Weight {
    fn semibold(self) -> Self;
}

impl Weight for egui::RichText {
    fn semibold(self) -> Self {
        self.family(semibold_family())
    }
}

/// Icons from the embedded Phosphor font (see `assets/fonts`). Each constant
/// is one private-use character; put it in any text.
pub mod icon {
    pub const SEARCH: &str = "\u{e30c}";
    pub const DOWNLOAD: &str = "\u{e20c}";
    pub const ARROW_LEFT: &str = "\u{e058}";
    pub const CARET_LEFT: &str = "\u{e138}";
    pub const CARET_RIGHT: &str = "\u{e13a}";
    pub const CARET_DOUBLE_LEFT: &str = "\u{e128}";
    pub const CARET_DOUBLE_RIGHT: &str = "\u{e12a}";
    pub const CARET_DOWN: &str = "\u{e136}";
    pub const SETTINGS: &str = "\u{e434}";
    pub const LIBRARY: &str = "\u{e758}";
    pub const CHECK: &str = "\u{e182}";
    pub const CHECK_CIRCLE: &str = "\u{e184}";
    pub const CLOSE: &str = "\u{e4f6}";
    pub const WARNING: &str = "\u{e4e0}";
    pub const WARNING_CIRCLE: &str = "\u{e4e2}";
    pub const INFO: &str = "\u{e2ce}";
    pub const FOLDER: &str = "\u{e256}";
    pub const GRID: &str = "\u{e464}";
    pub const LIST: &str = "\u{e2f2}";
    pub const RETRY: &str = "\u{e036}";
    pub const CUBE: &str = "\u{e1da}";
    pub const KEYBOARD: &str = "\u{e2d8}";
    pub const SUN: &str = "\u{e472}";
    pub const MOON: &str = "\u{e330}";
    pub const TERMINAL: &str = "\u{eae8}";
    pub const PACKAGE: &str = "\u{e390}";
    pub const SPARKLE: &str = "\u{e6a2}";
    pub const FUNNEL: &str = "\u{e266}";
    pub const BOLT: &str = "\u{e2de}";
    pub const CHIP: &str = "\u{e610}";
    pub const CIRCUIT: &str = "\u{e9c2}";
    pub const FILE_SEARCH: &str = "\u{e238}";
}

/// Install the fonts and set the theme. Call once at start-up.
pub fn install(ctx: &Context, dark: bool) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "inter-semibold".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "phosphor".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Phosphor.ttf"
        ))),
    );
    // Inter first; egui's built-in faces stay as fallbacks for other scripts,
    // and the icon font is the last fallback so icons work inside any text.
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "inter".into());
    proportional.push("phosphor".into());
    let mut semibold = vec!["inter-semibold".to_string(), "inter".to_string()];
    semibold.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|name| name != "inter"),
    );
    fonts.families.insert(semibold_family(), semibold);
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    monospace.push("phosphor".into());
    ctx.set_fonts(fonts);
    apply(ctx, dark);
}

/// Switch theme.
pub fn apply(ctx: &Context, dark: bool) {
    DARK_MODE.store(dark, Ordering::Relaxed);
    let pal = p();

    ctx.all_styles_mut(|style| {
        let text_style = |size: f32| FontId::new(size, FontFamily::Proportional);
        style
            .text_styles
            .insert(TextStyle::Heading, text_style(22.0));
        style.text_styles.insert(TextStyle::Body, text_style(14.0));
        style
            .text_styles
            .insert(TextStyle::Button, text_style(14.0));
        style.text_styles.insert(TextStyle::Small, text_style(12.0));
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        );
        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(14.0, 8.0);
        style.spacing.interact_size = Vec2::new(40.0, 34.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.animation_time = 0.12;
        style.visuals.window_corner_radius = CornerRadius::same(16);
        style.visuals.menu_corner_radius = CornerRadius::same(12);
        style.visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    });

    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.override_text_color = Some(pal.text);
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.surface;
    visuals.window_stroke = Stroke::new(1.0, pal.border);
    visuals.faint_bg_color = pal.surface;
    visuals.extreme_bg_color = pal.raised;
    visuals.text_edit_bg_color = Some(pal.raised);
    visuals.code_bg_color = pal.raised;
    visuals.hyperlink_color = pal.accent_text;
    visuals.warn_fg_color = pal.warning;
    visuals.error_fg_color = pal.error;
    visuals.selection.bg_fill = pal.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, pal.accent);
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 40 }),
    };
    visuals.window_shadow = visuals.popup_shadow;

    visuals.widgets.noninteractive.bg_fill = pal.surface;
    visuals.widgets.noninteractive.weak_bg_fill = pal.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.muted);
    visuals.widgets.inactive = widget_visuals(pal.raised, pal.border, pal.text);
    visuals.widgets.hovered = widget_visuals(pal.hover, pal.border_strong, pal.text);
    visuals.widgets.active = widget_visuals(pal.accent_soft, pal.accent, pal.text);
    visuals.widgets.open = visuals.widgets.hovered;

    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_visuals_of(theme, visuals.clone());
    ctx.set_visuals(visuals);
    ctx.set_theme(if dark {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    });
}

fn widget_visuals(
    fill: Color32,
    border: Color32,
    foreground: Color32,
) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(1.0, border),
        corner_radius: CornerRadius::same(10),
        fg_stroke: Stroke::new(1.0, foreground),
        expansion: 0.0,
    }
}

/// `a` blended towards `b` by `t` (0 to 1).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// `color` with its opacity set to `alpha` (0 to 1), without premultiplying
/// surprises: the result is for use as a paint colour.
pub fn with_alpha(color: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (alpha.clamp(0.0, 1.0) * 255.0) as u8,
    )
}
