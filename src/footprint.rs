//! Footprint reader for the GUI preview.
//!
//! Reads the geometry that makes a footprint recognisable (pads, silkscreen,
//! fab and courtyard graphics) from KiCad `.kicad_mod` text, in both the legacy
//! `(module ...)` syntax Samac ships and the current `(footprint ...)` syntax.
//! Everything is in millimetres with Y pointing down, as in KiCad itself.

use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Copper,
    Silk,
    Fab,
    Courtyard,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PadShape {
    Rect,
    /// Corner radius as a fraction of the shorter side.
    RoundRect(f32),
    Circle,
    Oval,
}

#[derive(Debug, Clone)]
pub struct Pad {
    pub number: String,
    pub shape: PadShape,
    pub at: [f32; 2],
    /// Rotation in degrees, as written in the file.
    pub angle: f32,
    pub size: [f32; 2],
    /// Drill width and height; `None` for surface-mount pads.
    pub drill: Option<[f32; 2]>,
}

#[derive(Debug, Clone)]
pub enum GraphicKind {
    Polyline(Vec<[f32; 2]>),
    Polygon {
        points: Vec<[f32; 2]>,
        filled: bool,
    },
    Circle {
        center: [f32; 2],
        radius: f32,
        filled: bool,
    },
}

#[derive(Debug, Clone)]
pub struct Graphic {
    pub layer: Layer,
    pub width: f32,
    pub kind: GraphicKind,
}

#[derive(Debug, Clone, Default)]
pub struct Footprint {
    pub name: String,
    pub graphics: Vec<Graphic>,
    pub pads: Vec<Pad>,
}

impl Footprint {
    /// Bounding box `(min, max)` of everything drawn, or `None` when empty.
    pub fn bounds(&self) -> Option<([f32; 2], [f32; 2])> {
        let mut min = [f32::MAX; 2];
        let mut max = [f32::MIN; 2];
        let mut any = false;
        let mut add = |point: [f32; 2], margin: f32| {
            any = true;
            for axis in 0..2 {
                min[axis] = min[axis].min(point[axis] - margin);
                max[axis] = max[axis].max(point[axis] + margin);
            }
        };
        for graphic in &self.graphics {
            let margin = graphic.width / 2.0;
            match &graphic.kind {
                GraphicKind::Polyline(points) | GraphicKind::Polygon { points, .. } => {
                    for point in points {
                        add(*point, margin);
                    }
                }
                GraphicKind::Circle { center, radius, .. } => add(*center, radius + margin),
            }
        }
        for pad in &self.pads {
            add(pad.at, pad.size[0].hypot(pad.size[1]) / 2.0);
        }
        any.then_some((min, max))
    }
}

/// Parse a `.kicad_mod` file.
pub fn parse(text: &str) -> Result<Footprint, String> {
    let root = parse_sexpr(text).ok_or_else(|| "not a KiCad footprint file".to_string())?;
    if !matches!(root.head(), Some("module") | Some("footprint")) {
        return Err("not a KiCad footprint file".to_string());
    }
    let mut footprint = Footprint {
        name: root.text(1).unwrap_or("").to_string(),
        ..Footprint::default()
    };

    for item in root.items().iter().skip(1) {
        match item.head() {
            Some("fp_line") => {
                if let (Some(a), Some(b)) = (
                    item.child("start").and_then(point),
                    item.child("end").and_then(point),
                ) {
                    footprint
                        .graphics
                        .push(graphic(item, GraphicKind::Polyline(vec![a, b])));
                }
            }
            Some("fp_rect") => {
                if let (Some(a), Some(b)) = (
                    item.child("start").and_then(point),
                    item.child("end").and_then(point),
                ) {
                    let points = vec![a, [b[0], a[1]], b, [a[0], b[1]]];
                    let filled = is_filled(item, false);
                    footprint
                        .graphics
                        .push(graphic(item, GraphicKind::Polygon { points, filled }));
                }
            }
            Some("fp_circle") => {
                if let (Some(center), Some(edge)) = (
                    item.child("center").and_then(point),
                    item.child("end").and_then(point),
                ) {
                    let radius = (edge[0] - center[0]).hypot(edge[1] - center[1]);
                    let filled = is_filled(item, false);
                    footprint.graphics.push(graphic(
                        item,
                        GraphicKind::Circle {
                            center,
                            radius,
                            filled,
                        },
                    ));
                }
            }
            Some("fp_arc") => {
                if let Some(points) = arc_points(item) {
                    footprint
                        .graphics
                        .push(graphic(item, GraphicKind::Polyline(points)));
                }
            }
            Some("fp_poly") => {
                let points: Vec<[f32; 2]> = item
                    .child("pts")
                    .map(|pts| {
                        pts.items()
                            .iter()
                            .skip(1)
                            .filter(|node| node.head() == Some("xy"))
                            .filter_map(point)
                            .collect()
                    })
                    .unwrap_or_default();
                if points.len() >= 2 {
                    // Legacy polygons are always filled.
                    let filled = is_filled(item, true);
                    footprint
                        .graphics
                        .push(graphic(item, GraphicKind::Polygon { points, filled }));
                }
            }
            Some("pad") => {
                if let Some(pad) = parse_pad(item) {
                    footprint.pads.push(pad);
                }
            }
            _ => {}
        }
    }
    Ok(footprint)
}

fn graphic(item: &Node, kind: GraphicKind) -> Graphic {
    Graphic {
        layer: classify(
            item.child("layer")
                .and_then(|layer| layer.text(1))
                .unwrap_or(""),
        ),
        width: width_of(item),
        kind,
    }
}

fn classify(name: &str) -> Layer {
    let lower = name.to_ascii_lowercase();
    if lower.contains("silk") {
        Layer::Silk
    } else if lower.contains("fab") {
        Layer::Fab
    } else if lower.contains("crtyd") || lower.contains("courtyard") {
        Layer::Courtyard
    } else if lower.ends_with(".cu") {
        Layer::Copper
    } else {
        Layer::Other
    }
}

/// Line width: `(width w)` in the legacy syntax, `(stroke (width w) ...)` now.
fn width_of(item: &Node) -> f32 {
    item.child("width")
        .and_then(|width| width.num(1))
        .or_else(|| {
            item.child("stroke")
                .and_then(|stroke| stroke.child("width"))
                .and_then(|width| width.num(1))
        })
        .unwrap_or(0.1)
}

fn is_filled(item: &Node, default: bool) -> bool {
    match item.child("fill").and_then(|fill| fill.text(1)) {
        Some("none") | Some("no") => false,
        Some(_) => true,
        None => default,
    }
}

fn point(node: &Node) -> Option<[f32; 2]> {
    Some([node.num(1)?, node.num(2)?])
}

/// Arc as a polyline. The legacy syntax gives centre, start point and sweep
/// angle; the current one gives start, mid and end points.
fn arc_points(item: &Node) -> Option<Vec<[f32; 2]>> {
    let (center, radius, start_angle, sweep) = if let Some(mid) = item.child("mid").and_then(point)
    {
        let start = item.child("start").and_then(point)?;
        let end = item.child("end").and_then(point)?;
        match circle_through(start, mid, end) {
            Some(center) => {
                let radius = (start[0] - center[0]).hypot(start[1] - center[1]);
                let angle = |p: [f32; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
                let (a0, am, a1) = (angle(start), angle(mid), angle(end));
                let counter_clockwise = (a1 - a0).rem_euclid(2.0 * PI);
                let to_mid = (am - a0).rem_euclid(2.0 * PI);
                let sweep = if to_mid <= counter_clockwise {
                    counter_clockwise
                } else {
                    counter_clockwise - 2.0 * PI
                };
                (center, radius, a0, sweep)
            }
            // Collinear points: draw the straight segments.
            None => return Some(vec![start, mid, end]),
        }
    } else {
        let center = item.child("start").and_then(point)?;
        let edge = item.child("end").and_then(point)?;
        let sweep = item
            .child("angle")
            .and_then(|angle| angle.num(1))?
            .to_radians();
        let radius = (edge[0] - center[0]).hypot(edge[1] - center[1]);
        (
            center,
            radius,
            (edge[1] - center[1]).atan2(edge[0] - center[0]),
            sweep,
        )
    };
    let steps = ((sweep.abs() / (PI / 24.0)).ceil() as usize).clamp(2, 96);
    Some(
        (0..=steps)
            .map(|step| {
                let angle = start_angle + sweep * step as f32 / steps as f32;
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            })
            .collect(),
    )
}

/// Centre of the circle through three points; `None` when they are collinear.
fn circle_through(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> Option<[f32; 2]> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return None;
    }
    let sq = |p: [f32; 2]| p[0] * p[0] + p[1] * p[1];
    let x = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
    let y = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
    Some([x, y])
}

fn parse_pad(item: &Node) -> Option<Pad> {
    let number = item.text(1)?.to_string();
    let surface_mount = item.text(2) == Some("smd");
    let shape = match item.text(3).unwrap_or("") {
        "circle" => PadShape::Circle,
        "oval" => PadShape::Oval,
        "roundrect" => PadShape::RoundRect(
            item.child("roundrect_rratio")
                .and_then(|ratio| ratio.num(1))
                .unwrap_or(0.25),
        ),
        // trapezoid and custom pads are drawn as their bounding rectangle
        _ => PadShape::Rect,
    };
    let at = item.child("at")?;
    let size = item.child("size")?;
    let width = size.num(1)?;
    let drill = if surface_mount {
        None
    } else {
        item.child("drill").and_then(parse_drill)
    };
    Some(Pad {
        number,
        shape,
        at: [at.num(1)?, at.num(2)?],
        angle: at.num(3).unwrap_or(0.0),
        size: [width, size.num(2).unwrap_or(width)],
        drill,
    })
}

fn parse_drill(node: &Node) -> Option<[f32; 2]> {
    if node.text(1) == Some("oval") {
        return Some([node.num(2)?, node.num(3)?]);
    }
    let diameter = node.num(1)?;
    (diameter > 0.0).then_some([diameter, diameter])
}

// ---------------------------------------------------------------------------
// Minimal S-expression reader.
// ---------------------------------------------------------------------------

enum Node {
    Atom(String),
    List(Vec<Node>),
}

impl Node {
    fn items(&self) -> &[Node] {
        match self {
            Node::List(items) => items,
            Node::Atom(_) => &[],
        }
    }

    fn atom(&self) -> Option<&str> {
        match self {
            Node::Atom(value) => Some(value),
            Node::List(_) => None,
        }
    }

    /// First element of a list, for example `pad` in `(pad 1 smd ...)`.
    fn head(&self) -> Option<&str> {
        self.items().first().and_then(Node::atom)
    }

    /// First child list whose head is `name`.
    fn child(&self, name: &str) -> Option<&Node> {
        self.items()
            .iter()
            .skip(1)
            .find(|node| node.head() == Some(name))
    }

    fn text(&self, index: usize) -> Option<&str> {
        self.items().get(index)?.atom()
    }

    fn num(&self, index: usize) -> Option<f32> {
        self.text(index)?.parse().ok()
    }
}

/// Parse the first top-level list. Stops at its closing paren, so trailing
/// garbage (such as an unbalanced extra `)`) does not matter.
fn parse_sexpr(text: &str) -> Option<Node> {
    let mut stack: Vec<Vec<Node>> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '(' => stack.push(Vec::new()),
            ')' => {
                let finished = Node::List(stack.pop()?);
                match stack.last_mut() {
                    Some(parent) => parent.push(finished),
                    None => return Some(finished),
                }
            }
            '"' => {
                let mut value = String::new();
                while let Some(next) = chars.next() {
                    match next {
                        '"' => break,
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                value.push(escaped);
                            }
                        }
                        _ => value.push(next),
                    }
                }
                if let Some(top) = stack.last_mut() {
                    top.push(Node::Atom(value));
                }
            }
            c if c.is_whitespace() => {}
            c => {
                let mut value = String::from(c);
                while let Some(&next) = chars.peek() {
                    if next.is_whitespace() || next == '(' || next == ')' {
                        break;
                    }
                    value.push(next);
                    chars.next();
                }
                if let Some(top) = stack.last_mut() {
                    top.push(Node::Atom(value));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY: &str = r#"(module "SOT95P230X110-3N" (layer F.Cu)
  (descr "x")
  (fp_text reference Q** (at 0 0) (layer F.SilkS)
    (effects (font (size 1 1) (thickness 0.1)))
  )
  (fp_line (start 0.7112 -0.6096) (end 0.7112 -1.4986) (layer F.SilkS) (width 0.1524))
  (fp_circle (center -2 -1) (end -1.9 -1) (layer F.CrtYd) (width 0.2))
  (fp_arc (start 0 0) (end 1 0) (angle 90) (layer F.Fab) (width 0.1))
  (pad 1 smd rect (at -1.0922 -0.9398 90) (size 0.5334 1.1684) (layers F.Cu F.Paste F.Mask))
  (pad 2 thru_hole circle (at 1 1) (size 1.5 1.5) (drill 0.8) (layers *.Cu *.Mask))
  (model "x.stp"
    (at (xyz 0 0 0))
  )
)
"#;

    #[test]
    fn reads_legacy_module() {
        let footprint = parse(LEGACY).expect("footprint");
        assert_eq!(footprint.name, "SOT95P230X110-3N");
        assert_eq!(footprint.graphics.len(), 3);
        assert_eq!(footprint.graphics[0].layer, Layer::Silk);
        assert_eq!(footprint.graphics[1].layer, Layer::Courtyard);
        assert_eq!(footprint.graphics[2].layer, Layer::Fab);
        assert_eq!(footprint.pads.len(), 2);
        assert_eq!(footprint.pads[0].number, "1");
        assert_eq!(footprint.pads[0].angle, 90.0);
        assert_eq!(footprint.pads[0].size, [0.5334, 1.1684]);
        assert_eq!(footprint.pads[0].drill, None);
        assert_eq!(footprint.pads[1].shape, PadShape::Circle);
        assert_eq!(footprint.pads[1].drill, Some([0.8, 0.8]));
    }

    #[test]
    fn legacy_arc_sweeps_from_end_point_by_angle() {
        let footprint = parse(LEGACY).expect("footprint");
        let GraphicKind::Polyline(points) = &footprint.graphics[2].kind else {
            panic!("arc should be a polyline");
        };
        let first = points[0];
        let last = *points.last().unwrap();
        assert!((first[0] - 1.0).abs() < 1e-4 && first[1].abs() < 1e-4);
        // 90 degrees from (1, 0) lands on (0, 1) with Y pointing down.
        assert!(last[0].abs() < 1e-4 && (last[1] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn reads_current_footprint_syntax() {
        let text = r#"(footprint "R_0603"
	(version 20260206)
	(layer "F.Cu")
	(fp_arc (start 1 0) (mid 0.70710678 0.70710678) (end 0 1)
		(stroke (width 0.12) (type solid)) (layer "F.SilkS"))
	(fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type default)) (fill no) (layer "F.CrtYd"))
	(pad "1" smd roundrect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu") (roundrect_rratio 0.25))
)"#;
        let footprint = parse(text).expect("footprint");
        assert_eq!(footprint.name, "R_0603");
        assert_eq!(footprint.pads[0].shape, PadShape::RoundRect(0.25));
        assert_eq!(footprint.graphics[0].width, 0.12);
        let GraphicKind::Polyline(points) = &footprint.graphics[0].kind else {
            panic!("arc should be a polyline");
        };
        // The arc passes through all three points around the origin.
        let radius = |p: &[f32; 2]| p[0].hypot(p[1]);
        assert!(points.iter().all(|p| (radius(p) - 1.0).abs() < 1e-3));
        let last = points.last().unwrap();
        assert!(last[0].abs() < 1e-3 && (last[1] - 1.0).abs() < 1e-3);
        assert!(matches!(
            footprint.graphics[1].kind,
            GraphicKind::Polygon { filled: false, .. }
        ));
    }

    #[test]
    fn bounds_cover_pads_and_graphics_and_tolerate_trailing_paren() {
        let footprint = parse(&format!("{})", LEGACY)).expect("footprint");
        let (min, max) = footprint.bounds().expect("bounds");
        assert!(min[0] < -2.0 && max[0] > 1.5);
        assert!(min[1] < -1.0 && max[1] > 1.5);
        assert!(parse("(kicad_pcb)").is_err());
        assert!(parse("hello").is_err());
    }
}
