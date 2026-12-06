//! The libdock widget set: buttons, tabs, chips, badges, cards, skeletons,
//! progress ring, toasts and empty states. All of them read the palette from
//! [`super::theme`] and animate their hover state.

use std::hash::Hash;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, Context, CornerRadius, FontId, Margin, RichText, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, Widget,
};

use super::theme::{icon, mix, p, semibold_family, with_alpha, Weight};

// ----------------------------------------------------------------- text

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(p().muted)
}

pub fn small_muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).small().color(p().muted)
}

pub fn heading(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text.into())
        .size(size)
        .semibold()
        .color(p().text)
}

/// A label limited to `max_rows` lines, with an ellipsis when cut.
pub fn clamped_label(ui: &mut Ui, text: &str, size: f32, color: Color32, max_rows: usize) {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: FontId::proportional(size),
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: ui.available_width(),
        max_rows,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    ui.add(egui::Label::new(job).selectable(false));
}

// -------------------------------------------------------------- buttons

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Ghost,
}

/// A button with an optional icon. Create it with [`primary_button`],
/// [`secondary_button`] or [`ghost_button`].
pub struct Btn {
    text: String,
    icon: Option<&'static str>,
    kind: Kind,
    min_size: Vec2,
    small: bool,
}

impl Btn {
    fn new(text: &str, kind: Kind) -> Self {
        Self {
            text: text.to_string(),
            icon: None,
            kind,
            min_size: vec2(0.0, 36.0),
            small: false,
        }
    }

    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }

    /// A compact version, for toolbars and banners.
    pub fn small(mut self) -> Self {
        self.small = true;
        self.min_size.y = 28.0;
        self
    }
}

pub fn primary_button(label: &str) -> Btn {
    Btn::new(label, Kind::Primary)
}

pub fn secondary_button(label: &str) -> Btn {
    Btn::new(label, Kind::Secondary)
}

pub fn ghost_button(label: &str) -> Btn {
    Btn::new(label, Kind::Ghost)
}

impl Widget for Btn {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let pal = p();
        let enabled = ui.is_enabled();
        let font = FontId::new(if self.small { 12.5 } else { 14.0 }, semibold_family());
        let label = match (self.icon, self.text.is_empty()) {
            (Some(glyph), true) => glyph.to_string(),
            (Some(glyph), false) => format!("{}  {}", glyph, self.text),
            (None, _) => self.text.clone(),
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font, Color32::PLACEHOLDER);
        let pad = if self.small {
            vec2(11.0, 5.0)
        } else {
            vec2(16.0, 9.0)
        };
        let mut size = galley.size() + pad * 2.0;
        size.x = size.x.max(self.min_size.x);
        size.y = size.y.max(self.min_size.y);
        if self.text.is_empty() {
            size.x = size.x.max(size.y);
        }
        let (rect, response) = ui.allocate_exact_size(
            size,
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.clone()));

        let hover = ui.ctx().animate_bool_with_time(
            response.id.with("hover"),
            enabled && response.hovered(),
            0.12,
        );
        let down = enabled && response.is_pointer_button_down_on();
        let (mut fill, stroke, mut text_color) = match self.kind {
            Kind::Primary => {
                let mut fill = mix(pal.accent, pal.accent_hover, hover);
                if down {
                    fill = mix(fill, Color32::BLACK, 0.14);
                }
                (fill, Stroke::NONE, pal.on_accent)
            }
            Kind::Secondary => {
                let mut fill = mix(pal.raised, pal.hover, hover);
                if down {
                    fill = mix(fill, pal.border, 0.5);
                }
                (
                    fill,
                    Stroke::new(1.0, mix(pal.border, pal.border_strong, hover)),
                    pal.text,
                )
            }
            Kind::Ghost => (
                with_alpha(pal.hover, hover),
                Stroke::NONE,
                mix(pal.muted, pal.text, hover),
            ),
        };
        if !enabled {
            text_color = pal.subtle;
            fill = match self.kind {
                Kind::Primary => mix(pal.raised, pal.bg, 0.2),
                Kind::Secondary => pal.raised,
                Kind::Ghost => Color32::TRANSPARENT,
            };
        }

        let painter = ui.painter();
        if self.kind == Kind::Primary && enabled && hover > 0.0 {
            painter.rect_filled(
                rect.expand(3.0 * hover),
                CornerRadius::same(13),
                with_alpha(pal.accent, 0.2 * hover),
            );
        }
        let stroke = if !enabled && self.kind != Kind::Ghost {
            Stroke::new(1.0, pal.border)
        } else {
            stroke
        };
        painter.rect(
            rect,
            CornerRadius::same(10),
            fill,
            stroke,
            StrokeKind::Inside,
        );
        painter.galley_with_override_text_color(
            rect.center() - galley.size() / 2.0,
            galley,
            text_color,
        );
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(12),
                Stroke::new(2.0, pal.accent),
                StrokeKind::Outside,
            );
        }
        if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    }
}

/// A top-level tab: text with an animated accent underline.
pub fn tab(ui: &mut Ui, glyph: &str, label: &str, selected: bool) -> egui::Response {
    let pal = p();
    let text = format!("{}  {}", glyph, label);
    let galley = ui.painter().layout_no_wrap(
        text.clone(),
        FontId::new(14.0, semibold_family()),
        Color32::PLACEHOLDER,
    );
    let size = vec2(galley.size().x + 28.0, 38.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, text.clone()));
    let id = response.id;
    let hover = ui
        .ctx()
        .animate_bool_with_time(id.with("h"), response.hovered(), 0.12);
    let sel = ui
        .ctx()
        .animate_bool_with_time(id.with("s"), selected, 0.18);
    let color = mix(mix(pal.muted, pal.text, hover * 0.8), pal.text, sel);
    let painter = ui.painter();
    if hover > 0.0 && sel < 1.0 {
        painter.rect_filled(
            rect.shrink2(vec2(2.0, 4.0)),
            CornerRadius::same(9),
            with_alpha(pal.hover, hover * 0.8),
        );
    }
    painter.galley_with_override_text_color(
        rect.center() - galley.size() / 2.0 - vec2(0.0, 1.0),
        galley,
        color,
    );
    let underline = (rect.width() - 24.0) * sel;
    painter.rect_filled(
        egui::Rect::from_center_size(
            pos2(rect.center().x, rect.bottom() - 1.5),
            vec2(underline.max(0.0), 3.0),
        ),
        CornerRadius::same(2),
        pal.accent,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A filter chip.
pub fn chip(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let pal = p();
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::new(13.0, semibold_family()),
        Color32::PLACEHOLDER,
    );
    let size = vec2(galley.size().x + 24.0, 30.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hover = ui
        .ctx()
        .animate_bool_with_time(response.id.with("h"), response.hovered(), 0.12);
    let sel = ui
        .ctx()
        .animate_bool_with_time(response.id.with("s"), selected, 0.15);
    let fill = mix(with_alpha(pal.hover, hover), pal.accent_soft, sel);
    let stroke = mix(
        mix(pal.border, pal.border_strong, hover),
        with_alpha(pal.accent, 0.7),
        sel,
    );
    let color = mix(mix(pal.muted, pal.text, hover), pal.accent_text, sel);
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(15),
        fill,
        Stroke::new(1.0, stroke),
        StrokeKind::Inside,
    );
    painter.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A group of icon toggles; returns the newly chosen index.
pub fn segmented(ui: &mut Ui, items: &[(&str, &str)], selected: usize) -> Option<usize> {
    let pal = p();
    let mut chosen = None;
    egui::Frame::new()
        .fill(pal.raised)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (index, (glyph, tip)) in items.iter().enumerate() {
                    let (rect, response) = ui.allocate_exact_size(vec2(34.0, 28.0), Sense::click());
                    let sel = ui.ctx().animate_bool_with_time(
                        response.id.with("s"),
                        index == selected,
                        0.15,
                    );
                    let hover = ui.ctx().animate_bool_with_time(
                        response.id.with("h"),
                        response.hovered(),
                        0.12,
                    );
                    let fill = mix(with_alpha(pal.hover, hover), pal.accent_soft, sel);
                    let painter = ui.painter();
                    painter.rect_filled(rect, CornerRadius::same(8), fill);
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        *glyph,
                        FontId::proportional(17.0),
                        mix(mix(pal.muted, pal.text, hover), pal.accent_text, sel),
                    );
                    if response.on_hover_text(*tip).clicked() {
                        chosen = Some(index);
                    }
                }
            });
        });
    chosen
}

// ---------------------------------------------------------------- tags

/// A small rounded tag.
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        FontId::new(12.0, semibold_family()),
        Color32::PLACEHOLDER,
    );
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 7.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same((rect.height() / 2.0) as u8), bg);
    ui.painter()
        .galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, fg);
}

/// "Includes this model" marker used on result cards.
pub fn badge(ui: &mut Ui, glyph: &str, label: &str, available: bool) {
    let pal = p();
    let (fg, bg, mark) = if available {
        (pal.success, pal.success_soft, icon::CHECK)
    } else {
        (pal.subtle, Color32::TRANSPARENT, "–")
    };
    let text = format!("{}  {}  {}", glyph, label, mark);
    let galley = ui.painter().layout_no_wrap(
        text,
        FontId::new(12.0, semibold_family()),
        Color32::PLACEHOLDER,
    );
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(18.0, 8.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(8),
        bg,
        Stroke::new(
            1.0,
            if available {
                with_alpha(fg, 0.35)
            } else {
                pal.border
            },
        ),
        StrokeKind::Inside,
    );
    painter.galley_with_override_text_color(rect.center() - galley.size() / 2.0, galley, fg);
    response.on_hover_text(if available {
        format!("{} included", label)
    } else {
        format!("No {} for this part", label.to_lowercase())
    });
}

/// A round icon bubble.
pub fn bubble(ui: &mut Ui, glyph: &str, size: f32, fg: Color32, bg: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size / 2.0, bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(size * 0.5),
        fg,
    );
}

// --------------------------------------------------------------- cards

/// A surface that lifts slightly while the pointer is over it.
pub fn card<R>(
    ui: &mut Ui,
    id: impl Hash + std::fmt::Debug,
    hoverable: bool,
    margin: Margin,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let pal = p();
    let id = ui.make_persistent_id(id);
    let was = hoverable && ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let t = ui.ctx().animate_bool_with_time(id.with("t"), was, 0.15);
    let shadow = egui::Shadow {
        offset: [0, (2.0 + 6.0 * t) as i8],
        blur: (8.0 + 16.0 * t) as u8,
        spread: 0,
        color: Color32::from_black_alpha(if pal.dark {
            (50.0 + 50.0 * t) as u8
        } else {
            (10.0 + 16.0 * t) as u8
        }),
    };
    let inner = egui::Frame::new()
        .fill(mix(pal.surface, pal.raised, t * 0.6))
        .stroke(Stroke::new(1.0, mix(pal.border, pal.border_strong, t)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(margin)
        .shadow(shadow)
        .show(ui, add);
    if hoverable {
        let hovered = ui.rect_contains_pointer(inner.response.rect);
        if hovered != was {
            ui.ctx().data_mut(|d| d.insert_temp(id, hovered));
            ui.ctx().request_repaint();
        }
    }
    inner
}

/// A titled settings-style card.
pub fn section(
    ui: &mut Ui,
    glyph: &str,
    title: &str,
    subtitle: &str,
    contents: impl FnOnce(&mut Ui),
) {
    let pal = p();
    card(
        ui,
        ("section", title),
        false,
        Margin::symmetric(20, 18),
        |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                bubble(ui, glyph, 36.0, pal.accent_text, pal.accent_soft);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(heading(title, 17.0));
                    ui.label(small_muted(subtitle));
                });
            });
            ui.add_space(12.0);
            contents(ui);
        },
    );
}

// -------------------------------------------------------------- motion

/// A pulsing placeholder block shown while content loads.
pub fn skeleton(ui: &mut Ui, size: Vec2, radius: u8) {
    let pal = p();
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let phase = ((ui.input(|input| input.time) * 2.2).sin() * 0.5 + 0.5) as f32;
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(radius),
        mix(pal.raised, pal.hover, phase),
    );
    ui.ctx().request_repaint_after(Duration::from_millis(33));
}

/// Draw a spinning arc around `center`.
pub fn paint_ring(ui: &Ui, center: egui::Pos2, radius: f32, width: f32, color: Color32) {
    let time = ui.input(|input| input.time);
    let painter = ui.painter();
    painter.circle_stroke(center, radius, Stroke::new(width, with_alpha(color, 0.22)));
    let start = (time * 5.0) as f32;
    let sweep = 1.8 + 0.8 * ((time * 2.4).sin() as f32);
    let points: Vec<egui::Pos2> = (0..=28)
        .map(|step| {
            let angle = start + sweep * step as f32 / 28.0;
            center + vec2(angle.cos(), angle.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(points, Stroke::new(width, color)));
    ui.ctx().request_repaint_after(Duration::from_millis(16));
}

/// An indeterminate progress ring of the given diameter.
pub fn ring(ui: &mut Ui, diameter: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    paint_ring(ui, rect.center(), diameter / 2.0 - 2.0, 2.4, color);
}

/// Fade factor (0 to 1) for something that appeared `age` seconds ago.
pub fn fade_in(age: f64, duration: f64) -> f32 {
    let t = (age / duration).clamp(0.0, 1.0) as f32;
    1.0 - (1.0 - t) * (1.0 - t)
}

// -------------------------------------------------------- empty states

/// Centered icon, title and explanation.
pub fn empty_state(ui: &mut Ui, glyph: &str, title: &str, body: &str) {
    let pal = p();
    ui.vertical_centered(|ui| {
        ui.add_space(36.0);
        bubble(ui, glyph, 68.0, pal.accent_text, pal.accent_soft);
        ui.add_space(6.0);
        ui.label(heading(title, 18.0));
        ui.scope(|ui| {
            ui.set_max_width(400.0);
            ui.label(muted(body));
        });
        ui.add_space(24.0);
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Warning,
    Error,
}

impl Tone {
    pub fn colors(self) -> (Color32, Color32) {
        let pal = p();
        match self {
            Self::Warning => (pal.warning, pal.warning_soft),
            Self::Error => (pal.error, pal.error_soft),
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Warning => icon::WARNING,
            Self::Error => icon::WARNING_CIRCLE,
        }
    }
}

/// A full-width notice with room for actions.
pub fn alert(ui: &mut Ui, tone: Tone, message: &str, actions: impl FnOnce(&mut Ui)) {
    let (fg, bg) = tone.colors();
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, with_alpha(fg, 0.45)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tone.glyph()).size(17.0).color(fg));
                ui.label(RichText::new(message).color(p().text));
                actions(ui);
            });
        });
}

// ---------------------------------------------------------------- logo

/// The libdock mark (the letters "l" and "d" drawn as PCB traces with vias),
/// painted in `rect`. Coordinates follow `assets/logo.svg`.
pub fn paint_logo(painter: &egui::Painter, rect: egui::Rect) {
    let tile = Color32::from_rgb(18, 21, 28);
    let amber = p().accent;
    let scale = rect.width() / 240.0;
    let at = |x: f32, y: f32| {
        pos2(
            rect.min.x + (x - 8.0) * scale,
            rect.min.y + (y - 8.0) * scale,
        )
    };
    painter.rect_filled(rect, CornerRadius::same((56.0 * scale) as u8), tile);
    let trace = Stroke::new(14.0 * scale, amber);
    let polyline = |points: &[(f32, f32)]| {
        let points: Vec<egui::Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
        painter.add(Shape::line(points.clone(), trace));
        for point in points {
            painter.circle_filled(point, trace.width / 2.0, amber);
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
        painter.circle_filled(at(x, 68.0), 16.0 * scale, amber);
        painter.circle_filled(at(x, 68.0), 6.0 * scale, tile);
    }
}

/// A soft amber glow at the top of the window.
pub fn paint_glow(painter: &egui::Painter, area: egui::Rect) {
    let pal = p();
    let height = 280.0_f32.min(area.height());
    let top = with_alpha(pal.accent, if pal.dark { 0.10 } else { 0.16 });
    let bottom = with_alpha(pal.accent, 0.0);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(area.left_top(), top);
    mesh.colored_vertex(area.right_top(), top);
    mesh.colored_vertex(pos2(area.right(), area.top() + height), bottom);
    mesh.colored_vertex(pos2(area.left(), area.top() + height), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

// -------------------------------------------------------------- toasts

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Success,
    Error,
    Info,
}

pub enum ToastAction {
    OpenFolder(PathBuf),
    ShowLog,
}

struct Toast {
    kind: ToastKind,
    title: String,
    body: String,
    action: Option<(String, ToastAction)>,
    born: f64,
    held: f64,
    dismissed: bool,
}

/// Short-lived notifications in the bottom-right corner.
#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

const TOAST_LIFE: f64 = 6.0;
const TOAST_LIFE_ERROR: f64 = 10.0;

impl Toasts {
    pub fn push(
        &mut self,
        ctx: &Context,
        kind: ToastKind,
        title: impl Into<String>,
        body: impl Into<String>,
        action: Option<(String, ToastAction)>,
    ) {
        self.items.push(Toast {
            kind,
            title: title.into(),
            body: body.into(),
            action,
            born: ctx.input(|input| input.time),
            held: 0.0,
            dismissed: false,
        });
        if self.items.len() > 4 {
            self.items.remove(0);
        }
        ctx.request_repaint();
    }

    /// Draw the toasts; returns the action the user clicked, if any.
    pub fn show(&mut self, ctx: &Context) -> Option<ToastAction> {
        if self.items.is_empty() {
            return None;
        }
        let pal = p();
        let now = ctx.input(|input| input.time);
        let dt = ctx.input(|input| input.stable_dt) as f64;
        let mut clicked: Option<ToastAction> = None;

        egui::Area::new(egui::Id::unique("libdock-toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -46.0))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_width(350.0);
                ui.spacing_mut().item_spacing.y = 10.0;
                for toast in self.items.iter_mut() {
                    let life = if toast.kind == ToastKind::Error {
                        TOAST_LIFE_ERROR
                    } else {
                        TOAST_LIFE
                    };
                    let age = now - toast.born - toast.held;
                    let opacity = fade_in(age, 0.22) * ((life - age) / 0.3).clamp(0.0, 1.0) as f32;
                    let (fg, bg, glyph) = match toast.kind {
                        ToastKind::Success => (pal.success, pal.success_soft, icon::CHECK_CIRCLE),
                        ToastKind::Error => (pal.error, pal.error_soft, icon::WARNING_CIRCLE),
                        ToastKind::Info => (pal.accent_text, pal.accent_soft, icon::INFO),
                    };
                    ui.scope(|ui| {
                        ui.set_opacity(opacity);
                        let frame = egui::Frame::new()
                            .fill(pal.surface)
                            .stroke(Stroke::new(1.0, pal.border_strong))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(14, 12))
                            .shadow(egui::Shadow {
                                offset: [0, 8],
                                blur: 24,
                                spread: 0,
                                color: Color32::from_black_alpha(if pal.dark { 120 } else { 45 }),
                            })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_top(|ui| {
                                    bubble(ui, glyph, 30.0, fg, bg);
                                    ui.vertical(|ui| {
                                        ui.set_max_width(236.0);
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.label(
                                            RichText::new(&toast.title).semibold().color(pal.text),
                                        );
                                        if !toast.body.is_empty() {
                                            ui.label(small_muted(clip_text(&toast.body, 220)));
                                        }
                                        if let Some((label, _)) = &toast.action {
                                            ui.add_space(4.0);
                                            if ui.add(ghost_button(label).small()).clicked() {
                                                if let Some((_, action)) = toast.action.take() {
                                                    clicked = Some(action);
                                                }
                                                toast.dismissed = true;
                                            }
                                        }
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::TOP),
                                        |ui| {
                                            if ui
                                                .add(ghost_button("").icon(icon::CLOSE).small())
                                                .clicked()
                                            {
                                                toast.dismissed = true;
                                            }
                                        },
                                    );
                                });
                            });
                        let rect = frame.response.rect;
                        if ui.rect_contains_pointer(rect) {
                            toast.held += dt;
                        }
                        let remaining = (1.0 - age / life).clamp(0.0, 1.0) as f32;
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                pos2(rect.min.x + 16.0, rect.max.y - 4.0),
                                vec2((rect.width() - 32.0) * remaining, 2.0),
                            ),
                            CornerRadius::same(1),
                            with_alpha(fg, 0.55),
                        );
                    });
                }
            });

        self.items.retain(|toast| {
            let life = if toast.kind == ToastKind::Error {
                TOAST_LIFE_ERROR
            } else {
                TOAST_LIFE
            };
            !toast.dismissed && now - toast.born - toast.held < life
        });
        if !self.items.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        clicked
    }
}

/// `text` flattened to one line and cut to `max` characters.
pub fn clip_text(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let cut: String = flat.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut)
    }
}
