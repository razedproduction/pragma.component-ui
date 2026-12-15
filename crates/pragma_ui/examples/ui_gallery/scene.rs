//! The gallery's application and its scripted session, shared by `ui_gallery` (software
//! rasterizer) and `pragma_ui_renderer`'s `ui_gallery_gpu` (the real renderer).

use pragma_ui::core::geometry::{Rect, Size, Vec2};
use pragma_ui::core::id::NodeId;
use pragma_ui::core::input::{
    InputEvent, Key, KeyEvent, PointerButton, PointerEvent, UserId, WheelDelta, WheelEvent,
};
use pragma_ui::prelude::*;
use pragma_ui::widgets::ImWidgets;

/// The frames of the session: 134 at 30 per second.
pub const FRAMES: u32 = 134;

/// The window, in logical pixels.
pub const VIEWPORT: Size = Size {
    width: 980.0,
    height: 620.0,
};

/// The background the gallery is drawn over (sRGB).
pub const BACKGROUND: [u8; 4] = [0x16, 0x18, 0x1d, 255];

/// The application state the panels edit, and the nodes the script aims at.
pub struct App {
    show_grid: bool,
    vsync: bool,
    volume: f32,
    exposure: f32,
    name: String,
    clicks: u32,
    pub targets: Targets,
}

#[derive(Default, Clone, Copy)]
pub struct Targets {
    button: Option<NodeId>,
    checkbox: Option<NodeId>,
    slider: Option<NodeId>,
    field: Option<NodeId>,
    header: Option<NodeId>,
    scroll: Option<NodeId>,
    drag: Option<NodeId>,
}

impl App {
    pub fn new() -> Self {
        Self {
            show_grid: false,
            vsync: true,
            volume: 0.35,
            exposure: 1.0,
            name: "pragma".to_owned(),
            clicks: 0,
            targets: Targets::default(),
        }
    }

    pub fn build(&mut self, im: &mut Im<'_>) {
        let t = &mut self.targets;
        im.root(|im| {
            im.heading("pragma UI — editor slice U2–U4 · галерея виджетов");
            im.row(|im| {
                im.window("Widgets / Виджеты", |im| {
                    im.label("Buttons, check boxes, sliders and fields in the dark theme.");
                    im.row(|im| {
                        let b = im.button("Apply");
                        if b.clicked {
                            self.clicks += 1;
                        }
                        t.button = Some(b.node);
                        im.button("Отмена");
                        im.small(&format!("clicked {} ×", self.clicks));
                    });
                    t.checkbox = Some(
                        im.checkbox("Show grid / Показать сетку", &mut self.show_grid)
                            .node,
                    );
                    im.checkbox("VSync", &mut self.vsync);
                    t.slider = Some(im.slider("Volume", &mut self.volume, 0.0..=1.0).node);
                    t.drag = Some(im.drag_value("Exposure", &mut self.exposure, 0.01).node);
                    im.separator();
                    im.small("Name / Имя:");
                    t.field = Some(im.text_field(&mut self.name).node);
                });
                im.window("Text / Текст", |im| {
                    im.label(
                        "Съешь же ещё этих мягких французских булок, да выпей чаю. \
                         The quick brown fox jumps over the lazy dog — 0123456789.",
                    );
                    im.small("Kerning: AVATAR, Wave, «ёлки-палки», №42, 100 €.");
                    let section =
                        im.collapsing("Advanced settings / Дополнительно", |im| {
                            im.label("Shadows: cascaded, 4 splits");
                            im.label("Ambient occlusion: on");
                            im.button("Reset to defaults");
                        });
                    t.header = Some(section.header.node);
                    im.small("Scroll area / Прокрутка:");
                    t.scroll = im.scroll_area(150.0, |im| {
                        for i in 0..30 {
                            im.id(i).label(&format!("Entity #{i:02} · сущность {i}"));
                        }
                        im.parent()
                    });
                });
            });
        });
    }
}

/// A scripted step: events for one frame.
pub fn script(frame: u32, t: &Targets, ui: &Ui) -> Vec<InputEvent> {
    let center = |n: Option<NodeId>| n.and_then(|n| ui.rect(n)).map(Rect::center);
    let left_of = |n: Option<NodeId>, dx: f32| {
        n.and_then(|n| ui.rect(n))
            .map(|r| Vec2::new(r.min.x + dx, r.center().y))
    };
    let mv = |p: Vec2| InputEvent::from(PointerEvent::moved(p));
    let down = |p: Vec2| InputEvent::from(PointerEvent::pressed(p, PointerButton::Primary));
    let up = |p: Vec2| InputEvent::from(PointerEvent::released(p, PointerButton::Primary));
    let mut ev = Vec::new();
    let lerp = |a: Vec2, b: Vec2, k: f32| a + (b - a) * k;
    let start = Vec2::new(40.0, 560.0);
    match frame {
        // Glide to the button and hover it.
        1..=10 => {
            if let Some(b) = center(t.button) {
                ev.push(mv(lerp(start, b, frame as f32 / 10.0)));
            }
        }
        12 => {
            if let Some(b) = center(t.button) {
                ev.extend([down(b)]);
            }
        }
        14 => {
            if let Some(b) = center(t.button) {
                ev.extend([up(b)]);
            }
        }
        // To the check box, click it.
        16..=24 => {
            if let (Some(a), Some(b)) = (center(t.button), left_of(t.checkbox, 8.0)) {
                ev.push(mv(lerp(a, b, (frame - 15) as f32 / 9.0)));
            }
        }
        26 => {
            if let Some(b) = left_of(t.checkbox, 8.0) {
                ev.extend([down(b), up(b)]);
            }
        }
        // Drag the slider from 35 % to 80 %.
        30 => {
            if let Some(s) = t.slider.and_then(|n| ui.rect(n)) {
                ev.push(mv(Vec2::new(s.min.x + 120.0, s.center().y)));
            }
        }
        32 => {
            if let Some(s) = t.slider.and_then(|n| ui.rect(n)) {
                ev.push(down(Vec2::new(s.min.x + 120.0, s.center().y)));
            }
        }
        33..=50 => {
            if let Some(s) = t.slider.and_then(|n| ui.rect(n)) {
                ev.push(mv(Vec2::new(
                    s.min.x + 120.0 + (frame - 32) as f32 * 4.0,
                    s.center().y,
                )));
            }
        }
        52 => {
            if let Some(s) = t.slider.and_then(|n| ui.rect(n)) {
                ev.push(up(Vec2::new(s.min.x + 192.0, s.center().y)));
            }
        }
        // Click into the text field and type.
        56 => {
            if let Some(f) = center(t.field) {
                ev.extend([mv(f), down(f), up(f)]);
                ev.push(KeyEvent::pressed(Key::End).into());
            }
        }
        58..=72 => {
            let text = ", привет!";
            let chars: Vec<char> = text.chars().collect();
            let i = (frame - 58) as usize;
            if let Some(c) = chars.get(i) {
                ev.push(InputEvent::Text {
                    user: UserId::PRIMARY,
                    text: c.to_string(),
                });
            }
        }
        // Open the collapsing header.
        76..=84 => {
            if let (Some(a), Some(b)) = (center(t.field), center(t.header)) {
                ev.push(mv(lerp(a, b, (frame - 75) as f32 / 9.0)));
            }
        }
        86 => {
            if let Some(b) = center(t.header) {
                ev.extend([down(b), up(b)]);
            }
        }
        // Scroll the list.
        90..=110 => {
            if let Some(s) = center(t.scroll) {
                ev.push(mv(s));
                if frame.is_multiple_of(2) {
                    ev.push(WheelEvent::new(s, WheelDelta::Lines(Vec2::new(0.0, 0.5))).into());
                }
            }
        }
        // Keyboard focus: Tab to the next widgets (focus rings).
        114 | 120 | 126 => ev.push(KeyEvent::pressed(Key::Tab).into()),
        _ => {}
    }
    ev
}
