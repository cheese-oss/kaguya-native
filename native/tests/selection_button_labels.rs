//! Labels of the explore, skip, info and meeting buttons: rebuilt icon art,
//! label placement, colours, overlaps, descenders and pinholes.

mod common;

#[path = "common/button_art.rs"]
mod button_art;

use button_art::*;
use common::*;
use kaguya_native::alp::Image;
use kaguya_native::fonts::TextRenderer;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::selection::*;
use kaguya_native::ui_labels::*;
use serde_json::{Value, json};

type Bounds = (i32, i32, i32, i32);

fn family(role: &str) -> SelectionLabelFamily {
    if matches!(role, "explore" | "skip") {
        SelectionLabelFamily::Action
    } else {
        SelectionLabelFamily::Branch
    }
}

fn cleaned(role: &str, state: &str, image: &Image) -> Image {
    let boxes = UiLabelBoxes::default();
    if family(role) == SelectionLabelFamily::Action {
        clean_selection_action_image(image, role, state, &boxes).unwrap()
    } else {
        clean_selection_branch_button_image(image, role, state, &boxes).unwrap()
    }
}

/// The bitmap font and the bundled regular TrueType test font.
fn renderers() -> Vec<Option<TextRenderer>> {
    vec![
        None,
        Some(TextRenderer::load(&fixture_font("LiberationSans-Regular.ttf"), 12, None).unwrap()),
    ]
}

/// Draw only the label of a button onto an empty frame.
fn label_alone(
    role: &str,
    state: &str,
    text: &str,
    scale: i32,
    renderer: Option<&mut TextRenderer>,
) -> (FrameBuffer, SaveLoadLabelDrawResult) {
    let mut frame = FrameBuffer::new(1280 * scale, 720 * scale).unwrap();
    let (_, _, x, y) = geometry(role);
    let overlay = ResolvedUiLabelOverlay::default();
    let result = draw_selection_label(
        &mut frame, &overlay, family(role), role, state, text, x, y, None, renderer,
    )
    .unwrap();
    (frame, result)
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let at = (y * frame.width + x) as usize * 4;
    frame.rgba[at..at + 4].try_into().unwrap()
}

/// Bounds of the pixels that pass, relative to the button.
fn bounds(frame: &FrameBuffer, role: &str, pass: impl Fn([u8; 4]) -> bool) -> Bounds {
    let (_, _, ox, oy) = geometry(role);
    let mut b = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..frame.height {
        for x in 0..frame.width {
            if pass(frame_pixel(frame, x, y)) {
                b = (b.0.min(x - ox), b.1.min(y - oy), b.2.max(x - ox), b.3.max(y - oy));
            }
        }
    }
    b
}

fn close(a: [u8; 4], b: [u8; 4], levels: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= levels)
}

/// Capital "H" sits on the measured centre with the stated capital height, and
/// a label too long for the button stays within its width.
fn assert_placement(role: &str, state: &str, centre: (i32, i32), cap: i32, max_width: i32) {
    let style = if family(role) == SelectionLabelFamily::Action {
        resolve_selection_action_label_style(&Default::default(), role, state, None)
    } else {
        resolve_selection_branch_label_style(&Default::default(), role, state, None)
    };
    for mut renderer in renderers() {
        let (frame, _) = label_alone(role, state, "H", 1, renderer.as_mut());
        let b = bounds(&frame, role, |p| p[3] > 200 && close(p, style.fill, 8));
        assert!((b.3 - b.1 + 1 - cap).abs() <= 1, "{role}/{state}: capital height {b:?}");
        assert!(((b.1 + b.3) - 2 * centre.1).abs() <= 2, "{role}/{state}: centre {b:?}");
        assert!(((b.0 + b.2) - 2 * centre.0).abs() <= 3, "{role}/{state}: centre {b:?}");

        let long = "Extraordinarily Long Made Up Label";
        let (frame, result) = label_alone(role, state, long, 1, renderer.as_mut());
        assert!(result.lines[0].ends_with("..."), "{role}: {:?}", result.lines);
        let b = bounds(&frame, role, |p| p[3] > 127);
        assert!(b.2 - b.0 + 1 <= max_width, "{role}/{state}: width {b:?}");
    }
}

fn assert_identical_outside(a: &Image, b: &Image, allowed: impl Fn(i32, i32) -> bool) {
    for y in 0..a.height as i32 {
        for x in 0..a.width as i32 {
            if !allowed(x, y) {
                assert_eq!(pixel(a, x, y), pixel(b, x, y), "changed at ({x},{y})");
            }
        }
    }
}

fn assert_no_marker(image: &Image) {
    for y in 0..image.height as i32 {
        for x in 0..image.width as i32 {
            assert!(!close(pixel(image, x, y), MARKER, 24), "marker left at ({x},{y})");
        }
    }
}

// ---------------------------------------------------------------------------
// the rebuilt art, label placement and colours

#[test]
fn explore_on() {
    let raw = art("explore", "on", true);
    let out = cleaned("explore", "on", &raw);
    assert_no_marker(&out);
    assert_identical_outside(&raw, &out, |_, y| (79..108).contains(&y));
    assert_placement("explore", "on", (162, 93), 19, 184);
}

#[test]
fn explore_target_and_click() {
    for state in ["target", "click"] {
        let raw = art("explore", state, true);
        let out = cleaned("explore", state, &raw);
        assert_no_marker(&out);
        assert_identical_outside(&raw, &out, |x, y| {
            (76..108).contains(&y) || (y == 108 && (83..=235).contains(&x))
        });
        for x in 83..=235 {
            assert_eq!(pixel(&out, x, 108), pixel(&raw, 67, 108));
        }
        // Dark outline, then a white rim outside it.
        let (frame, _) = label_alone("explore", state, "I", 1, None);
        let white = bounds(&frame, "explore", |p| p[3] == 255 && close(p, [255; 4], 2));
        let dark = bounds(&frame, "explore", |p| p[3] == 255 && close(p, [104, 82, 35, 255], 2));
        assert_eq!((white.0, white.1), (dark.0 - 2, dark.1 - 2), "{white:?} {dark:?}");
        assert_eq!((white.2, white.3), (dark.2 + 2, dark.3 + 2));
    }
}

#[test]
fn skip_rebuild_and_placement() {
    for state in states("skip") {
        let unmarked = art("skip", state, false);
        let out = cleaned("skip", state, &art("skip", state, true));
        for y in 0..63 {
            for x in 0..127 {
                // Antialiased icon edges: where the unmarked art changes
                // sharply between neighbours.
                let here = pixel(&unmarked, x, y);
                let edge = (-1..=1).any(|dy| {
                    (-1..=1).any(|dx| {
                        let (nx, ny) = ((x + dx).clamp(0, 126), (y + dy).clamp(0, 62));
                        !close(pixel(&unmarked, nx, ny), here, 6)
                    })
                });
                let levels = if edge { 24 } else { 6 };
                let got = pixel(&out, x, y);
                assert!(close(got, here, levels), "{state} ({x},{y}): {got:?} != {here:?}");
            }
        }
    }
    assert_placement("skip", "on", (65, 43), 13, 70);
}

#[test]
fn state_colours_and_outline_widths() {
    let white = [255; 4];
    let grey = |v: u8| [v, v, v, 255];
    let rgb = |r, g, b| [r, g, b, 255];
    let expected = [
        ("skip", "on", rgb(75, 137, 150), white, 2),
        ("skip", "lock", grey(106), grey(195), 2),
        ("skip", "target", white, rgb(31, 172, 177), 3),
        ("skip", "click", white, rgb(31, 172, 177), 3),
        ("explore", "on", rgb(63, 46, 38), white, 3),
        ("explore", "lock", grey(69), grey(225), 3),
        ("info_gather", "on", white, rgb(94, 135, 202), 4),
        ("info_gather", "target", white, rgb(105, 168, 246), 4),
        ("info_gather", "click", white, rgb(161, 202, 249), 4),
        ("meeting", "on", white, rgb(210, 77, 140), 4),
        ("meeting", "target", white, rgb(243, 107, 171), 4),
        ("meeting", "click", white, rgb(247, 166, 205), 4),
    ];
    for (role, state, fill, outline, width) in expected {
        let (frame, _) = label_alone(role, state, "I", 1, None);
        let inner = bounds(&frame, role, |p| p[3] == 255 && close(p, fill, 2));
        let outer = bounds(&frame, role, |p| p[3] == 255 && close(p, outline, 2));
        assert_eq!(outer.0, inner.0 - width, "{role}/{state}");
        assert_eq!(outer.2, inner.2 + width, "{role}/{state}");
        assert_eq!(outer.1, inner.1 - width, "{role}/{state}");
    }
}

#[test]
fn info_gather() {
    for state in states("info_gather") {
        let raw = art("info_gather", state, true);
        let out = cleaned("info_gather", state, &raw);
        let unmarked = art("info_gather", state, false);
        assert_no_marker(&out);
        // Colours come from this state's image: bezel and background.
        assert_eq!(pixel(&out, 105, 90), pixel(&raw, 100, 21), "{state}");
        assert!(close(pixel(&out, 105, 97), pixel(&unmarked, 105, 97), 6), "{state}");
        // Rows above 87 and the rim outside the rounded corners stay.
        assert_identical_outside(&raw, &out, |x, y| in_label("info_gather", state, x, y)
            || ((43..=154).contains(&x) && (87..=120).contains(&y)));
        for (x, y) in [(43, 120), (44, 119), (154, 120), (153, 119)] {
            assert_eq!(pixel(&out, x, y), pixel(&raw, x, y), "rim at ({x},{y})");
        }
    }
    assert_placement("info_gather", "on", (98, 103), 20, 126);
}

#[test]
fn meeting() {
    for state in states("meeting") {
        let raw = art("meeting", state, true);
        let out = cleaned("meeting", state, &raw);
        let unmarked = art("meeting", state, false);
        assert_no_marker(&out);
        let heart = [pixel(&raw, 108, 84), pixel(&raw, 100, 86)];
        let at = pixel(&out, 102, 99);
        // Between the fill and the highlight, whose edge passes there.
        assert!(
            (0..3).all(|c| (heart[0][c]..=heart[1][c]).contains(&at[c])),
            "{state}: {at:?}"
        );
        assert!(close(pixel(&out, 102, 108), pixel(&unmarked, 102, 108), 8), "{state}");
        assert!(close(pixel(&out, 81, 94), pixel(&raw, 134, 86), 24), "{state}");
        assert_identical_outside(&raw, &out, |x, y| {
            (68..=126).contains(&x) && (93..=126).contains(&y)
        });
    }
    assert_placement("meeting", "on", (97, 109), 20, 100);
}

#[test]
fn icons_continue_to_a_shaped_end() {
    // The synthetic icons have the specified shapes, so the rebuilt rows must
    // show what the unmarked art shows: no column stops at the region's top.
    for (role, columns, rows) in [
        ("explore", (128, 225), (79, 96)),
        ("info_gather", (78, 134), (87, 95)),
        ("meeting", (72, 124), (93, 105)),
    ] {
        for state in states(role) {
            let unmarked = art(role, state, false);
            let out = cleaned(role, state, &art(role, state, true));
            let top = if role == "explore" && matches!(*state, "target" | "click") {
                76
            } else {
                rows.0
            };
            let mut wrong = 0;
            for y in top..=rows.1 {
                for x in columns.0..=columns.1 {
                    wrong += i32::from(!close(pixel(&out, x, y), pixel(&unmarked, x, y), 48));
                }
            }
            // The synthetic lens handle starts a little further back.
            let allowed = if role == "explore" { 30 } else { 6 };
            assert!(wrong <= allowed, "{role}/{state}: {wrong} pixels differ");
        }
    }
    let out = cleaned("info_gather", "on", &art("info_gather", "on", true));
    let phone = art("info_gather", "on", false);
    assert!(close(pixel(&out, 105, 93), pixel(&phone, 100, 20), 8), "outline at the bottom");
    for state in states("skip") {
        let out = cleaned("skip", state, &art("skip", state, true));
        // The play icon ends as the mirror image of its top.
        for x in [29, 40, 60, 92] {
            for y in 36..=42 {
                let upper = pixel(&out, x, 55 - y);
                let ring = pixel(&out, 40, 22);
                assert_eq!(close(pixel(&out, x, y), ring, 8), close(upper, ring, 8), "({x},{y})");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// the screen as rendered

const NAMES: [(&str, &str); 4] = [
    ("explore", "action_explore"),
    ("skip", "action_skip"),
    ("info_gather", "info_gather"),
    ("meeting", "meeting"),
];

struct Fixture {
    _tmp: TempDir,
    game: Game,
    pack: Value,
}

/// A game whose four buttons show `image(role, state)`.
fn fixture(name: &str, labels: Value, image: impl Fn(&str, &str) -> Image) -> Fixture {
    let tmp = TempDir::new(name);
    let dir = tmp.path.join("game");
    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b""),
    )];
    let base = vec![vec![[20, 30, 40, 255]; 1280]; 720];
    let base = build_bmp(1280, 720, &base, 24, false, None, 0, b"");
    assets.push(AssetSpec::new("vrm", "fam_base.bmp", &base));
    let mut add = |file: String, image: &Image| {
        let rows: Rows = (0..image.height as i32)
            .map(|y| (0..image.width as i32).map(|x| pixel(image, x, y)).collect())
            .collect();
        let data = build_ap2(
            image.offset_x, image.offset_y, image.width as u32, image.height as u32, &rows, 24, b"",
        );
        assets.push(AssetSpec::new("vrm", &file, &data));
    };
    let mut cards = serde_json::Map::new();
    let mut branches = serde_json::Map::new();
    for (role, pack_role) in NAMES {
        let mut files = serde_json::Map::new();
        for state in states(role) {
            let file = format!("fam_{role}_{state}.ap2");
            add(file.clone(), &image(role, state));
            files.insert((*state).into(), file.into());
        }
        let entry = json!({ "states": files });
        if family(role) == SelectionLabelFamily::Action {
            cards.insert(pack_role.into(), entry);
        } else {
            branches.insert(pack_role.into(), entry);
        }
    }
    add("fam_close.ap2".into(), &{
        let mut close = art("skip", "on", false);
        (close.offset_x, close.offset_y) = (901, 156);
        (close.width, close.height) = (47, 38);
        close.rgba.truncate(47 * 38 * 4);
        close
    });
    branches.insert("close".into(), json!({"states": {"on": "fam_close.ap2"}}));
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let pack = json!({
        "assets": {"selection": {
            "base": "fam_base.bmp", "cards": cards, "branch_buttons": branches,
        }},
        "ui_label_overlay": labels,
    });
    let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
    Fixture { _tmp: tmp, game, pack }
}

fn labels(text: &str) -> Value {
    json!({"mode": "on", "built_in_defaults": false, "selection": {
        "action_roles": {"explore": text, "skip": text},
        "branch_buttons": {"info_gather": text, "meeting": text},
    }})
}

fn values(locked: bool) -> SelectionValues {
    SelectionValues {
        branch_main_event: [0; 4],
        branch_char_event: [0; 4],
        explore: i32::from(locked),
        ..SelectionValues::default()
    }
}

struct Rendered {
    main: FrameBuffer,
    branch: FrameBuffer,
    hits: Vec<(i32, i32, i32, i32, i32)>,
    diagnostics: Vec<String>,
}

/// Both pages with every button in one state, rendered twice.
fn render(fixture: &Fixture, state: &str) -> Rendered {
    let pack = SelectionPack::from_value(&fixture.pack).unwrap();
    let mut screen = SelectionScreen::build(&fixture.game, pack).screen.unwrap();
    screen.drain_diagnostics();
    let values = values(state == "lock");
    let mut hits = Vec::new();
    let mut frames = Vec::new();
    for page in 0..2 {
        if page == 1 {
            screen.activate_hit(SELECTION_HIT_MAIN_TOP_0, &values);
        }
        let interaction = |screen: &mut SelectionScreen, ids: [i32; 2]| match state {
            "target" => screen.hovered = Some(ids[0]),
            "click" => screen.pressed = Some(ids[0]),
            _ => {}
        };
        let ids = if page == 0 {
            [SELECTION_HIT_MAIN_EXPLORE, SELECTION_HIT_MAIN_SKIP]
        } else {
            [SELECTION_HIT_BRANCH_INFO, SELECTION_HIT_BRANCH_MEETING]
        };
        let mut frame = FrameBuffer::new(1280, 720).unwrap();
        // One button can be hovered at a time, so draw once for each.
        for (n, id) in ids.into_iter().enumerate() {
            screen.hovered = None;
            screen.pressed = None;
            interaction(&mut screen, [id, id]);
            let mut again = FrameBuffer::new(1280, 720).unwrap();
            let got = screen.render(&fixture.game, &mut again, &values);
            if n == 0 {
                hits.extend(got.iter().map(|h| {
                    (h.index, h.rect.x, h.rect.y, h.rect.width, h.rect.height)
                }));
                frame = again;
            } else {
                let role = ["skip", "meeting"][page];
                let (w, h, x, y) = geometry(role);
                for row in y..y + h {
                    let from = (row * 1280 + x) as usize * 4;
                    let to = from + w as usize * 4;
                    frame.rgba[from..to].copy_from_slice(&again.rgba[from..to]);
                }
            }
        }
        frames.push(frame);
    }
    let branch = frames.pop().unwrap();
    Rendered {
        main: frames.pop().unwrap(),
        branch,
        hits,
        diagnostics: screen.drain_diagnostics().iter().map(|d| d.message.clone()).collect(),
    }
}

/// The part of a rendered frame a button occupies.
fn shown(rendered: &Rendered, role: &str) -> Image {
    let frame = if family(role) == SelectionLabelFamily::Action {
        &rendered.main
    } else {
        &rendered.branch
    };
    let mut image = art(role, "on", false);
    let (w, h, ox, oy) = geometry(role);
    for y in 0..h {
        for x in 0..w {
            put(&mut image, x, y, frame_pixel(frame, ox + x, oy + y));
        }
    }
    image
}

#[test]
fn no_leftovers_in_any_state() {
    let fixture = fixture("buttons_45", labels("I"), |r, s| art(r, s, true));
    for state in ["on", "lock", "target", "click"] {
        let rendered = render(&fixture, state);
        for role in ROLES {
            // Branch buttons have no locked state.
            if states(role).contains(&state) {
                assert_no_marker(&shown(&rendered, role));
            }
        }
    }
}

#[test]
fn only_the_buttons_change() {
    let mut with_labels = labels("Look");
    with_labels["selection"]["branch_buttons"]["close"] = "Back".into();
    let on = fixture("buttons_32_on", with_labels, |r, s| art(r, s, false));
    let off = fixture("buttons_32_off", json!({"mode": "off"}), |r, s| art(r, s, false));
    let overlay = resolve_selection_pack_overlay(
        &SelectionPack::from_value(&on.pack).unwrap(),
        &Default::default(),
        &mut Vec::new(),
    );
    assert_eq!(overlay.selection_branch_label("close"), Some("Back"));
    let (on, off) = (render(&on, "on"), render(&off, "on"));
    assert_eq!(on.hits, off.hits);
    for (a, b, roles) in [
        (&on.main, &off.main, vec!["explore", "skip"]),
        // The default branch page dims the main screen instead of hiding it.
        (&on.branch, &off.branch, ROLES.to_vec()),
    ] {
        for y in 0..720 {
            for x in 0..1280 {
                // The fixture has no card art: their placeholders differ.
                let card = SELECTION_CARD_RECTS[..9]
                    .iter()
                    .any(|r| (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y));
                if card || frame_pixel(a, x, y) == frame_pixel(b, x, y) {
                    continue;
                }
                // Changes stay inside the buttons' own images, below the
                // region's top and, without descenders, the base limit.
                let own = roles.iter().any(|role| {
                    let (w, _, ox, oy) = geometry(role);
                    let (top, floor) = match *role {
                        "explore" => (79, 109),
                        "skip" => (33, 55),
                        "info_gather" => (87, 128),
                        _ => (93, 129),
                    };
                    (ox..ox + w).contains(&x) && (oy + top - 4..oy + floor).contains(&y)
                });
                assert!(own, "changed at ({x},{y})");
            }
        }
    }
}

/// The same art with the overlay off.
fn baked_render(name: &str, image: impl Fn(&str, &str) -> Image) -> Rendered {
    render(&fixture(name, json!({"mode": "off"}), image), "on")
}

#[test]
fn other_art_without_a_box_stays_baked() {
    let other = |role: &str, state: &str| {
        let mut image = art(role, state, true);
        for p in image.rgba.chunks_exact_mut(4).filter(|p| p[..3] != MARKER[..3]) {
            p[..3].copy_from_slice(&[90, 90, 140]);
        }
        image
    };
    let fixture = fixture("buttons_47", labels("Go"), other);
    let rendered = render(&fixture, "on");
    let baked = baked_render("buttons_47_off", other);
    for role in ROLES {
        assert_eq!(shown(&rendered, role).rgba, shown(&baked, role).rgba, "{role}");
        let count = rendered
            .diagnostics
            .iter()
            .filter(|m| m.contains(&format!("art of role {role:?}")))
            .count();
        assert_eq!(count, 1, "{role}: {:?}", rendered.diagnostics);
    }
}

#[test]
fn other_art_with_a_box_gets_a_plate() {
    let other = |role: &str, state: &str| {
        let mut image = art(role, state, true);
        for p in image.rgba.chunks_exact_mut(4).filter(|p| p[..3] != MARKER[..3]) {
            p[..3].copy_from_slice(&[90, 90, 140]);
        }
        image
    };
    let mut with_boxes = labels("Go");
    let mut boxes = serde_json::Map::new();
    for role in ROLES {
        let (x0, y0, x1, y1) = extent(role, "target");
        boxes.insert(role.into(), json!({"x0": x0, "y0": y0, "x1": x1, "y1": y1}));
    }
    with_boxes["selection"]["boxes"] = json!({
        "action_roles": {"explore": boxes["explore"], "skip": boxes["skip"]},
        "branch_buttons": {"info_gather": boxes["info_gather"], "meeting": boxes["meeting"]},
    });
    let fixture = fixture("buttons_48", with_boxes, other);
    let rendered = render(&fixture, "on");
    let baked = baked_render("buttons_48_off", other);
    for role in ROLES {
        let got = shown(&rendered, role);
        let (x0, y0, x1, y1) = extent(role, "target");
        assert_no_marker(&got);
        assert_identical_outside(&shown(&baked, role), &got, |x, y| {
            (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
        });
        // The plate is one opaque colour; the text is centred on it.
        let plate = pixel(&got, x0, y0);
        let mut text = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if !close(pixel(&got, x, y), plate, 40) {
                    text = (text.0.min(x), text.1.min(y), text.2.max(x), text.3.max(y));
                }
            }
        }
        assert!((text.0 + text.2 - x0 - x1).abs() <= 3, "{role}: {text:?}");
        assert!((text.1 + text.3 - y0 - y1).abs() <= 3, "{role}: {text:?}");
    }
}

#[test]
fn plate_colours_are_sampled_from_the_baked_label() {
    // A dark fill with a light outline on a mid-toned button.
    let (ink, rim) = ([40, 20, 90, 255], [250, 240, 200, 255]);
    let other = |_: &str, _: &str| {
        let mut image = art("skip", "on", false);
        for p in image.rgba.chunks_exact_mut(4) {
            p.copy_from_slice(&[90, 140, 90, 255]);
        }
        for y in 20..44 {
            for x in 30..100 {
                put(&mut image, x, y, rim);
            }
        }
        for y in 26..38 {
            for x in 40..90 {
                put(&mut image, x, y, ink);
            }
        }
        image
    };
    let mut with_box = labels("I");
    with_box["selection"]["boxes"] = json!({"action_roles": {"skip": [26, 16, 78, 32]}});
    let shown = shown(&render(&fixture("buttons_plate", with_box, other), "on"), "skip");
    assert_eq!(pixel(&shown, 27, 17), rim, "the plate takes the outline colour");
    assert!((55..=75).any(|x| close(pixel(&shown, x, 32), ink, 24)), "the text the fill");
}

#[test]
fn a_box_on_matching_art_moves_only_the_label() {
    let mut with_box = labels("I");
    with_box["selection"]["boxes"] = json!({"action_roles": {"skip": [4, 6, 40, 40]}});
    let moved = fixture("buttons_box", with_box, |r, s| art(r, s, true));
    let image = shown(&render(&moved, "on"), "skip");
    assert_no_marker(&image);
    // The label is in the box; the icon is rebuilt as without one.
    let rebuilt = cleaned("skip", "on", &art("skip", "on", true));
    assert_identical_outside(&rebuilt, &image, |x, y| {
        // Transparent pixels show the screen behind them.
        pixel(&rebuilt, x, y)[3] < 255 || ((4..=44).contains(&x) && (6..=46).contains(&y))
    });
    assert!(close(pixel(&image, 23, 25), [75, 137, 150, 255], 30));
}

#[test]
fn enlarged_window_scales_labels_with_the_art() {
    for mut renderer in renderers() {
        for role in ROLES {
            let (one, _) = label_alone(role, "on", "Label", 1, renderer.as_mut());
            let (two, _) = label_alone(role, "on", "Label", 2, renderer.as_mut());
            let small = bounds(&one, role, |p| p[3] > 127);
            // `bounds` subtracts the unscaled origin.
            let (_, _, ox, oy) = geometry(role);
            let big = bounds(&two, role, |p| p[3] > 127);
            let big = (big.0 - ox, big.1 - oy, big.2 - ox, big.3 - oy);
            for (a, b) in [(small.0, big.0), (small.1, big.1), (small.2, big.2), (small.3, big.3)] {
                assert!((2 * a - b).abs() <= 6, "{role}: {small:?} {big:?}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// row limits, descenders and pinholes

const DESCENDING: [&str; 2] = ["Explore", "Gypsy"];

/// The last rows without and with descenders.
fn row_limits(role: &str) -> (i32, i32) {
    match role {
        "explore" => (108, 114),
        "skip" => (54, 56),
        "info_gather" => (127, 130),
        _ => (128, 131),
    }
}

/// A label alone on an empty frame `scale` times the logical screen.
fn draw_alone(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    text: &str,
    scale: f32,
    renderer: Option<&mut TextRenderer>,
) -> (FrameBuffer, SaveLoadLabelDrawResult) {
    let size = |v: f32| (v * scale) as i32;
    let mut frame = FrameBuffer::new(size(1280.0), size(720.0)).unwrap();
    let (_, _, x, y) = geometry(role);
    let result = draw_selection_label(
        &mut frame, overlay, family(role), role, state, text, x, y, None, renderer,
    )
    .unwrap();
    (frame, result)
}

/// Every painted pixel as screen coordinates.
fn painted(frame: &FrameBuffer) -> Vec<(i32, i32)> {
    (0..frame.width * frame.height)
        .map(|i| (i % frame.width, i / frame.width))
        .filter(|&(x, y)| frame_pixel(frame, x, y)[3] > 0)
        .collect()
}

fn lowest_row(frame: &FrameBuffer) -> i32 {
    painted(frame).iter().map(|p| p.1).max().unwrap()
}

/// Sizes of the gaps, not fully opaque, that the label encloses.
fn enclosed_gaps(frame: &FrameBuffer) -> Vec<usize> {
    let ink = painted(frame);
    let x0 = ink.iter().map(|p| p.0).min().unwrap() - 1;
    let x1 = ink.iter().map(|p| p.0).max().unwrap() + 1;
    let y0 = ink.iter().map(|p| p.1).min().unwrap() - 1;
    let y1 = lowest_row(frame) + 1;
    let mut seen = std::collections::HashSet::new();
    let mut sizes = Vec::new();
    for start in (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))) {
        if frame_pixel(frame, start.0, start.1)[3] == 255 || !seen.insert(start) {
            continue;
        }
        let mut queue = vec![start];
        let (mut next, mut open) = (0, false);
        while let Some(&(x, y)) = queue.get(next) {
            next += 1;
            open |= x == x0 || x == x1 || y == y0 || y == y1;
            for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                let inside = (x0..=x1).contains(&nx) && (y0..=y1).contains(&ny);
                if inside && frame_pixel(frame, nx, ny)[3] < 255 && seen.insert((nx, ny)) {
                    queue.push((nx, ny));
                }
            }
        }
        if !open {
            sizes.push(queue.len());
        }
    }
    sizes
}

/// TrueType fonts to judge descenders with; the bitmap font has none.
fn outline_fonts() -> Vec<Option<TextRenderer>> {
    let mut out: Vec<_> = renderers().into_iter().skip(1).collect();
    out.push(Some(
        TextRenderer::load(&fixture_font("LiberationSans-Bold.ttf"), 12, None).unwrap(),
    ));
    assert!(!out.is_empty(), "no font to test with");
    out
}

#[test]
fn complete_descenders_without_pinholes() {
    // A fill unlike any outline or rim, to tell the glyphs apart.
    let mut overlay = ResolvedUiLabelOverlay::default();
    let styles = &mut overlay.styles;
    for style in [
        &mut styles.selection_action_explore,
        &mut styles.selection_action_skip,
        &mut styles.selection_branch_button,
    ] {
        style.fill = Some([200, 10, 10, 255]);
    }
    let mut fonts = outline_fonts();
    fonts.push(None);
    for renderer in &mut fonts {
        for (role, text) in ROLES.into_iter().flat_map(|r| DESCENDING.map(|t| (r, t))) {
            for scale in [1.0f32, 1.5, 2.0] {
                let mut first = None;
                for &state in states(role) {
                    let (frame, result) =
                        draw_alone(&overlay, role, state, text, scale, renderer.as_mut());
                    let colours = match family(role) {
                        SelectionLabelFamily::Action => {
                            resolve_selection_action_label_style(&overlay, role, state, None)
                        }
                        _ => resolve_selection_branch_label_style(&overlay, role, state, None),
                    };
                    let at = format!("{role}/{state} {text} x{scale}");
                    let rim = i32::from(role == "explore" && matches!(state, "target" | "click"));
                    let width = ((colours.outline_px as f32 * scale).round()
                        + (2.0 * rim as f32 * scale).round()) as i32;
                    // Each solid fill pixel has the full outline around it.
                    let fill: Vec<_> = painted(&frame)
                        .into_iter()
                        .filter(|&(x, y)| {
                            let p = frame_pixel(&frame, x, y);
                            p[3] == 255 && close(p, colours.fill, 0)
                        })
                        .collect();
                    assert!(!fill.is_empty(), "{at}");
                    for &(x, y) in &fill {
                        for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
                            let (ex, ey) = (x + dx * width, y + dy * width);
                            assert!(frame_pixel(&frame, ex, ey)[3] > 200, "{at}: cut ({x},{y})");
                        }
                    }
                    let limit = geometry(role).3 + row_limits(role).1;
                    let last = ((limit + 1) as f32 * scale).round() as i32 - 1;
                    assert!(lowest_row(&frame) <= last, "{at}: below the limit");
                    let largest = (4.0 * scale * scale) as usize;
                    let gaps = enclosed_gaps(&frame);
                    assert!(gaps.iter().all(|&n| n > largest), "{at}: {gaps:?}");
                    // The same size and place in every state.
                    let place = (
                        result.font_height,
                        fill.iter().map(|p| p.1).max(),
                        fill.iter().map(|p| p.0).min(),
                    );
                    let first = *first.get_or_insert(place);
                    assert_eq!(place, first, "{at}");
                }
            }
        }
    }
}

#[test]
fn explore_keeps_its_place_and_only_the_p_descends() {
    let overlay = ResolvedUiLabelOverlay::default();
    let (_, _, ox, oy) = geometry("explore");
    for mut renderer in outline_fonts() {
        for state in ["on", "target"] {
            let (frame, result) =
                draw_alone(&overlay, "explore", state, "Explore", 1.0, renderer.as_mut());
            assert_eq!(result.font_height, 26, "{state}");
            let (no_p, _) =
                draw_alone(&overlay, "explore", state, "Exlore", 1.0, renderer.as_mut());
            assert!(lowest_row(&no_p) <= oy + 108, "{state}");
            let top = |f: &FrameBuffer| painted(f).iter().map(|p| p.1).min().unwrap();
            assert_eq!(top(&frame), top(&no_p), "{state}: raised");
            assert!((oy + 109..=oy + 114).contains(&lowest_row(&frame)), "{state}");
            // Below the base limit there is only the p and its outline.
            let below: Vec<i32> = painted(&frame)
                .into_iter()
                .filter(|p| p.1 > oy + 108)
                .map(|p| p.0 - ox)
                .collect();
            let span = below.iter().max().unwrap() - below.iter().min().unwrap();
            assert!(span < 32, "{state}: {span}");
        }
    }
}

#[test]
fn a_long_descender_raises_then_shrinks_the_label() {
    let (_, _, ox, oy) = geometry("explore");
    for mut renderer in outline_fonts() {
        let (mut raised, mut shrunk) = (false, false);
        for size in 26..=60 {
            let mut overlay = ResolvedUiLabelOverlay::default();
            overlay.styles.selection_action_explore.font_height = Some(size);
            overlay.styles.selection_action_explore.max_width = Some(1000);
            // Rows past the limits where the given centre would put the label:
            // a safe box has no row limits.
            let excess = |height: i32, renderer: &mut Option<TextRenderer>| {
                let mut natural = |text: &str| {
                    let mut o = overlay.clone();
                    o.styles.selection_action_explore.font_height = Some(height);
                    let mut frame = FrameBuffer::new(1280, 720).unwrap();
                    let safe = kaguya_native::ui::Rect::new(ox + 62, oy + 93, 201, 1);
                    draw_selection_label_in_rect(
                        &mut frame, &o, SelectionLabelFamily::Action, "explore", "target", text,
                        safe, None, renderer.as_mut(),
                    )
                    .unwrap();
                    lowest_row(&frame) - oy
                };
                (natural("Explore") - 114).max(natural("Exlore") - 108).max(0)
            };
            let needed = excess(size, &mut renderer);
            let (frame, result) = draw_alone(
                &overlay, "explore", "on", "Explore", 1.0, renderer.as_mut(),
            );
            assert!(lowest_row(&frame) <= oy + 114, "{size}");
            let used = result.font_height;
            if needed <= 3 {
                assert_eq!(used, size);
                raised |= needed > 0;
            } else {
                assert!(used < size && excess(used, &mut renderer) <= 3, "{size}: {used}");
                assert!(excess(used + 1, &mut renderer) > 3, "{size}: {used} is too small");
                shrunk = true;
            }
        }
        assert!(raised && shrunk);
    }
}
