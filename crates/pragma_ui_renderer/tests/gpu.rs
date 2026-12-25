//! The bridge through the real renderer, read back and compared with pixels computed here:
//! scissor, blending, sRGB, the life of texture pages, text, and a lost device (DECISIONS.md #71,
//! #72).
//!
//! `PRAGMA_UI_GPU` names the adapter as the examples do (`lavapipe`, `any`, a part of a name) and
//! makes it required. Without it the tests run on the null backend, which draws nothing: frames,
//! warnings and live textures are checked, pixels are not.

#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    missing_docs
)]

#[allow(dead_code)]
#[path = "../examples/support/gpu.rs"]
mod gpu;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pragma_renderer::core::{
    Criticality, FrameInput, FrameOutcome, InitContext, PrepareContext, RenderError, RenderFeature,
    RenderGraphBuilder, RenderTarget, Renderer, RendererDescriptor, SurfaceDesc, SurfaceId,
    ViewDesc,
};
use pragma_renderer::d2::UiRenderer;
use pragma_renderer::pragma_rhi::{Adapter, Instance, ResourceKind};
use pragma_ui::core::geometry::Size;
use pragma_ui::prelude::*;
use pragma_ui::widgets::ImWidgets;
use pragma_ui_core::id::ImageId;
use pragma_ui_core::mesh::{BatchKind, ClipRect, TextureRef, UiBatch, UiMesh, UiVertex};
use pragma_ui_core::output::{Consumed, UiOutput};
use pragma_ui_core::report::UiReport;
use pragma_ui_core::texture::{ImageStore, TextureFormat, TexturePage, UiTextures};
use pragma_ui_renderer::{BridgeReport, UiBridge};

type Res<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SIZE: u32 = 64;

/// Loses the device just before the UI path uploads its pages, when it is told to.
#[derive(Debug)]
struct Loss(Arc<AtomicBool>);

impl RenderFeature for Loss {
    fn name(&self) -> &'static str {
        "loss"
    }
    fn criticality(&self) -> Criticality {
        Criticality::Optional
    }
    fn init(&mut self, _cx: &mut InitContext<'_>) -> Result<(), RenderError> {
        Ok(())
    }
    fn prepare(&mut self, cx: &mut PrepareContext<'_>) -> Result<(), RenderError> {
        if self.0.swap(false, Ordering::Relaxed) {
            cx.device().simulate_device_loss();
        }
        Ok(())
    }
    fn build(&self, _graph: &mut RenderGraphBuilder, _view: &ViewDesc) -> Result<(), RenderError> {
        Ok(())
    }
}

/// A renderer with one offscreen surface and the bridge that draws on it.
struct Rig {
    renderer: Renderer,
    bridge: UiBridge,
    surface: SurfaceId,
    pool: ThreadPool,
    input: FrameInput,
    size: (u32, u32),
    /// Whether pixels are drawn: not on the null backend.
    draws: bool,
    /// Set for the frame in which [`Loss`] takes the device away.
    loss: Arc<AtomicBool>,
    adapter: Adapter,
    _instance: Instance,
}

impl Rig {
    fn new(width: u32, height: u32) -> Res<Self> {
        let name = std::env::var("PRAGMA_UI_GPU").unwrap_or_else(|_| "null".to_owned());
        let (instance, adapter) = gpu::open(&name)?;
        let loss = Arc::new(AtomicBool::new(false));
        let mut renderer = Renderer::new(
            &adapter,
            &RendererDescriptor::default(),
            // In this order: the device goes before the UI path prepares.
            vec![Box::new(Loss(loss.clone())), Box::new(UiRenderer::new())],
        )?;
        let surface = renderer.add_offscreen_surface(&SurfaceDesc {
            width,
            height,
            ..SurfaceDesc::default()
        })?;
        Ok(Self {
            renderer,
            bridge: UiBridge::new(RenderTarget::Surface(surface)),
            surface,
            pool: ThreadPool::new(PoolConfig::default().with_workers(1))?,
            input: FrameInput::fixed(0, 1.0 / 30.0),
            size: (width, height),
            draws: name != "null",
            loss,
            adapter,
            _instance: instance,
        })
    }

    /// Hands `output` to the renderer without drawing.
    fn send(&mut self, output: &UiOutput<'_>) -> Res<BridgeReport> {
        let mut commands = self.renderer.commands();
        let report = self.bridge.update(&mut commands, output, self.size)?;
        self.renderer.apply(commands)?;
        Ok(report)
    }

    /// Draws a frame and reads it back.
    fn draw(&mut self) -> Res<Vec<[u8; 4]>> {
        let report = self.renderer.render(&self.pool, &self.input)?;
        self.input = self.input.next(1.0 / 30.0);
        assert_eq!(report.outcome, FrameOutcome::Presented);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(report.quarantined.is_empty(), "{:?}", report.quarantined);
        let texels = self.renderer.read_surface(self.surface)?;
        Ok(texels.as_chunks::<4>().0.to_vec())
    }

    fn frame(&mut self, output: &UiOutput<'_>) -> Res<Vec<[u8; 4]>> {
        self.send(output)?;
        self.draw()
    }

    /// Loses the device with what was sent still waiting; the renderer makes a new one. The
    /// bridge is told nothing.
    fn lose(&mut self) -> Res {
        self.renderer.simulate_device_loss();
        let lost = self.renderer.render(&self.pool, &self.input);
        assert!(lost.is_err_and(|e| e.is_device_lost()));
        self.renderer.recover(&self.adapter)?;
        Ok(())
    }

    /// Loses the device inside the frame that uploads what was sent; the renderer makes a new one.
    /// The bridge is told nothing.
    fn lose_in_upload(&mut self) -> Res {
        self.loss.store(true, Ordering::Relaxed);
        let lost = self.renderer.render(&self.pool, &self.input);
        assert!(lost.is_err_and(|e| e.is_device_lost()));
        assert!(!self.loss.load(Ordering::Relaxed), "lost before the upload");
        self.renderer.recover(&self.adapter)?;
        Ok(())
    }

    /// The live textures of the device.
    fn textures(&self) -> usize {
        self.renderer.device().live(ResourceKind::Texture)
    }

    /// The pixel at (`x`, `y`) is `want`, give or take one step of rounding.
    fn expect(&self, pixels: &[[u8; 4]], (x, y): (u32, u32), want: [u8; 3], what: &str) {
        if self.draws {
            let got = pixels[(y * self.size.0 + x) as usize];
            let near = got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 1);
            assert!(near, "{what} at {x},{y}: {got:?} instead of {want:?}");
        }
    }
}

fn to_linear(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(v: f64) -> u8 {
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

/// The sRGB color `over` with `alpha` over `under`, blended in linear light.
fn blend(over: [u8; 3], alpha: f64, under: [u8; 3]) -> [u8; 3] {
    [0, 1, 2].map(|c| to_srgb(to_linear(over[c]) * alpha + to_linear(under[c]) * (1.0 - alpha)))
}

/// A quad with its corners at `min` and `max`, a batch of its own.
fn quad(
    mesh: &mut UiMesh,
    (min, max): ([f32; 2], [f32; 2]),
    texture: TextureRef,
    color: [u8; 4],
    clip: ClipRect,
) {
    let (kind, vertex_kind) = match texture {
        TextureRef::Atlas(_) => (BatchKind::CoverageText, UiVertex::COVERAGE),
        TextureRef::Image(_) => (BatchKind::Image, UiVertex::IMAGE),
        _ => (BatchKind::Solid, UiVertex::SOLID),
    };
    let parts = mesh.parts_mut();
    let base = parts.vertices.len() as u32;
    let first = parts.indices.len() as u32;
    for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let position = [
            min[0] + (max[0] - min[0]) * u,
            min[1] + (max[1] - min[1]) * v,
        ];
        parts
            .vertices
            .push(UiVertex::new(position, [u, v], color, vertex_kind));
    }
    parts.indices.extend([0, 1, 2, 0, 2, 3].map(|k| base + k));
    parts
        .batches
        .push(UiBatch::new(first..first + 6, texture, clip, kind));
}

const FULL: ClipRect = ClipRect::new(0, 0, SIZE, SIZE);
const WHITE: [u8; 4] = [255; 4];
const BASE: [u8; 3] = [40, 90, 160];
const BASE_COLOR: [u8; 4] = [40, 90, 160, 255];
const ALL: ([f32; 2], [f32; 2]) = ([0.0, 0.0], [SIZE as f32, SIZE as f32]);

#[test]
fn scissor_blending_and_srgb() -> Res {
    let mut rig = Rig::new(SIZE, SIZE)?;
    let mut images = ImageStore::new();
    // Straight alpha in, premultiplied by the store: opaque orange, and red at alpha 128.
    let image = images.add(2, 1, vec![230, 120, 30, 255, 255, 0, 0, 128])?;
    // Coverage 0, 64, 128, 255 from left to right.
    let atlas = [TexturePage::from_pixels(
        4,
        1,
        TextureFormat::R8,
        vec![0, 64, 128, 255],
    )?];

    let mut mesh = UiMesh::new();
    quad(&mut mesh, ALL, TextureRef::None, BASE_COLOR, FULL);
    // White at alpha 128, premultiplied; clipped to 10..20 by 12..16.
    let clip = ClipRect::new(10, 12, 10, 4);
    quad(&mut mesh, ALL, TextureRef::None, [128; 4], clip);
    // Coverage tinted green: 16 pixels a texel.
    let strip = ([0.0, 20.0], [64.0, 30.0]);
    let green = [0, 255, 0, 255];
    quad(&mut mesh, strip, TextureRef::Atlas(0), green, FULL);
    let strip = ([0.0, 40.0], [64.0, 50.0]);
    quad(&mut mesh, strip, TextureRef::Image(image), WHITE, FULL);
    // An empty clip draws nothing.
    let nothing = ClipRect::new(0, 0, 0, 64);
    quad(&mut mesh, ALL, TextureRef::None, WHITE, nothing);

    let report = UiReport::new();
    let output = UiOutput::new(&mesh, Consumed::NONE, &[], &report).with_textures(UiTextures::new(
        &atlas,
        images.entries(),
        &[],
    ));
    let pixels = rig.frame(&output)?;

    rig.expect(&pixels, (2, 2), BASE, "an opaque color");
    let half = blend([255; 3], 128.0 / 255.0, BASE);
    for (x, y) in [(10, 12), (19, 12), (10, 15), (19, 15)] {
        rig.expect(&pixels, (x, y), half, "inside the scissor");
    }
    for (x, y) in [(9, 12), (20, 12), (10, 11), (19, 16)] {
        rig.expect(&pixels, (x, y), BASE, "outside the scissor");
    }
    for (i, coverage) in [0.0, 64.0, 128.0, 255.0].into_iter().enumerate() {
        let want = blend([0, 255, 0], coverage / 255.0, BASE);
        // Both ends of the texel: the atlas is not filtered.
        for x in [i as u32 * 16, i as u32 * 16 + 15] {
            rig.expect(&pixels, (x, 25), want, "coverage");
        }
    }
    rig.expect(&pixels, (4, 45), [230, 120, 30], "an sRGB image");
    let red = blend([255, 0, 0], 128.0 / 255.0, BASE);
    rig.expect(&pixels, (60, 45), red, "a translucent image");
    Ok(())
}

/// The base color with an image and an atlas page side by side over its upper half.
fn pages_mesh(image: ImageId) -> UiMesh {
    let mut mesh = UiMesh::new();
    quad(&mut mesh, ALL, TextureRef::None, BASE_COLOR, FULL);
    let left = ([0.0, 0.0], [32.0, 32.0]);
    quad(&mut mesh, left, TextureRef::Image(image), WHITE, FULL);
    let right = ([32.0, 0.0], [64.0, 32.0]);
    quad(&mut mesh, right, TextureRef::Atlas(0), WHITE, FULL);
    mesh
}

#[test]
fn texture_pages_live_and_die() -> Res {
    let mut rig = Rig::new(SIZE, SIZE)?;
    let report = UiReport::new();
    let mut images = ImageStore::new();
    let image = images.add(2, 2, [200, 30, 60, 255].repeat(4))?;
    let mut atlas = vec![TexturePage::from_pixels(
        8,
        8,
        TextureFormat::R8,
        vec![0; 64],
    )?];
    let mesh = pages_mesh(image);
    macro_rules! frame {
        ($mesh:expr) => {{
            let textures = UiTextures::new(&atlas, images.entries(), images.removed());
            let output = UiOutput::new($mesh, Consumed::NONE, &[], &report).with_textures(textures);
            let pixels = rig.frame(&output)?;
            atlas.iter_mut().for_each(TexturePage::clear_dirty);
            images.clear_frame();
            pixels
        }};
    }

    // Created.
    let pixels = frame!(&mesh);
    rig.expect(&pixels, (16, 16), [200, 30, 60], "a new image");
    rig.expect(&pixels, (48, 16), BASE, "an empty atlas");
    let both = rig.textures();

    // A partial update writes its rectangle and nothing else: texels 2..4 by 1..3, 4 pixels each.
    atlas[0].write(2, 1, 2, 2, &[255; 4]);
    let pixels = frame!(&mesh);
    for (x, y) in [(40, 4), (47, 11)] {
        rig.expect(&pixels, (x, y), [255; 3], "the updated rectangle");
    }
    for (x, y) in [(39, 4), (48, 4), (40, 3), (47, 12)] {
        rig.expect(&pixels, (x, y), BASE, "next to the updated rectangle");
    }

    // Another size under the same id: the old texture goes.
    atlas[0] = TexturePage::from_pixels(
        16,
        16,
        TextureFormat::R8,
        (0..256).map(|i| if i < 128 { 255 } else { 0 }).collect(),
    )?;
    let pixels = frame!(&mesh);
    rig.expect(
        &pixels,
        (33, 15),
        [255; 3],
        "the upper half of a larger page",
    );
    rig.expect(&pixels, (33, 16), BASE, "the lower half of a larger page");
    // Destroyed textures leave when the frames in flight are done.
    for _ in 0..4 {
        rig.draw()?;
    }
    assert_eq!(rig.textures(), both);

    // Removed: the image is not drawn any more, its texture goes.
    images.remove(image)?;
    let pixels = frame!(&mesh);
    rig.expect(&pixels, (16, 16), BASE, "a removed image");
    for _ in 0..4 {
        rig.draw()?;
    }
    assert_eq!(rig.textures(), both - 1);
    Ok(())
}

/// A window with a heading, a check box and a text of the frame.
fn build(im: &mut Im<'_>, frame: u32, on: &mut bool) {
    im.root(|im| {
        im.window("Lost device / Потеря", |im| {
            im.checkbox("Enabled", on);
            // Every few frames glyphs that the atlas does not have yet.
            let text = ["alpha", "βeta", "Жук 42", "quick—fox", "№ 7 @ {x}"][frame as usize / 3];
            im.label(text);
        });
    });
}

#[test]
fn a_lost_device_comes_back() -> Res {
    let (width, height) = (320, 200);
    let mut healthy = Rig::new(width, height)?;
    // One rig only recovers, the other also gives its pages up and sends everything again.
    let mut quiet = Rig::new(width, height)?;
    let mut resent = Rig::new(width, height)?;
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let mut on = true;
    let mut seen = Vec::new();
    let mut updates = 0;
    for frame in 0..15 {
        let input = UiInput::new(
            f64::from(frame) / 30.0,
            Size::new(width as f32, height as f32),
        )
        .with_dt(1.0 / 30.0);
        let output = ui.frame_with(&pool, &input, |im| build(im, frame, &mut on))?;
        let want = healthy.frame(&output)?;
        updates += quiet.send(&output)?.pages_updated;
        // Frame 6 has new glyphs waiting, frame 10 nothing.
        if frame == 6 || frame == 10 {
            quiet.lose()?;
            resent.lose()?;
            let mut commands = resent.renderer.commands();
            resent.bridge.release(&mut commands);
            resent.renderer.apply(commands)?;
        }
        assert!(quiet.draw()? == want, "frame {frame} after recovery");
        assert!(resent.frame(&output)? == want, "frame {frame} sent again");
        if healthy.draws {
            assert!(want.iter().any(|p| *p != want[0]), "nothing was drawn");
        }
        if !seen.contains(&want) {
            seen.push(want);
        }
    }
    assert!(updates >= 3, "{updates}");
    assert!(seen.len() >= 5 || !healthy.draws, "{}", seen.len());
    // Nothing of the lost devices is left over.
    for _ in 0..4 {
        for rig in [&mut healthy, &mut quiet, &mut resent] {
            rig.draw()?;
        }
    }
    assert_eq!(quiet.textures(), healthy.textures());
    assert_eq!(resent.textures(), healthy.textures());
    Ok(())
}

/// An atlas page of one value.
fn plain(size: u32, value: u8) -> Res<TexturePage> {
    let texels = vec![value; (size * size) as usize];
    Ok(TexturePage::from_pixels(
        size,
        size,
        TextureFormat::R8,
        texels,
    )?)
}

/// The base color with the textures over it, side by side in columns of 8 pixels.
fn columns(textures: &[TextureRef]) -> UiMesh {
    let mut mesh = UiMesh::new();
    quad(&mut mesh, ALL, TextureRef::None, BASE_COLOR, FULL);
    for (i, texture) in textures.iter().enumerate() {
        let x = i as f32 * 8.0;
        let column = ([x, 0.0], [x + 8.0, SIZE as f32]);
        quad(&mut mesh, column, *texture, WHITE, FULL);
    }
    mesh
}

/// The frame in which the device goes carries every kind of page command the bridge records.
#[test]
fn pages_survive_a_device_lost_in_their_upload() -> Res {
    let mut healthy = Rig::new(SIZE, SIZE)?;
    let mut quiet = Rig::new(SIZE, SIZE)?;
    let mut forgetful = Rig::new(SIZE, SIZE)?;
    let report = UiReport::new();
    let mut images = ImageStore::new();
    let kept = images.add(1, 1, vec![200, 30, 60, 255])?;
    let removed = images.add(1, 1, vec![30, 200, 60, 255])?;
    let mut atlas = vec![plain(8, 0)?, plain(8, 255)?];
    macro_rules! send {
        ($mesh:expr, $($rig:expr),+) => {{
            let textures = UiTextures::new(&atlas, images.entries(), images.removed());
            let output = UiOutput::new($mesh, Consumed::NONE, &[], &report).with_textures(textures);
            let sent = [$($rig.send(&output)?),+];
            atlas.iter_mut().for_each(TexturePage::clear_dirty);
            images.clear_frame();
            sent
        }};
    }
    let before = columns(&[
        TextureRef::Atlas(0),
        TextureRef::Atlas(1),
        TextureRef::Image(kept),
        TextureRef::Image(removed),
    ]);
    send!(&before, healthy, quiet, forgetful);
    let first = healthy.draw()?;
    assert!(quiet.draw()? == first && forgetful.draw()? == first);

    // An update, another size, two new pages and a removal, all in the frame that is lost.
    atlas[0].write(0, 2, 8, 2, &[255; 16]);
    atlas[1] = plain(16, 128)?;
    atlas.push(plain(4, 255)?);
    images.remove(removed)?;
    let added = images.add(1, 1, vec![30, 60, 200, 255])?;
    let after = columns(&[
        TextureRef::Atlas(0),
        TextureRef::Atlas(1),
        TextureRef::Image(kept),
        TextureRef::Image(added),
        TextureRef::Atlas(2),
    ]);
    let [sent, ..] = send!(&after, healthy, quiet, forgetful);
    assert_eq!((sent.pages_updated, sent.pages_recreated), (1, 1));
    assert_eq!((sent.pages_created, sent.pages_freed), (2, 1));
    quiet.lose_in_upload()?;
    forgetful.lose_in_upload()?;

    // Nothing is sent again, and everything is there.
    let pixels = quiet.draw()?;
    let half = blend([255; 3], 128.0 / 255.0, BASE);
    quiet.expect(&pixels, (4, 15), BASE, "above the updated rectangle");
    quiet.expect(&pixels, (4, 16), [255; 3], "the updated rectangle");
    quiet.expect(&pixels, (4, 32), BASE, "below the updated rectangle");
    quiet.expect(&pixels, (12, 32), half, "a page of another size");
    quiet.expect(&pixels, (20, 32), [200, 30, 60], "an image from before");
    quiet.expect(&pixels, (28, 32), [30, 60, 200], "a new image");
    quiet.expect(&pixels, (36, 32), [255; 3], "a new page");
    assert!(healthy.draw()? == pixels, "after the recovery");

    // The next update finds the page as the bridge left it. `invalidate` is the wrong thing to do:
    // it draws the same, but the pages that the renderer restored are nobody's from then on.
    forgetful.bridge.invalidate();
    atlas[0].write(0, 5, 8, 1, &[255; 8]);
    let [_, sent, again] = send!(&after, healthy, quiet, forgetful);
    assert_eq!((sent.pages_updated, sent.pages_created), (1, 0));
    assert_eq!((again.pages_updated, again.pages_created), (0, 5));
    let want = healthy.draw()?;
    healthy.expect(&want, (4, 40), [255; 3], "the second update");
    assert!(quiet.draw()? == want, "the update after the recovery");
    assert!(forgetful.draw()? == want, "everything again");
    // Destroyed textures leave when the frames in flight are done.
    for _ in 0..4 {
        for rig in [&mut healthy, &mut quiet, &mut forgetful] {
            rig.draw()?;
        }
    }
    assert_eq!(quiet.textures(), healthy.textures());
    assert_eq!(forgetful.textures(), healthy.textures() + 5);
    Ok(())
}
