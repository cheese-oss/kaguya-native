//! The newer generation's (v5.8) save/load screen renders and clicks as it did
//! before the older screen was added. The expected digests were produced by
//! running this file against the code from before that change.

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;

use common::*;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::{
    SaveLoadDialogKind, SaveLoadScreen, SaveLoadSlotView, SaveLoadView,
};
use kaguya_native::system::{SaveLoadMode, SaveLoadTab};
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

fn fnv(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn views() -> Vec<SaveLoadView> {
    let slots: Vec<SaveLoadSlotView> = (1..=8)
        .map(|slot| {
            let mut view = SaveLoadSlotView::empty(slot);
            if slot % 3 != 0 {
                view.exists = true;
                view.title = format!("Invented {slot}");
                view.comment = "two\nlines of an invented caption".into();
                view.date = "31/01/02\r\n   03:45".into();
                view.is_new = slot == 2;
            }
            view
        })
        .collect();
    let base = |mode, tab| SaveLoadView {
        mode,
        tab,
        page: 1,
        page_count: 50,
        selected: 1,
        slots: slots.clone(),
        ..SaveLoadView::default()
    };
    let mut out = Vec::new();
    for mode in [SaveLoadMode::Save, SaveLoadMode::Load] {
        for tab in [SaveLoadTab::Normal, SaveLoadTab::Quick, SaveLoadTab::Auto] {
            out.push(base(mode, tab));
        }
        let mut hover = base(mode, SaveLoadTab::Normal);
        hover.hover = Some(42);
        hover.pressed = Some(31);
        out.push(hover);
    }
    for dialog in [
        SaveLoadDialogKind::SaveConfirm,
        SaveLoadDialogKind::OverwriteConfirm,
        SaveLoadDialogKind::LoadConfirm,
        SaveLoadDialogKind::QuickLoadConfirm,
        SaveLoadDialogKind::DeleteSlot { slot: 10 },
        SaveLoadDialogKind::DeletePage,
        SaveLoadDialogKind::DeleteQuickAll,
        SaveLoadDialogKind::DeleteAutoAll,
        SaveLoadDialogKind::TitleConfirm,
        SaveLoadDialogKind::Error {
            message: "Invented failure".into(),
        },
    ] {
        let mut view = base(SaveLoadMode::Load, SaveLoadTab::Normal);
        view.dialog = Some(dialog);
        view.dialog_slot = Some(slots[0].clone());
        view.pending_slot = 10;
        out.push(view);
    }
    out
}

fn digests(pack: Option<UiPack>) -> (u64, u64) {
    let tmp = TempDir::new("v58_unchanged");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    let rows = vec![vec![[44, 88, 132, 255]; 64]; 36];
    let script = build_script(&[instruction(0x04, b"")], 3, None, &[], b"");
    write_game_dir(
        &tmp.path,
        &params,
        &MessageBuilder::default(),
        &[
            AssetSpec::new("scr", "main.scr", &script),
            AssetSpec::new(
                "vrm",
                "save_base.bmp",
                &build_bmp(64, 36, &rows, 24, false, None, 0, b""),
            ),
        ],
    );
    let runtime = HeadlessRuntime::from_game_dir(
        &tmp.path,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let mut screen = SaveLoadScreen::build(runtime.game(), pack.as_ref());
    let (mut pixels, mut areas) = (0xcbf2_9ce4_8422_2325u64, 0xcbf2_9ce4_8422_2325u64);
    for view in views() {
        for (width, height) in [(1280, 720), (640, 360)] {
            let mut frame = FrameBuffer::new(width, height).unwrap();
            let hits = screen.render(runtime.game(), &mut frame, None, &view);
            fnv(&mut pixels, &frame.rgba);
            for hit in hits.iter().chain(&screen.hit_regions(&view, width, height)) {
                let r = hit.rect;
                let line = format!(
                    "{} {} {} {} {} {};",
                    hit.index, hit.label, r.x, r.y, r.width, r.height
                );
                fnv(&mut areas, line.as_bytes());
            }
        }
    }
    (pixels, areas)
}

#[test]
fn newer_screen_without_a_pack_is_unchanged() {
    assert_eq!(digests(None), NO_PACK);
}

#[test]
fn newer_screen_with_a_pack_is_unchanged() {
    let pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "save_load": {
            "layout": {"version": "v5.8", "slot_count": 8, "rows": 2, "columns": 4},
            "assets": {"bases": {"save": "save_base.bmp"}}
        }
    }))
    .unwrap();
    assert_eq!(digests(Some(pack)), WITH_PACK);
}

const NO_PACK: (u64, u64) = (14978879285213868568, 12607272914265601589);
const WITH_PACK: (u64, u64) = (17173296661783797932, 12607272914265601589);

#[test]
fn a_layout_for_the_older_generation_does_not_change_the_newer_screen() {
    let pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "save_load": {"layout": {"version": "v5.7", "slot_count": 6, "columns": 3, "rows": 2}}
    }))
    .unwrap();
    assert_eq!(digests(Some(pack)), NO_PACK);
}
