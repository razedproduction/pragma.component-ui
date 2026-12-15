//! `editor_mock_gpu`: `pragma_ui`'s `editor_mock` — a mock editor of the slice-U5 widgets: menu
//! bar, docks with a hierarchy tree, a scene viewport, a property-grid inspector and a
//! 10 000-line log, a context menu, a combo, a tab dragged to another dock — and the same
//! scripted session, drawn by **the real renderer** through [`UiBridge`] on an offscreen surface
//! read back every frame (editor slice U5, DECISIONS.md #64).
//!
//! The scene view is a viewport node on `ExternalTexture(1)`; the bridge maps it to a renderer
//! texture asset (`UiTexture::Asset`) holding a test image, as an editor maps it to its scene
//! render target. Each frame is also drawn by the software rasterizer and the two are compared.
//!
//! It writes, under `OUT/<adapter>/`: `editor*.png` at the session's steps of interest,
//! `frames/frame_NNNN.png` (every frame with the pointer, for a video) and `compare_*.png`
//! (renderer, software rasterizer, difference ×4) for the screenshots. The session runs on 1 and
//! 4 workers: mesh hashes and read-back pixels must be equal frame by frame.
//!
//! ```text
//! cargo run --release -p pragma_ui_renderer --example editor_mock_gpu -- --adapter lavapipe --out target/ui-e3
//! cargo run --release -p pragma_ui_renderer --example editor_mock_gpu -- --adapter warp --out target/ui-e3
//! cargo run --release -p pragma_ui_renderer --example editor_mock_gpu                    # null backend, no images
//! ```

// An example: a failure is reported by `main`; indexing is on buffers it sized itself.
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::needless_range_loop,
    clippy::chunks_exact_to_as_chunks,
    clippy::too_many_lines,
    dead_code,
    missing_docs
)]

#[path = "../../../pragma_ui/examples/ui_gallery/raster.rs"]
mod raster;
#[path = "../../../pragma_ui/examples/editor_mock/scene.rs"]
mod scene;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pragma_renderer::core::{
    FrameInput, FrameOutcome, ImageData, ImageFormat, RenderFeature, RenderTarget, Renderer,
    RendererDescriptor, SurfaceDesc,
};
use pragma_renderer::d2::{UiCommands as _, UiFrame, UiRenderer, UiTexture, UiVertex as RVertex};
use pragma_renderer::pragma_math::Vec2 as RVec2;
use pragma_renderer::pragma_rhi::{
    Adapter, Backend, Backends, DeviceType, Instance, InstanceDescriptor,
};
use pragma_ui::core::texture::{TextureFormat, TexturePage};
use pragma_ui::prelude::*;
use pragma_ui_renderer::UiBridge;
use scene::{App, BACKGROUND, SCENE_SIZE, SCENE_TEXTURE, Script, VIEWPORT, scene_pixels};

/// Frames after the session ends.
const TAIL: u32 = 8;

type Res<T> = Result<T, Box<dyn Error>>;

// -------------------------------------------------------------------------------------------
// The adapter.

/// The name of a software adapter.
fn software_name(adapter: &Adapter) -> Option<&'static str> {
    let info = adapter.info();
    match (info.backend, info.device_type) {
        (Backend::Dx12, DeviceType::Cpu) => Some("warp"),
        (Backend::Vulkan, DeviceType::Cpu) if info.name.contains("llvmpipe") => Some("lavapipe"),
        (Backend::Null, _) => Some("null"),
        _ => None,
    }
}

fn adapter(name: &str) -> Res<(Instance, Adapter)> {
    let instance = if name == "null" {
        Instance::new(&InstanceDescriptor::null())
    } else {
        Instance::new(&InstanceDescriptor {
            backends: Backends::VULKAN | Backends::DX12,
            ..InstanceDescriptor::default()
        })
    };
    let adapter = instance
        .adapters()
        .into_iter()
        .find(|a| name == "any" || software_name(a) == Some(name))
        .ok_or_else(|| format!("the `{name}` adapter is not present"))?;
    Ok((instance, adapter))
}

// -------------------------------------------------------------------------------------------
// The session.

/// What a run gives back: per frame, the mesh hash and the read-back pixel hash.
#[derive(PartialEq, Eq, Debug)]
struct Hashes {
    mesh: Vec<u64>,
    pixels: Vec<u64>,
}

/// Totals of the bridge over a run.
#[derive(Default, Debug)]
struct Totals {
    frames_sent: u32,
    pages_created: u32,
    pages_updated: u32,
    bytes_uploaded: u64,
    ui_batches: u64,
}

/// The difference between the renderer and the software rasterizer.
#[derive(Default, Debug, Clone, Copy)]
struct Diff {
    /// The mean absolute difference per channel, 0..255.
    mean: f64,
    /// The share of pixels where some channel differs by more than 24.
    over: f64,
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A full-surface quad in the background color: layer -1, set once and kept by the renderer.
fn background(target: RenderTarget, (w, h): (u32, u32)) -> Res<UiFrame> {
    let mut frame = UiFrame::new(target).with_layer(-1).with_layout_size(w, h);
    let (w, h) = (w as f32, h as f32);
    let v = |x: f32, y: f32| RVertex::new(RVec2::new(x, y), RVec2::ZERO, BACKGROUND);
    frame.push_mesh(
        UiTexture::White,
        None,
        &[v(0.0, 0.0), v(w, 0.0), v(w, h), v(0.0, h)],
        &[0, 1, 2, 0, 2, 3],
    )?;
    Ok(frame)
}

/// Read-back RGBA8 (opaque) as a rasterizer canvas.
fn canvas(texels: &[u8], width: u32, height: u32) -> raster::Canvas {
    raster::Canvas {
        width,
        height,
        pixels: texels
            .chunks_exact(4)
            .map(|p| [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0))
            .collect(),
    }
}

/// The difference outside `mask` (the viewport: the renderer samples its texture bilinearly,
/// the software rasterizer nearest, so a stretched checkerboard differs there by design).
fn compare(
    gpu: &[u8],
    soft: &[u8],
    width: u32,
    mask: Option<pragma_ui::core::geometry::Rect>,
) -> Diff {
    let mut sum = 0u64;
    let mut over = 0u64;
    let mut counted = 0u64;
    for (i, (a, b)) in gpu.chunks_exact(4).zip(soft.chunks_exact(4)).enumerate() {
        let (x, y) = (
            (i as u32 % width) as f32 + 0.5,
            (i as u32 / width) as f32 + 0.5,
        );
        if mask.is_some_and(|m| {
            x >= m.min.x - 2.0 && x <= m.max.x + 2.0 && y >= m.min.y - 2.0 && y <= m.max.y + 2.0
        }) {
            continue;
        }
        counted += 1;
        let mut worst = 0;
        for c in 0..3 {
            let d = a[c].abs_diff(b[c]);
            sum += u64::from(d);
            worst = worst.max(d);
        }
        if worst > 24 {
            over += 1;
        }
    }
    let pixels = counted.max(1) as f64;
    Diff {
        mean: sum as f64 / (pixels * 3.0),
        over: over as f64 / pixels,
    }
}

/// The renderer, the software rasterizer and |difference| × 4, side by side.
fn side_by_side(gpu: &[u8], soft: &[u8], width: u32, height: u32) -> raster::Canvas {
    let mut out = raster::Canvas::new(width * 3, height, [0, 0, 0, 255]);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let i = (y * width as usize + x) * 4;
            let row = y * width as usize * 3;
            let px = |p: &[u8]| [p[0], p[1], p[2], 255].map(|v| f32::from(v) / 255.0);
            out.pixels[row + x] = px(&gpu[i..i + 4]);
            out.pixels[row + width as usize + x] = px(&soft[i..i + 4]);
            let mut d = [1.0; 4];
            for c in 0..3 {
                d[c] = (f32::from(gpu[i + c].abs_diff(soft[i + c])) * 4.0 / 255.0).min(1.0);
            }
            out.pixels[row + 2 * width as usize + x] = d;
        }
    }
    out
}

struct Run<'a> {
    adapter: &'a str,
    workers: usize,
    out: Option<&'a Path>,
}

fn run(options: &Run<'_>, totals: &mut Totals, diffs: &mut Vec<(u32, Diff)>) -> Res<Hashes> {
    let (_instance, adapter) = adapter(options.adapter)?;
    let gpu = options.adapter != "null";
    let features: Vec<Box<dyn RenderFeature>> = vec![Box::new(UiRenderer::new())];
    let mut renderer = Renderer::new(&adapter, &RendererDescriptor::default(), features)?;
    let size = (VIEWPORT.width as u32, VIEWPORT.height as u32);
    let surface = renderer.add_offscreen_surface(&SurfaceDesc {
        width: size.0,
        height: size.1,
        ..SurfaceDesc::default()
    })?;
    let target = RenderTarget::Surface(surface);
    let mut bridge = UiBridge::new(target);

    // The scene view's texture: a renderer texture asset the viewport node's external texture
    // is mapped to (an editor maps its scene render target the same way).
    let pixels = scene_pixels();
    let soft_texture = TexturePage::from_pixels(
        SCENE_SIZE.0,
        SCENE_SIZE.1,
        TextureFormat::Rgba8,
        pixels.clone(),
    )?;
    let mut commands = renderer.commands();
    commands.set_ui(background(target, size)?);
    let scene_texture = commands.add_texture(ImageData::new(
        ImageFormat::Rgba8UnormSrgb,
        SCENE_SIZE.0,
        SCENE_SIZE.1,
        pixels,
    )?);
    renderer.apply(commands)?;
    bridge.set_external(SCENE_TEXTURE, Some(UiTexture::Asset(scene_texture)));

    let pool = ThreadPool::new(PoolConfig::default().with_workers(options.workers))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let mut app = App::new();
    let mut script = Script::new();
    let mut input_frame = FrameInput::fixed(0, 1.0 / 30.0);
    let mut hashes = Hashes {
        mesh: Vec::new(),
        pixels: Vec::new(),
    };
    if let Some(out) = options.out {
        std::fs::create_dir_all(out.join("frames"))?;
    }
    let mut frame = 0u32;
    let mut tail = 0;
    while tail < TAIL {
        let events = if frame == 0 {
            Vec::new()
        } else {
            script.events(&app.targets, &ui)
        };
        if script.done() {
            tail += 1;
        }
        let input = UiInput::new(f64::from(frame) / 30.0, VIEWPORT)
            .with_dt(1.0 / 30.0)
            .with_events(&events);
        let output = ui.frame_with(&pool, &input, |im| app.build(im))?;
        for w in output.report.warnings() {
            eprintln!("frame {frame}: {w}");
        }
        hashes.mesh.push(output.mesh_hash());

        // The bridge: pages and the frame as commands.
        let mut commands = renderer.commands();
        let sent = bridge.update(&mut commands, &output, size)?;
        renderer.apply(commands)?;
        let report = renderer.render(&pool, &input_frame)?;
        input_frame = input_frame.next(1.0 / 30.0);
        if report.outcome != FrameOutcome::Presented {
            return Err(format!("frame {frame}: {:?}", report.outcome).into());
        }
        if !report.warnings.is_empty() || !report.quarantined.is_empty() {
            return Err(format!(
                "frame {frame}: {:?} {:?}",
                report.warnings, report.quarantined
            )
            .into());
        }
        totals.frames_sent += u32::from(sent.frame_sent);
        totals.pages_created += sent.pages_created;
        totals.pages_updated += sent.pages_updated;
        totals.bytes_uploaded += sent.bytes_uploaded;
        totals.ui_batches += u64::from(report.counters.ui_batches);
        if options.workers == 1 {
            println!(
                "frame {frame:3}: sent {:5}, pages +{} ~{} ({:6} bytes), ui {} batches, {} triangles",
                sent.frame_sent,
                sent.pages_created,
                sent.pages_updated,
                sent.bytes_uploaded,
                report.counters.ui_batches,
                report.counters.triangles,
            );
        }
        frame += 1;
        if !gpu {
            continue;
        }
        let texels = renderer.read_surface(surface)?;
        hashes.pixels.push(fnv(&texels));
        let Some(out) = options.out else { continue };
        let frame = frame - 1;

        // The software rasterizer on the same output.
        let mut soft = raster::Canvas::new(size.0, size.1, BACKGROUND);
        raster::draw_with_externals(
            &mut soft,
            output.mesh,
            &output.textures,
            &[(SCENE_TEXTURE, &soft_texture)],
        );
        let soft = soft.rgba8();
        let diff = compare(&texels, &soft, size.0, app.targets.viewport);
        // The drop hint of a dragged tab is a large translucent area: blended in linear light by
        // the renderer and in sRGB values by the rasterizer, it differs by design (DECISIONS.md
        // #63), so those frames are shown (`compare_*`) but not checked.
        if !app.targets.dragging {
            diffs.push((frame, diff));
        }
        let image = canvas(&texels, size.0, size.1);
        if let Some(name) = script.shot {
            raster::save_png(&image, &out.join(format!("{name}.png")))?;
            raster::save_png(
                &side_by_side(&texels, &soft, size.0, size.1),
                &out.join(format!("compare_{frame:04}_{name}.png")),
            )?;
        }
        let mut with_cursor = image;
        let p = script.pointer();
        raster::draw_cursor(&mut with_cursor, p.x, p.y, 1.0);
        raster::save_png(
            &with_cursor,
            &out.join(format!("frames/frame_{frame:04}.png")),
        )?;
    }
    // Shutdown: the bridge frees its pages and clears its layer.
    let mut commands = renderer.commands();
    bridge.release(&mut commands);
    commands.remove_texture(scene_texture);
    renderer.apply(commands)?;
    renderer.wait_idle()?;
    Ok(hashes)
}

// -------------------------------------------------------------------------------------------

struct Options {
    adapter: String,
    out: Option<PathBuf>,
}

fn options() -> Res<Options> {
    let mut options = Options {
        adapter: "null".to_owned(),
        out: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--adapter" => options.adapter = args.next().ok_or("--adapter needs a name")?,
            "--out" => options.out = Some(args.next().ok_or("--out needs a directory")?.into()),
            other => return Err(format!("unknown argument `{other}`").into()),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let result = options().and_then(|options| {
        let (_, adapter_info) = adapter(&options.adapter)?;
        let info = adapter_info.info();
        println!("adapter: {:?} {}", info.backend, info.name);
        let out = options.out.as_ref().map(|o| o.join(&options.adapter));
        let mut totals = Totals::default();
        let mut diffs = Vec::new();
        let one = run(
            &Run {
                adapter: &options.adapter,
                workers: 1,
                out: out.as_deref(),
            },
            &mut totals,
            &mut diffs,
        )?;
        let four = run(
            &Run {
                adapter: &options.adapter,
                workers: 4,
                out: None,
            },
            &mut Totals::default(),
            &mut Vec::new(),
        )?;
        if one != four {
            return Err("mesh or pixel hashes differ between 1 and 4 workers".into());
        }
        println!(
            "editor_mock_gpu: {} frames, {} sent to the renderer, {} pages created, {} partial updates, {} bytes uploaded, {} UI batches drawn; equal on 1 and 4 workers",
            one.mesh.len(),
            totals.frames_sent,
            totals.pages_created,
            totals.pages_updated,
            totals.bytes_uploaded,
            totals.ui_batches
        );
        if !diffs.is_empty() {
            let worst = diffs
                .iter()
                .copied()
                .fold((0, Diff::default()), |a, b| if b.1.mean > a.1.mean { b } else { a });
            let mean = diffs.iter().map(|d| d.1.mean).sum::<f64>() / diffs.len() as f64;
            println!(
                "against the software rasterizer: mean |difference| {mean:.3}/255 per channel; worst frame {} with {:.3}/255 and {:.3} % of pixels over 24",
                worst.0,
                worst.1.mean,
                worst.1.over * 100.0
            );
            // The renderer blends in linear light, the rasterizer in sRGB values: anti-aliased
            // edges and glyphs differ a little, the geometry must not. The editor is mostly small
            // text, so the bounds are a little wider than the gallery's (DECISIONS.md #64).
            if worst.1.mean > 3.0 || worst.1.over > 0.06 {
                return Err("the renderer and the software rasterizer differ too much".into());
            }
        }
        if let Some(out) = &out {
            println!("written to {}", out.display());
        }
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("editor_mock_gpu: {e}");
            ExitCode::FAILURE
        }
    }
}
