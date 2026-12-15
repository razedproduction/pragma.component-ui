//! Input scripts against the editor widgets of slice U5 (DECISIONS.md #64–#68): the virtualized
//! list, the tree with lazy children, menus and context menus, the property grid, docking and
//! viewport nodes.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use pragma_ui_runtime::Im;
use pragma_ui_runtime::core::geometry::{Rect, Size, Vec2};
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::{Key, PointerButton, PointerEvent};
use pragma_ui_runtime::core::mesh::TextureRef;
use pragma_ui_runtime::core::texture::ExternalTexture;
use pragma_ui_runtime::style::StateFlags;
use pragma_ui_test::{TesterConfig, UiTester};
use pragma_ui_widgets::dock::{Axis, DockError, DockLayout, DockNode, DropZone, TabId};
use pragma_ui_widgets::inspect::{EditPhase, Property, PropertyPath, PropertyTree, PropertyValue};
use pragma_ui_widgets::list::{TreeItem, TreeModel, TreeState};
use pragma_ui_widgets::{ImWidgets, ViewportEvent};

fn tester(w: f32, h: f32) -> UiTester {
    UiTester::with_config(TesterConfig::default().with_viewport(Size::new(w, h))).unwrap()
}

// --- The virtualized list ------------------------------------------------------------------

#[test]
fn virtual_list_builds_only_rows_in_view() {
    let mut t = tester(400.0, 300.0);
    let mut built = Vec::new();
    let mut last = None;
    let frame = |t: &mut UiTester, built: &mut Vec<usize>, last: &mut Option<_>| {
        built.clear();
        t.step_with(|im| {
            im.app_root(|im| {
                *last = Some(im.virtual_list(100_000, 20.0, |im, i| {
                    built.push(i);
                    im.id(i).row_text(&format!("line {i}"));
                }));
            });
        })
        .unwrap();
    };
    frame(&mut t, &mut built, &mut last);
    frame(&mut t, &mut built, &mut last);
    let r = last.clone().unwrap();
    // 300 px of 20 px rows: 15 in view, a few more around them.
    assert!(built.len() <= 22, "{} rows built", built.len());
    assert_eq!(built.first(), Some(&0));
    assert!((r.content_height - 2_000_000.0).abs() < 1.0);
    // The tree holds the rows built, not 100 000.
    assert!(t.ui().tree().len() < 200);
    // Scrolling far down builds the rows there.
    let _ = t.ui_mut().set_scroll_offset(r.node, [0.0, 1_000_000.0]);
    frame(&mut t, &mut built, &mut last);
    frame(&mut t, &mut built, &mut last);
    assert!(built.contains(&50_000), "{built:?}");
    assert!(built.len() <= 22);
    // Wheel scrolling works through the runtime's scroll container.
    let before = last.clone().unwrap().scroll;
    t.wheel(Vec2::new(100.0, 100.0), 3.0);
    frame(&mut t, &mut built, &mut last);
    frame(&mut t, &mut built, &mut last);
    assert!(last.clone().unwrap().scroll > before);
}

// --- The tree ---------------------------------------------------------------------------------

/// Roots 0..3; item n has children n*10+1..=n*10+3 below depth 3. Counts `children` calls.
#[derive(Default)]
struct Numbers {
    asked: Vec<u64>,
}

impl TreeModel for Numbers {
    fn roots(&mut self, out: &mut Vec<TreeItem>) {
        out.extend((1..=3).map(TreeItem));
    }
    fn children(&mut self, item: TreeItem, out: &mut Vec<TreeItem>) {
        self.asked.push(item.0);
        out.extend((1..=3).map(|i| TreeItem(item.0 * 10 + i)));
    }
    fn has_children(&self, item: TreeItem) -> bool {
        item.0 < 100
    }
    fn label(&self, item: TreeItem) -> String {
        format!("item {}", item.0)
    }
}

#[test]
fn tree_asks_for_children_only_when_expanded_and_navigates() {
    let mut t = tester(300.0, 400.0);
    let mut model = Numbers::default();
    let mut state = TreeState::new();
    let frame = |t: &mut UiTester, model: &mut Numbers, state: &mut TreeState| {
        let mut r = None;
        t.step_with(|im| {
            im.app_root(|im| r = Some(im.tree_view(state, model)));
        })
        .unwrap();
        r.unwrap()
    };
    let r = frame(&mut t, &mut model, &mut state);
    assert_eq!(r.rows, 3);
    assert!(model.asked.is_empty(), "nothing is expanded");
    let r = frame(&mut t, &mut model, &mut state);
    let list = t.ui().rect(r.list.node).unwrap();
    // A click on the first row's arrow expands it; a click on its text selects it.
    t.click_at(Vec2::new(list.min.x + 12.0, list.min.y + 10.0));
    let r = frame(&mut t, &mut model, &mut state);
    assert_eq!(r.toggled, Some((TreeItem(1), true)));
    assert!(state.is_expanded(TreeItem(1)));
    model.asked.clear();
    let r = frame(&mut t, &mut model, &mut state);
    assert_eq!(r.rows, 6);
    assert_eq!(model.asked, vec![1], "only the expanded item is asked");
    // Select the second row ("item 11") and walk with the keyboard.
    t.click_at(Vec2::new(list.min.x + 120.0, list.min.y + 30.0));
    let r = frame(&mut t, &mut model, &mut state);
    assert_eq!(r.selected, Some(TreeItem(11)));
    t.key(Key::ArrowDown);
    frame(&mut t, &mut model, &mut state);
    assert_eq!(state.selected, Some(TreeItem(12)));
    t.key(Key::ArrowLeft); // a leaf-less but collapsed item: to its parent
    frame(&mut t, &mut model, &mut state);
    assert_eq!(state.selected, Some(TreeItem(1)));
    t.key(Key::ArrowLeft); // collapses
    frame(&mut t, &mut model, &mut state);
    assert!(!state.is_expanded(TreeItem(1)));
    // A secondary click asks for a context menu.
    frame(&mut t, &mut model, &mut state);
    let p = Vec2::new(list.min.x + 120.0, list.min.y + 50.0);
    t.push_input(PointerEvent::moved(p));
    t.push_input(PointerEvent::pressed(p, PointerButton::Secondary));
    t.push_input(PointerEvent::released(p, PointerButton::Secondary));
    let r = frame(&mut t, &mut model, &mut state);
    assert_eq!(r.context_menu.map(|c| c.0), Some(TreeItem(3)));
}

// --- Menus --------------------------------------------------------------------------------------

#[derive(Default)]
struct MenuState {
    file: Option<NodeId>,
    edit: Option<NodeId>,
    open_item: Option<NodeId>,
    opened: u32,
    grid: bool,
    context_item: Option<NodeId>,
    deleted: u32,
    target: Option<NodeId>,
}

fn menus(im: &mut Im<'_>, s: &mut MenuState) {
    s.open_item = None;
    s.context_item = None;
    im.app_root(|im| {
        im.menu_bar(|im| {
            im.menu("File", |im| {
                let r = im.menu_item_with("Open…", Some("Ctrl+O"), true);
                s.open_item = Some(r.node);
                if r.clicked {
                    s.opened += 1;
                }
                im.menu_separator();
                im.menu_item_with("Disabled", None, false);
            });
            s.file = im.ui().tree().first_child(im.parent().unwrap());
            im.menu("Edit", |im| {
                im.menu_check("Grid", &mut s.grid);
            });
            s.edit = im.ui().tree().last_child(im.parent().unwrap());
        });
        let target = im.button("Right-click me");
        s.target = Some(target.node);
        if t_secondary(im, target.node) {
            let at = im.ui().rect(target.node).unwrap().center();
            im.open_context_menu("ctx", at);
        }
        im.context_menu("ctx", |im| {
            let r = im.menu_item("Delete");
            s.context_item = Some(r.node);
            if r.clicked {
                s.deleted += 1;
            }
        });
    });
}

/// Whether the node got a secondary click this frame (its `Pressable` ignores those, so the test
/// attaches an `ItemInput`).
fn t_secondary(im: &mut Im<'_>, node: NodeId) -> bool {
    im.attach_once(node, pragma_ui_widgets::ItemInput::default);
    let frame = im.frame();
    im.behavior::<pragma_ui_widgets::ItemInput>(node)
        .and_then(|b| b.clicked(frame))
        .is_some_and(|c| c.button == PointerButton::Secondary)
}

#[test]
fn menu_bar_opens_switches_activates_and_closes() {
    let mut t = tester(600.0, 400.0);
    let mut s = MenuState::default();
    let step = |t: &mut UiTester, s: &mut MenuState| t.step_with(|im| menus(im, s)).unwrap();
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    assert!(s.open_item.is_none());
    t.click(s.file.unwrap()).unwrap();
    step(&mut t, &mut s);
    let item = s.open_item.expect("the File menu is open");
    assert!(t.ui().state(s.file.unwrap()).contains(StateFlags::CHECKED));
    step(&mut t, &mut s);
    // The popup is above everything: the item is hit where it is drawn.
    let c = t.center(item).unwrap();
    assert_eq!(t.ui().hit_test(c), Some(item));
    // Hovering "Edit" while File is open switches menus.
    t.move_to(t.center(s.edit.unwrap()).unwrap());
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    assert!(s.open_item.is_none());
    assert!(t.ui().state(s.edit.unwrap()).contains(StateFlags::CHECKED));
    // Back to File, activate "Open…": counted once, the menu closes.
    t.click(s.file.unwrap()).unwrap();
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    let item = s.open_item.unwrap();
    t.click(item).unwrap();
    step(&mut t, &mut s);
    assert_eq!(s.opened, 1);
    step(&mut t, &mut s);
    assert!(s.open_item.is_none(), "closed after activation");
    // A press outside closes a menu without activating anything below.
    t.click(s.file.unwrap()).unwrap();
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    assert!(s.open_item.is_some());
    t.click_at(Vec2::new(590.0, 390.0));
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    assert!(s.open_item.is_none());
    // A context menu.
    let target = s.target.unwrap();
    let p = t.center(target).unwrap();
    t.push_input(PointerEvent::moved(p));
    t.push_input(PointerEvent::pressed(p, PointerButton::Secondary));
    t.push_input(PointerEvent::released(p, PointerButton::Secondary));
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    let del = s.context_item.expect("the context menu is open");
    t.click(del).unwrap();
    step(&mut t, &mut s);
    step(&mut t, &mut s);
    assert_eq!(s.deleted, 1);
    assert!(s.context_item.is_none());
}

// --- The property grid ------------------------------------------------------------------------

#[test]
fn property_grid_reports_edits_and_one_commit_per_drag() {
    let mut t = tester(500.0, 400.0);
    let (mut visible, mut speed, mut layer) = (true, 2.0_f64, 0usize);
    let mut edits = Vec::new();
    let step = |t: &mut UiTester, v: &mut bool, sp: &mut f64, l: &mut usize, e: &mut Vec<_>| {
        let mut props = PropertyTree::new();
        let root = PropertyPath::root();
        props.push(Property::boolean("Visible", root.field("visible"), *v));
        props.push(Property::float("Speed", root.field("speed"), *sp));
        props.push(Property::enumeration(
            "Layer",
            root.field("layer"),
            *l,
            &["A", "B", "C"],
        ));
        props.push(Property::group(
            "Inner",
            root.field("inner"),
            vec![Property::int(
                "Count",
                root.field("inner").field("count"),
                3,
            )],
        ));
        let mut out = None;
        t.step_with(|im| {
            im.app_root(|im| out = Some(im.property_grid(&props)));
        })
        .unwrap();
        let out = out.unwrap();
        // The "editor" applies every edit (previews included).
        for edit in &out.edits {
            match (edit.path.to_string().as_str(), &edit.new) {
                ("visible", PropertyValue::Bool(b)) => *v = *b,
                ("speed", PropertyValue::Float(f)) => *sp = *f,
                ("layer", PropertyValue::Enum(i)) => *l = *i,
                _ => {}
            }
        }
        e.extend(out.edits);
        out.rows
    };
    step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    let mut rows = step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    assert_eq!(rows.len(), 5, "four properties and the group's child");
    let value_of = |t: &UiTester, rows: &[(PropertyPath, NodeId)], path: &str| {
        let row = rows.iter().find(|r| r.0.to_string() == path).unwrap().1;
        let name = t.ui().tree().first_child(row).unwrap();
        let value = t.ui().tree().next_sibling(name).unwrap();
        t.ui().tree().first_child(value).unwrap()
    };
    // A check box: one commit.
    t.click(value_of(&t, &rows, "visible")).unwrap();
    rows = step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    assert!(!visible);
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].phase, EditPhase::Commit);
    assert_eq!(edits[0].old, PropertyValue::Bool(true));
    edits.clear();
    // A drag over several frames: previews, then one commit from the value before the drag.
    let speed_node = value_of(&t, &rows, "speed");
    let c = t.center(speed_node).unwrap();
    t.push_input(PointerEvent::moved(c));
    t.push_input(PointerEvent::pressed(c, PointerButton::Primary));
    step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    for i in 1..=5 {
        t.push_input(PointerEvent::moved(c + Vec2::new(i as f32 * 10.0, 0.0)));
        step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    }
    t.push_input(PointerEvent::released(
        c + Vec2::new(50.0, 0.0),
        PointerButton::Primary,
    ));
    rows = step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    let commits: Vec<_> = edits
        .iter()
        .filter(|e| e.phase == EditPhase::Commit)
        .collect();
    assert!(edits.iter().any(|e| e.phase == EditPhase::Preview));
    assert_eq!(commits.len(), 1, "{edits:?}");
    assert_eq!(commits[0].old, PropertyValue::Float(2.0));
    assert_eq!(commits[0].new, PropertyValue::Float(speed));
    assert!(speed > 2.0);
    edits.clear();
    // A combo: open, choose "C".
    t.click(value_of(&t, &rows, "layer")).unwrap();
    step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    rows = step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    let combo = t.ui().rect(value_of(&t, &rows, "layer")).unwrap();
    // The third option of the popup below the combo.
    t.click_at(Vec2::new(
        combo.min.x + 20.0,
        combo.max.y + 2.0 + 4.0 + 2.0 * 25.0 + 12.0,
    ));
    step(&mut t, &mut visible, &mut speed, &mut layer, &mut edits);
    assert_eq!(layer, 2, "{edits:?}");
    assert_eq!(edits.last().map(|e| e.phase), Some(EditPhase::Commit));
}

// --- Docking ------------------------------------------------------------------------------------

fn three() -> DockLayout {
    DockLayout::new(DockNode::split(
        Axis::Horizontal,
        0.3,
        DockNode::tabs(&[TabId(1)]),
        DockNode::split(
            Axis::Vertical,
            0.6,
            DockNode::tabs(&[TabId(2), TabId(3)]),
            DockNode::tabs(&[TabId(4)]),
        ),
    ))
}

#[test]
fn dock_layout_operations_and_text() {
    let mut l = three();
    assert_eq!(l.all_tabs(), vec![TabId(1), TabId(2), TabId(3), TabId(4)]);
    assert_eq!(l.find(TabId(3)), Some(vec![1, 0]));
    // The only tab of a dock onto its own edge changes nothing.
    assert!(!l.drop_tab(TabId(1), &[0], DropZone::Left));
    // Tab 4 to the right of dock [1]: that dock splits; the emptied dock disappears.
    assert!(l.drop_tab(TabId(4), &[0], DropZone::Right));
    assert_eq!(l.find(TabId(4)), Some(vec![0, 1]));
    assert_eq!(l.find(TabId(2)), Some(vec![1]));
    // Into the tabs of another dock: it becomes the active one.
    assert!(l.drop_tab(TabId(1), &[1], DropZone::Center));
    match l.node(&[1]) {
        Some(DockNode::Tabs { tabs, active }) => {
            assert_eq!(tabs, &vec![TabId(2), TabId(3), TabId(1)]);
            assert_eq!(*active, 2);
        }
        n => panic!("{n:?}"),
    }
    // Text round trip.
    let text = l.to_text();
    assert!(text.starts_with("pragma-dock 1\n"));
    assert_eq!(DockLayout::from_text(&text).unwrap(), l);
    assert!(l.remove_tab(TabId(4)));
    assert_eq!(l.all_tabs(), vec![TabId(2), TabId(3), TabId(1)]);
    // Hostile text.
    assert_eq!(DockLayout::from_text("nope"), Err(DockError::Version));
    assert_eq!(
        DockLayout::from_text("pragma-dock 1\nsplit h 0.5\ntabs 1 0\n"),
        Err(DockError::Truncated)
    );
    assert_eq!(
        DockLayout::from_text("pragma-dock 1\ntabs x 0\n"),
        Err(DockError::Syntax(2))
    );
    let deep = format!("pragma-dock 1\n{}", "split h 0.5\n".repeat(10_000));
    assert_eq!(DockLayout::from_text(&deep), Err(DockError::TooDeep));
    assert!(matches!(
        DockLayout::from_text("pragma-dock 1\ntabs 1 0\ntabs 2 0\n"),
        Err(DockError::Trailing(_))
    ));
}

#[test]
fn dock_widget_activates_resizes_and_drops_tabs() {
    let mut t = tester(800.0, 600.0);
    let mut layout = three();
    let mut built: Vec<TabId> = Vec::new();
    let step = |t: &mut UiTester, layout: &mut DockLayout, built: &mut Vec<TabId>| {
        built.clear();
        let mut r = None;
        t.step_with(|im| {
            im.app_root(|im| {
                r = Some(im.dock(layout, &|tab| format!("Tab {}", tab.0), |im, tab| {
                    built.push(tab);
                    im.label(&format!("content {}", tab.0));
                }));
            });
        })
        .unwrap();
        r.unwrap()
    };
    step(&mut t, &mut layout, &mut built);
    let r = step(&mut t, &mut layout, &mut built);
    // Each dock builds only its shown tab.
    assert_eq!(built, vec![TabId(1), TabId(2), TabId(4)]);
    // Activate tab 3.
    let tab3 = r.tab_nodes.iter().find(|n| n.0 == TabId(3)).unwrap().1;
    t.click(tab3).unwrap();
    let r = step(&mut t, &mut layout, &mut built);
    assert!(r.changed);
    step(&mut t, &mut layout, &mut built);
    assert!(built.contains(&TabId(3)) && !built.contains(&TabId(2)));
    // Drag the first splitter 80 px right: the ratio grows by about 80 / 796.
    let r = step(&mut t, &mut layout, &mut built);
    let (_, splitter) = r.splitters.iter().find(|s| s.0.is_empty()).unwrap().clone();
    let c = t.center(splitter).unwrap();
    t.drag(c, c + Vec2::new(80.0, 0.0), 4);
    step(&mut t, &mut layout, &mut built);
    match &layout.root {
        DockNode::Split { ratio, .. } => assert!((ratio - 0.4).abs() < 0.02, "{ratio}"),
        n => panic!("{n:?}"),
    }
    // Drag tab 4 onto the middle of dock [0] (tab 1): it joins those tabs.
    let r = step(&mut t, &mut layout, &mut built);
    let tab4 = r.tab_nodes.iter().find(|n| n.0 == TabId(4)).unwrap().1;
    let dock0 = r.shown.iter().find(|s| s.0 == TabId(1)).unwrap().1;
    let from = t.center(tab4).unwrap();
    t.push_input(PointerEvent::moved(from));
    t.push_input(PointerEvent::pressed(from, PointerButton::Primary));
    step(&mut t, &mut layout, &mut built);
    let to = dock0.center();
    t.push_input(PointerEvent::moved(from.lerp(to, 0.5)));
    step(&mut t, &mut layout, &mut built);
    t.push_input(PointerEvent::moved(to));
    let r = step(&mut t, &mut layout, &mut built);
    assert_eq!(r.dragging, Some(TabId(4)));
    t.push_input(PointerEvent::released(to, PointerButton::Primary));
    let r = step(&mut t, &mut layout, &mut built);
    assert_eq!(
        r.dropped.as_ref().map(|d| (d.0, d.2)),
        Some((TabId(4), DropZone::Center))
    );
    assert_eq!(layout.find(TabId(4)), layout.find(TabId(1)));
}

// --- Viewport nodes -----------------------------------------------------------------------------

#[test]
fn viewport_draws_its_texture_and_forwards_input_in_texture_pixels() {
    let mut t = tester(400.0, 300.0);
    let tex = ExternalTexture(42);
    let step = |t: &mut UiTester| {
        let mut r = None;
        t.step_with(|im| {
            im.app_root(|im| r = Some(im.viewport(tex, (800, 600))));
        })
        .unwrap();
        r.unwrap()
    };
    step(&mut t);
    let r = step(&mut t);
    assert!(
        t.ui()
            .mesh()
            .batches()
            .iter()
            .any(|b| b.texture == TextureRef::External(tex)),
        "the texture is drawn"
    );
    // The content box: inside the 1 px border.
    let rect = Rect::new(
        r.rect.min + Vec2::new(1.0, 1.0),
        r.rect.max - Vec2::new(1.0, 1.0),
    );
    let at = |fx: f32, fy: f32| {
        Vec2::new(
            rect.min.x + rect.width() * fx,
            rect.min.y + rect.height() * fy,
        )
    };
    // Hover, press (focus and capture), drag outside, release.
    t.move_to(at(0.25, 0.5));
    let r = step(&mut t);
    assert!(r.hovered);
    let p = r.pointer.unwrap();
    assert!(
        (p.x - 200.0).abs() < 2.0 && (p.y - 300.0).abs() < 2.0,
        "{p:?}"
    );
    t.push_input(PointerEvent::pressed(at(0.25, 0.5), PointerButton::Primary));
    let r = step(&mut t);
    assert!(r.focused && r.captured);
    assert!(r.events.iter().any(|e| matches!(
        e,
        ViewportEvent::PointerDown {
            button: PointerButton::Primary,
            ..
        }
    )));
    t.move_to(Vec2::new(rect.max.x + 50.0, rect.center().y));
    let r = step(&mut t);
    match r.events.last() {
        Some(ViewportEvent::PointerMove { position }) => assert!(position.x > 800.0),
        e => panic!("{e:?}"),
    }
    t.push_input(PointerEvent::released(
        Vec2::new(rect.max.x + 50.0, rect.center().y),
        PointerButton::Primary,
    ));
    let r = step(&mut t);
    assert!(!r.captured);
    // Keys go to the focused viewport.
    t.key(Key::Character('w'));
    t.type_text("w");
    let r = step(&mut t);
    assert!(
        r.events
            .iter()
            .any(|e| matches!(e, ViewportEvent::Key(k) if k.key == Key::Character('w')))
    );
    assert!(
        r.events
            .iter()
            .any(|e| *e == ViewportEvent::Text("w".into()))
    );
}

#[test]
fn property_grid_shows_lists_optionals_enum_fields_units_and_errors() {
    let mut t = tester(500.0, 600.0);
    let root = PropertyPath::root();
    let mut props = PropertyTree::new();
    props.push(
        Property::enumeration("Shape", root.field("shape"), 1, &["Box", "Sphere"]).with_children(
            vec![
                Property::float("Radius", root.field("shape").field("radius"), 0.5).with_unit("m"),
            ],
        ),
    );
    props.push(Property::optional(
        "Parent",
        root.field("parent"),
        Some(Property::entity(
            "Entity",
            root.field("parent").field("0"),
            7,
            "Player",
        )),
    ));
    props.push(Property::list(
        "Tags",
        root.field("tags"),
        vec![
            Property::text("0", root.field("tags").index(0), "enemy"),
            Property::text("1", root.field("tags").index(1), "boss"),
        ],
    ));
    props.push(Property::uint("Seed", root.field("seed"), 42).with_error("OutOfRange: 0..=10"));
    props.push(Property::boolean("Secret", root.field("secret"), true).with_hidden(true));
    let mut rows = Vec::new();
    for _ in 0..3 {
        t.step_with(|im| {
            im.app_root(|im| rows = im.property_grid(&props).rows);
        })
        .unwrap();
    }
    let paths: Vec<String> = rows.iter().map(|r| r.0.to_string()).collect();
    for p in [
        "shape",
        "shape.radius",
        "parent",
        "parent.0",
        "tags",
        "tags[0]",
        "tags[1]",
        "seed",
    ] {
        assert!(paths.iter().any(|x| x == p), "{p} in {paths:?}");
    }
    assert!(!paths.iter().any(|x| x == "secret"), "hidden");
    let has_text = |t: &UiTester, s: &str| {
        let mut stack: Vec<NodeId> = t.ui().tree().roots().collect();
        while let Some(n) = stack.pop() {
            if t.ui().text(n) == Some(s) {
                return true;
            }
            let mut c = t.ui().tree().first_child(n);
            while let Some(x) = c {
                stack.push(x);
                c = t.ui().tree().next_sibling(x);
            }
        }
        false
    };
    assert!(has_text(&t, "m"), "the unit");
    assert!(has_text(&t, "OutOfRange: 0..=10"), "the refused change");
    assert!(has_text(&t, "Player (#7)"), "the entity");
    assert!(has_text(&t, "Tags [2]"), "the list's length");
}

#[test]
fn viewport_reports_its_physical_size() {
    let mut t = tester(400.0, 300.0);
    let mut r = None;
    for _ in 0..2 {
        t.step_with(|im| {
            im.app_root(|im| r = Some(im.viewport(ExternalTexture(1), (16, 16))));
        })
        .unwrap();
    }
    let r = r.unwrap();
    // The whole window less the 1 px border.
    assert_eq!(r.physical_size, (398, 298), "{:?}", r.rect);
}
