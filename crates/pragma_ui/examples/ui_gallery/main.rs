//! `ui_gallery`: every widget of the editor slice in the default dark theme, drawn headless by a
//! software rasterizer into PNG files (roadmap U2–U4).
//!
//! It runs a scripted session — hover, a click on a check box, a slider drag, typing in a text
//! field, opening a collapsing header, scrolling, keyboard focus — and writes:
//!
//! - `gallery.png`: the gallery at rest, and `gallery@2x.png` at scale 2;
//! - `gallery_interaction.png`: after the session (focus ring, typed text, open section);
//! - `frames/frame_NNNN.png`: every frame of the session, for a video (`ffmpeg`).
//!
//! The same session runs on 1 and 4 workers; the mesh hashes must be equal frame by frame.
//!
//! ```text
//! cargo run -p pragma_ui --example ui_gallery --release -- [output-dir]
//! ffmpeg -framerate 30 -i out/frames/frame_%04d.png -pix_fmt yuv420p out/ui_gallery.mp4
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
    missing_docs
)]

mod raster;
mod scene;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pragma_ui::core::geometry::Vec2;
use pragma_ui::core::input::InputEvent;
use pragma_ui::prelude::*;
use scene::{App, BACKGROUND, FRAMES, VIEWPORT, script};

fn run(
    workers: usize,
    scale: f32,
    out: Option<&Path>,
) -> Result<Vec<u64>, Box<dyn std::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(workers))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let mut app = App::new();
    let viewport = VIEWPORT;
    let mut hashes = Vec::new();
    let mut pointer: Option<Vec2> = None;
    let (w, h) = (
        (viewport.width * scale) as u32,
        (viewport.height * scale) as u32,
    );
    if let Some(out) = out {
        std::fs::create_dir_all(out.join("frames"))?;
    }
    for frame in 0..FRAMES {
        let events = if frame == 0 {
            Vec::new()
        } else {
            script(frame, &app.targets, &ui)
        };
        for e in &events {
            if let InputEvent::Pointer(p) = e {
                pointer = Some(p.position);
            }
        }
        let time = f64::from(frame) / 30.0;
        let input = UiInput::new(time, viewport)
            .with_dt(1.0 / 30.0)
            .with_scale_factor(scale)
            .with_events(&events);
        let output = ui.frame_with(&pool, &input, |im| app.build(im))?;
        hashes.push(output.mesh_hash());
        if let Some(out) = out {
            let mut canvas = raster::Canvas::new(w, h, BACKGROUND);
            raster::draw(&mut canvas, output.mesh, &output.textures);
            if scale == 1.0 {
                let mut with_cursor = raster::Canvas {
                    width: canvas.width,
                    height: canvas.height,
                    pixels: canvas.pixels.clone(),
                };
                if let Some(p) = pointer {
                    raster::draw_cursor(&mut with_cursor, p.x, p.y, 1.0);
                }
                raster::save_png(
                    &with_cursor,
                    &out.join(format!("frames/frame_{frame:04}.png")),
                )?;
                if frame == 2 {
                    raster::save_png(&canvas, &out.join("gallery.png"))?;
                }
                if frame == FRAMES - 1 {
                    raster::save_png(&canvas, &out.join("gallery_interaction.png"))?;
                }
            } else if frame == 2 {
                raster::save_png(&canvas, &out.join("gallery@2x.png"))?;
                break;
            }
        }
        for w in output.report.warnings() {
            eprintln!("frame {frame}: {w}");
        }
    }
    Ok(hashes)
}

fn main() -> ExitCode {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/ui_gallery".into()),
    );
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let one = run(1, 1.0, Some(&out))?;
        run(1, 2.0, Some(&out))?;
        let four = run(4, 1.0, None)?;
        if one != four {
            return Err("mesh hashes differ between 1 and 4 workers".into());
        }
        println!(
            "ui_gallery: {} frames written to {}, equal on 1 and 4 workers",
            one.len(),
            out.display()
        );
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ui_gallery: {e}");
            ExitCode::FAILURE
        }
    }
}
