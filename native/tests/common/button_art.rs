//! Made-up art for the explore, skip, info and meeting buttons: two-tone
//! backgrounds, icons with the expected built-in shapes, the pixels checked to
//! recognize matching art, and a marker block where the baked label sits.

use kaguya_native::alp::Image;

pub const MARKER: [u8; 4] = [10, 250, 10, 255];
pub const ROLES: [&str; 4] = ["explore", "skip", "info_gather", "meeting"];

pub fn states(role: &str) -> &'static [&'static str] {
    if matches!(role, "explore" | "skip") {
        &["on", "lock", "target", "click"]
    } else {
        &["on", "target", "click"]
    }
}

pub fn geometry(role: &str) -> (i32, i32, i32, i32) {
    match role {
        "explore" => (327, 123, 477, 76),
        "skip" => (127, 63, 951, 530),
        "info_gather" => (193, 137, 695, 210),
        _ => (193, 138, 695, 374),
    }
}

/// The baked label extent `(x0, y0, x1, y1)`.
pub fn extent(role: &str, state: &str) -> (i32, i32, i32, i32) {
    let bold = matches!(state, "target" | "click");
    match role {
        "explore" if bold => (77, 76, 249, 108),
        "explore" => (81, 79, 245, 107),
        "skip" if bold => (30, 33, 101, 52),
        "skip" => (31, 33, 100, 51),
        "info_gather" => (45, 87, 151, 120),
        _ => (68, 93, 124, 123),
    }
}

/// Whether a pixel of the extent belongs to the label: the rim outside the
/// rounded bottom corners, and explore's frame row outside columns 83..235,
/// never held label pixels.
pub fn in_label(role: &str, state: &str, x: i32, y: i32) -> bool {
    let (x0, y0, x1, y1) = extent(role, state);
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let corner = |left: f32, right: f32, bottom: f32, r: f32| {
        let cx = (x as f32).clamp(left + r, right - r);
        let cy = bottom - r;
        y as f32 <= cy || (x as f32 - cx).hypot(y as f32 - cy) <= r - 0.5
    };
    match role {
        "explore" => y < 108 || (83..=235).contains(&x),
        "info_gather" => corner(42.5, 154.5, 120.5, 9.0),
        "meeting" => corner(67.5, 126.5, 126.5, 6.0),
        _ => true,
    }
}

pub fn pixel(image: &Image, x: i32, y: i32) -> [u8; 4] {
    let at = (y as usize * image.width + x as usize) * 4;
    image.rgba[at..at + 4].try_into().unwrap()
}

pub fn put(image: &mut Image, x: i32, y: i32, colour: [u8; 4]) {
    let at = (y as usize * image.width + x as usize) * 4;
    image.rgba[at..at + 4].copy_from_slice(&colour);
}

fn segment((px, py): (f32, f32), (ax, ay): (f32, f32), (bx, by): (f32, f32)) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

fn line(p: (f32, f32), points: &[(f32, f32)]) -> f32 {
    points
        .windows(2)
        .map(|s| segment(p, s[0], s[1]))
        .fold(f32::MAX, f32::min)
}

fn polygon(p: (f32, f32), points: &[(f32, f32)]) -> f32 {
    let mut closed = points.to_vec();
    closed.push(points[0]);
    let mut inside = false;
    for s in closed.windows(2) {
        let (a, b) = (s[0], s[1]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            inside = !inside;
        }
    }
    let d = line(p, &closed);
    if inside { -d } else { d }
}

fn round_box((px, py): (f32, f32), (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32) -> f32 {
    let qx = (x0 + r - px).max(px - (x1 - r));
    let qy = (y0 + r - py).max(py - (y1 - r));
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Paint an antialiased shape given by its signed distance.
fn paint(image: &mut Image, colour: [u8; 3], distance: impl Fn((f32, f32)) -> f32) {
    for y in 0..image.height as i32 {
        for x in 0..image.width as i32 {
            let cover = (0.5 - distance((x as f32, y as f32))).clamp(0.0, 1.0);
            if cover > 0.0 {
                let under = pixel(image, x, y);
                let mut out = under;
                for c in 0..3 {
                    out[c] = (f32::from(under[c]) * (1.0 - cover) + f32::from(colour[c]) * cover)
                        .round() as u8;
                }
                out[3] = under[3].max((cover * 255.0).round() as u8);
                put(image, x, y, out);
            }
        }
    }
}

fn explore(image: &mut Image) {
    paint(image, [246, 127, 147], |p| round_box(p, (-1.0, -1.0, 327.0, 123.0), 1.0));
    paint(image, [207, 77, 109], |(x, y)| 92.0 - 0.00069 * (x - 163.0).powi(2) - y);
    paint(image, [196, 158, 84], |(_, y)| 107.5 - y);
    paint(image, [250, 226, 160], |(_, y)| (y - 114.0).abs() - 3.0);
    let lens = |r: f32| move |(x, y): (f32, f32)| (x - 159.5).hypot(y - 51.5) - r;
    paint(image, [255, 255, 255], lens(32.5));
    paint(image, [72, 52, 44], lens(27.0));
    paint(image, [136, 129, 153], lens(24.8));
    paint(image, [202, 232, 250], lens(18.0));
    for (width, colour) in [(20.0, [255, 255, 255]), (12.5, [72, 52, 44]), (8.5, [164, 104, 58])] {
        // Starts a little inside the lens so that (195,64) lies on the halo.
        let (start, end) = ((187.5f32, 70.35f32), (212.0f32, 86.5f32));
        let length = (end.0 - start.0).hypot(end.1 - start.1);
        let (ux, uy) = ((end.0 - start.0) / length, (end.1 - start.1) / length);
        paint(image, colour, move |(x, y)| {
            let along = (x - start.0) * ux + (y - start.1) * uy;
            if along > length {
                (x - end.0).hypot(y - end.1) - width / 2.0
            } else {
                (((y - start.1) * ux - (x - start.0) * uy).abs() - width / 2.0).max(-along)
            }
        });
    }
}

fn skip(image: &mut Image) {
    let pill = (0.0, 2.0, 126.0, 60.0);
    paint(image, [255, 255, 255], |p| round_box(p, pill, 29.0));
    let interior = |p| round_box(p, (4.0, 6.0, 122.0, 56.0), 25.0);
    paint(image, [198, 239, 241], interior);
    paint(image, [166, 224, 227], |p @ (x, y)| {
        interior(p).max(42.0 - 0.0029 * (x - 63.0).powi(2) - y)
    });
    let first = [(29.0, 13.0), (58.0, 27.5), (29.0, 42.0)];
    let second = [(56.0, 13.0), (85.0, 27.5), (56.0, 42.0)];
    for triangle in [first, second] {
        paint(image, [255, 255, 255], |p| polygon(p, &triangle));
        paint(image, [46, 150, 168], |p| polygon(p, &triangle) + 5.0);
    }
    paint(image, [255, 255, 255], |p| round_box(p, (85.5, 13.0, 101.0, 42.0), 3.0));
    paint(image, [46, 150, 168], |p| round_box(p, (92.0, 18.0, 96.0, 37.0), 1.0));
}

/// The interior reaches down to the lowest sampled row in the margin columns;
/// between them it continues to the clean region's rounded bottom corners.
fn branch_pill(image: &mut Image, inner_left: f32, radius: f32, bottom: f32, colours: [[u8; 3]; 3]) {
    let [ring, upper, lower] = colours;
    let inner = move |p: (f32, f32), grow: f32| {
        let lowest = if radius > 7.0 { 111.5 } else { 118.5 };
        let wide = round_box(p, (16.0, 8.0, 176.0, lowest), 14.0);
        let right = if radius > 7.0 { 154.5 } else { 126.5 };
        let low = round_box(p, (inner_left, 40.0, right, bottom), radius);
        wide.min(low) - grow
    };
    paint(image, [255, 255, 255], |p| inner(p, 9.0));
    paint(image, ring, |p| inner(p, 4.0));
    paint(image, upper, |p| inner(p, 0.0));
    let (a, k) = if radius > 7.0 { (94.0, 0.0029) } else { (103.0, 0.0027) };
    paint(image, lower, |p @ (x, y)| {
        inner(p, 0.0).max(a + k * (x - 96.0).powi(2) - y)
    });
}

fn info_gather(image: &mut Image) {
    branch_pill(image, 42.5, 9.0, 120.5, [[94, 135, 202], [193, 221, 253], [160, 203, 246]]);
    let l = |y: f32| 79.0 + 0.315 * (y - 86.0);
    let r = |y: f32| 130.0 + 0.315 * (y - 86.0);
    let outline = [
        (l(19.0), 19.0),
        (r(19.0), 19.0),
        (r(91.5), 91.5),
        (r(93.0) - 2.0, 94.0),
        (l(93.0) + 3.0, 94.0),
        (l(91.5), 91.5),
    ];
    let bezel = [
        (l(20.5) + 1.2, 20.5),
        (r(20.5) - 1.2, 20.5),
        (r(91.0) - 1.2, 91.0),
        (r(92.5) - 2.6, 92.6),
        (l(92.5) + 3.2, 92.6),
        (l(91.0) + 1.2, 91.0),
    ];
    let side = [
        (l(24.0) + 1.2, 24.0),
        (l(24.0) + 5.0, 24.0),
        (l(92.6) + 5.0, 92.6),
        (l(92.6) + 3.0, 92.6),
        (l(91.0) + 1.2, 91.0),
    ];
    paint(image, [52, 48, 72], |p| polygon(p, &outline));
    paint(image, [117, 115, 132], |p| polygon(p, &bezel));
    paint(image, [170, 168, 196], |p| polygon(p, &side));
    let screen = [(l(28.0) + 9.0, 28.0), (r(28.0) - 6.0, 28.0), (r(80.0) - 6.0, 80.0), (l(80.0) + 9.0, 80.0)];
    paint(image, [255, 255, 255], |p| polygon(p, &screen));
}

fn meeting(image: &mut Image) {
    branch_pill(image, 67.5, 6.0, 126.5, [[210, 77, 140], [246, 180, 210], [248, 157, 202]]);
    let outline = [124, 34, 72];
    let small_tip = [(72.0, 88.0), (77.5, 92.2), (81.0, 94.6), (83.5, 93.0), (87.0, 87.0)];
    let small = [
        (72.0, 88.0), (77.5, 92.2), (81.0, 94.6), (83.5, 93.0), (87.0, 87.0), (91.0, 78.0),
        (90.0, 69.0), (85.0, 66.0), (79.0, 71.0), (73.0, 65.0), (67.0, 68.0), (66.0, 77.0),
    ];
    paint(image, [230, 97, 131], |p| polygon(p, &small));
    paint(image, outline, |p| line(p, &small).min(line(p, &[small[11], small[0]])) - 1.0);
    paint(image, outline, |p| line(p, &small_tip) - 1.0);
    let large = [
        (95.6, 86.0), (98.0, 92.0), (99.5, 98.0), (101.0, 102.0), (102.6, 103.4), (108.0, 100.0),
        (114.0, 95.8), (119.0, 93.0), (123.0, 92.0), (134.5, 86.0), (141.0, 74.0), (140.0, 60.0),
        (131.0, 51.0), (121.0, 54.0), (114.0, 62.0), (107.0, 52.0), (96.0, 51.0), (88.0, 60.0),
        (88.0, 72.0),
    ];
    let shine = [(97.0, 86.0), (98.5, 92.0), (101.0, 99.0), (103.5, 100.0), (101.5, 90.0), (100.5, 86.0)];
    paint(image, [246, 111, 155], |p| polygon(p, &large));
    paint(image, [255, 190, 212], |p| polygon(p, &shine));
    paint(image, outline, |p| {
        line(p, &large).min(line(p, &[large[18], large[0]])) - 1.1
    });
}

/// One state of a button. With `marker`, the label extent holds the marker.
pub fn art(role: &str, state: &str, marker: bool) -> Image {
    let (width, height, x, y) = geometry(role);
    let mut image = Image {
        format: "AP-2".into(),
        width: width as usize,
        height: height as usize,
        rgba: vec![0; (width * height * 4) as usize],
        offset_x: x,
        offset_y: y,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    };
    match role {
        "explore" => explore(&mut image),
        "skip" => skip(&mut image),
        "info_gather" => info_gather(&mut image),
        _ => meeting(&mut image),
    }
    for p in image.rgba.chunks_exact_mut(4) {
        match state {
            // Greyscale, with white at 225.
            "lock" => {
                let grey = (299 * u32::from(p[0]) + 587 * u32::from(p[1]) + 114 * u32::from(p[2]))
                    / 1000;
                p[..3].fill((grey * 225 / 255) as u8);
            }
            // A pale wash, so that each state has its own colours.
            "target" | "click" => {
                let wash = if state == "target" { 18 } else { 34 };
                for c in &mut p[..3] {
                    *c += ((255 - u32::from(*c)) * wash / 100) as u8;
                }
            }
            _ => {}
        }
    }
    if marker {
        for y in 0..height {
            for x in 0..width {
                if in_label(role, state, x, y) {
                    put(&mut image, x, y, MARKER);
                }
            }
        }
    }
    image
}
