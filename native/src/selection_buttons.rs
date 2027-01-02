//! The explore, skip, `info_gather` and `meeting` buttons of the selection
//! screen: built-in button shapes, label clearing and overlay drawing.
//!
//! Their baked labels hide the lower edge of an icon. For matching art the
//! background is rebuilt, the hidden icon parts are redrawn and the new label
//! is laid over the icon's lower edge. All shape coordinates are local, with a
//! pixel's centre at its integer coordinate.

use crate::alp::Image;
use crate::fonts::TextRenderer;
use crate::render::{FrameBuffer, glyph_bits};
use crate::ui::Rect;

type Rgba = [u8; 4];
type Point = (f32, f32);

/// Measurements of one button's art.
pub(crate) struct ButtonArt {
    pub role: &'static str,
    pub size: (i32, i32),
    /// Pixels the `on` image must show for the built-in geometry to apply.
    checks: [(i32, i32, [u8; 3]); 3],
    /// Band edge `yb(x) = a + k (x - x0)^2`.
    band: (f32, f32, f32),
    margins: [(i32, i32); 2],
    lowest_row: i32,
    /// Clean region `(x0, y0, x1, y1)`, idle and target/click.
    clean: [(i32, i32, i32, i32); 2],
    /// Radius of the clean region's bottom corners.
    corner: f32,
    pub centre: (i32, i32),
    /// Capital height at the default font height.
    cap: f32,
    pub font_height: i32,
    pub min_font_height: i32,
    /// Width limit including outlines.
    pub max_width: i32,
    /// Last rows the label may touch: without and with descenders.
    pub row_limits: (i32, i32),
}

pub(crate) const BUTTONS: [ButtonArt; 4] = [
    ButtonArt {
        role: "explore",
        size: (327, 123),
        checks: [
            (60, 50, [246, 127, 147]),
            (163, 75, [136, 129, 153]),
            (280, 100, [207, 77, 109]),
        ],
        band: (92.0, -0.00069, 163.0),
        margins: [(72, 79), (250, 257)],
        lowest_row: 106,
        clean: [(81, 79, 245, 107), (77, 76, 249, 108)],
        corner: 0.0,
        centre: (162, 93),
        cap: 19.0,
        font_height: 26,
        min_font_height: 12,
        max_width: 184,
        row_limits: (108, 114),
    },
    ButtonArt {
        role: "skip",
        size: (127, 63),
        checks: [
            (40, 22, [255, 255, 255]),
            (91, 22, [255, 255, 255]),
            (15, 45, [166, 224, 227]),
        ],
        band: (42.0, -0.0029, 63.0),
        margins: [(22, 27), (104, 108)],
        lowest_row: 52,
        clean: [(29, 33, 102, 53); 2],
        corner: 0.0,
        centre: (65, 43),
        cap: 13.0,
        font_height: 19,
        min_font_height: 10,
        max_width: 70,
        row_limits: (54, 56),
    },
    ButtonArt {
        role: "info_gather",
        size: (193, 137),
        checks: [
            (100, 21, [117, 115, 132]),
            (100, 45, [255, 255, 255]),
            (30, 60, [193, 221, 253]),
        ],
        band: (94.0, 0.0029, 96.0),
        margins: [(38, 42), (155, 159)],
        lowest_row: 111,
        clean: [(43, 87, 154, 120); 2],
        corner: 9.0,
        centre: (98, 103),
        cap: 20.0,
        font_height: 28,
        min_font_height: 13,
        max_width: 126,
        row_limits: (127, 130),
    },
    ButtonArt {
        role: "meeting",
        size: (193, 138),
        checks: [
            (115, 70, [246, 111, 155]),
            (80, 75, [230, 97, 131]),
            (30, 40, [246, 180, 210]),
        ],
        band: (103.0, 0.0027, 96.0),
        margins: [(62, 67), (128, 134)],
        lowest_row: 118,
        clean: [(68, 93, 126, 126); 2],
        corner: 6.0,
        centre: (97, 109),
        cap: 20.0,
        font_height: 28,
        min_font_height: 13,
        max_width: 100,
        row_limits: (128, 131),
    },
];

pub(crate) fn button(role: &str) -> Option<&'static ButtonArt> {
    BUTTONS.iter().find(|art| art.role == role)
}

/// Colours and outlines of one button label.
pub(crate) struct LabelColours {
    pub fill: Rgba,
    pub outline: Rgba,
    pub outline_px: i32,
}

/// The white rim outside the outline, in logical pixels.
pub(crate) fn label_rim(role: &str, state: &str) -> i32 {
    if role == "explore" && matches!(state, "target" | "click") {
        2
    } else {
        0
    }
}

pub(crate) fn label_colours(role: &str, state: &str) -> LabelColours {
    let white = [255, 255, 255, 255];
    let bold = matches!(state, "target" | "click");
    let lock = state == "lock";
    let by_state = |on: [u8; 3], target: [u8; 3], click: [u8; 3]| {
        let [r, g, b] = match state {
            "target" => target,
            "click" => click,
            _ => on,
        };
        [r, g, b, 255]
    };
    let (fill, outline, outline_px) = match role {
        "explore" if bold => (white, [104, 82, 35, 255], 4),
        "explore" if lock => ([69, 69, 69, 255], [225, 225, 225, 255], 3),
        "explore" => ([63, 46, 38, 255], white, 3),
        "skip" if bold => (white, [31, 172, 177, 255], 3),
        "skip" if lock => ([106, 106, 106, 255], [195, 195, 195, 255], 2),
        "skip" => ([75, 137, 150, 255], white, 2),
        "meeting" => (
            white,
            by_state([210, 77, 140], [243, 107, 171], [247, 166, 205]),
            4,
        ),
        _ => (
            white,
            by_state([94, 135, 202], [105, 168, 246], [161, 202, 249]),
            4,
        ),
    };
    LabelColours {
        fill,
        outline,
        outline_px,
    }
}

fn pixel(image: &Image, x: i32, y: i32) -> Rgba {
    let x = x.clamp(0, image.width as i32 - 1) as usize;
    let y = y.clamp(0, image.height as i32 - 1) as usize;
    let at = (y * image.width + x) * 4;
    [0, 1, 2, 3].map(|c| image.rgba[at + c])
}

fn set_pixel(image: &mut Image, x: i32, y: i32, colour: Rgba) {
    if x >= 0 && y >= 0 && (x as usize) < image.width && (y as usize) < image.height {
        let at = (y as usize * image.width + x as usize) * 4;
        image.rgba[at..at + 4].copy_from_slice(&colour);
    }
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2, 3].map(|c| (f32::from(a[c]) + (f32::from(b[c]) - f32::from(a[c])) * t).round() as u8)
}

fn median(samples: &[Rgba]) -> Option<Rgba> {
    if samples.is_empty() {
        return None;
    }
    Some([0, 1, 2, 3].map(|c| {
        let mut values: Vec<u8> = samples.iter().map(|s| s[c]).collect();
        values.sort_unstable();
        values[values.len() / 2]
    }))
}

fn darkest(image: &Image, row: i32, x0: i32, x1: i32) -> Rgba {
    (x0..=x1)
        .map(|x| pixel(image, x, row))
        .filter(|p| p[3] > 0)
        .min_by_key(|p| 299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2]))
        .unwrap_or([0, 0, 0, 255])
}

/// Whether the `on` image shows the art the built-in geometry was measured on.
pub(crate) fn art_matches(role: &str, on: &Image) -> bool {
    let Some(art) = button(role) else {
        return false;
    };
    (on.width as i32, on.height as i32) == art.size
        && art.checks.iter().all(|&(x, y, expected)| {
            let found = pixel(on, x, y);
            (0..3).all(|c| found[c].abs_diff(expected[c]) <= 12)
        })
}

// ---------------------------------------------------------------------------
// Rebuilding the art

impl ButtonArt {
    fn band_edge(&self, x: i32) -> f32 {
        let (a, k, x0) = self.band;
        a + k * (x as f32 - x0).powi(2)
    }

    /// How much of a pixel belongs to the clean region: 1 inside, 0 outside,
    /// in between along the rounded bottom corners.
    fn region_coverage(&self, (x0, y0, x1, y1): (i32, i32, i32, i32), x: i32, y: i32) -> f32 {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return 0.0;
        }
        let (px, py, r) = (x as f32, y as f32, self.corner);
        let cy = y1 as f32 + 0.5 - r;
        let cx = px.clamp(x0 as f32 - 0.5 + r, x1 as f32 + 0.5 - r);
        if r == 0.0 || py <= cy || px == cx {
            return 1.0;
        }
        (r + 0.5 - (px - cx).hypot(py - cy)).clamp(0.0, 1.0)
    }

    /// The background colour a margin shows at signed distance `d` from the
    /// band edge, using only rows on the same side of the edge.
    fn margin_colour(&self, image: &Image, (from, to): (i32, i32), d: f32) -> Rgba {
        let lower = d > 0.0;
        let row = (self.band_edge((from + to) / 2) + d).round() as i32;
        let side = |x: i32, y: i32| {
            let distance = y as f32 - self.band_edge(x);
            if lower {
                distance >= 0.5
            } else {
                distance <= -0.5
            }
        };
        let sample = |rows: [i32; 3]| {
            let mut samples = Vec::new();
            for y in rows {
                let y = y.min(self.lowest_row);
                for x in from..=to {
                    if side(x, y) {
                        samples.push(pixel(image, x, y));
                    }
                }
            }
            median(&samples)
        };
        sample([row - 1, row, row + 1])
            .or_else(|| {
                // The nearest row on that side of the edge.
                (1..=self.size.1)
                    .flat_map(|step| [row - step, row + step])
                    .filter(|y| (0..=self.lowest_row).contains(y))
                    .find_map(|y| sample([y; 3]))
            })
            .unwrap_or_else(|| pixel(image, from, row.min(self.lowest_row)))
    }

    fn background(&self, image: &Image, x: i32, y: i32) -> Rgba {
        let d = y as f32 - self.band_edge(x);
        let [left, right] = self.margins;
        let (xl, xr) = ((left.0 + left.1) / 2, (right.0 + right.1) / 2);
        let t = (x - xl) as f32 / (xr - xl) as f32;
        let side = |d: f32| {
            mix(
                self.margin_colour(image, left, d),
                self.margin_colour(image, right, d),
                t,
            )
        };
        if d.abs() < 0.5 {
            // Antialias the band edge itself.
            mix(side(-0.5), side(0.5), d + 0.5)
        } else {
            side(d)
        }
    }
}

/// Signed distance to a shape, negative inside.
enum Shape<'a> {
    Disc(Point, f32),
    /// A stroke with a flat start and a round end.
    Handle(Point, Point, f32),
    Polygon(&'a [Point]),
    /// An open polyline of the given width, round joined.
    Line(&'a [Point], f32),
}

fn segment_distance((px, py): Point, (ax, ay): Point, (bx, by): Point) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

impl Shape<'_> {
    fn distance(&self, p: Point) -> f32 {
        match *self {
            Shape::Disc((cx, cy), radius) => (p.0 - cx).hypot(p.1 - cy) - radius,
            Shape::Handle((ax, ay), (bx, by), width) => {
                let length = (bx - ax).hypot(by - ay);
                let (ux, uy) = ((bx - ax) / length, (by - ay) / length);
                let along = (p.0 - ax) * ux + (p.1 - ay) * uy;
                let across = ((p.1 - ay) * ux - (p.0 - ax) * uy).abs() - width / 2.0;
                if along > length {
                    (p.0 - bx).hypot(p.1 - by) - width / 2.0
                } else if along < 0.0 && across > 0.0 {
                    along.hypot(across)
                } else {
                    across.max(-along)
                }
            }
            Shape::Line(points, width) => {
                points
                    .windows(2)
                    .map(|s| segment_distance(p, s[0], s[1]))
                    .fold(f32::MAX, f32::min)
                    - width / 2.0
            }
            Shape::Polygon(points) => {
                let mut nearest = f32::MAX;
                let mut inside = false;
                for (index, &a) in points.iter().enumerate() {
                    let b = points[(index + 1) % points.len()];
                    nearest = nearest.min(segment_distance(p, a, b));
                    if (a.1 > p.1) != (b.1 > p.1)
                        && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)
                    {
                        inside = !inside;
                    }
                }
                if inside { -nearest } else { nearest }
            }
        }
    }
}

/// Paint an antialiased shape over the rows and columns of `clip`.
fn paint(image: &mut Image, clip: (i32, i32, i32, i32), shape: Shape<'_>, colour: Rgba) {
    for y in clip.1..=clip.3 {
        for x in clip.0..=clip.2 {
            let coverage = (0.5 - shape.distance((x as f32, y as f32))).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let under = pixel(image, x, y);
                let mut over = mix(under, colour, coverage);
                over[3] = under[3].max((coverage * 255.0).round() as u8);
                set_pixel(image, x, y, over);
            }
        }
    }
}

fn repair_magnifier(out: &mut Image, original: &Image, clip: (i32, i32, i32, i32)) {
    let clip = (clip.0.max(126), clip.1, clip.2.min(231), clip.3);
    let halo = pixel(original, 195, 64);
    let outline = darkest(original, 72, 195, 214);
    let rim = pixel(original, 159, 73);
    let grip = pixel(original, 192, 72);
    let lens = (159.5, 51.5);
    for (radius, colour) in [(32.5, halo), (27.0, outline), (24.8, rim)] {
        paint(out, clip, Shape::Disc(lens, radius), colour);
    }
    for (width, colour) in [(20.0, halo), (12.5, outline), (8.5, grip)] {
        let stroke = Shape::Handle((190.0, 72.0), (212.0, 86.5), width);
        paint(out, clip, stroke, colour);
    }
}

/// The icon is mirror symmetric: row `y` shows what row `55 - y` shows.
fn repair_play_icon(
    art: &ButtonArt,
    out: &mut Image,
    original: &Image,
    clip: (i32, i32, i32, i32),
) {
    let [left, right] = art.margins;
    let (xl, xr) = ((left.0 + left.1) / 2, (right.0 + right.1) / 2);
    for y in clip.1..=clip.3.min(43) {
        let mirrored = 55 - y;
        let interior = |(from, to): (i32, i32)| {
            let row: Vec<Rgba> = (from..=to).map(|x| pixel(original, x, mirrored)).collect();
            median(&row).unwrap_or_default()
        };
        let (from_left, from_right) = (interior(left), interior(right));
        for x in clip.0.max(29)..=clip.2.min(101) {
            let upper = mix(from_left, from_right, (x - xl) as f32 / (xr - xl) as f32);
            let icon = pixel(original, x, mirrored);
            let difference: i32 = (0..3).map(|c| i32::from(icon[c].abs_diff(upper[c]))).sum();
            let weight = (difference - 4) as f32 / 16.0;
            if weight > 0.0 {
                let under = pixel(out, x, y);
                set_pixel(out, x, y, mix(under, icon, weight));
            }
        }
    }
}

fn repair_phone(out: &mut Image, original: &Image, clip: (i32, i32, i32, i32)) {
    let clip = (clip.0, clip.1.max(87), clip.2, clip.3.min(95));
    let l = |y: f32| 79.0 + 0.315 * (y - 86.0);
    let r = |y: f32| 130.0 + 0.315 * (y - 86.0);
    let outline = [
        (l(86.0), 86.0),
        (r(86.0), 86.0),
        (r(91.5), 91.5),
        (r(93.0) - 2.0, 94.0),
        (l(93.0) + 3.0, 94.0),
        (l(91.5), 91.5),
    ];
    let bezel = [
        (l(86.0) + 1.2, 86.0),
        (r(86.0) - 1.2, 86.0),
        (r(91.0) - 1.2, 91.0),
        (r(92.5) - 2.6, 92.6),
        (l(92.5) + 3.2, 92.6),
        (l(91.0) + 1.2, 91.0),
    ];
    let side = [
        (l(86.0) + 1.2, 86.0),
        (l(86.0) + 5.0, 86.0),
        (l(92.6) + 5.0, 92.6),
        (l(92.6) + 3.0, 92.6),
        (l(91.0) + 1.2, 91.0),
    ];
    for (points, at) in [
        (&outline[..], (100, 20)),
        (&bezel[..], (100, 21)),
        (&side[..], (81, 80)),
    ] {
        let colour = pixel(original, at.0, at.1);
        paint(out, clip, Shape::Polygon(points), colour);
    }
}

fn repair_hearts(out: &mut Image, original: &Image, clip: (i32, i32, i32, i32)) {
    let outline = darkest(original, 86, 133, 136);
    let fill = pixel(original, 108, 84);
    let highlight = pixel(original, 100, 86);
    let tip = [
        (95.6, 86.0),
        (98.0, 92.0),
        (99.5, 98.0),
        (101.0, 102.0),
        (102.6, 103.4),
        (108.0, 100.0),
        (114.0, 95.8),
        (119.0, 93.0),
        (123.0, 92.0),
        (134.5, 86.0),
    ];
    let shine = [
        (97.0, 86.0),
        (98.5, 92.0),
        (101.0, 99.0),
        (103.5, 100.0),
        (101.5, 90.0),
        (100.5, 86.0),
    ];
    let small = [
        (72.0, 88.0),
        (77.5, 92.2),
        (81.0, 94.6),
        (83.5, 93.0),
        (87.0, 87.0),
    ];
    paint(out, clip, Shape::Polygon(&tip), fill);
    paint(out, clip, Shape::Polygon(&shine), highlight);
    paint(out, clip, Shape::Line(&tip, 2.2), outline);
    paint(out, clip, Shape::Line(&small, 2.0), outline);
}

/// A copy of `original` with the baked label removed and the hidden part of
/// the icon redrawn, in colours sampled from that state's own art.
pub(crate) fn rebuild(role: &str, state: &str, original: &Image) -> Result<Image, String> {
    let art = button(role).ok_or_else(|| format!("unsupported selection button {role:?}"))?;
    if (original.width as i32, original.height as i32) != art.size {
        return Err(format!(
            "selection button {role}/{state} is {}x{}, expected {}x{}",
            original.width, original.height, art.size.0, art.size.1
        ));
    }
    let bold = matches!(state, "target" | "click");
    let region = art.clean[usize::from(bold)];
    let mut clip = region;
    let mut out = original.clone();
    // In the bold explore states row 108 is the frame's edge line: it is
    // restored, not rebuilt.
    if role == "explore" && bold {
        clip.3 = 107;
        let samples: Vec<Rgba> = (60..=74).map(|x| pixel(original, x, 108)).collect();
        let edge = median(&samples).unwrap_or_default();
        for x in 83..=235 {
            set_pixel(&mut out, x, 108, edge);
        }
    }
    for y in clip.1..=clip.3 {
        for x in clip.0..=clip.2 {
            let coverage = art.region_coverage(region, x, y);
            if coverage > 0.0 {
                let background = art.background(original, x, y);
                set_pixel(&mut out, x, y, mix(pixel(original, x, y), background, coverage));
            }
        }
    }
    match role {
        "explore" => repair_magnifier(&mut out, original, clip),
        "skip" => repair_play_icon(art, &mut out, original, clip),
        "info_gather" => repair_phone(&mut out, original, clip),
        _ => repair_hearts(&mut out, original, clip),
    }
    Ok(out)
}

/// Paint the opaque caption plate used on art without built-in geometry. It
/// fills the whole box, so that no part of the baked label can show.
pub(crate) fn paint_plate(image: &mut Image, rect: Rect, colour: Rgba) {
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            set_pixel(image, x, y, [colour[0], colour[1], colour[2], 255]);
        }
    }
}

// ---------------------------------------------------------------------------
// Labels

/// Glyph coverage of one line. `y` places the top row relative to the
/// baseline.
struct Mask {
    y: i32,
    width: i32,
    height: i32,
    coverage: Vec<u8>,
    /// Row below the lowest ink, relative to the baseline, of the glyphs
    /// without and with a descender.
    bottoms: [Option<i32>; 2],
}

/// One glyph: left, top (relative to pen and baseline), width, coverage.
struct Glyph {
    left: i32,
    top: i32,
    width: i32,
    coverage: Vec<u8>,
    descender: bool,
}

impl Glyph {
    /// Tell a descender from the slight overshoot of a round letter, and put
    /// the latter on the baseline.
    fn new(ch: char, left: i32, top: i32, width: i32, mut coverage: Vec<u8>, cap: f32) -> Self {
        let slack = (cap * 0.07).round().max(1.0) as i32;
        let below = |index: usize| top + index as i32 / width.max(1);
        let descender = coverage.iter().enumerate().any(|(index, &value)| {
            // CJK strokes just below the baseline are part of the character.
            (value >= 128 && below(index) >= slack) || (value > 0 && is_cjk(ch) && below(index) >= 0)
        });
        if !descender {
            for (index, value) in coverage.iter_mut().enumerate() {
                if below(index) >= 0 {
                    *value = 0;
                }
            }
        }
        Self {
            left,
            top,
            width,
            coverage,
            descender,
        }
    }
}

/// Lay out `text` with the given capital height in output pixels, emboldened by
/// spreading each glyph `bold` pixels to the right.
fn text_mask(
    renderer: Option<&mut TextRenderer>,
    text: &str,
    cap: f32,
    bold: i32,
) -> Option<Mask> {
    let mut glyphs = Vec::new();
    let mut pen = 0.0f32;
    match renderer {
        Some(renderer) => {
            let px = cap / renderer.cap_height_ratio();
            for ch in text.chars() {
                let (metrics, coverage) = renderer.raster_glyph(ch, px);
                glyphs.push(Glyph::new(
                    ch,
                    pen.round() as i32 + metrics.xmin,
                    -(metrics.ymin + metrics.height as i32),
                    metrics.width as i32,
                    coverage,
                    cap,
                ));
                pen += metrics.advance_width + bold as f32 * 0.5;
            }
        }
        None => {
            // The built-in 5x7 font, area sampled to the capital height.
            let unit = cap / 7.0;
            let (width, height) = ((5.0 * unit).ceil() as i32, cap.ceil() as i32);
            for ch in text.chars() {
                let rows = glyph_bits(ch);
                let mut coverage = Vec::with_capacity((width * height) as usize);
                for y in 0..height {
                    for x in 0..width {
                        let mut hits = 0;
                        for sample in 0..16 {
                            let col = ((x as f32 + (sample % 4) as f32 / 4.0 + 0.125) / unit) as i32;
                            let row = ((y as f32 + (sample / 4) as f32 / 4.0 + 0.125) / unit) as i32;
                            if col < 5 && row < 7 && rows[row as usize] & (1 << (4 - col)) != 0 {
                                hits += 1;
                            }
                        }
                        coverage.push((hits * 255 / 16) as u8);
                    }
                }
                glyphs.push(Glyph::new(ch, pen.round() as i32, -height, width, coverage, cap));
                pen += 6.0 * unit + bold as f32;
            }
        }
    }
    glyphs.retain(|g| g.width > 0 && g.coverage.iter().any(|&c| c > 0));
    let height_of = |g: &Glyph| g.coverage.len() as i32 / g.width;
    let x = glyphs.iter().map(|g| g.left).min()?;
    let y = glyphs.iter().map(|g| g.top).min()?;
    let width = glyphs.iter().map(|g| g.left + g.width + bold).max()? - x;
    let height = glyphs.iter().map(|g| g.top + height_of(g)).max()? - y;
    let mut coverage = vec![0u8; (width * height) as usize];
    for glyph in &glyphs {
        for (index, &value) in glyph.coverage.iter().enumerate() {
            let gx = glyph.left - x + index as i32 % glyph.width;
            let gy = glyph.top - y + index as i32 / glyph.width;
            for spread in 0..=bold {
                let at = (gy * width + gx + spread) as usize;
                coverage[at] = coverage[at].max(value);
            }
        }
    }
    let mut bottoms = [None; 2];
    for glyph in &glyphs {
        let lowest = glyph.coverage.iter().rposition(|&c| c > 0);
        let bottom = lowest.map(|index| glyph.top + index as i32 / glyph.width + 1);
        let slot = &mut bottoms[usize::from(glyph.descender)];
        *slot = (*slot).max(bottom);
    }
    Some(Mask {
        y,
        width,
        height,
        coverage,
        bottoms,
    })
}

/// Distance from every pixel of the padded mask to the glyph edge, for pixels
/// up to `reach` away. Partial coverage places the edge within its pixel, which
/// keeps wide outlines smooth.
fn edge_distance(mask: &Mask, pad: i32, reach: f32) -> Vec<f32> {
    let (width, height) = (mask.width + 2 * pad, mask.height + 2 * pad);
    let mut distance = vec![f32::MAX; (width * height) as usize];
    let at = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= mask.width || y >= mask.height {
            0
        } else {
            mask.coverage[(y * mask.width + x) as usize]
        }
    };
    let span = reach.ceil() as i32;
    for y in 0..mask.height {
        for x in 0..mask.width {
            let value = at(x, y);
            if value == 0 {
                continue;
            }
            let inside = value == 255
                && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .all(|(dx, dy)| at(x + dx, y + dy) == 255);
            let span = if inside { 0 } else { span };
            let offset = f32::from(value) / 255.0 - 0.5;
            for dy in -span..=span {
                for dx in -span..=span {
                    let index = ((y + pad + dy) * width + x + pad + dx) as usize;
                    let d = ((dx * dx + dy * dy) as f32).sqrt() - offset;
                    distance[index] = distance[index].min(d);
                }
            }
        }
    }
    distance
}

/// How a label is painted, in logical pixels.
pub(crate) struct LabelStyle {
    pub cap_ratio: f32,
    pub fill: Rgba,
    pub outline: Rgba,
    pub outline_px: i32,
    /// White rim outside the outline.
    pub rim: i32,
}

impl LabelStyle {
    /// Capital height per font height for a button.
    pub(crate) fn cap_ratio_of(art: &ButtonArt) -> f32 {
        art.cap / art.font_height as f32
    }

    /// Width of a label at a logical font height, outlines included.
    pub(crate) fn width(
        &self,
        renderer: Option<&mut TextRenderer>,
        text: &str,
        font_height: i32,
    ) -> i32 {
        let cap = font_height as f32 * self.cap_ratio;
        text_mask(renderer, text, cap, 1)
            .map_or(0, |mask| mask.width + 2 * (self.outline_px + self.rim))
    }
}

/// Characters whose character box, not capital height, is centred.
fn is_cjk(ch: char) -> bool {
    matches!(u32::from(ch), 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFF60)
}

/// The baseline that puts the middle of the capital height (of the character
/// box for CJK) on the row `cy`, in output pixels.
fn baseline(renderer: Option<&mut TextRenderer>, text: &str, cap: f32, cy: f32) -> i32 {
    let box_mask = if text.chars().any(is_cjk) {
        text_mask(renderer, "国", cap, 0)
    } else {
        None
    };
    match box_mask {
        Some(reference) => (cy - reference.y as f32 - reference.height as f32 / 2.0).round() as i32,
        None => (cy + cap / 2.0).round() as i32,
    }
}

impl Mask {
    /// Rows by which the label, `outer` pixels thick, passes its row limits.
    fn excess(&self, baseline: i32, outer: i32, limits: [i32; 2]) -> i32 {
        self.bottoms
            .iter()
            .zip(limits)
            .filter_map(|(bottom, limit)| bottom.map(|b| baseline + b - 1 + outer - limit))
            .fold(0, i32::max)
    }
}

/// Font height and upward shift, in logical pixels, that keep a label within
/// its row limits: raise it by up to 3 rows, else make it smaller. `style`
/// has the thickest outline of the button's states.
pub(crate) fn fit_rows(
    mut renderer: Option<&mut TextRenderer>,
    text: &str,
    (mut height, floor): (i32, i32),
    style: &LabelStyle,
    centre_y: f32,
    limits: (i32, i32),
) -> (i32, i32) {
    loop {
        let cap = height as f32 * style.cap_ratio;
        let Some(mask) = text_mask(renderer.as_deref_mut(), text, cap, 1) else {
            return (height, 0);
        };
        let line = baseline(renderer.as_deref_mut(), text, cap, centre_y + 0.5);
        let raise = mask.excess(line, style.outline_px + style.rim, [limits.0, limits.1]);
        if raise <= 3 || height <= floor {
            return (height, raise);
        }
        height -= 1;
    }
}

/// Make opaque every gap the label encloses whose uncovered area is at most
/// `largest` pixels, using the colour of the outermost layer. The pixels on the
/// border of the buffer lie outside the label.
fn fill_pinholes(pixels: &mut [([f32; 3], f32)], width: usize, largest: f32, layer: [f32; 3]) {
    let height = pixels.len() / width;
    let mut seen: Vec<bool> = pixels.iter().map(|p| p.1 >= 254.5 / 255.0).collect();
    for start in 0..pixels.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut gap = vec![start];
        let mut next = 0;
        let (mut open, mut area) = (false, 0.0);
        while let Some(&i) = gap.get(next) {
            next += 1;
            area += 1.0 - pixels[i].1;
            let (x, y) = (i % width, i / width);
            open |= x == 0 || y == 0 || x + 1 == width || y + 1 == height;
            for n in [
                (x > 0).then(|| i - 1),
                (x + 1 < width).then(|| i + 1),
                (y > 0).then(|| i - width),
                (y + 1 < height).then(|| i + width),
            ]
            .into_iter()
            .flatten()
            {
                if !seen[n] {
                    seen[n] = true;
                    gap.push(n);
                }
            }
        }
        if !open && area <= largest {
            for i in gap {
                let (colour, alpha) = pixels[i];
                let filled = [0, 1, 2].map(|c| colour[c] * alpha + layer[c] * (1.0 - alpha));
                pixels[i] = (filled, 1.0);
            }
        }
    }
}

/// Draw a fitted label, never clipping it. `centre` is in logical screen
/// coordinates of a pixel centre. Text is rasterised at the frame's own
/// resolution, where `limits` (logical screen rows) are kept by moving the
/// label up as judged with the `thickest` outline and rim. Returns the logical
/// rectangle of the outlined ink.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_label(
    frame: &mut FrameBuffer,
    mut renderer: Option<&mut TextRenderer>,
    text: &str,
    font_height: i32,
    style: &LabelStyle,
    thickest: (i32, i32),
    centre: Point,
    limits: Option<(i32, i32)>,
) -> Option<Rect> {
    let sx = frame.width as f32 / 1280.0;
    let sy = frame.height as f32 / 720.0;
    let cap = font_height as f32 * style.cap_ratio * sy;
    let bold = (sy.round() as i32).max(1);
    let mask = text_mask(renderer.as_deref_mut(), text, cap, bold)?;
    let scaled = |px: i32| {
        if px > 0 {
            (px as f32 * sy).round().max(1.0)
        } else {
            0.0
        }
    };
    let outline = scaled(style.outline_px);
    let outer = outline + scaled(style.rim);
    let pad = outer.ceil() as i32 + 1;
    let distance = edge_distance(&mask, pad, outer + 1.0);
    let cx = (centre.0 + 0.5) * sx;
    let mut line = baseline(renderer, text, cap, (centre.1 + 0.5) * sy);
    if let Some((base, descender)) = limits {
        // Scaling may round the label a pixel past a limit.
        let last = |row: i32| ((row + 1) as f32 * sy).round() as i32 - 1;
        let thick = (scaled(thickest.0) + scaled(thickest.1)) as i32;
        line -= mask.excess(line, thick, [last(base), last(descender)]);
    }
    let left = (cx - mask.width as f32 / 2.0).round() as i32 - pad;
    let top = line + mask.y - pad;
    let width = mask.width + 2 * pad;
    let mut pixels: Vec<([f32; 3], f32)> = distance
        .iter()
        .enumerate()
        .map(|(index, &d)| {
            let (x, y) = (index as i32 % width, index as i32 / width);
            let ring = |radius: f32| {
                if radius > 0.0 {
                    (radius + 0.5 - d).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            };
            let (mx, my) = (x - pad, y - pad);
            let fill = if mx >= 0 && my >= 0 && mx < mask.width && my < mask.height {
                f32::from(mask.coverage[(my * mask.width + mx) as usize]) / 255.0
            } else {
                0.0
            };
            // Rim, outline and fill are laid over one another as one pixel.
            let mut colour = [0.0f32; 3];
            let mut alpha = 0.0f32;
            for (layer, coverage) in [
                ([255; 4], if style.rim > 0 { ring(outer) } else { 0.0 }),
                (style.outline, ring(outline)),
                (style.fill, fill),
            ] {
                let a = coverage * f32::from(layer[3]) / 255.0;
                if a <= 0.0 {
                    continue;
                }
                let total = a + alpha * (1.0 - a);
                for c in 0..3 {
                    colour[c] =
                        (f32::from(layer[c]) * a + colour[c] * alpha * (1.0 - a)) / total;
                }
                alpha = total;
            }
            (colour, alpha)
        })
        .collect();
    let outermost = if style.rim > 0 {
        [255; 4]
    } else {
        style.outline
    };
    if outer > 0.0 && outermost[3] == 255 {
        let layer = [0, 1, 2].map(|c| f32::from(outermost[c]));
        fill_pinholes(&mut pixels, width as usize, 4.0 * sx * sy, layer);
    }
    for (index, &(colour, alpha)) in pixels.iter().enumerate() {
        if alpha > 0.0 {
            let (x, y) = (index as i32 % width, index as i32 / width);
            let [r, g, b] = colour.map(|c| c.round() as u8);
            frame.blend_pixel_at(left + x, top + y, r, g, b, (alpha * 255.0).round() as u8);
        }
    }
    let edge = outer.ceil() as i32;
    let ink_left = left + pad - edge;
    Some(Rect::new(
        (ink_left as f32 / sx).round() as i32,
        ((line + mask.y - edge) as f32 / sy).round() as i32,
        ((mask.width + 2 * edge) as f32 / sx).round() as i32,
        ((mask.height + 2 * edge) as f32 / sy).round() as i32,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_small_enclosed_gaps_are_filled() {
        // A block with a speck, a partly covered pixel, an opening of 9 pixels
        // and a notch open to the outside.
        let clear = [(2, 2), (6, 2), (7, 2), (8, 2), (6, 3), (7, 3), (8, 3), (6, 4), (7, 4), (8, 4)];
        let mut pixels = vec![([0.0; 3], 0.0); 12 * 8];
        for y in 1..7 {
            for x in 1..11 {
                pixels[y * 12 + x] = ([10.0; 3], 1.0);
            }
        }
        for (x, y) in clear.into_iter().chain([(1, 5)]) {
            pixels[y * 12 + x] = ([0.0; 3], 0.0);
        }
        pixels[5 * 12 + 3] = ([10.0; 3], 0.5);
        fill_pinholes(&mut pixels, 12, 4.0, [200.0; 3]);
        assert_eq!(pixels[2 * 12 + 2], ([200.0; 3], 1.0));
        assert_eq!(pixels[5 * 12 + 3], ([105.0; 3], 1.0));
        assert_eq!(pixels[3 * 12 + 7].1, 0.0);
        assert_eq!(pixels[5 * 12 + 1].1, 0.0);
    }
}
