//! Input scripts against the widgets (DECISIONS.md #51): pointer, keyboard and focus, the
//! immediate facade's reconciliation and no-op frames.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use pragma_ui_runtime::core::geometry::{Size, Vec2};
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::{Key, Modifiers, UserId};
use pragma_ui_runtime::core::output::{CursorIcon, OutputRequest};
use pragma_ui_runtime::style::StateFlags;
use pragma_ui_test::{TesterConfig, UiTester};
use pragma_ui_widgets::ImWidgets;

#[derive(Default)]
struct State {
    clicks: u32,
    on: bool,
    volume: f32,
    exposure: f32,
    name: String,
    nodes: Vec<NodeId>,
    open: bool,
    scroll: Option<NodeId>,
}

fn panel(im: &mut pragma_ui_runtime::Im<'_>, s: &mut State) {
    s.nodes.clear();
    im.root(|im| {
        im.window("Test", |im| {
            let b = im.button("Press");
            if b.clicked {
                s.clicks += 1;
            }
            s.nodes.push(b.node); // 0
            s.nodes.push(im.checkbox("Enabled", &mut s.on).node); // 1
            s.nodes
                .push(im.slider("Volume", &mut s.volume, 0.0..=1.0).node); // 2
            s.nodes
                .push(im.drag_value("Exposure", &mut s.exposure, 0.1).node); // 3
            s.nodes.push(im.text_field(&mut s.name).node); // 4
            let c = im.collapsing("More", |im| {
                im.label("inside");
            });
            s.open = c.body.is_some();
            s.nodes.push(c.header.node); // 5
            s.scroll = im.scroll_area(60.0, |im| {
                for i in 0..20 {
                    im.id(i).label("row");
                }
                im.parent()
            });
        });
    });
}

fn tester() -> UiTester {
    UiTester::with_config(TesterConfig::default().with_viewport(Size::new(600.0, 600.0))).unwrap()
}

fn step(t: &mut UiTester, s: &mut State) {
    t.step_with(|im| panel(im, s)).unwrap();
}

#[test]
fn button_click_keyboard_and_hover() {
    let (mut t, mut s) = (tester(), State::default());
    step(&mut t, &mut s);
    let b = s.nodes[0];
    let c = t.center(b).unwrap();
    t.move_to(c);
    step(&mut t, &mut s);
    assert!(t.ui().state(b).contains(StateFlags::HOVERED));
    assert!(
        t.requests()
            .contains(&OutputRequest::Cursor(CursorIcon::Pointer))
    );
    t.click(b).unwrap();
    step(&mut t, &mut s);
    assert_eq!(s.clicks, 1);
    // Focused by the press; Enter activates it again.
    assert_eq!(t.ui().focused(UserId::PRIMARY), Some(b));
    assert!(!t.ui().state(b).contains(StateFlags::FOCUS_VISIBLE));
    t.key(Key::Enter);
    step(&mut t, &mut s);
    assert_eq!(s.clicks, 2);
    // A press that leaves the button before the release is not a click.
    t.drag(c, c + Vec2::new(300.0, 300.0), 3);
    step(&mut t, &mut s);
    assert_eq!(s.clicks, 2);
    t.expect_no_warnings().unwrap();
}

#[test]
fn checkbox_slider_drag_value() {
    let (mut t, mut s) = (tester(), State::default());
    step(&mut t, &mut s);
    t.click(s.nodes[1]).unwrap();
    step(&mut t, &mut s);
    assert!(s.on);
    t.click(s.nodes[1]).unwrap();
    step(&mut t, &mut s);
    assert!(!s.on, "a second click unchecks");

    // The slider's track: drag to its right end.
    let r = t.ui().rect(s.nodes[2]).unwrap();
    t.drag(
        Vec2::new(r.min.x + 90.0, r.center().y),
        Vec2::new(r.max.x + 50.0, r.center().y),
        4,
    );
    step(&mut t, &mut s);
    assert_eq!(s.volume, 1.0);
    // Arrow keys step it while focused (the press focused it).
    t.key(Key::ArrowLeft);
    step(&mut t, &mut s);
    assert!((s.volume - 0.95).abs() < 1e-4, "{}", s.volume);

    let c = t.center(s.nodes[3]).unwrap();
    t.drag(c, c + Vec2::new(30.0, 0.0), 3);
    step(&mut t, &mut s);
    assert!((s.exposure - 3.0).abs() < 1e-3, "{}", s.exposure);
    t.expect_no_warnings().unwrap();
}

#[test]
fn text_field_typing_editing_and_clipboard() {
    let (mut t, mut s) = (tester(), State::default());
    s.name = "abc".into();
    step(&mut t, &mut s);
    t.click(s.nodes[4]).unwrap();
    step(&mut t, &mut s);
    assert!(t.ui().focused(UserId::PRIMARY) == Some(s.nodes[4]));
    t.key(Key::End);
    t.type_text("dé");
    t.type_text("ф");
    step(&mut t, &mut s);
    assert_eq!(s.name, "abcdéф");
    t.key(Key::Backspace);
    step(&mut t, &mut s);
    assert_eq!(s.name, "abcdé");
    t.key_with(Key::Character('a'), Modifiers::CTRL);
    t.key_with(Key::Character('c'), Modifiers::CTRL);
    step(&mut t, &mut s);
    assert!(
        t.requests()
            .contains(&OutputRequest::ClipboardWrite("abcdé".into()))
    );
    t.key_with(Key::Character('z'), Modifiers::CTRL);
    step(&mut t, &mut s);
    assert_eq!(s.name, "abcdéф");
    // The owner changing the value updates the field.
    s.name = "reset".into();
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    assert_eq!(
        t.ui().text(t.ui().tree().first_child(s.nodes[4]).unwrap()),
        Some("reset")
    );
    assert!(
        t.ui().requests().is_empty()
            || t.ui()
                .requests()
                .iter()
                .all(|r| !matches!(r, OutputRequest::ClipboardRead { .. }))
    );
}

#[test]
fn focus_traversal_collapsing_and_scroll() {
    let (mut t, mut s) = (tester(), State::default());
    step(&mut t, &mut s);
    // Tab from nothing: the first focusable widget, with a visible focus ring.
    t.key(Key::Tab);
    step(&mut t, &mut s);
    assert_eq!(t.ui().focused(UserId::PRIMARY), Some(s.nodes[0]));
    assert!(t.ui().state(s.nodes[0]).contains(StateFlags::FOCUS_VISIBLE));
    for i in 1..=5 {
        t.key(Key::Tab);
        step(&mut t, &mut s);
        assert_eq!(t.ui().focused(UserId::PRIMARY), Some(s.nodes[i]), "tab {i}");
    }
    // Space on the focused header opens it; the body appears in the same frame.
    t.key(Key::Space);
    step(&mut t, &mut s);
    assert!(s.open);
    // Shift+Tab goes back.
    t.key_with(Key::Tab, Modifiers::SHIFT);
    step(&mut t, &mut s);
    assert_eq!(t.ui().focused(UserId::PRIMARY), Some(s.nodes[4]));

    let area = s.scroll.unwrap();
    let (content, view) = t.ui().nodes().scroll_extent(area).unwrap();
    t.ui_mut()
        .set_scroll_offset(area, [f64::MAX, f64::MAX])
        .unwrap();
    assert_eq!(
        t.ui().scroll_offset(area),
        [
            f64::from((content.width - view.width).max(0.0)),
            f64::from((content.height - view.height).max(0.0))
        ]
    );
    t.ui_mut().set_scroll_offset(area, [0.0, 0.0]).unwrap();
    let c = t.center(area).unwrap();
    t.wheel(c, 2.0);
    step(&mut t, &mut s);
    assert_eq!(t.ui().scroll_offset(area)[1], 80.0);
    t.wheel(c, 100.0);
    step(&mut t, &mut s);
    let (content, view) = t.ui().nodes().scroll_extent(area).unwrap();
    assert_eq!(
        t.ui().scroll_offset(area)[1],
        f64::from(content.height - view.height)
    );
    t.expect_no_warnings().unwrap();
}

#[test]
fn unchanged_frames_do_no_layout_or_tessellation() {
    let (mut t, mut s) = (tester(), State::default());
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    let nodes = t.ui().tree().len();
    for _ in 0..3 {
        let out = {
            t.step_with(|im| panel(im, &mut s)).unwrap();
            *t.ui().report().counters()
        };
        assert_eq!(
            (
                out.laid_out,
                out.tessellated,
                out.nodes_spawned,
                out.nodes_despawned
            ),
            (0, 0, 0, 0)
        );
    }
    assert_eq!(t.ui().tree().len(), nodes);
    // A hover changes paint only: no layout.
    t.move_to(t.center(s.nodes[0]).unwrap());
    step(&mut t, &mut s);
    let c = *t.ui().report().counters();
    assert_eq!(c.laid_out, 0);
    assert!(c.tessellated >= 1);
}

#[test]
fn keyed_reconciliation_moves_instead_of_rebuilding() {
    let mut t = tester();
    let mut order: Vec<u32> = (0..10).collect();
    let mut ids = std::collections::HashMap::new();
    for round in 0..5 {
        let mut seen = Vec::new();
        t.step_with(|im| {
            im.root(|im| {
                for &k in &order {
                    let r = im.id(k).label(&format!("item {k}"));
                    seen.push((k, r.node));
                }
            });
        })
        .unwrap();
        for (k, n) in &seen {
            // The same key keeps its node across reorders.
            assert_eq!(*ids.entry(*k).or_insert(*n), *n, "round {round} key {k}");
        }
        // The tree's order equals the call order.
        let root = t.ui().tree().roots().next().unwrap();
        let children: Vec<NodeId> = t.ui().tree().children(root).collect();
        assert_eq!(children, seen.iter().map(|(_, n)| *n).collect::<Vec<_>>());
        order.rotate_left(3);
        order.reverse();
        if round == 3 {
            order.truncate(6);
        }
    }
    let root = t.ui().tree().roots().next().unwrap();
    assert_eq!(t.ui().tree().children(root).count(), 6);
}
