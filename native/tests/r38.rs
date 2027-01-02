#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::persistence::SlotFamily;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::SaveLoadView;
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::system::SaveLoadMode;
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

// ---------------------------------------------------------------------------
// Synthetic clean-room fixture builder (generic geometry only)

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn main_script() -> Vec<u8> {
    let title = cp932("Synthetic Title");
    let title_payload = concat(&[vec![title.len() as u8], title]);
    build_script(
        &[
            set_inst(105, 123),
            instruction(0x15, &title_payload),
            instruction(0x19, &u32le(0x1234)),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn message_fixture() -> MessageBuilder {
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Tester")];
    m.messages = vec![MessageItem::text("Synthetic line")];
    m.commands = vec![(0, vec![0])];
    m
}

struct Fixture {
    dir: PathBuf,
    save_dir: PathBuf,
}

fn write_fixture(tmp: &TempDir, name: &str) -> Fixture {
    let dir = tmp.path.join(name);
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    let rows = vec![vec![[44, 88, 132, 255]; 320]; 180];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &main_script()),
        AssetSpec::new(
            "vrm",
            "save_base.bmp",
            &build_bmp(320, 180, &rows, 24, false, None, 0, b""),
        ),
    ];
    write_game_dir(&dir, &params, &message_fixture(), &assets);
    let save_dir = tmp.path.join(format!("{name}_saves"));
    Fixture { dir, save_dir }
}

fn synthetic_pack() -> UiPack {
    UiPack::from_value(&json!({
        "schema_version": 1,
        "engine_family": "v5.8-new",
        "save_load": {
            "assets": {
                "bases": {"save": "save_base.bmp"}
            }
        },
        "save_load_config": {
            "new_flag_key": "synthetic_new"
        }
    }))
    .unwrap()
}

fn headless_app(fixture: &Fixture, ui_pack: Option<UiPack>) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: false,
            ui_pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app.present_frame().unwrap();
    app
}

fn save_slot_with_title(app: &mut InteractiveApp, slot: u32, title: &str) {
    app.runtime.vm.save_metadata = json!({"title": title, "point_value": null});
    assert!(app.save_slot(slot));
}

fn write_slot_external(app: &mut InteractiveApp, family: SlotFamily, slot: u32, title: &str) {
    app.runtime.vm.save_metadata = json!({"title": title, "point_value": null});
    let InteractiveApp {
        save_store,
        runtime,
        ..
    } = app;
    save_store
        .save_runtime_slot_family_v58(family, runtime, slot, None, None)
        .unwrap();
}

fn write_slot_with_thumbnail(
    app: &mut InteractiveApp,
    family: SlotFamily,
    slot: u32,
    thumb: &FrameBuffer,
) {
    let InteractiveApp {
        save_store,
        runtime,
        ..
    } = app;
    save_store
        .save_runtime_slot_family_v58(family, runtime, slot, Some(thumb), None)
        .unwrap();
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let offset = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.rgba[offset],
        frame.rgba[offset + 1],
        frame.rgba[offset + 2],
        frame.rgba[offset + 3],
    ]
}

#[test]
fn app_v58_slot_entries_cache_shared_across_frames_and_invalidated() {
    let tmp = TempDir::new("r38_cache");
    let fixture = write_fixture(&tmp, "cache");
    let mut app = headless_app(&fixture, Some(synthetic_pack()));
    app.open_system_page(SystemPage::Save, 0);
    let new_key = app.save_load_config_pack().new_flag_key;
    assert_eq!(new_key, "synthetic_new");

    save_slot_with_title(&mut app, 1, "Synthetic One");
    save_slot_with_title(&mut app, 9, "Synthetic Nine");
    app.invalidate_slot_entries_cache();

    // A single v58 scan serves repeated page queries, renders and hit regions.
    let scans_before = app.slot_entries_scan_count();
    let first_page = app.current_save_load_page_entries();
    let scans_after = app.slot_entries_scan_count();
    assert_eq!(scans_after, scans_before + 1, "first v58 read scans once");
    assert_eq!(first_page.len(), 8);
    assert_eq!(first_page[0].slot, 1);
    assert!(first_page[0].exists);
    assert!(first_page[0].is_new, "fresh save sets configured NEW key");
    assert_eq!(
        first_page[0].metadata.as_ref().unwrap().title,
        "Synthetic One"
    );
    assert_eq!(first_page[1].slot, 2);
    assert!(!first_page[1].exists);

    for _ in 0..4 {
        assert_eq!(app.current_save_load_page_entries(), first_page);
    }
    for _ in 0..3 {
        app.present_frame().unwrap();
        assert_eq!(app.last_save_load_hits.len(), 23);
    }
    let _ = app.system_menu_options();
    let _ = app.save_load_selected_slot();
    assert_eq!(
        app.slot_entries_scan_count(),
        scans_after,
        "render/hit-region/page reads must reuse the v58 cache"
    );
    assert!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len()
            >= 1
    );

    // Page navigation slices the cached 400-slot table without rescanning.
    assert_eq!(app.save_load_page_jump(1), 0);
    let second_page = app.current_save_load_page_entries();
    assert_eq!(second_page[0].slot, 9);
    assert!(second_page[0].exists);
    assert_eq!(
        second_page[0].metadata.as_ref().unwrap().title,
        "Synthetic Nine"
    );
    assert_eq!(app.slot_entries_scan_count(), scans_after);
    app.save_load_page_jump(-1);
    assert_eq!(app.current_save_load_page_entries()[0].slot, 1);
    assert_eq!(app.slot_entries_scan_count(), scans_after);

    // Saving a slot clears metadata + thumbnail caches; next read rescans once.
    app.present_frame().unwrap();
    assert!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len()
            >= 1
    );
    save_slot_with_title(&mut app, 2, "Synthetic Two");
    assert_eq!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len(),
        0,
        "saving invalidates cached thumbnails"
    );
    let scans_before_save_read = app.slot_entries_scan_count();
    let after_save = app.current_save_load_page_entries();
    assert_eq!(app.slot_entries_scan_count(), scans_before_save_read + 1);
    assert!(after_save[1].exists);
    assert!(after_save[1].is_new);
    assert_eq!(
        after_save[1].metadata.as_ref().unwrap().title,
        "Synthetic Two"
    );

    // Deleting clears metadata + thumbnail caches; next read sees the removal.
    app.present_frame().unwrap();
    assert!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len()
            >= 1
    );
    assert!(app.delete_slot(2));
    assert_eq!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len(),
        0,
        "deleting invalidates cached thumbnails"
    );
    let scans_before_delete_read = app.slot_entries_scan_count();
    let after_delete = app.current_save_load_page_entries();
    assert_eq!(
        app.slot_entries_scan_count(),
        scans_before_delete_read + 1
    );
    assert!(!after_delete[1].exists);

    // External writes/flag changes stay invisible until refresh; refresh clears
    // both legacy and v58 caches (including thumbnails).
    app.present_frame().unwrap();
    write_slot_external(&mut app, SlotFamily::Normal, 17, "Synthetic Seventeen");
    app.save_store
        .set_slot_metadata_flag_v58(SlotFamily::Normal, 1, &new_key, false)
        .unwrap();
    let stale_page = app.current_save_load_page_entries();
    assert!(stale_page[0].is_new, "cached NEW flag until refresh");
    app.refresh_slot_entries_cache();
    assert_eq!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len(),
        0,
        "refresh invalidates cached thumbnails"
    );
    let scans_after_refresh = app.slot_entries_scan_count();
    let refreshed = app.current_save_load_page_entries();
    assert_eq!(
        app.slot_entries_scan_count(),
        scans_after_refresh + 1,
        "refresh clears v58 cache and next read scans once"
    );
    assert!(!refreshed[0].is_new, "refresh picks up NEW flag changes");

    // Distinct configured flag keys get distinct cache entries.
    app.save_load_screen
        .as_mut()
        .unwrap()
        .config
        .new_flag_key = "other_new_key".into();
    let scans_other_key = app.slot_entries_scan_count();
    let _ = app.current_save_load_page_entries();
    assert_eq!(app.slot_entries_scan_count(), scans_other_key + 1);
    app.save_load_screen
        .as_mut()
        .unwrap()
        .config
        .new_flag_key = new_key.clone();
    let scans_cached_key = app.slot_entries_scan_count();
    let _ = app.current_save_load_page_entries();
    assert_eq!(
        app.slot_entries_scan_count(),
        scans_cached_key,
        "original NEW key cache entry is still reused"
    );

    assert_eq!(app.save_load_page_jump(1), 0);
    assert_eq!(app.save_load_page_jump(1), 0);
    let page_three = app.current_save_load_page_entries();
    assert_eq!(page_three[0].slot, 17);
    assert!(page_three[0].exists);
    assert_eq!(
        page_three[0].metadata.as_ref().unwrap().title,
        "Synthetic Seventeen"
    );
    app.close();
}

#[test]
fn save_load_screen_shared_image_caches_and_thumbnail_invalidation() {
    let tmp = TempDir::new("r38_screen");
    let fixture = write_fixture(&tmp, "screen");
    let mut app = headless_app(&fixture, Some(synthetic_pack()));
    app.open_system_page(SystemPage::Save, 0);

    let InteractiveApp {
        runtime,
        save_load_screen,
        ..
    } = &mut app;
    let game = runtime.game();
    let screen = save_load_screen.as_mut().unwrap();

    let asset1 = screen
        .cached_asset_image(game, "base.save")
        .expect("synthetic base asset decodes");
    let asset2 = screen
        .cached_asset_image(game, "base.save")
        .expect("cached base asset");
    assert!(Rc::ptr_eq(&asset1, &asset2), "asset cache returns shared handle");
    assert_eq!(screen.asset_cache_len(), 1);

    let view = SaveLoadView {
        mode: SaveLoadMode::Save,
        ..SaveLoadView::default()
    };
    let mut frame1 = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let mut frame2 = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits1 = screen.render(game, &mut frame1, None, &view);
    let hits2 = screen.render(game, &mut frame2, None, &view);
    assert_eq!(frame1.rgba, frame2.rgba, "repeated frames match");
    assert_eq!(
        hits1.iter().map(|h| h.index).collect::<Vec<_>>(),
        hits2.iter().map(|h| h.index).collect::<Vec<_>>()
    );
    assert_eq!(frame_pixel(&frame1, 4, 4), [44, 88, 132, 255]);
    assert_eq!(screen.asset_cache_len(), 1);
    let asset3 = screen
        .cached_asset_image(game, "base.save")
        .expect("asset still cached");
    assert!(Rc::ptr_eq(&asset1, &asset3));

    // Thumbnail records are shared per path and invalidated explicitly on overwrite.
    fs::create_dir_all(&fixture.save_dir).unwrap();
    let thumb_path = fixture.save_dir.join("direct_thumb.png");
    let color_a = [12, 200, 80, 255];
    let color_b = [220, 40, 160, 255];
    let color_c = [90, 180, 250, 255];
    FrameBuffer::new_with_clear(64, 36, color_a)
        .unwrap()
        .to_png(&thumb_path)
        .unwrap();
    let thumb1 = screen.cached_thumbnail(&thumb_path).unwrap();
    let thumb2 = screen.cached_thumbnail(&thumb_path).unwrap();
    assert!(Rc::ptr_eq(&thumb1, &thumb2));
    assert_eq!(screen.thumbnail_cache_len(), 1);
    assert_eq!(&thumb1.rgba[0..4], &color_a);

    FrameBuffer::new_with_clear(64, 36, color_b)
        .unwrap()
        .to_png(&thumb_path)
        .unwrap();
    let stale = screen.cached_thumbnail(&thumb_path).unwrap();
    assert!(Rc::ptr_eq(&thumb1, &stale), "path-keyed cache until invalidated");
    screen.invalidate_thumbnail_cache();
    assert_eq!(screen.thumbnail_cache_len(), 0);
    assert_eq!(
        screen.asset_cache_len(),
        1,
        "thumbnail invalidation keeps static pack assets"
    );
    let asset_after_thumb_clear = screen
        .cached_asset_image(game, "base.save")
        .expect("asset still cached");
    assert!(Rc::ptr_eq(&asset1, &asset_after_thumb_clear));

    let fresh = screen.cached_thumbnail(&thumb_path).unwrap();
    assert!(!Rc::ptr_eq(&thumb1, &fresh));
    assert_eq!(&fresh.rgba[0..4], &color_b);

    // Deleted thumbnails are negatively cached, and invalidation retries.
    fs::remove_file(&thumb_path).unwrap();
    screen.invalidate_thumbnail_cache();
    assert!(screen.cached_thumbnail(&thumb_path).is_none());
    assert_eq!(screen.thumbnail_cache_len(), 1);
    FrameBuffer::new_with_clear(64, 36, color_c)
        .unwrap()
        .to_png(&thumb_path)
        .unwrap();
    assert!(
        screen.cached_thumbnail(&thumb_path).is_none(),
        "missing thumbnail remains cached until invalidated"
    );
    screen.invalidate_thumbnail_cache();
    let fresh2 = screen.cached_thumbnail(&thumb_path).unwrap();
    assert_eq!(&fresh2.rgba[0..4], &color_c);

    // App invalidation after overwriting the same slot path shows the new
    // thumbnail; app save/delete clear thumbnail cache entries.
    app.open_system_page(SystemPage::Save, 0);
    let thumb_a = FrameBuffer::new_with_clear(64, 36, [220, 40, 60, 255]).unwrap();
    write_slot_with_thumbnail(&mut app, SlotFamily::Normal, 1, &thumb_a);
    app.invalidate_slot_entries_cache();
    app.present_frame().unwrap();
    assert_eq!(
        frame_pixel(app.last_frame.as_ref().unwrap(), 300, 300),
        [220, 40, 60, 255]
    );

    let thumb_b = FrameBuffer::new_with_clear(64, 36, [30, 200, 80, 255]).unwrap();
    write_slot_with_thumbnail(&mut app, SlotFamily::Normal, 1, &thumb_b);
    app.invalidate_slot_entries_cache();
    assert_eq!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len(),
        0
    );
    app.present_frame().unwrap();
    assert_eq!(
        frame_pixel(app.last_frame.as_ref().unwrap(), 300, 300),
        [30, 200, 80, 255],
        "overwritten slot thumbnail replaces stale cached image"
    );

    assert!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len()
            >= 1
    );
    app.runtime.vm.save_metadata = json!({"title": "Synthetic Saved", "point_value": null});
    assert!(app.save_slot(1));
    assert_eq!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len(),
        0,
        "app save clears thumbnail cache"
    );
    app.present_frame().unwrap();
    assert!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len()
            >= 1
    );
    assert!(app.delete_slot(1));
    assert_eq!(
        app.save_load_screen
            .as_ref()
            .unwrap()
            .thumbnail_cache_len(),
        0,
        "app delete clears thumbnail cache"
    );
    assert!(!app.current_save_load_page_entries()[0].exists);
    app.close();
}
