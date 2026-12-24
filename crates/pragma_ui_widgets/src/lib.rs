//! The widget library of the pragma UI (`docs/architecture.md` §14, DECISIONS.md #61).
//!
//! **Status: editor slice U4 (part of roadmap M5): the first tool widgets in the immediate
//! facade, with the default dark theme.** Every widget is the runtime's nodes plus a behavior
//! from [`behaviors`], built only on `pragma_ui_runtime`'s public API (a third-party widget crate
//! has the same access), focusable, usable with the keyboard and the `Confirm` action, and styled
//! only from [`Theme`] constants.
//!
//! | Widget | Call | Input |
//! |---|---|---|
//! | label, heading | [`ImWidgets::label`], [`ImWidgets::heading`] | — |
//! | button | [`ImWidgets::button`] | click, Enter, Space, `Confirm` |
//! | check box | [`ImWidgets::checkbox`] | the same |
//! | slider | [`ImWidgets::slider`] | press and drag on the track, arrows |
//! | drag value | [`ImWidgets::drag_value`] | horizontal drag, arrows |
//! | text field | [`ImWidgets::text_field`] | typing, selection, clipboard requests, undo (rope, DECISIONS.md #54) |
//! | collapsing header | [`ImWidgets::collapsing`] | click, Enter, Space, `Confirm` |
//! | scroll area | [`ImWidgets::scroll_area`] | wheel, scroll bar drag |
//! | panel, row, column, separator | [`ImWidgets::panel`], … | — |
//!
//! ```
//! use pragma_ui_widgets::ImWidgets;
//! use pragma_ui_widgets::pragma_ui_runtime::{Ui, UiInput, UiSettings};
//! use pragma_ui_widgets::pragma_ui_runtime::core::geometry::Size;
//! use pragma_ui_widgets::pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
//!
//! let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
//! let mut ui = Ui::new(UiSettings::default())?;
//! let (mut draw_contacts, mut time_scale) = (true, 1.0_f32);
//! let input = UiInput::new(0.0, Size::new(800.0, 600.0));
//! ui.frame_with(&pool, &input, |im| {
//!     im.window("Physics", |im| {
//!         im.checkbox("Draw contacts", &mut draw_contacts);
//!         im.slider("Time scale", &mut time_scale, 0.0..=4.0);
//!         if im.button("Reset").clicked {
//!             time_scale = 1.0;
//!         }
//!     });
//! })?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

pub mod behaviors;
pub mod dock;
pub mod inspect;
pub mod list;
mod popup;
mod theme;
mod viewport;

use core::hash::Hash;
use core::ops::RangeInclusive;
use core::panic::Location;
use std::sync::Arc;

use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::length::pct;
use pragma_ui_runtime::core::props::Dimension;
use pragma_ui_runtime::core::tree::NodeKind;
use pragma_ui_runtime::style::{StateFlags, Style, StyleRules};
use pragma_ui_runtime::{Im, Ui};

pub use behaviors::{
    Backdrop, Collapsible, DragInput, ItemClick, ItemDrag, ItemInput, Pressable, ScrollBarDrag,
    SliderInput, TextEditing, ViewportEvent, ViewportInput,
};
pub use dock::{DockLayout, DockNode, DockResponse, DropZone, TabId};
pub use inspect::{
    EditPhase, GridResponse, Inspect, Property, PropertyEdit, PropertyPath, PropertyTree,
};
pub use list::{ListResponse, TreeItem, TreeModel, TreeResponse, TreeState, scroll_list_to_end};
pub use theme::{Theme, ThemeStyles};
pub use viewport::ViewportResponse;

use pragma_ui_runtime::core::geometry::Vec2;
use pragma_ui_runtime::core::texture::ExternalTexture;

/// The runtime this crate is built on.
pub use pragma_ui_runtime;

/// What a widget call reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Response {
    /// The widget's node.
    pub node: NodeId,
    /// Activated this frame (click, Enter, Space, `Confirm`).
    pub clicked: bool,
    /// Double-clicked this frame.
    pub double_clicked: bool,
    /// Its value changed this frame.
    pub changed: bool,
    /// Under the pointer.
    pub hovered: bool,
    /// Pressed.
    pub pressed: bool,
    /// Focused.
    pub focused: bool,
}

impl Response {
    fn new(ui: &Ui, node: NodeId) -> Self {
        let s = ui.state(node);
        Self {
            node,
            clicked: false,
            double_clicked: false,
            changed: false,
            hovered: s.contains(StateFlags::HOVERED),
            pressed: s.contains(StateFlags::ACTIVE),
            focused: s.contains(StateFlags::FOCUSED),
        }
    }
}

/// What a collapsing section reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Collapsing<R> {
    /// The header (`clicked` when it toggled this frame).
    pub header: Response,
    /// What the body returned, when open.
    pub body: Option<R>,
}

/// Makes `theme` the theme of the widgets in `ui` (the default is [`Theme::dark`]).
pub fn set_theme(ui: &mut Ui, theme: &Theme) {
    ui.insert_resource(Arc::new(theme.styles()));
}

fn styles(im: &mut Im<'_>) -> Arc<ThemeStyles> {
    if let Some(s) = im.ui().resource::<Arc<ThemeStyles>>() {
        return Arc::clone(s);
    }
    let s = Arc::new(Theme::dark().styles());
    im.ui_mut().insert_resource(Arc::clone(&s));
    s
}

/// A text child of `node` with `rules`.
fn text_child(im: &mut Im<'_>, node: NodeId, rules: &Arc<StyleRules>, text: &str) -> NodeId {
    im.children(node, |im| {
        let t = im.text_node();
        im.style(t, rules);
        im.text(t, text);
        t
    })
}

/// The widgets as calls of the immediate facade. Each call names its node by the caller's
/// location (`#[track_caller]`) unless [`Im::id`] gave it a key.
pub trait ImWidgets {
    /// A themed root that fills the viewport: call it first, at the top level.
    #[track_caller]
    fn root<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// A panel with a heading.
    #[track_caller]
    fn window<R>(&mut self, title: &str, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// A panel without a heading.
    #[track_caller]
    fn panel<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// Children side by side.
    #[track_caller]
    fn row<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// Children one under the other.
    #[track_caller]
    fn column<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// Wrapping text.
    #[track_caller]
    fn label(&mut self, text: &str) -> Response;
    /// Secondary, smaller text.
    #[track_caller]
    fn small(&mut self, text: &str) -> Response;
    /// A heading.
    #[track_caller]
    fn heading(&mut self, text: &str) -> Response;
    /// One line of text that never wraps (list and log rows).
    #[track_caller]
    fn row_text(&mut self, text: &str) -> Response;
    /// A horizontal line.
    #[track_caller]
    fn separator(&mut self) -> Response;
    /// A button.
    #[track_caller]
    fn button(&mut self, text: &str) -> Response;
    /// A check box with a label, toggling `value`.
    #[track_caller]
    fn checkbox(&mut self, text: &str, value: &mut bool) -> Response;
    /// A slider for `value` in `range`.
    #[track_caller]
    fn slider(&mut self, text: &str, value: &mut f32, range: RangeInclusive<f32>) -> Response;
    /// A value changed by dragging horizontally, `speed` per logical pixel.
    #[track_caller]
    fn drag_value(&mut self, text: &str, value: &mut f32, speed: f32) -> Response;
    /// A single-line text field editing `value`.
    #[track_caller]
    fn text_field(&mut self, value: &mut String) -> Response;
    /// A collapsing section, closed at first: `f` builds its body while open.
    #[track_caller]
    fn collapsing<R>(&mut self, title: &str, f: impl FnOnce(&mut Im<'_>) -> R) -> Collapsing<R>;
    /// A vertically scrolling area `height` logical pixels high.
    #[track_caller]
    fn scroll_area<R>(&mut self, height: f32, f: impl FnOnce(&mut Im<'_>) -> R) -> R;

    // --- Editor widgets (editor slice U5) ----------------------------------------------------

    /// A themed root without padding that fills the viewport, for an application shell (a menu
    /// bar, docks): call it first, at the top level. Like [`root`](Self::root), it keeps the
    /// overlay of popups.
    #[track_caller]
    fn app_root<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// A menu bar: call [`menu`](Self::menu) in it.
    #[track_caller]
    fn menu_bar<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R;
    /// A menu of a menu bar: `f` builds its items while it is open (`None` when closed). A
    /// click opens and closes it; while one menu of a bar is open, hovering another switches.
    #[track_caller]
    fn menu<R>(&mut self, title: &str, f: impl FnOnce(&mut Im<'_>) -> R) -> Option<R>;
    /// An item of a menu or context menu; activating it closes the menu.
    #[track_caller]
    fn menu_item(&mut self, text: &str) -> Response;
    /// A menu item with a shortcut shown on the right and whether it is enabled.
    #[track_caller]
    fn menu_item_with(&mut self, text: &str, shortcut: Option<&str>, enabled: bool) -> Response;
    /// A menu item toggling `value`, with a check mark.
    #[track_caller]
    fn menu_check(&mut self, text: &str, value: &mut bool) -> Response;
    /// A line between menu items.
    #[track_caller]
    fn menu_separator(&mut self) -> Response;
    /// Opens the context menu `key` at `at` (logical pixels), closing any other popup: call it
    /// on a secondary click, then build it with [`context_menu`](Self::context_menu).
    fn open_context_menu(&mut self, key: impl Hash, at: Vec2);
    /// The context menu `key`: `f` builds its items while it is open (`None` when closed).
    fn context_menu<R>(&mut self, key: impl Hash, f: impl FnOnce(&mut Im<'_>) -> R) -> Option<R>;
    /// Closes the open menu, context menu or combo list.
    fn close_popup(&mut self);
    /// A drop-down choice of one of `options`.
    #[track_caller]
    fn combo(&mut self, selected: &mut usize, options: &[&str]) -> Response;
    /// A virtualized list of `rows` rows `row_height` logical pixels high that fills the rest of
    /// its column: `row` builds row `i` into the row's node, only for rows in view.
    #[track_caller]
    fn virtual_list(
        &mut self,
        rows: usize,
        row_height: f32,
        row: impl FnMut(&mut Im<'_>, usize),
    ) -> ListResponse;
    /// A tree of `model`'s items in a virtualized list: expand and collapse with the arrow or a
    /// double click, select with a click or the arrow keys, a secondary click asks for a context
    /// menu. Children are asked for only while expanded.
    #[track_caller]
    fn tree_view(&mut self, state: &mut TreeState, model: &mut dyn TreeModel) -> TreeResponse;
    /// A property grid of `tree`: it never writes; changes come back as edits for the caller
    /// to apply (as undoable commands).
    #[track_caller]
    fn property_grid(&mut self, tree: &PropertyTree) -> GridResponse;
    /// Docks laid out by `layout` (changed by activating tabs, dragging splitters, dropping
    /// tabs): `title` names a tab, `content` builds the shown tab of each dock.
    #[track_caller]
    fn dock(
        &mut self,
        layout: &mut DockLayout,
        title: &dyn Fn(TabId) -> String,
        content: impl FnMut(&mut Im<'_>, TabId),
    ) -> DockResponse;
    /// A viewport showing the external `texture` of `size` pixels, stretched over the rest of
    /// its column, with the input over it forwarded in texture pixels.
    #[track_caller]
    fn viewport(&mut self, texture: ExternalTexture, size: (u32, u32)) -> ViewportResponse;
}

fn popup_key(key: impl Hash) -> u64 {
    pragma_ui_runtime::core::hash::stable_hash(&key) ^ 0x5bd1_e995_a1b2_c3d4
}

fn container<R>(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    kind: &'static str,
    rules: &Arc<StyleRules>,
    f: impl FnOnce(&mut Im<'_>) -> R,
) -> R {
    let node = im.node_at(NodeKind::Element, at);
    im.style_type(node, Some(kind));
    im.style(node, rules);
    im.children(node, f)
}

fn format_value(v: f32) -> String {
    // No "-0.00".
    let v = if v == 0.0 { 0.0 } else { v };
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

impl ImWidgets for Im<'_> {
    #[track_caller]
    fn root<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("root"));
        self.style(node, &s.root);
        popup::begin(self, &s);
        let r = self.children(node, f);
        popup::end(self, &s);
        r
    }

    #[track_caller]
    fn app_root<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("app-root"));
        self.style(node, &s.app_root);
        popup::begin(self, &s);
        let r = self.children(node, f);
        popup::end(self, &s);
        r
    }

    #[track_caller]
    fn menu_bar<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        container(self, Location::caller(), "menu-bar", &s.menu_bar, f)
    }

    #[track_caller]
    fn menu<R>(&mut self, title: &str, f: impl FnOnce(&mut Im<'_>) -> R) -> Option<R> {
        popup::menu(self, Location::caller(), title, f)
    }

    #[track_caller]
    fn menu_item(&mut self, text: &str) -> Response {
        popup::menu_item(self, Location::caller(), text, None, None, true)
    }

    #[track_caller]
    fn menu_item_with(&mut self, text: &str, shortcut: Option<&str>, enabled: bool) -> Response {
        popup::menu_item(self, Location::caller(), text, shortcut, None, enabled)
    }

    #[track_caller]
    fn menu_check(&mut self, text: &str, value: &mut bool) -> Response {
        let r = popup::menu_item(self, Location::caller(), text, None, Some(*value), true);
        if r.clicked {
            *value = !*value;
        }
        r
    }

    #[track_caller]
    fn menu_separator(&mut self) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("separator"));
        self.style(node, &s.separator);
        Response::new(self.ui(), node)
    }

    fn open_context_menu(&mut self, key: impl Hash, at: Vec2) {
        popup::open(
            self.ui_mut(),
            popup::OpenPopup {
                key: popup_key(key),
                at,
                group: 0,
            },
        );
    }

    fn context_menu<R>(&mut self, key: impl Hash, f: impl FnOnce(&mut Im<'_>) -> R) -> Option<R> {
        popup::build(self, popup_key(key), f)
    }

    fn close_popup(&mut self) {
        popup::close(self.ui_mut());
    }

    #[track_caller]
    fn combo(&mut self, selected: &mut usize, options: &[&str]) -> Response {
        popup::combo(self, Location::caller(), selected, options)
    }

    #[track_caller]
    fn virtual_list(
        &mut self,
        rows: usize,
        row_height: f32,
        mut row: impl FnMut(&mut Im<'_>, usize),
    ) -> ListResponse {
        list::virtual_list(self, Location::caller(), rows, row_height, |im, i, _| {
            row(im, i);
        })
    }

    #[track_caller]
    fn tree_view(&mut self, state: &mut TreeState, model: &mut dyn TreeModel) -> TreeResponse {
        list::tree_view(self, Location::caller(), state, model)
    }

    #[track_caller]
    fn property_grid(&mut self, tree: &PropertyTree) -> GridResponse {
        inspect::property_grid(self, Location::caller(), tree)
    }

    #[track_caller]
    fn dock(
        &mut self,
        layout: &mut DockLayout,
        title: &dyn Fn(TabId) -> String,
        mut content: impl FnMut(&mut Im<'_>, TabId),
    ) -> DockResponse {
        dock::dock(self, Location::caller(), layout, title, &mut content)
    }

    #[track_caller]
    fn viewport(&mut self, texture: ExternalTexture, size: (u32, u32)) -> ViewportResponse {
        viewport::viewport(self, Location::caller(), texture, size)
    }

    #[track_caller]
    fn window<R>(&mut self, title: &str, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("window"));
        self.style(node, &s.panel);
        self.children(node, |im| {
            let h = im.text_node();
            im.style(h, &s.heading);
            im.text(h, title);
            let line = im.node();
            im.style(line, &s.separator);
            f(im)
        })
    }

    #[track_caller]
    fn panel<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        container(self, Location::caller(), "panel", &s.panel, f)
    }

    #[track_caller]
    fn row<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        container(self, Location::caller(), "row", &s.row, f)
    }

    #[track_caller]
    fn column<R>(&mut self, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        container(self, Location::caller(), "column", &s.column, f)
    }

    #[track_caller]
    fn label(&mut self, text: &str) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Text, Location::caller());
        self.style_type(node, Some("label"));
        self.style(node, &s.label);
        self.text(node, text);
        Response::new(self.ui(), node)
    }

    #[track_caller]
    fn small(&mut self, text: &str) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Text, Location::caller());
        self.style_type(node, Some("small"));
        self.style(node, &s.label_muted);
        self.text(node, text);
        Response::new(self.ui(), node)
    }

    #[track_caller]
    fn row_text(&mut self, text: &str) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Text, Location::caller());
        self.style_type(node, Some("row-text"));
        self.style(node, &s.row_text);
        self.text(node, text);
        Response::new(self.ui(), node)
    }

    #[track_caller]
    fn heading(&mut self, text: &str) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Text, Location::caller());
        self.style_type(node, Some("heading"));
        self.style(node, &s.heading);
        self.text(node, text);
        Response::new(self.ui(), node)
    }

    #[track_caller]
    fn separator(&mut self) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("separator"));
        self.style(node, &s.separator);
        Response::new(self.ui(), node)
    }

    #[track_caller]
    fn button(&mut self, text: &str) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("button"));
        self.style(node, &s.button);
        self.focusable(node);
        self.attach_once(node, Pressable::default);
        text_child(self, node, &s.button_text, text);
        let frame = self.frame();
        let mut r = Response::new(self.ui(), node);
        if let Some(p) = self.behavior::<Pressable>(node) {
            r.clicked = p.activated == frame;
            r.double_clicked = p.double_clicked == frame;
        }
        r
    }

    #[track_caller]
    fn checkbox(&mut self, text: &str, value: &mut bool) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("checkbox"));
        self.style(node, &s.checkbox);
        self.focusable(node);
        self.attach_once(node, Pressable::default);
        let frame = self.frame();
        let clicked = self
            .behavior::<Pressable>(node)
            .is_some_and(|p| p.activated == frame);
        if clicked {
            *value = !*value;
        }
        let checked = *value;
        self.state(node, StateFlags::CHECKED, checked);
        self.children(node, |im| {
            let b = im.node();
            im.style(b, &s.checkbox_box);
            im.state(b, StateFlags::CHECKED, checked);
            let hovered = im.ui().state(node).contains(StateFlags::HOVERED);
            im.state(b, StateFlags::HOVERED, hovered);
            let t = im.text_node();
            im.style(t, &s.label);
            im.text(t, text);
        });
        let mut r = Response::new(self.ui(), node);
        r.clicked = clicked;
        r.changed = clicked;
        r
    }

    #[track_caller]
    fn slider(&mut self, text: &str, value: &mut f32, range: RangeInclusive<f32>) -> Response {
        let s = styles(self);
        let (lo, hi) = (*range.start(), *range.end());
        let span = if hi > lo { hi - lo } else { 1.0 };
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("slider"));
        self.style(node, &s.slider);
        self.focusable(node);
        self.attach_once(node, SliderInput::default);
        let frame = self.frame();
        let mut changed = false;
        let (set, steps) = self.behavior::<SliderInput>(node).map_or((None, 0), |b| {
            (
                b.set.filter(|(f, _)| *f == frame).map(|(_, v)| v),
                if b.steps.0 == frame { b.steps.1 } else { 0 },
            )
        });
        if let Some(f) = set {
            let v = lo + f * span;
            changed |= v != *value;
            *value = v;
        }
        if steps != 0 {
            #[allow(clippy::cast_precision_loss)]
            let v = (*value + span / 20.0 * steps as f32).clamp(lo, hi);
            changed |= v != *value;
            *value = v;
        }
        if !value.is_finite() {
            *value = lo;
        }
        *value = value.clamp(lo.min(hi), hi.max(lo));
        let frac = ((*value - lo) / span).clamp(0.0, 1.0);
        let track = self.children(node, |im| {
            let label = im.text_node();
            im.style(label, &s.label);
            im.text(label, text);
            let track = im.node();
            im.style(track, &s.slider_track);
            im.children(track, |im| {
                let fill = im.node();
                let fill_rules = Arc::new(StyleRules::new(
                    s.slider_fill.base.width(Dimension::from(pct(frac * 100.0))),
                ));
                im.style(fill, &fill_rules);
                let knob = im.node();
                let k = s.slider_knob.base;
                let knob_rules = Arc::new(StyleRules::new(
                    k.absolute(Some(-5.0), None, None, None)
                        .margin_edges(pragma_ui_runtime::core::geometry::Edges::new(
                            0.0.into(),
                            0.0.into(),
                            0.0.into(),
                            (-7.0).into(),
                        ))
                        .left_pct(frac * 100.0),
                ));
                im.style(knob, &knob_rules);
            });
            let v = im.text_node();
            im.style(v, &s.value_text);
            im.text(v, &format_value(*value));
            track
        });
        if let Some(b) = self.behavior_mut::<SliderInput>(node) {
            b.track = Some(track);
        }
        let mut r = Response::new(self.ui(), node);
        r.changed = changed;
        r
    }

    #[track_caller]
    fn drag_value(&mut self, text: &str, value: &mut f32, speed: f32) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("drag-value"));
        self.style(node, &s.drag_value);
        self.focusable(node);
        self.attach_once(node, DragInput::default);
        let frame = self.frame();
        let (delta, steps) = self.behavior::<DragInput>(node).map_or((0.0, 0), |b| {
            (
                if b.delta.0 == frame { b.delta.1 } else { 0.0 },
                if b.steps.0 == frame { b.steps.1 } else { 0 },
            )
        });
        #[allow(clippy::cast_precision_loss)]
        let change = delta * speed + steps as f32 * speed * 10.0;
        let changed = change != 0.0 && change.is_finite();
        if changed {
            *value += change;
        }
        text_child(
            self,
            node,
            &s.button_text,
            &format!("{text}: {}", format_value(*value)),
        );
        let mut r = Response::new(self.ui(), node);
        r.changed = changed;
        r
    }

    #[track_caller]
    fn text_field(&mut self, value: &mut String) -> Response {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        self.style_type(node, Some("text-field"));
        self.style(node, &s.text_field);
        self.focusable(node);
        let _ = self.ui_mut().set_text_input(node, true);
        let initial = value.clone();
        self.attach_once(node, || TextEditing::new(&initial));
        let frame = self.frame();
        let text_node = self.children(node, |im| {
            let t = im.text_node();
            im.style(t, &s.text_field_text);
            t
        });
        let mut changed = false;
        let mut shown = None;
        if let Some(b) = self.behavior_mut::<TextEditing>(node) {
            b.text_node = Some(text_node);
            if b.changed == frame {
                value.clear();
                value.push_str(b.editor.text());
                changed = true;
            } else if b.editor.text() != value.as_str() {
                b.editor.set_text(value);
            }
            shown = Some(b.editor.text().to_owned());
        }
        if let Some(text) = shown {
            self.text(text_node, &text);
        }
        let mut r = Response::new(self.ui(), node);
        r.changed = changed;
        r
    }

    #[track_caller]
    fn collapsing<R>(&mut self, title: &str, f: impl FnOnce(&mut Im<'_>) -> R) -> Collapsing<R> {
        let s = styles(self);
        let at = Location::caller();
        let section = self.node_at(NodeKind::Element, at);
        self.style(section, &s.column);
        self.children(section, |im| {
            let header = im.node();
            im.style(header, &s.header);
            im.focusable(header);
            im.attach_once(header, Collapsible::default);
            let open = im.behavior::<Collapsible>(header).is_some_and(|c| c.open);
            im.state(header, StateFlags::CHECKED, open);
            im.children(header, |im| {
                let icon = im.node();
                im.style(icon, &s.header_icon);
                im.state(icon, StateFlags::CHECKED, open);
                let t = im.text_node();
                im.style(t, &s.label);
                im.text(t, title);
            });
            let frame = im.frame();
            let mut header_response = Response::new(im.ui(), header);
            header_response.clicked = im
                .behavior::<Collapsible>(header)
                .is_some_and(|c| c.toggled == frame);
            header_response.changed = header_response.clicked;
            let body = if open {
                let body = im.node();
                im.style(body, &s.collapsing_body);
                Some(im.children(body, f))
            } else {
                None
            };
            Collapsing {
                header: header_response,
                body,
            }
        })
    }

    #[track_caller]
    fn scroll_area<R>(&mut self, height: f32, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let s = styles(self);
        let node = self.node_at(NodeKind::Element, Location::caller());
        let rules = Arc::new(StyleRules::new(
            s.scroll_area.base.height(height).shrink(0.0),
        ));
        self.style(node, &rules);
        self.attach_once(node, ScrollBarDrag::default);
        self.children(node, f)
    }
}

/// `Style` additions the widgets use.
trait StyleExt {
    fn left_pct(self, p: f32) -> Self;
}

impl StyleExt for Style {
    fn left_pct(mut self, p: f32) -> Self {
        self.layout.inset.left = Dimension::from(pct(p));
        self
    }
}
