//! GUI preview helpers: PNG decoding for the site's renders and a painter that
//! draws a parsed footprint the way KiCad's footprint viewer does.

use std::f32::consts::PI;
use std::io::Cursor;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Pos2, Sense, Shape, Stroke, Vec2,
};

use crate::footprint::{Footprint, GraphicKind, Layer, Pad, PadShape};

/// Light backdrop the site's transparent 3D renders are flattened onto, so a
/// black package body stays visible.
pub const RENDER_BACKGROUND: [u8; 3] = [226, 231, 238];

/// Decode a PNG, flatten any transparency onto `background`, and shrink it so
/// its longer side is at most `max_side` when one is given.
pub fn decode_png(
    bytes: &[u8],
    background: [u8; 3],
    max_side: Option<usize>,
) -> Result<ColorImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| "image is too large".to_string())?;
    let mut buffer = vec![0u8; size];
    let info = reader.next_frame(&mut buffer).map_err(|e| e.to_string())?;
    let (width, height) = (info.width as usize, info.height as usize);
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("unsupported palette image".to_string()),
    };

    let blend = |value: u8, alpha: u8, back: u8| -> u8 {
        ((value as u32 * alpha as u32 + back as u32 * (255 - alpha as u32)) / 255) as u8
    };
    let mut rgb = Vec::with_capacity(width * height * 3);
    for pixel in buffer[..info.buffer_size()].chunks_exact(channels) {
        let (r, g, b, a) = match channels {
            1 => (pixel[0], pixel[0], pixel[0], 255),
            2 => (pixel[0], pixel[0], pixel[0], pixel[1]),
            3 => (pixel[0], pixel[1], pixel[2], 255),
            _ => (pixel[0], pixel[1], pixel[2], pixel[3]),
        };
        rgb.push(blend(r, a, background[0]));
        rgb.push(blend(g, a, background[1]));
        rgb.push(blend(b, a, background[2]));
    }

    match max_side {
        Some(limit) if width.max(height) > limit => {
            let (small, w, h) = downscale(&rgb, width, height, limit);
            Ok(ColorImage::from_rgb([w, h], &small))
        }
        _ => Ok(ColorImage::from_rgb([width, height], &rgb)),
    }
}

/// Box-filter shrink so the longer side becomes `limit` pixels.
fn downscale(rgb: &[u8], width: usize, height: usize, limit: usize) -> (Vec<u8>, usize, usize) {
    let ratio = limit as f32 / width.max(height) as f32;
    let new_w = ((width as f32 * ratio).round() as usize).max(1);
    let new_h = ((height as f32 * ratio).round() as usize).max(1);
    let mut out = Vec::with_capacity(new_w * new_h * 3);
    for y in 0..new_h {
        let y0 = y * height / new_h;
        let y1 = (((y + 1) * height).div_ceil(new_h)).clamp(y0 + 1, height);
        for x in 0..new_w {
            let x0 = x * width / new_w;
            let x1 = (((x + 1) * width).div_ceil(new_w)).clamp(x0 + 1, width);
            let mut sum = [0u32; 3];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = (sy * width + sx) * 3;
                    for channel in 0..3 {
                        sum[channel] += rgb[at + channel] as u32;
                    }
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u32;
            for channel in sum {
                out.push((channel / count) as u8);
            }
        }
    }
    (out, new_w, new_h)
}

// ---------------------------------------------------------------------------
// Footprint drawing
// ---------------------------------------------------------------------------

const BOARD: Color32 = Color32::from_rgb(10, 14, 20);
const PAD_COLOR: Color32 = Color32::from_rgb(200, 52, 52);
const SILK_COLOR: Color32 = Color32::from_rgb(242, 237, 161);
const FAB_COLOR: Color32 = Color32::from_rgb(175, 175, 175);
const COURTYARD_COLOR: Color32 = Color32::from_rgb(255, 38, 226);

/// Pan and zoom of the footprint canvas. Zoom 1 fits the footprint.
pub struct FootprintView {
    pub zoom: f32,
    pub pan: Vec2,
}

impl Default for FootprintView {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
}

impl FootprintView {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(0.4, 40.0);
    }
}

/// Draw `footprint` in a square canvas `side` pixels wide. Drag pans,
/// Ctrl+wheel zooms and double-click resets.
pub fn paint_footprint(
    ui: &mut egui::Ui,
    footprint: &Footprint,
    view: &mut FootprintView,
    side: f32,
) {
    let (response, painter) = ui.allocate_painter(Vec2::splat(side), Sense::click_and_drag());
    let rect = response.rect;
    painter.rect_filled(rect, CornerRadius::same(10), BOARD);

    let Some((min, max)) = footprint.bounds() else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "This footprint has no drawable geometry",
            FontId::proportional(13.0),
            Color32::GRAY,
        );
        return;
    };

    if response.dragged() {
        view.pan += response.drag_delta();
    }
    if response.hovered() {
        let zoom = ui.input(|input| input.zoom_delta());
        if (zoom - 1.0).abs() > 1e-4 {
            view.zoom_by(zoom);
        }
    }
    if response.double_clicked() {
        view.reset();
    }

    let extent = (max[0] - min[0]).max(max[1] - min[1]).max(0.1);
    let scale = rect.width().min(rect.height()) * 0.8 / extent * view.zoom;
    let middle = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    let origin = rect.center() + view.pan;
    let to_screen = |p: [f32; 2]| -> Pos2 {
        Pos2::new(
            origin.x + (p[0] - middle[0]) * scale,
            origin.y + (p[1] - middle[1]) * scale,
        )
    };
    let stroke_for = |width: f32, color: Color32| Stroke::new((width * scale).max(1.2), color);

    // Courtyard and fab first, then copper, then silkscreen on top.
    for (layer, color) in [(Layer::Courtyard, COURTYARD_COLOR), (Layer::Fab, FAB_COLOR)] {
        draw_graphics(
            &painter,
            footprint,
            layer,
            color,
            &to_screen,
            &stroke_for,
            scale,
        );
    }
    for pad in &footprint.pads {
        draw_pad(&painter, pad, &to_screen, scale);
    }
    draw_graphics(
        &painter,
        footprint,
        Layer::Silk,
        SILK_COLOR,
        &to_screen,
        &stroke_for,
        scale,
    );
    draw_graphics(
        &painter,
        footprint,
        Layer::Copper,
        PAD_COLOR,
        &to_screen,
        &stroke_for,
        scale,
    );
    for pad in &footprint.pads {
        let shortest = pad.size[0].min(pad.size[1]) * scale;
        if shortest >= 8.0 {
            painter.text(
                to_screen(pad.at),
                Align2::CENTER_CENTER,
                &pad.number,
                FontId::proportional((shortest * 0.6).clamp(8.0, 22.0)),
                Color32::WHITE,
            );
        }
    }

    // Scale bar: the first round length that is at least 50 px long.
    let length = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0]
        .into_iter()
        .find(|mm| mm * scale >= 50.0)
        .unwrap_or(100.0);
    let start = Pos2::new(rect.left() + 14.0, rect.bottom() - 20.0);
    let end = Pos2::new(start.x + length * scale, start.y);
    painter.line_segment([start, end], Stroke::new(2.0, Color32::LIGHT_GRAY));
    painter.text(
        Pos2::new(start.x, start.y - 4.0),
        Align2::LEFT_BOTTOM,
        format!("{} mm", length),
        FontId::proportional(12.0),
        Color32::LIGHT_GRAY,
    );
}

fn draw_graphics(
    painter: &egui::Painter,
    footprint: &Footprint,
    layer: Layer,
    color: Color32,
    to_screen: &dyn Fn([f32; 2]) -> Pos2,
    stroke_for: &dyn Fn(f32, Color32) -> Stroke,
    scale: f32,
) {
    for graphic in footprint
        .graphics
        .iter()
        .filter(|graphic| graphic.layer == layer)
    {
        let stroke = stroke_for(graphic.width, color);
        match &graphic.kind {
            GraphicKind::Polyline(points) => {
                let points: Vec<Pos2> = points.iter().map(|p| to_screen(*p)).collect();
                painter.add(Shape::line(points, stroke));
            }
            GraphicKind::Polygon { points, filled } => {
                let points: Vec<Pos2> = points.iter().map(|p| to_screen(*p)).collect();
                if *filled {
                    painter.add(Shape::convex_polygon(points, color, stroke));
                } else {
                    painter.add(Shape::closed_line(points, stroke));
                }
            }
            GraphicKind::Circle {
                center,
                radius,
                filled,
            } => {
                let center = to_screen(*center);
                if *filled {
                    painter.circle_filled(center, radius * scale, color);
                } else {
                    painter.circle_stroke(center, radius * scale, stroke);
                }
            }
        }
    }
}

fn draw_pad(painter: &egui::Painter, pad: &Pad, to_screen: &dyn Fn([f32; 2]) -> Pos2, scale: f32) {
    let place = |local: [f32; 2]| -> Pos2 {
        let turned = rotate(local, pad.angle);
        to_screen([pad.at[0] + turned[0], pad.at[1] + turned[1]])
    };
    let outline: Vec<Pos2> = pad_outline(pad).into_iter().map(place).collect();
    painter.add(Shape::convex_polygon(outline, PAD_COLOR, Stroke::NONE));

    if let Some([width, height]) = pad.drill {
        let hole: Vec<Pos2> = stadium(width, height).into_iter().map(place).collect();
        painter.add(Shape::convex_polygon(
            hole,
            BOARD,
            Stroke::new((0.04 * scale).max(1.0), Color32::from_rgb(120, 120, 120)),
        ));
    }
}

/// KiCad rotates positive angles counter-clockwise on screen (Y points down).
fn rotate(point: [f32; 2], degrees: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [
        point[0] * cos + point[1] * sin,
        -point[0] * sin + point[1] * cos,
    ]
}

/// Pad outline around its centre, before rotation.
fn pad_outline(pad: &Pad) -> Vec<[f32; 2]> {
    let [w, h] = pad.size;
    match pad.shape {
        PadShape::Rect => vec![
            [-w / 2.0, -h / 2.0],
            [w / 2.0, -h / 2.0],
            [w / 2.0, h / 2.0],
            [-w / 2.0, h / 2.0],
        ],
        PadShape::Circle => ellipse(w, h),
        PadShape::Oval => stadium(w, h),
        PadShape::RoundRect(ratio) => round_rect(w, h, ratio),
    }
}

fn ellipse(w: f32, h: f32) -> Vec<[f32; 2]> {
    (0..32)
        .map(|i| {
            let angle = 2.0 * PI * i as f32 / 32.0;
            [w / 2.0 * angle.cos(), h / 2.0 * angle.sin()]
        })
        .collect()
}

/// A rectangle with fully rounded short ends; a circle when `w == h`.
fn stadium(w: f32, h: f32) -> Vec<[f32; 2]> {
    if (w - h).abs() < 1e-6 {
        return ellipse(w, h);
    }
    let horizontal = w >= h;
    let (long, short) = if horizontal { (w, h) } else { (h, w) };
    let radius = short / 2.0;
    let offset = (long - short) / 2.0;
    let mut points = Vec::new();
    for i in 0..=12 {
        let angle = -PI / 2.0 + PI * i as f32 / 12.0;
        points.push([offset + radius * angle.cos(), radius * angle.sin()]);
    }
    for i in 0..=12 {
        let angle = PI / 2.0 + PI * i as f32 / 12.0;
        points.push([-offset + radius * angle.cos(), radius * angle.sin()]);
    }
    if !horizontal {
        for point in &mut points {
            *point = [point[1], point[0]];
        }
    }
    points
}

fn round_rect(w: f32, h: f32, ratio: f32) -> Vec<[f32; 2]> {
    let radius = (ratio * w.min(h)).clamp(0.0, w.min(h) / 2.0);
    let (cx, cy) = (w / 2.0 - radius, h / 2.0 - radius);
    let mut points = Vec::new();
    // Top-right, bottom-right, bottom-left, top-left corner arcs.
    for (center, start) in [
        ([cx, -cy], -PI / 2.0),
        ([cx, cy], 0.0),
        ([-cx, cy], PI / 2.0),
        ([-cx, -cy], PI),
    ] {
        for i in 0..=6 {
            let angle = start + (PI / 2.0) * i as f32 / 6.0;
            points.push([
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
            ]);
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        out
    }

    #[test]
    fn transparent_pixels_take_the_background_colour() {
        // One opaque black pixel and one fully transparent pixel.
        let bytes = png_bytes(2, 1, &[0, 0, 0, 255, 255, 0, 0, 0]);
        let image = decode_png(&bytes, [200, 210, 220], None).expect("decode");
        assert_eq!(image.size, [2, 1]);
        assert_eq!(image.pixels[0], Color32::from_rgb(0, 0, 0));
        assert_eq!(image.pixels[1], Color32::from_rgb(200, 210, 220));
    }

    #[test]
    fn large_images_shrink_to_the_limit() {
        let pixels = vec![255u8; 8 * 4 * 4];
        let bytes = png_bytes(8, 4, &pixels);
        let image = decode_png(&bytes, [0, 0, 0], Some(4)).expect("decode");
        assert_eq!(image.size, [4, 2]);
    }

    #[test]
    fn kicad_positive_angles_turn_counter_clockwise_on_screen() {
        // A point to the right of the origin turns up (negative Y) at 90 degrees.
        let turned = rotate([1.0, 0.0], 90.0);
        assert!(turned[0].abs() < 1e-5 && (turned[1] + 1.0).abs() < 1e-5);
    }

    #[test]
    fn stadium_pads_keep_their_long_axis() {
        let wide = stadium(2.0, 1.0);
        let tall = stadium(1.0, 2.0);
        let extent = |points: &[[f32; 2]], axis: usize| {
            points.iter().map(|p| p[axis].abs()).fold(0.0f32, f32::max)
        };
        assert!((extent(&wide, 0) - 1.0).abs() < 1e-4 && (extent(&wide, 1) - 0.5).abs() < 1e-4);
        assert!((extent(&tall, 1) - 1.0).abs() < 1e-4 && (extent(&tall, 0) - 0.5).abs() < 1e-4);
    }
}
