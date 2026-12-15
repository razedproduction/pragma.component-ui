//! `editor_mock`: a mock editor built from the editor widgets of slice U5 — a menu bar, docks
//! (the hierarchy as a tree with lazy children, the scene view as a viewport node on an external
//! texture, the inspector as a property grid, a log of 10 000 lines in a virtualized list), a
//! context menu, a combo, a tab dragged to another dock and a splitter — drawn headless by
//! `ui_gallery`'s software rasterizer into PNG files.
//!
//! It runs a scripted session and writes:
//!
//! - `editor.png` and one PNG per step of interest (`editor_menu.png`, `editor_context_menu.png`,
//!   `editor_combo.png`, `editor_viewport.png`, `editor_tab_drag.png`, `editor_docked.png`,
//!   `editor_interaction.png`);
//! - `frames/frame_NNNN.png`: every frame with the pointer, for a video (`ffmpeg`).
//!
//! The same session runs on 1 and 4 workers; the mesh hashes must be equal frame by frame. The
//! same scene drawn by the real renderer is `pragma_ui_renderer`'s `editor_mock_gpu`.
//!
//! ```text
//! cargo run -p pragma_ui --example editor_mock --release -- [output-dir]
//! ```

// An example: a failure is reported by `main`; indexing is on buffers it sized itself.
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap,
    clippy::needless_range_loop,
    clippy::chunks_exact_to_as_chunks,
    clippy::too_many_lines,
    dead_code,
    missing_docs
)]

#[path = "../ui_gallery/raster.rs"]
mod raster;
mod scene;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pragma_ui::core::texture::{TextureFormat, TexturePage};
use pragma_ui::prelude::*;
use scene::{App, BACKGROUND, SCENE_SIZE, SCENE_TEXTURE, Script, VIEWPORT, scene_pixels};

/// Frames after the session ends.
const TAIL: u32 = 8;

fn run(workers: usize, out: Option<&Path>) -> Result<Vec<u64>, Box<dyn std::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(workers))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let mut app = App::new();
    let mut script = Script::new();
    let texture = TexturePage::from_pixels(
        SCENE_SIZE.0,
        SCENE_SIZE.1,
        TextureFormat::Rgba8,
        scene_pixels(),
    )?;
    let mut hashes = Vec::new();
    let (w, h) = (VIEWPORT.width as u32, VIEWPORT.height as u32);
    if let Some(out) = out {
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
        hashes.push(output.mesh_hash());
        for w in output.report.warnings() {
            eprintln!("frame {frame}: {w}");
        }
        if let Some(out) = out {
            let mut canvas = raster::Canvas::new(w, h, BACKGROUND);
            raster::draw_with_externals(
                &mut canvas,
                output.mesh,
                &output.textures,
                &[(SCENE_TEXTURE, &texture)],
            );
            if let Some(name) = script.shot {
                raster::save_png(&canvas, &out.join(format!("{name}.png")))?;
            }
            let p = script.pointer();
            raster::draw_cursor(&mut canvas, p.x, p.y, 1.0);
            raster::save_png(&canvas, &out.join(format!("frames/frame_{frame:04}.png")))?;
        }
        frame += 1;
    }
    Ok(hashes)
}

fn main() -> ExitCode {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/editor_mock".into()),
    );
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let one = run(1, Some(&out))?;
        let four = run(4, None)?;
        if one != four {
            return Err("mesh hashes differ between 1 and 4 workers".into());
        }
        println!(
            "editor_mock: {} frames written to {}, equal on 1 and 4 workers",
            one.len(),
            out.display()
        );
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("editor_mock: {e}");
            ExitCode::FAILURE
        }
    }
}
