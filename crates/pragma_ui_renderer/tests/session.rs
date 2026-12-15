//! A real `Ui` with widgets through the bridge: after every frame the simulated renderer pages
//! equal the UI's atlas pages, unchanged frames send nothing, typing uploads small rectangles.

#![allow(clippy::arithmetic_side_effects, clippy::panic, missing_docs)]

mod common;

use common::{Cmd, Recorder, target};
use pragma_ui::core::geometry::{Rect, Size};
use pragma_ui::core::input::{InputEvent, PointerButton, PointerEvent, UserId};
use pragma_ui::core::mesh::TextureRef;
use pragma_ui::prelude::*;
use pragma_ui::widgets::ImWidgets;
use pragma_ui_renderer::UiBridge;

type Res = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_widget_session_mirrors_every_page() -> Res {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let mut r = Recorder::new();
    let mut bridge = UiBridge::new(target(&r));
    let viewport = Size::new(480.0, 320.0);
    let mut name = String::from("pragma");
    let mut on = false;
    let mut field = None;
    let mut sent_frames = 0;
    let mut quiet_frames = 0;
    for frame in 0..40_u32 {
        let center = field.and_then(|n| ui.rect(n)).map(Rect::center);
        let events: Vec<InputEvent> = match (frame, center) {
            (5, Some(c)) => vec![
                PointerEvent::moved(c).into(),
                PointerEvent::pressed(c, PointerButton::Primary).into(),
                PointerEvent::released(c, PointerButton::Primary).into(),
            ],
            (10..=16, _) => vec![InputEvent::Text {
                user: UserId::PRIMARY,
                text: ["ж", "q", "Ё", "7", "!", "ß", "z"][(frame - 10) as usize].to_owned(),
            }],
            _ => Vec::new(),
        };
        let input = UiInput::new(f64::from(frame) / 30.0, viewport)
            .with_dt(1.0 / 30.0)
            .with_events(&events);
        let output = ui.frame_with(&pool, &input, |im| {
            im.root(|im| {
                im.heading("Bridge");
                im.checkbox("Enabled / Включено", &mut on);
                field = Some(im.text_field(&mut name).node);
            });
        })?;
        let report = bridge.update(&mut r, &output, (480, 320))?;
        for (i, page) in output.textures.atlas.iter().enumerate() {
            r.expect_page(&bridge, TextureRef::Atlas(u32::try_from(i)?), page);
        }
        let log = r.take();
        if report.frame_sent {
            sent_frames += 1;
        } else {
            quiet_frames += 1;
            // Nothing but page updates (a caret blink re-sends the frame, glyphs never stay
            // unchanged and unsent).
            assert!(!log.iter().any(|c| matches!(c, Cmd::Set(_))), "{log:?}");
        }
        // A typed character rasterizes at most a few glyphs: small rectangles, never a whole
        // page.
        if (10..=16).contains(&frame) {
            for c in &log {
                if let Cmd::Update { w, h, .. } = c {
                    assert!(w * h < 64 * 64, "frame {frame}: {c:?}");
                }
            }
        }
    }
    assert!(name.ends_with("жqЁ7!ßz"), "{name}");
    assert!(sent_frames >= 8, "{sent_frames}");
    assert!(quiet_frames >= 5, "{quiet_frames}");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    Ok(())
}
