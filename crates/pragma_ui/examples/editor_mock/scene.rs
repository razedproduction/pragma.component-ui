//! The editor mock's application and its scripted session, shared by `editor_mock` (software
//! rasterizer) and `pragma_ui_renderer`'s `editor_mock_gpu` (the real renderer).
//!
//! A menu bar; docks — the hierarchy (a tree with lazy children) on the left, the scene view (a
//! viewport node on an external texture) in the center, the inspector (a property grid over the
//! `Inspect` protocol) on the right, a log of 10 000 lines (a virtualized list) at the bottom;
//! a context menu; a tab dragged to another dock.

use pragma_ui::core::geometry::{Rect, Size, Vec2};
use pragma_ui::core::id::NodeId;
use pragma_ui::core::input::{
    InputEvent, Key, KeyEvent, PointerButton, PointerEvent, WheelDelta, WheelEvent,
};
use pragma_ui::core::texture::ExternalTexture;
use pragma_ui::prelude::*;
use pragma_ui::widgets::dock::{Axis, DockLayout, DockNode, TabId};
use pragma_ui::widgets::inspect::{
    EditPhase, Inspect, Property, PropertyPath, PropertyTree, PropertyValue,
};
use pragma_ui::widgets::list::{TreeItem, TreeModel, TreeState};
use pragma_ui::widgets::{ImWidgets, ViewportEvent, scroll_list_to_end};

/// The window, in logical pixels.
pub const VIEWPORT: Size = Size {
    width: 1280.0,
    height: 760.0,
};

/// The background the editor is drawn over (sRGB).
pub const BACKGROUND: [u8; 4] = [0x16, 0x18, 0x1d, 255];

/// The scene view's texture: its handle and size.
pub const SCENE_TEXTURE: ExternalTexture = ExternalTexture(1);
pub const SCENE_SIZE: (u32, u32) = (640, 400);

/// Lines in the log before the session adds its own.
pub const LOG_LINES: usize = 10_000;

const HIERARCHY: TabId = TabId(1);
const SCENE: TabId = TabId(2);
const GAME: TabId = TabId(3);
const INSPECTOR: TabId = TabId(4);
const LOG: TabId = TabId(5);
const ASSETS: TabId = TabId(6);

fn tab_title(tab: TabId) -> String {
    match tab {
        HIERARCHY => "Hierarchy",
        SCENE => "Scene",
        GAME => "Game",
        INSPECTOR => "Inspector",
        LOG => "Log",
        ASSETS => "Assets",
        _ => "?",
    }
    .to_owned()
}

/// The scene view's test texture: sky, sun, a checkered floor in perspective and a grid, RGBA8
/// (opaque, so premultiplied and straight are the same).
pub fn scene_pixels() -> Vec<u8> {
    let (w, h) = SCENE_SIZE;
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    let horizon = h as f32 * 0.55;
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32, y as f32);
            let mut c = if fy < horizon {
                let t = fy / horizon;
                [40.0 + 90.0 * t, 70.0 + 100.0 * t, 140.0 + 80.0 * t]
            } else {
                // Floor: a checkerboard in perspective.
                let d = (fy - horizon + 1.0) / (h as f32 - horizon);
                let z = 1.0 / d;
                let u = (fx - w as f32 / 2.0) * z / 40.0;
                let v = z * 4.0;
                let check = ((u.floor() as i64 + v.floor() as i64) & 1) == 0;
                let shade = (0.35 + 0.65 * d).min(1.0);
                let base = if check { 150.0 } else { 90.0 };
                [base * shade, (base + 10.0) * shade, (base - 10.0) * shade]
            };
            // The sun.
            let (dx, dy) = (fx - w as f32 * 0.72, fy - h as f32 * 0.22);
            let r = (dx * dx + dy * dy).sqrt();
            if r < 34.0 {
                c = [255.0, 214.0, 120.0];
            } else if r < 60.0 {
                let k = (60.0 - r) / 26.0 * 0.5;
                c = [c[0] + (255.0 - c[0]) * k, c[1] + (214.0 - c[1]) * k, c[2]];
            }
            // A cube's silhouette on the floor.
            let (cx, cy) = (fx - w as f32 * 0.34, fy - h as f32 * 0.62);
            if cx.abs() < 46.0 && cy.abs() < 40.0 {
                let face = if cx > 16.0 { 0.65 } else { 1.0 };
                c = [200.0 * face, 80.0 * face, 70.0 * face];
            }
            // Gizmo axes at the cube.
            if (cy + 40.0).abs() < 1.5 && cx > -46.0 && cx < 90.0 {
                c = [235.0, 70.0, 70.0];
            }
            if (cx + 46.0).abs() < 1.5 && cy > -110.0 && cy < -40.0 {
                c = [90.0, 220.0, 90.0];
            }
            px.extend_from_slice(&[c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    px
}

// -------------------------------------------------------------------------------------------
// The scene: a lazily expanded hierarchy.

/// An entity of the mock scene.
#[derive(Clone)]
struct Entity {
    name: String,
    position: [f64; 3],
    rotation: [f64; 3],
    scale: [f64; 3],
    visible: bool,
    layer: usize,
    mass: f64,
    lod: i64,
    tint: [f32; 4],
}

impl Entity {
    fn new(name: &str, i: u64) -> Self {
        let f = i as f64;
        Self {
            name: name.to_owned(),
            position: [f * 1.5, 0.0, -f * 0.5],
            rotation: [0.0, f * 15.0 % 360.0, 0.0],
            scale: [1.0; 3],
            visible: true,
            layer: (i % 3) as usize,
            mass: 10.0 + f,
            lod: (i % 4) as i64,
            tint: [0.8, 0.3, 0.25, 1.0],
        }
    }
}

const LAYERS: [&str; 4] = ["Default", "Static", "Characters", "UI"];

impl Inspect for Entity {
    fn inspect(&self, at: &PropertyPath, out: &mut PropertyTree) {
        out.push(Property::text("Name", at.field("name"), &self.name));
        out.push(Property::boolean(
            "Visible",
            at.field("visible"),
            self.visible,
        ));
        out.push(Property::enumeration(
            "Layer",
            at.field("layer"),
            self.layer,
            &LAYERS,
        ));
        let t = at.field("transform");
        out.push(Property::group(
            "Transform",
            t.clone(),
            vec![
                Property::vector("Position", t.field("position"), &self.position).with_range(
                    f64::MIN,
                    f64::MAX,
                    0.05,
                ),
                Property::vector("Rotation", t.field("rotation"), &self.rotation).with_range(
                    f64::MIN,
                    f64::MAX,
                    0.5,
                ),
                Property::vector("Scale", t.field("scale"), &self.scale),
            ],
        ));
        let r = at.field("render");
        out.push(Property::group(
            "Rendering",
            r.clone(),
            vec![
                Property::color("Tint", r.field("tint"), self.tint, true),
                Property::int("LOD", r.field("lod"), self.lod).with_range(0.0, 3.0, 1.0),
            ],
        ));
        out.push(
            Property::float("Mass", at.field("mass"), self.mass)
                .with_range(0.0, 100.0, 0.5)
                .with_unit("kg"),
        );
        let c = at.field("collider");
        out.push(
            Property::enumeration("Collider", c.clone(), 1, &["Box", "Capsule", "Mesh"])
                .with_children(vec![
                    Property::float("Radius", c.field("radius"), 0.4).with_unit("m"),
                    Property::float("Height", c.field("height"), 1.8).with_unit("m"),
                ]),
        );
        out.push(Property::optional(
            "Target",
            at.field("target"),
            Some(Property::entity(
                "Entity",
                at.field("target").field("0"),
                0x2a,
                "Player",
            )),
        ));
        out.push(Property::text("Id", at.field("id"), "0x7f3a_0012").with_read_only(true));
    }
}

/// The hierarchy: groups with children made on demand (the model counts how often it is asked).
struct Scene {
    entities: Vec<Entity>,
    children_calls: u64,
}

const WORLD: u64 = 1;
const GROUPS: [(u64, &str, u64); 5] = [
    (10, "Environment", 4),
    (11, "Player", 3),
    (12, "Enemies", 250),
    (13, "Lights", 6),
    (14, "UI Canvas", 5),
];

fn group_child_name(group: u64, i: u64) -> String {
    match group {
        10 => ["Sun", "Sky", "Terrain", "Water"]
            .get(i as usize)
            .copied()
            .unwrap_or("Prop")
            .to_owned(),
        11 => ["Camera", "Mesh", "Collider"]
            .get(i as usize)
            .copied()
            .unwrap_or("Part")
            .to_owned(),
        12 => format!("Enemy {i:03}"),
        13 => format!("Point light {i}"),
        _ => format!("Widget {i}"),
    }
}

impl Scene {
    fn new() -> Self {
        Self {
            entities: Vec::new(),
            children_calls: 0,
        }
    }

    /// The entity of an item (made the first time it is inspected).
    fn entity(&mut self, item: TreeItem) -> &mut Entity {
        let name = self.label(item);
        let pos = match self.entities.iter().position(|e| e.name == name) {
            Some(p) => p,
            None => {
                self.entities.push(Entity::new(&name, item.0 % 1000));
                self.entities.len() - 1
            }
        };
        &mut self.entities[pos]
    }
}

impl TreeModel for Scene {
    fn roots(&mut self, out: &mut Vec<TreeItem>) {
        out.push(TreeItem(WORLD));
    }

    fn children(&mut self, item: TreeItem, out: &mut Vec<TreeItem>) {
        self.children_calls += 1;
        if item.0 == WORLD {
            out.extend(GROUPS.iter().map(|g| TreeItem(g.0)));
        } else if let Some(g) = GROUPS.iter().find(|g| g.0 == item.0) {
            out.extend((0..g.2).map(|i| TreeItem(g.0 * 1000 + i)));
        }
    }

    fn has_children(&self, item: TreeItem) -> bool {
        item.0 == WORLD || GROUPS.iter().any(|g| g.0 == item.0)
    }

    fn label(&self, item: TreeItem) -> String {
        if item.0 == WORLD {
            return "World".to_owned();
        }
        if let Some(g) = GROUPS.iter().find(|g| g.0 == item.0) {
            return g.1.to_owned();
        }
        group_child_name(item.0 / 1000, item.0 % 1000)
    }
}

// -------------------------------------------------------------------------------------------
// The application.

/// Nodes the script aims at, recorded while building.
#[derive(Default, Clone)]
pub struct Targets {
    pub menus: Vec<(String, NodeId)>,
    pub items: Vec<(String, NodeId)>,
    pub tree_list: Option<NodeId>,
    pub tree_scroll: f64,
    pub grid_rows: Vec<(String, NodeId)>,
    pub tabs: Vec<(TabId, NodeId)>,
    pub shown: Vec<(TabId, Rect)>,
    pub splitters: Vec<NodeId>,
    pub viewport: Option<Rect>,
    pub log_list: Option<NodeId>,
    /// A tab is being dragged (its translucent drop hint is drawn).
    pub dragging: bool,
}

pub struct App {
    layout: DockLayout,
    scene: Scene,
    tree: TreeState,
    log: Vec<String>,
    follow_log: bool,
    show_grid: bool,
    show_stats: bool,
    pointer: Option<Vec2>,
    viewport_info: String,
    pub targets: Targets,
}

fn log_line(i: usize) -> String {
    const SYSTEMS: [&str; 6] = ["renderer", "assets", "physics", "audio", "ecs", "ui"];
    const LEVELS: [&str; 4] = ["INFO ", "INFO ", "DEBUG", "WARN "];
    let ms = i * 37 + 1200;
    let sys = SYSTEMS[i % SYSTEMS.len()];
    let level = LEVELS[(i / 7) % LEVELS.len()];
    let msg = match sys {
        "renderer" => format!(
            "frame {i} presented in {:.2} ms",
            2.0 + (i % 13) as f32 * 0.37
        ),
        "assets" => format!("loaded textures/tile_{:04}.png (64×64)", i % 4096),
        "physics" => format!("step {i}: {} contacts, {} islands", i % 97, i % 11),
        "audio" => format!("voice {} started (ambient_wind.ogg)", i % 32),
        "ecs" => format!("archetype #{} grew to {} entities", i % 23, 100 + i % 900),
        _ => format!(
            "layout of {} nodes in {:.1} µs",
            200 + i % 300,
            40.0 + (i % 50) as f32
        ),
    };
    format!(
        "[{:02}:{:02}.{:03}] {level} {sys:<8} {msg}",
        ms / 60_000,
        (ms / 1000) % 60,
        ms % 1000
    )
}

impl App {
    pub fn new() -> Self {
        let layout = DockLayout::new(DockNode::split(
            Axis::Horizontal,
            0.2,
            DockNode::tabs(&[HIERARCHY]),
            DockNode::split(
                Axis::Horizontal,
                0.68,
                DockNode::split(
                    Axis::Vertical,
                    0.66,
                    DockNode::tabs(&[SCENE, GAME]),
                    DockNode::tabs(&[LOG, ASSETS]),
                ),
                DockNode::tabs(&[INSPECTOR]),
            ),
        ));
        let mut tree = TreeState::new();
        tree.set_expanded(TreeItem(WORLD), true);
        tree.set_expanded(TreeItem(11), true);
        tree.selected = Some(TreeItem(11_000));
        Self {
            layout,
            scene: Scene::new(),
            tree,
            log: (0..LOG_LINES).map(log_line).collect(),
            follow_log: true,
            show_grid: true,
            show_stats: false,
            pointer: None,
            viewport_info: String::new(),
            targets: Targets::default(),
        }
    }

    fn log(&mut self, line: String) {
        let i = self.log.len();
        self.log.push(format!("[editor] #{i} {line}"));
        self.follow_log = true;
    }

    pub fn build(&mut self, im: &mut Im<'_>) {
        self.targets.menus.clear();
        self.targets.items.clear();
        self.targets.grid_rows.clear();
        self.scene.children_calls = 0;
        let mut messages: Vec<String> = Vec::new();
        im.app_root(|im| {
            self.menu_bar(im, &mut messages);
            let layout = &mut self.layout;
            let mut panels = Panels {
                scene: &mut self.scene,
                tree: &mut self.tree,
                log: &self.log,
                follow_log: &mut self.follow_log,
                pointer: &mut self.pointer,
                viewport_info: &mut self.viewport_info,
                targets: &mut self.targets,
                messages: &mut messages,
                show_stats: self.show_stats,
            };
            let response = im.dock(layout, &tab_title, |im, tab| panels.panel(im, tab));
            if let Some((tab, _, zone)) = &response.dropped {
                messages.push(format!("dock: {} dropped ({zone:?})", tab_title(*tab)));
            }
            self.targets.dragging = response.dragging.is_some();
            self.targets.tabs = response.tab_nodes;
            self.targets.shown = response.shown;
            self.targets.splitters = response.splitters.iter().map(|s| s.1).collect();
            // A status bar.
            im.row(|im| {
                im.small(&format!(
                    "pragma UI · editor slice U5 · {} log lines · the hierarchy asked for the children of {} expanded items this frame",
                    self.log.len(),
                    self.scene.children_calls
                ));
            });
        });
        for m in messages {
            self.log(m);
        }
    }

    fn menu_bar(&mut self, im: &mut Im<'_>, messages: &mut Vec<String>) {
        let t = &mut self.targets;
        im.menu_bar(|im| {
            fn item(
                im: &mut Im<'_>,
                t: &mut Targets,
                messages: &mut Vec<String>,
                text: &str,
                key: Option<&str>,
            ) {
                let r = im.id(text).menu_item_with(text, key, true);
                t.items.push((text.to_owned(), r.node));
                if r.clicked {
                    messages.push(format!("menu: {text}"));
                }
            }
            let file = im.menu("File", |im| {
                item(im, t, messages, "New scene", Some("Ctrl+N"));
                item(im, t, messages, "Open…", Some("Ctrl+O"));
                item(im, t, messages, "Save", Some("Ctrl+S"));
                im.menu_separator();
                item(im, t, messages, "Exit", None);
            });
            let _ = file;
            im.menu("Edit", |im| {
                item(im, t, messages, "Undo", Some("Ctrl+Z"));
                item(im, t, messages, "Redo", Some("Ctrl+Y"));
                im.menu_separator();
                item(im, t, messages, "Preferences…", None);
            });
            im.menu("View", |im| {
                let r = im.menu_check("Show grid", &mut self.show_grid);
                t.items.push(("Show grid".to_owned(), r.node));
                if r.clicked {
                    messages.push(format!("view: show grid = {}", self.show_grid));
                }
                let r = im.menu_check("Show stats", &mut self.show_stats);
                t.items.push(("Show stats".to_owned(), r.node));
                im.menu_separator();
                item(im, t, messages, "Reset layout", None);
            });
            im.menu("Help", |im| {
                item(im, t, messages, "About pragma", None);
            });
            // The titles, for the script: the bar's children in order.
            if let Some(bar) = im.parent() {
                let mut n = im.ui().tree().first_child(bar);
                let names = ["File", "Edit", "View", "Help"];
                let mut i = 0;
                while let Some(c) = n {
                    if let Some(name) = names.get(i) {
                        t.menus.push(((*name).to_owned(), c));
                    }
                    i += 1;
                    n = im.ui().tree().next_sibling(c);
                }
            }
        });
    }
}

/// What the panels borrow.
struct Panels<'a> {
    scene: &'a mut Scene,
    tree: &'a mut TreeState,
    log: &'a [String],
    follow_log: &'a mut bool,
    pointer: &'a mut Option<Vec2>,
    viewport_info: &'a mut String,
    targets: &'a mut Targets,
    messages: &'a mut Vec<String>,
    show_stats: bool,
}

impl Panels<'_> {
    fn panel(&mut self, im: &mut Im<'_>, tab: TabId) {
        match tab {
            HIERARCHY => self.hierarchy(im),
            SCENE => self.scene_view(im),
            INSPECTOR => self.inspector(im),
            LOG => self.log_view(im),
            GAME => {
                im.heading("Game");
                im.label("The game is not running. Press Play to start it.");
            }
            ASSETS => {
                im.virtual_list(400, 0.0, |im, i| {
                    im.id(i)
                        .row_text(&format!("assets/textures/tile_{i:04}.png"));
                });
            }
            _ => {}
        }
    }

    fn hierarchy(&mut self, im: &mut Im<'_>) {
        let r = im.tree_view(self.tree, self.scene);
        self.targets.tree_list = Some(r.list.node);
        self.targets.tree_scroll = r.list.scroll;
        if let Some(item) = r.selected {
            let name = self.scene.label(item);
            self.messages.push(format!("hierarchy: selected {name}"));
        }
        if let Some((item, open)) = r.toggled {
            let name = self.scene.label(item);
            let verb = if open { "expanded" } else { "collapsed" };
            self.messages.push(format!("hierarchy: {verb} {name}"));
        }
        if let Some((item, at)) = r.context_menu {
            im.open_context_menu(("hierarchy", item.0), at);
        }
        let selected = self.tree.selected;
        if let Some(item) = selected {
            let name = self.scene.label(item);
            let targets = &mut *self.targets;
            let messages = &mut *self.messages;
            im.context_menu(("hierarchy", item.0), |im| {
                for (text, key) in [
                    ("Rename", Some("F2")),
                    ("Duplicate", Some("Ctrl+D")),
                    ("Delete", Some("Del")),
                ] {
                    let r = im.id(text).menu_item_with(text, key, true);
                    targets.items.push((text.to_owned(), r.node));
                    if r.clicked {
                        messages.push(format!("hierarchy: {text} {name}"));
                    }
                }
                im.menu_separator();
                let r = im.menu_item("Create child");
                targets.items.push(("Create child".to_owned(), r.node));
            });
        }
    }

    fn scene_view(&mut self, im: &mut Im<'_>) {
        let r = im.viewport(SCENE_TEXTURE, SCENE_SIZE);
        self.targets.viewport = Some(r.rect);
        for e in &r.events {
            match e {
                ViewportEvent::PointerDown {
                    button, position, ..
                } => self.messages.push(format!(
                    "scene: {button:?} down at ({:.0}, {:.0}) px",
                    position.x, position.y
                )),
                ViewportEvent::PointerUp { position, .. } => self.messages.push(format!(
                    "scene: up at ({:.0}, {:.0}) px",
                    position.x, position.y
                )),
                ViewportEvent::Wheel { delta, .. } => {
                    self.messages.push(format!("scene: zoom {:+.0}", -delta.y));
                }
                ViewportEvent::Focus(true) => self.messages.push("scene: focused".to_owned()),
                _ => {}
            }
        }
        if r.pointer.is_some() {
            *self.pointer = r.pointer;
        }
        *self.viewport_info = match self.pointer {
            Some(p) => format!(
                "{}×{} px · pointer {:.0}, {:.0}{}{}{}",
                SCENE_SIZE.0,
                SCENE_SIZE.1,
                p.x,
                p.y,
                if r.hovered { " · hover" } else { "" },
                if r.focused { " · focus" } else { "" },
                if r.captured { " · captured" } else { "" },
            ),
            None => format!("{}×{} px · pointer outside", SCENE_SIZE.0, SCENE_SIZE.1),
        };
        im.small(self.viewport_info);
        if self.show_stats {
            im.small("draw calls 42 · triangles 18 532 · 2.8 ms");
        }
    }

    fn inspector(&mut self, im: &mut Im<'_>) {
        let Some(item) = self.tree.selected else {
            im.label("Nothing selected.");
            return;
        };
        let entity = self.scene.entity(item);
        im.heading(&entity.name.clone());
        let mut props = PropertyTree::new();
        entity.inspect(&PropertyPath::root(), &mut props);
        let r = im.property_grid(&props);
        for (path, node) in &r.rows {
            self.targets.grid_rows.push((path.to_string(), *node));
        }
        // The "editor" applies each edit as a command (here: directly) and logs commits.
        for e in r.edits {
            apply(entity, &e.path.to_string(), &e.new);
            if e.phase == EditPhase::Commit {
                self.messages.push(format!(
                    "inspector: {} {} -> {} (one undo step)",
                    e.path,
                    short(&e.old),
                    short(&e.new)
                ));
            }
        }
    }

    fn log_view(&mut self, im: &mut Im<'_>) {
        let log = self.log;
        let r = im.virtual_list(log.len(), 18.0, |im, i| {
            if let Some(line) = log.get(i) {
                im.row_text(line);
            }
        });
        self.targets.log_list = Some(r.node);
        if *self.follow_log {
            scroll_list_to_end(im.ui_mut(), &r);
            *self.follow_log = false;
        }
    }
}

fn short(v: &PropertyValue) -> String {
    match v {
        PropertyValue::Bool(b) => b.to_string(),
        PropertyValue::Int(i) => i.to_string(),
        PropertyValue::Float(f) => format!("{f:.2}"),
        PropertyValue::Text(t) => format!("\"{t}\""),
        PropertyValue::Enum(i) => LAYERS.get(*i).copied().unwrap_or("?").to_owned(),
        PropertyValue::Vector(v) => format!(
            "({})",
            v.iter()
                .map(|c| format!("{c:.2}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        PropertyValue::Color(c) => {
            format!("rgba({:.2}, {:.2}, {:.2}, {:.2})", c[0], c[1], c[2], c[3])
        }
        _ => String::new(),
    }
}

fn apply(e: &mut Entity, path: &str, v: &PropertyValue) {
    let vec3 = |v: &[f64]| [v[0], v[1], v[2]];
    match (path, v) {
        ("name", PropertyValue::Text(t)) => e.name.clone_from(t),
        ("visible", PropertyValue::Bool(b)) => e.visible = *b,
        ("layer", PropertyValue::Enum(i)) => e.layer = *i,
        ("transform.position", PropertyValue::Vector(v)) if v.len() >= 3 => e.position = vec3(v),
        ("transform.rotation", PropertyValue::Vector(v)) if v.len() >= 3 => e.rotation = vec3(v),
        ("transform.scale", PropertyValue::Vector(v)) if v.len() >= 3 => e.scale = vec3(v),
        ("render.tint", PropertyValue::Color(c)) => e.tint = *c,
        ("render.lod", PropertyValue::Int(i)) => e.lod = *i,
        ("mass", PropertyValue::Float(f)) => e.mass = *f,
        _ => {}
    }
}

// -------------------------------------------------------------------------------------------
// The scripted session.

/// What a step aims at.
#[derive(Clone, Copy, Debug)]
pub enum Target {
    /// A point in the window.
    At(Vec2),
    /// A menu title.
    Menu(&'static str),
    /// A menu item (by its text) while its menu is open.
    Item(&'static str),
    /// A row of the hierarchy, `dx` from the row's left.
    Row(usize, f32),
    /// The value of a property row, `dx` from the value column's left.
    Property(&'static str, f32),
    /// A tab of the dock bar.
    Tab(TabId),
    /// A point in the content of the dock showing a tab, as fractions.
    InDock(TabId, f32, f32),
    /// `dx` left of the dock showing a tab, at its middle height (its splitter for `-2`).
    LeftOf(TabId, f32),
    /// Relative to where the pointer was when the step began.
    By(f32, f32),
}

/// A step of the session.
#[derive(Clone, Copy, Debug)]
pub enum Step {
    /// Glide the pointer to a target in `n` frames.
    Glide(Target, u32),
    /// Press a button where the pointer is.
    Down(PointerButton),
    /// Release it.
    Up(PointerButton),
    /// A click (press and release in one frame).
    Click(PointerButton),
    /// Wheel lines over `n` frames.
    Wheel(f32, u32),
    /// A key.
    Key(Key),
    /// Nothing for `n` frames.
    Wait(u32),
    /// A screenshot (a frame without input).
    Shot(&'static str),
}

use PointerButton::{Primary, Secondary};
use Step::{Click, Down, Glide, Shot, Up, Wait, Wheel};
use Target::{At, By, InDock, Item, LeftOf, Menu, Property as Prop, Row, Tab};

/// The session: the menu bar, a context menu, the tree, the property grid, the log, the
/// viewport, a tab dragged to another dock, a splitter.
pub const SESSION: &[Step] = &[
    Wait(3),
    Shot("editor"),
    // The menu bar: open File, slide over Edit and View, toggle "Show stats".
    Glide(Menu("File"), 10),
    Click(Primary),
    Wait(4),
    Glide(Item("Open…"), 6),
    Wait(4),
    Shot("editor_menu"),
    Glide(Menu("Edit"), 6),
    Wait(4),
    Glide(Menu("View"), 6),
    Wait(3),
    Glide(Item("Show stats"), 6),
    Click(Primary),
    Wait(3),
    // The hierarchy: expand "Enemies" (row 6), select "Enemy 002", open its context menu.
    Glide(Row(6, 26.0), 10),
    Click(Primary),
    Wait(4),
    Glide(Row(9, 80.0), 6),
    Click(Primary),
    Wait(4),
    Click(Secondary),
    Wait(4),
    Glide(Item("Duplicate"), 6),
    Wait(4),
    Shot("editor_context_menu"),
    Click(Primary),
    Wait(4),
    // The tree scrolls (250 enemies, built lazily).
    Glide(Row(12, 90.0), 6),
    Wheel(3.0, 12),
    Wait(3),
    // The inspector: drag Position X, toggle Visible, choose a layer.
    Glide(Prop("transform.position", 30.0), 10),
    Down(Primary),
    Glide(Prop("transform.position", 110.0), 14),
    Up(Primary),
    Wait(3),
    Glide(Prop("visible", 8.0), 6),
    Click(Primary),
    Wait(3),
    Glide(Prop("layer", 30.0), 6),
    Click(Primary),
    Wait(4),
    Glide(By(10.0, 81.0), 6),
    Wait(2),
    Shot("editor_combo"),
    Click(Primary),
    Wait(4),
    // The log: 10 000 lines, scrolled up a page at a time.
    Glide(InDock(LOG, 0.5, 0.5), 8),
    Wheel(-12.0, 16),
    Wait(4),
    // The viewport: hover, press, drag (captured), release.
    Glide(InDock(SCENE, 0.45, 0.4), 10),
    Down(Primary),
    Glide(InDock(SCENE, 0.65, 0.55), 10),
    Up(Primary),
    Wheel(2.0, 4),
    Wait(4),
    Shot("editor_viewport"),
    // Drag the Log tab onto the bottom of the hierarchy's dock.
    Glide(Tab(LOG), 10),
    Down(Primary),
    Glide(InDock(HIERARCHY, 0.5, 0.5), 10),
    Glide(InDock(HIERARCHY, 0.5, 0.9), 10),
    Wait(3),
    Shot("editor_tab_drag"),
    Up(Primary),
    Wait(6),
    Shot("editor_docked"),
    // Widen the inspector by its splitter.
    Glide(LeftOf(INSPECTOR, -2.0), 10),
    Down(Primary),
    Glide(By(-120.0, 0.0), 14),
    Up(Primary),
    Wait(10),
    Shot("editor_interaction"),
];

/// The session's state.
pub struct Script {
    step: usize,
    /// Frames into the current step.
    frame_in_step: u32,
    from: Vec2,
    pointer: Vec2,
    /// The screenshot asked for this frame.
    pub shot: Option<&'static str>,
}

impl Script {
    pub fn new() -> Self {
        let start = Vec2::new(VIEWPORT.width * 0.5, VIEWPORT.height * 0.6);
        Self {
            step: 0,
            frame_in_step: 0,
            from: start,
            pointer: start,
            shot: None,
        }
    }

    pub fn done(&self) -> bool {
        self.step >= SESSION.len()
    }

    pub fn pointer(&self) -> Vec2 {
        self.pointer
    }

    fn resolve(t: Target, targets: &Targets, ui: &Ui) -> Option<Vec2> {
        let rect = |n: NodeId| ui.rect(n);
        match t {
            At(p) => Some(p),
            Menu(name) => targets
                .menus
                .iter()
                .find(|m| m.0 == name)
                .and_then(|m| rect(m.1))
                .map(|r| r.center()),
            Item(name) => targets
                .items
                .iter()
                .find(|m| m.0 == name)
                .and_then(|m| rect(m.1))
                .map(|r| Vec2::new(r.min.x + 30.0, r.center().y)),
            Row(i, dx) => {
                let list = rect(targets.tree_list?)?;
                let y = list.min.y + (i as f32 + 0.5) * 20.0 - targets.tree_scroll as f32;
                Some(Vec2::new(list.min.x + dx, y))
            }
            Prop(path, dx) => {
                let row = targets.grid_rows.iter().find(|r| r.0 == path)?.1;
                let tree = ui.tree();
                let name = tree.first_child(row)?;
                let value = tree.next_sibling(name)?;
                let r = rect(value)?;
                Some(Vec2::new(r.min.x + dx, r.center().y))
            }
            Tab(tab) => targets
                .tabs
                .iter()
                .find(|t| t.0 == tab)
                .and_then(|t| rect(t.1))
                .map(|r| r.center()),
            InDock(tab, fx, fy) => targets
                .shown
                .iter()
                .find(|s| s.0 == tab)
                .map(|(_, r)| Vec2::new(r.min.x + r.width() * fx, r.min.y + r.height() * fy)),
            LeftOf(tab, dx) => targets
                .shown
                .iter()
                .find(|s| s.0 == tab)
                .map(|(_, r)| Vec2::new(r.min.x + dx, r.center().y)),
            By(..) => None,
        }
    }

    /// The events of the next frame.
    pub fn events(&mut self, targets: &Targets, ui: &Ui) -> Vec<InputEvent> {
        self.shot = None;
        let mut ev = Vec::new();
        let mv = |p: Vec2| InputEvent::from(PointerEvent::moved(p));
        // Each step takes at least one frame.
        if let Some(&step) = SESSION.get(self.step) {
            match step {
                // A frame of its own without input: the state the previous steps left.
                Shot(name) => {
                    self.shot = Some(name);
                    self.next();
                    return ev;
                }
                Down(b) => {
                    ev.push(PointerEvent::pressed(self.pointer, b).into());
                    self.next();
                    return ev;
                }
                Up(b) => {
                    ev.push(PointerEvent::released(self.pointer, b).into());
                    self.next();
                    return ev;
                }
                Click(b) => {
                    ev.push(PointerEvent::pressed(self.pointer, b).into());
                    ev.push(PointerEvent::released(self.pointer, b).into());
                    self.next();
                    return ev;
                }
                Step::Key(k) => {
                    ev.push(KeyEvent::pressed(k).into());
                    ev.push(KeyEvent::released(k).into());
                    self.next();
                    return ev;
                }
                Wait(n) => {
                    self.frame_in_step += 1;
                    if self.frame_in_step >= n {
                        self.next();
                    }
                    return ev;
                }
                Glide(t, n) => {
                    self.frame_in_step += 1;
                    let to = match t {
                        By(dx, dy) => self.from + Vec2::new(dx, dy),
                        t => Self::resolve(t, targets, ui).unwrap_or(self.pointer),
                    };
                    let k = (self.frame_in_step as f32 / n.max(1) as f32).min(1.0);
                    // Ease in and out.
                    let k = k * k * (3.0 - 2.0 * k);
                    self.pointer = self.from + (to - self.from) * k;
                    ev.push(mv(self.pointer));
                    if self.frame_in_step >= n {
                        self.next();
                    }
                    return ev;
                }
                Wheel(lines, n) => {
                    self.frame_in_step += 1;
                    let d = lines / n.max(1) as f32;
                    ev.push(mv(self.pointer));
                    ev.push(
                        WheelEvent::new(self.pointer, WheelDelta::Lines(Vec2::new(0.0, d))).into(),
                    );
                    if self.frame_in_step >= n {
                        self.next();
                    }
                    return ev;
                }
            }
        }
        ev
    }

    fn next(&mut self) {
        self.step += 1;
        self.frame_in_step = 0;
        self.from = self.pointer;
    }
}
