//! The bridge's mapping without a GPU: the commands are recorded and applied to a simulated set
//! of renderer pages, which must equal the UI's CPU copies after every update.

// Tests: indexing into vectors the test built, small arithmetic.
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    missing_docs
)]

mod common;

use common::{Cmd, Recorder, target};
use pragma_renderer::d2::{UiFilter, UiTexture, UiTextureDesc, UiTextureFormat};
use pragma_ui_core::id::ImageId;
use pragma_ui_core::mesh::{BatchKind, ClipRect, TextureRef, UiBatch, UiMesh, UiVertex};
use pragma_ui_core::output::{Consumed, UiOutput};
use pragma_ui_core::report::UiReport;
use pragma_ui_core::texture::{ImageStore, TextureFormat, TexturePage, UiTextures};
use pragma_ui_renderer::{BridgeError, UiBridge};

type Res = Result<(), Box<dyn std::error::Error>>;

/// A mesh of three quads: solid, from atlas page 0, from `image`, each in its own batch.
fn mesh(image: ImageId, shift: f32) -> UiMesh {
    let mut m = UiMesh::new();
    let parts = m.parts_mut();
    let quads = [
        (TextureRef::None, BatchKind::Solid, UiVertex::SOLID),
        (
            TextureRef::Atlas(0),
            BatchKind::CoverageText,
            UiVertex::COVERAGE,
        ),
        (TextureRef::Image(image), BatchKind::Image, UiVertex::IMAGE),
    ];
    for (i, (texture, kind, vkind)) in quads.into_iter().enumerate() {
        let base = parts.vertices.len() as u32;
        let x = i as f32 * 20.0 + shift;
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            parts.vertices.push(UiVertex::new(
                [x + u * 10.0, 5.0 + v * 10.0],
                [u, v],
                [200, 100, 50, 255],
                vkind,
            ));
        }
        let first = parts.indices.len() as u32;
        parts.indices.extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
        parts.batches.push(UiBatch::new(
            first..first + 6,
            texture,
            ClipRect::new(i as u32 * 20, 0, 15, 40),
            kind,
        ));
    }
    m
}

fn coverage_page(size: u32) -> TexturePage {
    let mut p = TexturePage::new(size, size, TextureFormat::R8).unwrap();
    let texels: Vec<u8> = (0..16).map(|i| i * 15).collect();
    p.write(1, 2, 4, 4, &texels);
    p
}

fn report() -> UiReport {
    UiReport::new()
}

#[test]
fn batches_map_to_white_coverage_and_image_pages() -> Res {
    let mut r = Recorder::new();
    let window = target(&r);
    let mut bridge = UiBridge::new(window).with_layer(3);
    let atlas = [coverage_page(64)];
    let mut images = ImageStore::new();
    let image = images.add(2, 2, vec![255; 16])?;
    let m = mesh(image, 0.0);
    let rep = report();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    let sent = bridge.update(&mut r, &out, (320, 200))?;
    assert!(sent.frame_sent);
    assert_eq!(
        (sent.pages_created, sent.batches, sent.skipped_batches),
        (2, 3, 0)
    );
    assert_eq!(sent.bytes_uploaded, 64 * 64 + 2 * 2 * 4);

    let log = r.take();
    assert_eq!(log.len(), 3, "{log:?}");
    let Cmd::Create(atlas_id, atlas_desc) = log[0] else {
        panic!("{log:?}")
    };
    assert_eq!(
        atlas_desc,
        UiTextureDesc::new(UiTextureFormat::Coverage, 64, 64).with_filter(UiFilter::Nearest)
    );
    let Cmd::Create(image_id, image_desc) = log[1] else {
        panic!("{log:?}")
    };
    assert_eq!(
        image_desc,
        UiTextureDesc::new(UiTextureFormat::Rgba8Srgb, 2, 2)
    );
    let Cmd::Set(frame) = &log[2] else {
        panic!("{log:?}")
    };
    // The frame is the mesh: one copy of vertices and indices, one batch per UI batch.
    assert_eq!(
        (frame.layer(), frame.layout_size(), frame.scale()),
        (3, Some((320, 200)), 1.0)
    );
    assert_eq!(frame.target(), window);
    assert_eq!(frame.vertices().len(), m.vertices().len());
    assert_eq!(frame.indices(), m.indices());
    for (rv, uv) in frame.vertices().iter().zip(m.vertices()) {
        assert_eq!([rv.position.x, rv.position.y], uv.position);
        assert_eq!([rv.uv.x, rv.uv.y], uv.uv);
        assert_eq!(rv.color, uv.color);
    }
    let textures: Vec<_> = frame.batches().iter().map(|b| b.texture).collect();
    assert_eq!(
        textures,
        [
            UiTexture::White,
            UiTexture::Page(atlas_id),
            UiTexture::Page(image_id)
        ]
    );
    let b = frame.batches()[1];
    assert_eq!((b.first_index, b.index_count, b.base_vertex), (6, 6, 0));
    let s = b.scissor.unwrap();
    assert_eq!(
        (s.min.x, s.min.y, s.max.x, s.max.y),
        (20.0, 0.0, 35.0, 40.0)
    );

    r.expect_page(&bridge, TextureRef::Atlas(0), &atlas[0]);
    r.expect_page(
        &bridge,
        TextureRef::Image(image),
        images.get(image).unwrap(),
    );
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    Ok(())
}

#[test]
fn an_unchanged_frame_is_not_sent_again() -> Res {
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r));
    let mut atlas = [coverage_page(64)];
    let mut images = ImageStore::new();
    let image = images.add(1, 1, vec![255; 4])?;
    let rep = report();
    let m = mesh(image, 0.0);
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    bridge.update(&mut r, &out, (320, 200))?;
    r.take();
    // The UI clears dirty rectangles at the start of the next frame.
    atlas[0].clear_dirty();
    images.clear_frame();

    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    let same = bridge.update(&mut r, &out, (320, 200))?;
    assert!(!same.frame_sent);
    assert_eq!(same.bytes_uploaded, 0);
    assert!(r.take().is_empty());

    // Another layout size: sent (the renderer stretches by it).
    let resized = bridge.update(&mut r, &out, (640, 400))?;
    assert!(resized.frame_sent);
    assert!(matches!(r.take().as_slice(), [Cmd::Set(_)]));

    // Moved geometry: sent.
    let moved = mesh(image, 1.0);
    let out = UiOutput::new(&moved, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    assert!(bridge.update(&mut r, &out, (640, 400))?.frame_sent);

    // An empty mesh clears the layer, once.
    let empty = UiMesh::new();
    let out = UiOutput::new(&empty, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    r.take();
    assert!(bridge.update(&mut r, &out, (640, 400))?.frame_sent);
    assert_eq!(r.take(), [Cmd::ClearLayer(0)]);
    assert!(!bridge.update(&mut r, &out, (640, 400))?.frame_sent);
    assert!(r.take().is_empty());
    Ok(())
}

#[test]
fn only_the_dirty_rectangle_is_uploaded() -> Res {
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r));
    let mut atlas = [coverage_page(64)];
    let rep = report();
    let m = UiMesh::new();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        &[],
        &[],
    ));
    bridge.update(&mut r, &out, (0, 0))?;
    let Some(UiTexture::Page(id)) = bridge.texture(TextureRef::Atlas(0)) else {
        panic!("no page")
    };
    r.take();

    // A glyph rasterized into the page.
    atlas[0].clear_dirty();
    atlas[0].write(40, 10, 3, 5, &[7; 15]);
    atlas[0].write(44, 12, 2, 2, &[9; 4]);
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        &[],
        &[],
    ));
    let rep1 = bridge.update(&mut r, &out, (0, 0))?;
    assert_eq!(
        r.take(),
        [Cmd::Update {
            id,
            x: 40,
            y: 10,
            w: 6,
            h: 5
        }]
    );
    assert_eq!((rep1.pages_updated, rep1.bytes_uploaded), (1, 30));
    r.expect_page(&bridge, TextureRef::Atlas(0), &atlas[0]);

    // The same generation again: nothing.
    bridge.update(&mut r, &out, (0, 0))?;
    assert!(r.take().is_empty());

    // A write whose dirty rectangle the bridge never saw (a frame it was not given): the
    // generation changed without a rectangle, so the whole page goes.
    atlas[0].write(0, 0, 1, 1, &[1]);
    atlas[0].clear_dirty();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        &[],
        &[],
    ));
    bridge.update(&mut r, &out, (0, 0))?;
    assert_eq!(
        r.take(),
        [Cmd::Update {
            id,
            x: 0,
            y: 0,
            w: 64,
            h: 64
        }]
    );
    r.expect_page(&bridge, TextureRef::Atlas(0), &atlas[0]);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    Ok(())
}

#[test]
fn pages_grow_are_resized_and_evicted() -> Res {
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r));
    let mut images = ImageStore::new();
    let image = images.add(1, 1, vec![255; 4])?;
    let rep = report();
    let m = mesh(image, 0.0);

    // One page, then a second: created; the frame is re-sent because the mapping changed.
    let one = vec![coverage_page(64)];
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &one,
        images.entries(),
        &[],
    ));
    bridge.update(&mut r, &out, (100, 100))?;
    let first = bridge.texture(TextureRef::Atlas(0));
    r.take();
    images.clear_frame();
    let mut two = vec![one[0].clone(), coverage_page(64)];
    two[0].clear_dirty();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &two,
        images.entries(),
        &[],
    ));
    let grown = bridge.update(&mut r, &out, (100, 100))?;
    assert_eq!((grown.pages_created, grown.frame_sent), (1, true));
    assert_eq!(bridge.page_count(), 3);
    assert_eq!(bridge.texture(TextureRef::Atlas(0)), first);
    r.take();

    // Page 0 grows to 128: re-created under the same id, the frame is not re-sent.
    let mut bigger = vec![coverage_page(128), two[1].clone()];
    bigger[1].clear_dirty();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &bigger,
        images.entries(),
        &[],
    ));
    let resized = bridge.update(&mut r, &out, (100, 100))?;
    assert_eq!((resized.pages_recreated, resized.frame_sent), (1, false));
    let Some(UiTexture::Page(id)) = first else {
        panic!("no page")
    };
    let log = r.take();
    assert!(
        matches!(log.as_slice(), [Cmd::Recreate(i, d)] if *i == id && d.width == 128),
        "{log:?}"
    );
    r.expect_page(&bridge, TextureRef::Atlas(0), &bigger[0]);

    // The atlas shrinks to one page and the image is removed: both freed, the image's batch is
    // skipped, the frame re-sent.
    let second = bridge.texture(TextureRef::Atlas(1));
    let image_page = bridge.texture(TextureRef::Image(image));
    images.clear_frame();
    images.remove(image)?;
    let mut back = vec![bigger[0].clone()];
    back[0].clear_dirty();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &back,
        images.entries(),
        images.removed(),
    ));
    let shrunk = bridge.update(&mut r, &out, (100, 100))?;
    assert_eq!(
        (
            shrunk.pages_freed,
            shrunk.frame_sent,
            shrunk.batches,
            shrunk.skipped_batches
        ),
        (2, true, 2, 1)
    );
    let log = r.take();
    for freed in [second, image_page] {
        let Some(UiTexture::Page(id)) = freed else {
            panic!("no page")
        };
        assert!(log.contains(&Cmd::Free(id)), "{log:?}");
    }
    assert_eq!(bridge.page_count(), 1);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    Ok(())
}

#[test]
fn invalidate_recreates_and_release_frees() -> Res {
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r)).with_layer(-2);
    let mut atlas = [coverage_page(64)];
    let rep = report();
    let mut images = ImageStore::new();
    let image = images.add(1, 1, vec![255; 4])?;
    let m = mesh(image, 0.0);
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    bridge.update(&mut r, &out, (100, 100))?;
    r.take();
    atlas[0].clear_dirty();
    images.clear_frame();

    // A device loss: the renderer's pages are gone. Everything comes back from the CPU copies.
    bridge.invalidate();
    r.pages.clear();
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    let again = bridge.update(&mut r, &out, (100, 100))?;
    assert_eq!((again.pages_created, again.frame_sent), (2, true));
    r.expect_page(&bridge, TextureRef::Atlas(0), &atlas[0]);
    r.take();

    bridge.release(&mut r);
    let log = r.take();
    assert_eq!(log.iter().filter(|c| matches!(c, Cmd::Free(_))).count(), 2);
    assert_eq!(log.last(), Some(&Cmd::ClearLayer(-2)));
    assert!(r.pages.is_empty());
    assert_eq!(bridge.page_count(), 0);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    Ok(())
}

#[test]
fn an_invalid_frame_is_an_error_and_retried() -> Res {
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r));
    let rep = report();
    let mut bad = UiMesh::new();
    let parts = bad.parts_mut();
    parts
        .vertices
        .extend([UiVertex::new([f32::NAN, 0.0], [0.0; 2], [255; 4], 0); 3]);
    parts.indices.extend([0, 1, 2]);
    parts.batches.push(UiBatch::new(
        0..3,
        TextureRef::None,
        ClipRect::new(0, 0, 10, 10),
        BatchKind::Solid,
    ));
    let out = UiOutput::new(&bad, Consumed::NONE, &[], &rep);
    let err = bridge.update(&mut r, &out, (10, 10));
    assert!(matches!(err, Err(BridgeError::Frame(_))), "{err:?}");
    assert!(r.take().is_empty());

    // Once the mesh is valid it is sent, though its hash may equal nothing sent before.
    for (i, v) in bad.parts_mut().vertices.iter_mut().enumerate() {
        v.position = [i as f32, (i % 2) as f32];
    }
    let out = UiOutput::new(&bad, Consumed::NONE, &[], &rep);
    assert!(bridge.update(&mut r, &out, (10, 10))?.frame_sent);
    Ok(())
}

#[test]
fn empty_clips_and_ranges_are_skipped() -> Res {
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r));
    let rep = report();
    let mut images = ImageStore::new();
    let image = images.add(1, 1, vec![255; 4])?;
    let mut m = mesh(image, 0.0);
    let parts = m.parts_mut();
    parts.batches[0].clip = ClipRect::new(5, 5, 0, 10);
    parts.batches[2].indices = 12..12;
    // Atlas page 0 is not in the output.
    let out = UiOutput::new(&m, Consumed::NONE, &[], &rep).with_textures(UiTextures::new(
        &[],
        images.entries(),
        &[],
    ));
    let sent = bridge.update(&mut r, &out, (10, 10))?;
    assert_eq!((sent.batches, sent.skipped_batches), (0, 3));
    Ok(())
}
