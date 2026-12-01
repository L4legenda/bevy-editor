use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);
#[path = "photo_selection_tests.rs"]
mod selection;

#[test]
fn bucket_replaces_antialiased_stroke_without_repainting_neighboring_colors() {
    let fixture = Fixture::new();
    image::RgbaImage::from_fn(16, 8, |x, _| {
        let c = match x {
            4 | 9 => [192; 3],
            5 | 8 => [64; 3],
            6 | 7 => [0; 3],
            12.. => [210, 50, 30],
            _ => [255; 3],
        };
        image::Rgba([c[0], c[1], c[2], 255])
    })
    .save(&fixture.0)
    .unwrap();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let before = doc.composite().pixels;
    assert!(doc.fill(6, 4, [1.0; 4]).unwrap());
    let filled = doc.composite();
    for row in filled.pixels.chunks_exact(16 * 4) {
        assert!(row[..12 * 4].iter().all(|&value| value == 255), "{row:?}");
        assert_eq!(&row[12 * 4..], &before[12 * 4..16 * 4]);
    }
    doc.undo();
    assert_eq!(doc.composite().pixels, before);
    assert!(!doc.can_undo());
}

#[test]
fn animation_frames_keep_their_own_pixels_and_history() {
    let fixture = Fixture::new();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 10, 10, 255]))
        .save(&fixture.0)
        .unwrap();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let first = doc.composite().pixels;
    let blank = doc.blank_frame("Кадр 2");
    let parked = doc.swap_frame(blank);
    assert!(doc.composite().pixels.chunks_exact(4).all(|p| p[3] == 0));
    assert_eq!(doc.document.id, parked.snapshot.document.id);
    assert!(doc.fill(1, 1, [0.0, 0.0, 1.0, 1.0]).unwrap());
    let second = doc.composite().pixels;
    assert!(doc.can_undo());
    let parked = doc.swap_frame(parked);
    assert_eq!(doc.composite().pixels, first);
    assert!(!doc.can_undo());
    let copy = doc.frame_copy();
    assert_ne!(copy.revision(), doc.revision);
    doc.swap_frame(parked);
    assert_eq!(doc.composite().pixels, second);
    doc.undo();
    assert!(doc.composite().pixels.chunks_exact(4).all(|p| p[3] == 0));
}

#[test]
fn animation_frames_roundtrip_in_one_pcraft_and_share_identical_tiles() {
    let fixture = Fixture::new();
    image::RgbaImage::from_fn(300, 300, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 90, 255]))
        .save(&fixture.0)
        .unwrap();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let first = doc.composite().pixels;
    let copy = doc.frame_copy();
    let copy_doc = copy.document().clone();
    assert!(doc.fill(0, 0, [0.0, 0.0, 1.0, 1.0]).unwrap());
    let edited = doc.composite().pixels;
    let frames = vec![copy_doc.clone(), copy_doc, doc.document.clone()];
    let tiles = |bytes: &[u8]| {
        photocraft_format::zip::ZipReader::new(bytes)
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.name.starts_with("tiles/"))
            .count()
    };
    save_frames(&fixture.0, &frames[..1], None, false).unwrap();
    let still = tiles(&std::fs::read(sidecar(&fixture.0)).unwrap());
    save_frames(&fixture.0, &frames[..2], Some(Timing { fps: 8, current: 1 }), false).unwrap();
    let doubled = tiles(&std::fs::read(sidecar(&fixture.0)).unwrap());
    assert_eq!(still, doubled, "an identical frame adds no tiles");
    save_frames(&fixture.0, &frames, Some(Timing { fps: 8, current: 2 }), false).unwrap();
    let bytes = std::fs::read(sidecar(&fixture.0)).unwrap();
    // The edited frame's new tiles go to a pack, not to separate entries.
    assert_eq!(tiles(&bytes), still);
    let archive = photocraft_format::zip::ZipReader::new(&bytes).unwrap();
    assert!(archive.find("animation/pack-1.bin").is_some());
    assert!(archive.find("animation/pack-2.bin").is_none());
    // An unchanged first frame keeps the source file and the embedded full composite.
    let source = std::fs::read(&fixture.0).unwrap();
    let full = photocraft_format::read_full_composite(&bytes).unwrap().unwrap();
    std::fs::write(&fixture.0, b"left alone").unwrap();
    save_frames(&fixture.0, &frames, Some(Timing { fps: 8, current: 2 }), true).unwrap();
    assert_eq!(std::fs::read(&fixture.0).unwrap(), b"left alone");
    std::fs::write(&fixture.0, &source).unwrap();
    let bytes = std::fs::read(sidecar(&fixture.0)).unwrap();
    assert_eq!(photocraft_format::read_full_composite(&bytes).unwrap().unwrap(), full);
    // Readers without animation support see the first frame.
    let plain = photocraft_format::load_from_bytes(&bytes).unwrap();
    assert_eq!(composite(&plain).pixels, first);
    let (mut loaded, frames) = PhotoDocument::load_with_frames(&fixture.0, None).unwrap();
    let frames = frames.unwrap();
    assert_eq!(frames.timing, Timing { fps: 8, current: 2 });
    assert_eq!(frames.extra.len(), 2);
    assert_eq!(loaded.composite().pixels, first);
    assert_eq!(composite(&frames.extra[1]).pixels, edited);
    // Identical frames load as one shared, copy-on-write copy of each tile.
    let raster = |doc: &Document| match &doc.layers[0].content {
        LayerContent::Raster(surface) => surface.tile(photocraft_geom::TileCoord::new(0, 0)).unwrap().clone(),
        _ => panic!("raster layer"),
    };
    assert!(std::sync::Arc::ptr_eq(&raster(&loaded.document), &raster(&frames.extra[0])));
    let parked = loaded.parked_frame(frames.extra[1].clone());
    assert!(!parked.dirty());
    assert_eq!(parked.document().id, loaded.document.id);
}

#[test]
fn animation_packs_split_by_object_count_and_load_back() {
    let fixture = Fixture::new();
    image::RgbaImage::from_fn(600, 600, |x, y| image::Rgba([(x % 251) as u8, (y % 241) as u8, 30, 255]))
        .save(&fixture.0)
        .unwrap();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let mut frames = vec![doc.document.clone()];
    let mut expected = vec![doc.composite().pixels];
    for (index, color) in [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]
        .into_iter()
        .enumerate()
    {
        assert!(doc.fill(index as i32 * 7, 3, color).unwrap());
        frames.push(doc.document.clone());
        expected.push(doc.composite().pixels);
    }
    let mut first = frames[0].clone();
    first.name = fixture.0.file_name().unwrap().to_string_lossy().into_owned();
    let bytes = animation::pack_with(
        &first,
        &frames[1..],
        Some(Timing { fps: 24, current: 0 }),
        Default::default(),
        None,
        animation::PackLimits { bytes: 1 << 30, objects: 1 },
    )
    .unwrap();
    let archive = photocraft_format::zip::ZipReader::new(&bytes).unwrap();
    let packs = archive
        .entries
        .iter()
        .filter(|e| e.name.ends_with(".bin"))
        .count();
    assert!(packs >= 3, "small limits split the objects into several packs: {packs}");
    std::fs::write(sidecar(&fixture.0), &bytes).unwrap();
    let (loaded, extra) = PhotoDocument::load_with_frames(&fixture.0, None).unwrap();
    let extra = extra.unwrap();
    assert_eq!(loaded.composite().pixels, expected[0]);
    assert_eq!(extra.extra.len(), 3);
    for (frame, pixels) in extra.extra.iter().zip(&expected[1..]) {
        assert_eq!(&composite(frame).pixels, pixels);
    }
}

#[test]
fn a_second_save_reuses_verified_objects_and_recompresses_damaged_ones() {
    let fixture = Fixture::new();
    image::RgbaImage::from_fn(520, 520, |x, y| image::Rgba([(x * 7 % 256) as u8, (y * 13 % 256) as u8, ((x ^ y) % 256) as u8, 255]))
        .save(&fixture.0)
        .unwrap();
    let doc = PhotoDocument::load(&fixture.0).unwrap();
    let opts = photocraft_format::SaveOptions::default();
    let (previous, first) = photocraft_format::PcraftWriter::new().save_zip(&doc.document, &opts).unwrap();
    assert!(first.tiles_written > 1);
    let archive = photocraft_format::zip::ZipReader::new(&previous).unwrap();
    let lookup = |path: &str| archive.read_by_name(path, usize::MAX).ok();
    let (_, again) = photocraft_format::PcraftWriter::new()
        .save_zip_reusing(&doc.document, &opts, &lookup)
        .unwrap();
    assert_eq!((again.tiles_written, again.tiles_reused), (0, first.tiles_written));
    // Bytes that do not decode to the object's content are never copied.
    let damaged = |path: &str| {
        let mut data = archive.read_by_name(path, usize::MAX).ok()?;
        if path.starts_with("tiles/") {
            let middle = data.len() / 2;
            data[middle] ^= 0x55;
        }
        Some(data)
    };
    let (bytes, repaired) = photocraft_format::PcraftWriter::new()
        .save_zip_reusing(&doc.document, &opts, &damaged)
        .unwrap();
    assert_eq!(repaired.tiles_written, first.tiles_written);
    let reloaded = photocraft_format::load_from_bytes(&bytes).unwrap();
    assert_eq!(composite(&reloaded).pixels, doc.composite().pixels);
}

#[test]
#[ignore = "timing report: cargo test --release --lib animation_save_timing -- --ignored --nocapture"]
fn animation_save_timing() {
    let fixture = Fixture::new();
    image::RgbaImage::from_fn(2048, 2048, |x, y| {
        let n = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 7;
        image::Rgba([n as u8, (n >> 8) as u8, (x / 8) as u8, 255])
    })
    .save(&fixture.0)
    .unwrap();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let mut frames = vec![doc.document.clone()];
    for index in 0..23 {
        assert!(doc.fill(index * 80, index * 80, [1.0, 0.0, 0.0, 1.0]).unwrap());
        frames.push(doc.document.clone());
    }
    let timing = Some(Timing { fps: 12, current: 0 });
    let started = std::time::Instant::now();
    save_frames(&fixture.0, &frames, timing, false).unwrap();
    let cold = started.elapsed();
    let started = std::time::Instant::now();
    save_frames(&fixture.0, &frames, timing, false).unwrap();
    let warm = started.elapsed();
    let started = std::time::Instant::now();
    save_frames(&fixture.0, &frames, timing, true).unwrap();
    let kept = started.elapsed();
    let size = std::fs::metadata(sidecar(&fixture.0)).unwrap().len();
    let started = std::time::Instant::now();
    let (_, loaded) = PhotoDocument::load_with_frames(&fixture.0, None).unwrap();
    let load = started.elapsed();
    assert_eq!(loaded.unwrap().extra.len(), 23);
    println!("24 frames 2048²: first save {cold:?}, repeat save {warm:?}, repeat save with first frame unchanged {kept:?}, load {load:?}, .pcraft {} KiB", size / 1024);
}

#[test]
fn shared_layer_libraries_preserve_pattern_pixels_styles_and_effect_defaults() {
    let fixture = Fixture::new();
    let mut source = PhotoDocument::load(&fixture.0).unwrap();
    let revision = source.revision;
    source
        .layer_command("edit.definePattern", json!({"name":"Мой узор"}))
        .unwrap();
    source
        .layer_command(
            "layer.layerStyle.makeDefault",
            json!({"kind":"dropShadow","params":{"opacity":37.25,"size":19}}),
        )
        .unwrap();
    assert_eq!(
        source.revision, revision,
        "Library edits must not dirty the image"
    );
    source
        .layer_command(
            "layer.layerStyle.stroke",
            json!({"size":3,"color":"#ff0000"}),
        )
        .unwrap();
    source
        .layer_command("style.presets.new", json!({"name":"Моя обводка"}))
        .unwrap();
    let libraries = source.libraries();
    let path = fixture.0.with_file_name("layer-libraries.pcraft");
    libraries.save(&path).unwrap();
    let restored = LayerLibraries::load(&path).unwrap();
    let pattern = restored
        .patterns
        .items
        .iter()
        .find(|p| p.name == "Мой узор")
        .unwrap();
    let original = libraries
        .patterns
        .items
        .iter()
        .find(|p| p.id == pattern.id)
        .unwrap();
    assert_eq!(pattern.surface, original.surface);
    assert_eq!((pattern.width, pattern.height), (48, 32));
    let target_fixture = Fixture::new();
    let mut target = PhotoDocument::load(&target_fixture.0).unwrap();
    target.set_libraries(&restored);
    assert_eq!(target.effect_defaults("dropShadow")["opacity"], 37.25);
    assert_eq!(target.effect_defaults("dropShadow")["size"], 19);
    assert!(
        target
            .library_options("pattern", "layer.newFillLayer.pattern")
            .unwrap()
            .contains(&json!("Мой узор"))
    );
    target
        .layer_command("style.presets.apply", json!({"preset":"Моя обводка"}))
        .unwrap();
    assert_eq!(
        target.active_layer().unwrap().effects.items,
        source.active_layer().unwrap().effects.items
    );
    target
        .layer_command("layer.newFillLayer.pattern", json!({"pattern":"Мой узор"}))
        .unwrap();
    assert_eq!(
        target
            .document
            .patterns
            .iter()
            .find(|p| p.id == pattern.id)
            .unwrap()
            .surface,
        pattern.surface
    );
    assert_eq!(target.composite().pixels[3], 255);
}

#[test]
fn nested_layers_masks_and_effects_share_paint_history_and_roundtrip() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    doc.add_layer();
    doc.fill(0, 0, [1.0, 0.0, 0.0, 1.0]).unwrap();
    let red = doc.active_id().unwrap();
    doc.layer_command("layer.layerMask.hideAll", json!({}))
        .unwrap();
    assert_eq!(&doc.composite().pixels[..4], &[30, 60, 90, 255]);
    doc.mask_target = true;
    let original = doc.paint_surface().unwrap().clone();
    doc.checkpoint();
    doc.paint(
        &original,
        &BrushSettings {
            size: 12.0,
            color: [1.0; 4],
            ..Default::default()
        },
        &[StrokePoint::new(20.0, 16.0, 1.0)],
    );
    assert_eq!(
        &doc.composite().pixels[(16 * 48 + 20) * 4..(16 * 48 + 20) * 4 + 4],
        &[255, 0, 0, 255]
    );
    doc.undo();
    assert_eq!(&doc.composite().pixels[..4], &[30, 60, 90, 255]);
    doc.redo();
    doc.add_layer();
    let top = doc.active;
    doc.select(1, false, false);
    doc.select(top, true, false);
    doc.layer_command("layer.groupLayers", json!({})).unwrap();
    assert_eq!(doc.document.layers.len(), 2);
    assert_eq!(doc.active_layer().unwrap().children().unwrap().len(), 2);
    assert!(doc.document.layer(red).unwrap().mask.is_some());
    doc.layer_command(
        "layer.layerStyle.stroke",
        json!({"size":2,"color":"#ffffff"}),
    )
    .unwrap();
    let expected = doc.composite().pixels;
    save(&fixture.0, &doc.document).unwrap();
    let reopened = PhotoDocument::load(&fixture.0).unwrap();
    assert_eq!(reopened.document.layer_count(), 4);
    assert_eq!(reopened.composite().pixels, expected);
    doc.undo();
    assert!(doc.active_layer().unwrap().effects.items.is_empty());
    doc.undo();
    assert_eq!(doc.document.layers.len(), 3);
}

#[test]
fn smart_contents_return_to_parent_as_one_undoable_edit() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    doc.layer_command("layer.smartObjects.convertToSmartObject", json!({}))
        .unwrap();
    let parent = doc.document.id;
    let before = doc.composite().pixels;
    doc.layer_command("layer.smartObjects.editContents", json!({}))
        .unwrap();
    assert!(doc.editing_smart());
    assert_ne!(doc.document.id, parent);
    doc.fill(2, 2, [1.0, 0.0, 0.0, 1.0]).unwrap();
    doc.finish_smart().unwrap();
    assert!(!doc.editing_smart());
    assert_eq!(doc.document.id, parent);
    assert_ne!(doc.composite().pixels, before);
    doc.undo();
    assert_eq!(doc.composite().pixels, before);
    doc.redo();
    assert_eq!(&doc.composite().pixels[..4], &[255, 0, 0, 255]);
}

#[test]
fn moving_a_group_keeps_mask_alignment_and_one_history_step() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    doc.layer_command("layer.groupLayers", json!({})).unwrap();
    let before = doc.composite().pixels;
    let mut original = doc.begin_move();
    doc.translate_live(&mut original, 4, 0).unwrap();
    doc.translate_live(&mut original, 8, 0).unwrap();
    assert_eq!(doc.composite().pixels[3], 0);
    doc.undo();
    assert_eq!(doc.composite().pixels, before);
    assert!(doc.active_layer().unwrap().is_group());
}

#[test]
fn moving_back_to_origin_and_cancel_preserve_full_undo_and_redo_history() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    for i in 0..HISTORY {
        doc.layer_command(
            "layer.renameLayer",
            json!({"name": format!("Название {i}")}),
        )
        .unwrap();
    }
    let revisions = doc.undo.iter().map(|s| s.revision).collect::<Vec<_>>();
    let before = doc.composite().pixels;
    let mut movement = doc.begin_move();
    doc.translate_live(&mut movement, 4, 0).unwrap();
    doc.translate_live(&mut movement, 0, 0).unwrap();
    assert_eq!(
        doc.undo.iter().map(|s| s.revision).collect::<Vec<_>>(),
        revisions
    );
    doc.translate_live(&mut movement, 8, 0).unwrap();
    doc.translate_live(&mut movement, 0, 0).unwrap();
    doc.translate_live(&mut movement, 3, 0).unwrap();
    doc.cancel_move(&mut movement);
    assert_eq!(
        doc.undo.iter().map(|s| s.revision).collect::<Vec<_>>(),
        revisions
    );
    assert_eq!(doc.composite().pixels, before);
    doc.undo();
    let redo = doc.redo.len();
    let revision = doc.revision;
    let mut movement = doc.begin_move();
    doc.translate_live(&mut movement, 7, 0).unwrap();
    doc.cancel_move(&mut movement);
    assert_eq!(doc.revision, revision);
    assert_eq!(doc.redo.len(), redo);
    doc.redo();
    assert_eq!(
        doc.document.layers[0].name,
        format!("Название {}", HISTORY - 1)
    );
}

#[test]
fn mask_preview_is_view_state_and_never_changes_exported_pixels() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    doc.layer_command("layer.layerMask.hideAll", json!({}))
        .unwrap();
    doc.saved_revision = doc.revision;
    let before = doc.composite().pixels;
    let revision = doc.revision;
    doc.layer_command("view.layerMask", json!({"mode":"gray"}))
        .unwrap();
    assert!(!doc.dirty());
    assert_eq!(doc.revision, revision);
    assert!(doc.mask_target);
    assert_eq!(&doc.preview().pixels[..4], &[0, 0, 0, 255]);
    assert_eq!(doc.composite().pixels, before);
    save(&fixture.0, &doc.document).unwrap();
    assert_eq!(
        image::open(&fixture.0).unwrap().into_rgba8().as_raw(),
        &before
    );
    doc.layer_command("view.layerMask", json!({"mode":"off"}))
        .unwrap();
    assert_eq!(doc.preview().pixels, before);
    doc.layer_command("view.layerMask", json!({"mode":"gray"}))
        .unwrap();
    doc.select(doc.active, false, false);
    assert!(!doc.mask_target);
    doc.layer_command("layer.layerMask.edit", json!({"density":75}))
        .unwrap();
    assert!(
        doc.mask_view.is_none(),
        "A later command must not restore a dismissed mask preview"
    );
    assert!(!doc.mask_target);
}

#[test]
fn every_layer_blend_and_effect_family_survives_native_save() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    doc.add_layer();
    doc.fill(0, 0, [0.9, 0.4, 0.1, 0.8]).unwrap();
    for blend in photocraft_color::BlendMode::layer_modes() {
        doc.layer_command("layer.setProps", json!({"blend":blend.label()}))
            .unwrap();
        assert_eq!(doc.composite().pixels.len(), 48 * 32 * 4);
    }
    for kind in [
        "dropShadow",
        "innerShadow",
        "outerGlow",
        "innerGlow",
        "stroke",
        "colorOverlay",
        "gradientOverlay",
        "patternOverlay",
        "bevelEmboss",
        "satin",
    ] {
        doc.layer_command(&format!("layer.layerStyle.{kind}"), json!({}))
            .unwrap();
    }
    assert_eq!(doc.active_layer().unwrap().effects.items.len(), 10);
    save(&fixture.0, &doc.document).unwrap();
    let reopened = PhotoDocument::load(&fixture.0).unwrap();
    assert_eq!(
        reopened.document.layers.last().unwrap().effects.items.len(),
        10
    );
    assert_eq!(reopened.composite().pixels, doc.composite().pixels);
}

#[test]
fn smart_filter_mask_paint_refreshes_cache_and_undo_restores_the_filtered_image() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let unfiltered = doc.composite().pixels;
    doc.layer_command("filter.other.highPass", json!({"radius":2}))
        .unwrap();
    let filtered = doc.composite().pixels;
    assert_ne!(filtered, unfiltered);
    doc.ensure_filter_mask().unwrap();
    doc.layer_command("view.layerMask", json!({"mask":"filter","mode":"gray"}))
        .unwrap();
    doc.layer_command("view.layerMask", json!({"mask":"filter","mode":"off"}))
        .unwrap();
    assert!(
        doc.mask_target && doc.filter_target,
        "Dismissing grayscale preview keeps the filter mask selected for painting"
    );
    let original = doc
        .paint_surface()
        .expect("Smart filters have an editable white mask")
        .clone();
    let brush = BrushSettings {
        size: 16.0,
        hardness: 1.0,
        color: [0.0, 0.0, 0.0, 1.0],
        ..Default::default()
    };
    let mut renderer = photocraft_paint::StrokeRenderer::new(&brush, Some(original.format()), 1.0)
        .with_clip(doc.document.bounds());
    doc.checkpoint();
    doc.take_damage();
    let mut tail = Rect::EMPTY;
    doc.paint_live(
        &original,
        &mut renderer,
        &[StrokePoint::new(20.0, 16.0, 1.0)],
        &mut tail,
        true,
    )
    .unwrap();
    let center = (16 * 48 + 20) * 4;
    assert_eq!(
        &doc.composite().pixels[center..center + 4],
        &unfiltered[center..center + 4]
    );
    assert!(
        doc.take_damage().is_none(),
        "A changed filter mask invalidates the full filtered cache"
    );
    doc.undo();
    assert_eq!(doc.composite().pixels, filtered);
    doc.redo();
    assert_eq!(
        &doc.composite().pixels[center..center + 4],
        &unfiltered[center..center + 4]
    );
    doc.layer_command(
        "editor.filterMaskOptions",
        json!({"density":50,"feather":2}),
    )
    .unwrap();
    let LayerContent::Smart(smart) = &doc.active_layer().unwrap().content else {
        panic!("smart layer")
    };
    assert_eq!(smart.filter_mask.as_ref().unwrap().density, 0.5);
    assert_eq!(smart.filter_mask.as_ref().unwrap().feather, 2.0);
    doc.undo();
    assert_eq!(
        &doc.composite().pixels[center..center + 4],
        &unfiltered[center..center + 4]
    );
}

#[test]
fn cross_document_paste_keeps_nested_masks_and_remaps_link_groups() {
    let first = Fixture::new();
    let second = Fixture::new();
    let mut source = PhotoDocument::load(&first.0).unwrap();
    source.add_layer();
    source
        .layer_command("layer.layerMask.hideAll", json!({}))
        .unwrap();
    source.select(0, false, false);
    source.select(1, true, false);
    source.layer_command("layer.linkLayers", json!({})).unwrap();
    source
        .layer_command("layer.groupLayers", json!({}))
        .unwrap();
    let copied = source.copy_layers();
    assert_eq!(copied.len(), 1);
    let mut target = PhotoDocument::load(&second.0).unwrap();
    target.paste_layers(&copied).unwrap();
    let group = target.active_layer().unwrap();
    let children = group.children().unwrap();
    assert_ne!(group.id, copied[0].id);
    assert_eq!(children[0].link_group, children[1].link_group);
    assert!(children[1].mask.is_some());
    target.undo();
    assert_eq!(target.document.layer_count(), 1);
}
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "bevy-photo-doc-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("photo.png");
        image::RgbaImage::from_pixel(48, 32, image::Rgba([30, 60, 90, 255]))
            .save(&path)
            .unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
    }
}

#[test]
fn native_sidecar_round_trips_layers_and_save_updates_source_pixels() {
    let fixture = Fixture::new();
    let original = std::fs::read(&fixture.0).unwrap();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    assert!(sidecar(&fixture.0).exists());
    assert_eq!(std::fs::read(&fixture.0).unwrap(), original);
    doc.add_layer();
    let surface = doc.document.layers[doc.active].surface().unwrap().clone();
    doc.paint(
        &surface,
        &BrushSettings {
            size: 12.0,
            color: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        },
        &[StrokePoint::new(20.0, 16.0, 1.0)],
    );
    assert!(doc.dirty());
    save(&fixture.0, &doc.document).unwrap();
    let reopened = PhotoDocument::load(&fixture.0).unwrap();
    assert_eq!(reopened.document.layers.len(), 2);
    let native = photocraft_format::load_path(&sidecar(&fixture.0)).unwrap();
    assert_eq!(native.layers.len(), 2);
    let pixels = image::open(&fixture.0).unwrap().into_rgba8();
    assert_eq!(pixels.get_pixel(20, 16).0, [255, 0, 0, 255]);
    assert_eq!(pixels.as_raw(), &reopened.composite().pixels);
}

#[test]
fn layer_commands_and_undo_restore_pixels_order_and_saved_state() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    doc.add_layer();
    doc.fill(2, 2, [0.0, 1.0, 0.0, 1.0]).unwrap();
    assert_eq!(doc.composite().pixels[..4], [0, 255, 0, 255]);
    doc.visibility(1);
    assert_eq!(doc.composite().pixels[..4], [30, 60, 90, 255]);
    doc.undo();
    assert_eq!(doc.composite().pixels[..4], [0, 255, 0, 255]);
    doc.opacity(0.5);
    let color = doc.composite().pixels[..4].to_vec();
    assert!(color[0] > 10 && color[1] > 150);
    doc.undo();
    doc.reorder(false);
    assert_eq!(doc.composite().pixels[..4], [30, 60, 90, 255]);
    doc.undo();
    doc.layer_command("layer.renameLayer", json!({"name": "Краска"}))
        .unwrap();
    doc.duplicate_layer();
    assert_eq!(doc.document.layers.len(), 3);
    doc.delete_layer();
    assert_eq!(doc.document.layers.len(), 2);
    while doc.can_undo() {
        doc.undo();
    }
    assert!(!doc.dirty());
    assert_eq!(doc.document.layers.len(), 1);
    assert!(doc.can_redo());
}

#[test]
fn corrupt_sidecar_never_overwrites_source_or_native_file() {
    let fixture = Fixture::new();
    let original = std::fs::read(&fixture.0).unwrap();
    std::fs::write(sidecar(&fixture.0), b"broken").unwrap();
    assert!(PhotoDocument::load(&fixture.0).is_err());
    assert_eq!(std::fs::read(&fixture.0).unwrap(), original);
    assert_eq!(std::fs::read(sidecar(&fixture.0)).unwrap(), b"broken");
}

#[test]
fn saving_keeps_the_source_format_for_every_supported_raster_type() {
    let fixture = Fixture::new();
    for extension in ["png", "jpg", "webp", "bmp", "tga", "ico"] {
        let source = fixture
            .0
            .with_file_name(format!("raster-{extension}.{extension}"));
        if extension == "jpg" {
            image::RgbImage::from_pixel(24, 24, image::Rgb([20, 40, 60]))
                .save(&source)
                .unwrap();
        } else {
            image::RgbaImage::from_pixel(24, 24, image::Rgba([20, 40, 60, 255]))
                .save(&source)
                .unwrap();
        }
        let mut doc = PhotoDocument::load(&source).unwrap();
        doc.fill(2, 2, [0.0, 1.0, 0.0, 1.0]).unwrap();
        save(&source, &doc.document).unwrap();
        let pixels = image::open(&source).unwrap().into_rgb8();
        let color = pixels.get_pixel(2, 2);
        assert!(color[1] > 240 && color[0] < 15, "{extension}: {color:?}");
        assert_eq!(
            PhotoDocument::load(&source).unwrap().document.layers.len(),
            1
        );
    }
}

#[test]
fn images_with_the_same_stem_never_reuse_another_images_native_project() {
    let fixture = Fixture::new();
    PhotoDocument::load(&fixture.0).unwrap();
    let jpeg = fixture.0.with_extension("jpg");
    image::RgbImage::from_pixel(48, 32, image::Rgb([255, 0, 0]))
        .save(&jpeg)
        .unwrap();
    let bytes = std::fs::read(&jpeg).unwrap();
    let native = std::fs::read(sidecar(&jpeg)).unwrap();
    assert!(PhotoDocument::load(&jpeg).is_err());
    assert_eq!(std::fs::read(&jpeg).unwrap(), bytes);
    assert_eq!(std::fs::read(sidecar(&jpeg)).unwrap(), native);
}

#[test]
fn eraser_and_layer_move_preserve_the_original_layer_and_dimensions() {
    let fixture = Fixture::new();
    let mut doc = PhotoDocument::load(&fixture.0).unwrap();
    let source = doc.document.layers[0].surface().unwrap().clone();
    doc.checkpoint();
    doc.paint(
        &source,
        &BrushSettings {
            size: 10.0,
            erase: true,
            ..Default::default()
        },
        &[StrokePoint::new(12.0, 12.0, 1.0)],
    );
    assert_eq!(doc.composite().pixels[(12 * 48 + 12) * 4 + 3], 0);
    doc.undo();
    assert!(!doc.dirty());
    doc.checkpoint();
    doc.move_layer(&source, 4, 0);
    assert_eq!(doc.composite().pixels[3], 0);
    assert_eq!(doc.size(), Size::new(48, 32));
}

#[test]
fn live_paint_shows_the_finished_prefix_before_release_without_opacity_build_up() {
    for (erase, aliased) in [(false, false), (true, false), (false, true)] {
        let fixture = Fixture::new();
        let mut doc = PhotoDocument::load(&fixture.0).unwrap();
        let original = doc.document.layers[0].surface().unwrap().clone();
        let brush = BrushSettings {
            size: 9.0,
            hardness: 0.4,
            opacity: 0.35,
            color: [1.0, 0.15, 0.1, 1.0],
            erase,
            aliased,
            ..Default::default()
        };
        let bounds = Rect::from_size(doc.size());
        let mut renderer =
            photocraft_paint::StrokeRenderer::new(&brush, Some(original.format()), 1.0)
                .with_clip(bounds);
        let mut tail = Rect::EMPTY;
        let mut points = Vec::new();
        doc.checkpoint();
        doc.take_damage();
        for (x, y) in [(8.0, 15.0), (20.0, 8.0), (33.0, 25.0), (44.0, 14.0)] {
            let point = StrokePoint::new(x, y, 1.0);
            points.push(point);
            doc.paint_live(&original, &mut renderer, &[point], &mut tail, false)
                .unwrap();
            let mut expected = original.clone();
            photocraft_paint::render_stroke_clipped(
                &mut expected,
                &brush,
                &points,
                None,
                false,
                1.0,
                Some(bounds),
            );
            assert_eq!(
                doc.document.layers[0]
                    .surface()
                    .unwrap()
                    .to_interleaved(bounds),
                expected.to_interleaved(bounds),
                "The current pointer position must be visible while held: erase={erase}, aliased={aliased}, points={}",
                points.len()
            );
            let damage = doc
                .take_damage()
                .expect("A stroke updates a region, not the whole document");
            assert!(!damage.is_empty());
            let region = doc.composite_region(damage);
            let full = doc.composite();
            for (row, pixels) in region
                .pixels
                .chunks_exact(region.width as usize * 4)
                .enumerate()
            {
                let start =
                    ((damage.y0 as usize + row) * full.width as usize + damage.x0 as usize) * 4;
                assert_eq!(pixels, &full.pixels[start..start + pixels.len()]);
            }
        }
        let before_release = doc.composite().pixels;
        doc.paint_live(&original, &mut renderer, &[], &mut tail, true)
            .unwrap();
        assert_eq!(
            doc.composite().pixels,
            before_release,
            "Release must not suddenly add the missing tail"
        );
        assert!(tail.is_empty());
        doc.undo();
        assert!(!doc.dirty());
        assert!(
            doc.take_damage().is_none(),
            "Undo invalidates the full preview"
        );
        assert_eq!(
            doc.document.layers[0]
                .surface()
                .unwrap()
                .to_interleaved(bounds),
            original.to_interleaved(bounds)
        );
    }
}

#[test]
#[ignore = "times the previous full-canvas compositor and damage-only compositor on 1 and 16 MP canvases"]
fn paint_damage_compositing_benchmark() {
    use std::{hint::black_box, time::Instant};
    for size in [1024, 4096] {
        let mut document = Document::new(
            "latency",
            Size::new(size, size),
            ColorMode::Rgb,
            SampleType::U8,
        );
        document.layers.push(Layer::new(
            "Background",
            LayerContent::Raster(Surface::with_default(
                PixelFormat::RGBA8,
                &[0.9, 0.9, 0.9, 1.0],
            )),
        ));
        document.layers.push(Layer::new(
            "Paint",
            LayerContent::Raster(Surface::new(PixelFormat::RGBA8)),
        ));
        let rect = Rect::new(400, 400, 496, 496);
        let mut whole = Vec::new();
        let mut damage = Vec::new();
        for _ in 0..7 {
            let start = Instant::now();
            black_box(composite(&document));
            whole.push(start.elapsed().as_secs_f64() * 1000.0);
            let start = Instant::now();
            black_box(super::composite_region(&document, rect));
            damage.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        whole.sort_by(f64::total_cmp);
        damage.sort_by(f64::total_cmp);
        println!(
            "PAINT_COMPOSITE {size}x{size}, 2 layers, 96x96 damage, n=7 median: full={:.3} ms, region={:.3} ms, {:.1}x; upload {} -> {} bytes",
            whole[3],
            damage[3],
            whole[3] / damage[3],
            size as u64 * size as u64 * 4,
            rect.width() * rect.height() * 4
        );
    }
}


#[test]
fn pending_reference_pixels_follow_the_authored_version_through_edits_and_history() {
    use crate::editor::image_reference::{ModelReference, ReferenceRender, ReferenceTarget};
    let file = Fixture::new();
    let mut doc = PhotoDocument::load(&file.0).unwrap();
    let document = doc.document.id;
    let initial = ModelReference {
        uid: None,
        asset: "model.glb".into(),
        center: [8.; 2],
        direction: [0., 0., 1.],
        pose: bevy::prelude::Transform::IDENTITY.into(),
        joints: Default::default(),
        pixels_per_unit: 1.,
        pending_frame: None,
    };
    let mut first = Surface::new(PixelFormat::RGBA8);
    first.write_interleaved(Rect::new(0, 0, 1, 1), &[255, 0, 0, 255]);
    doc.add_reference("model".into(), first.clone(), &initial)
        .unwrap();
    let id = doc.active_id().unwrap();
    let mut queue = ReferenceRender::default();
    let moved = bevy::prelude::Transform::from_xyz(3., 0., 0.).into();
    queue.transform_selected(1, &mut doc, moved).unwrap();
    let packet = doc.document.layer(id).unwrap().xmp.clone().unwrap();
    let mut authored = ModelReference::from_xmp(&packet).unwrap();
    assert_eq!(authored.pose, moved);
    assert!(authored.pending_frame.take().is_some());
    let target = ReferenceTarget {
        packet,
        previous_pose: initial.reference_pose(),
    };

    doc.duplicate_layer();
    let copy = doc.active_id().unwrap();
    assert_ne!(id, copy);
    doc.add_layer();
    doc.undo();
    doc.undo();
    doc.undo();
    assert_eq!(
        doc.active_layer()
            .unwrap()
            .surface()
            .unwrap()
            .content_bounds(),
        Rect::new(0, 0, 1, 1)
    );
    let mut finished = Surface::new(PixelFormat::RGBA8);
    finished.write_interleaved(Rect::new(3, 0, 4, 1), &[0, 255, 0, 255]);
    let rev = doc.revision;
    doc.finish_reference(document, &target, &finished, &authored)
        .unwrap();
    assert_eq!(doc.revision, rev);
    assert_eq!(
        ModelReference::from_xmp(doc.active_layer().unwrap().xmp.as_deref().unwrap()).unwrap(),
        initial
    );
    doc.redo();
    doc.redo();
    doc.redo();
    for id in [id, copy] {
        let layer = doc.document.layer(id).unwrap();
        assert_eq!(
            ModelReference::from_xmp(layer.xmp.as_deref().unwrap()).unwrap(),
            authored
        );
        assert_eq!(
            layer.surface().unwrap().content_bounds(),
            Rect::new(3, 0, 4, 1)
        );
    }
}
