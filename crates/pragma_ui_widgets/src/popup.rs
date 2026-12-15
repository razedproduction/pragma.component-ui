//! Popups — menus of the menu bar, context menus, combo lists — drawn above everything in an
//! overlay root (DECISIONS.md #65).
//!
//! [`ImWidgets::root`](crate::ImWidgets::root) and [`ImWidgets::app_root`](crate::ImWidgets::app_root)
//! keep a second root after the application's root: the **overlay**, positioned over the whole
//! viewport and transparent to the pointer. It holds a **backdrop** (present only while a popup is
//! open: a press on it closes the popup and is consumed) and a **host** whose children are the
//! open popup. A widget anywhere in the frame builds the popup into the host with
//! [`Im::children`], so the popup's calls run where the widget is called and its responses
//! (an item clicked) reach the caller in the same frame. One popup is open at a time; a popup
//! whose widget is not called in a frame closes.

use core::panic::Location;
use std::sync::Arc;

use pragma_ui_runtime::core::geometry::Vec2;
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::{Key, PointerButton};
use pragma_ui_runtime::core::tree::{NodeDesc, NodeKind};
use pragma_ui_runtime::style::{StateFlags, StyleRules};
use pragma_ui_runtime::{Im, Ui};

use crate::behaviors::{Backdrop, ItemInput};
use crate::{Response, ThemeStyles, styles, text_child};

/// The open popup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OpenPopup {
    /// Its key.
    pub key: u64,
    /// Its top-left corner, in logical pixels.
    pub at: Vec2,
    /// The menu bar it belongs to (its node's bits), or 0.
    pub group: u64,
}

/// The overlay's nodes and the open popup (a resource of the `Ui`).
#[derive(Debug, Default)]
pub(crate) struct Overlay {
    root: Option<NodeId>,
    backdrop: Option<NodeId>,
    host: Option<NodeId>,
    pub open: Option<OpenPopup>,
    /// The frame the open popup was last built in.
    built: u64,
    /// The frame it was opened in.
    opened: u64,
    /// The pointer over the backdrop.
    pub pointer: Option<Vec2>,
    /// A press on the backdrop this frame: where, and the popup it closed.
    pub dismissed: Option<(Vec2, OpenPopup)>,
}

fn overlay(ui: &mut Ui) -> Option<&mut Overlay> {
    if ui.resource::<Overlay>().is_none() {
        ui.insert_resource(Overlay::default());
    }
    ui.resource_mut::<Overlay>()
}

fn live(ui: &Ui, node: Option<NodeId>) -> Option<NodeId> {
    node.filter(|&n| ui.tree().contains(n))
}

/// Before the application's root is built: the overlay root last among the roots, the backdrop
/// press of the previous input closing the popup.
pub(crate) fn begin(im: &mut Im<'_>, s: &ThemeStyles) {
    let ui = im.ui_mut();
    let Some(o) = overlay(ui) else { return };
    let (root, backdrop, host) = (o.root, o.backdrop, o.host);
    let root = match live(ui, root) {
        Some(r) => r,
        None => match ui.spawn(None, NodeDesc::new(NodeKind::Element)) {
            Ok(r) => r,
            Err(_) => return,
        },
    };
    if ui.tree().roots().last() != Some(root) {
        let _ = ui.move_node(root, None, None);
    }
    let _ = ui.set_style(root, Arc::clone(&s.overlay));
    let host = match live(ui, host).filter(|&h| ui.tree().parent(h) == Some(root)) {
        Some(h) => h,
        None => match ui.spawn(Some(root), NodeDesc::new(NodeKind::Element)) {
            Ok(h) => h,
            Err(_) => return,
        },
    };
    let backdrop = live(ui, backdrop);
    let frame = ui.frame_number();
    let (pressed, pointer) = backdrop
        .and_then(|b| ui.behavior::<Backdrop>(b))
        .map_or((false, None), |b| (b.pressed == frame, b.pointer));
    if let Some(o) = ui.resource_mut::<Overlay>() {
        o.root = Some(root);
        o.host = Some(host);
        o.backdrop = backdrop;
        o.pointer = pointer;
        o.dismissed = None;
        if pressed {
            o.dismissed = o.open.zip(pointer).map(|(open, p)| (p, open));
            o.open = None;
        }
    }
}

/// After the application's root is built: an unbuilt popup closes, the host is emptied, the
/// backdrop follows whether a popup is open.
pub(crate) fn end(im: &mut Im<'_>, s: &ThemeStyles) {
    let frame = im.frame();
    let Some(o) = im.ui_mut().resource_mut::<Overlay>() else {
        return;
    };
    if o.built != frame && o.opened != frame {
        o.open = None;
    }
    let (root, host, backdrop, open, built) = (o.root, o.host, o.backdrop, o.open, o.built);
    if built != frame
        && let Some(h) = host
    {
        im.children(h, |_| {});
    }
    let ui = im.ui_mut();
    match (open.is_some(), live(ui, backdrop), root) {
        (true, None, Some(r)) => {
            if let Ok(b) = ui.spawn(Some(r), NodeDesc::new(NodeKind::Element)) {
                let _ = ui.set_style(b, Arc::clone(&s.backdrop));
                let _ = ui.attach(b, Backdrop::default());
                let _ = ui.move_node(b, Some(r), host);
                if let Some(o) = ui.resource_mut::<Overlay>() {
                    o.backdrop = Some(b);
                }
            }
        }
        (false, Some(b), _) => {
            let _ = ui.despawn(b);
            if let Some(o) = ui.resource_mut::<Overlay>() {
                o.backdrop = None;
            }
        }
        _ => {}
    }
}

/// The open popup.
pub(crate) fn open_popup(ui: &Ui) -> Option<OpenPopup> {
    ui.resource::<Overlay>().and_then(|o| o.open)
}

/// Opens a popup (closing any other).
pub(crate) fn open(ui: &mut Ui, popup: OpenPopup) {
    let frame = ui.frame_number();
    if let Some(o) = overlay(ui) {
        o.open = Some(popup);
        o.opened = frame;
    }
}

/// Closes the open popup.
pub(crate) fn close(ui: &mut Ui) {
    if let Some(o) = ui.resource_mut::<Overlay>() {
        o.open = None;
    }
}

/// Builds the popup `key` with `f` when it is the open one.
pub(crate) fn build<R>(im: &mut Im<'_>, key: u64, f: impl FnOnce(&mut Im<'_>) -> R) -> Option<R> {
    let s = styles(im);
    let frame = im.frame();
    let viewport = im.ui().viewport();
    let o = im.ui().resource::<Overlay>()?;
    let open = o.open.filter(|p| p.key == key)?;
    let host = live(im.ui(), o.host)?;
    if let Some(o) = im.ui_mut().resource_mut::<Overlay>() {
        o.built = frame;
    }
    Some(im.children(host, |im| {
        let panel = im.id(key).node();
        // Kept inside the viewport by its size in the previous frame.
        let size = im.ui().rect(panel).map(|r| r.size()).unwrap_or_default();
        let x = open.at.x.min(viewport.width - size.width).max(0.0);
        let y = open.at.y.min(viewport.height - size.height).max(0.0);
        let rules = Arc::new(StyleRules::new(s.popup.base.absolute(
            Some(y),
            None,
            None,
            Some(x),
        )));
        im.style(panel, &rules);
        im.children(panel, f)
    }))
}

/// Whether `node`'s item input was activated this frame by the primary button or a key, and
/// whether Escape was pressed on it.
fn item_input(im: &Im<'_>, node: NodeId) -> (bool, bool) {
    let frame = im.frame();
    im.behavior::<ItemInput>(node).map_or((false, false), |b| {
        (
            b.clicked(frame)
                .is_some_and(|c| c.button == PointerButton::Primary),
            b.key(frame) == Some(Key::Escape),
        )
    })
}

/// A title in a menu bar; `f` builds its menu while open.
pub(crate) fn menu<R>(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    title: &str,
    f: impl FnOnce(&mut Im<'_>) -> R,
) -> Option<R> {
    let s = styles(im);
    let node = im.node_at(NodeKind::Element, at);
    im.style(node, &s.menu_title);
    im.focusable(node);
    im.attach_once(node, ItemInput::default);
    text_child(im, node, &s.label, title);
    let key = pragma_ui_runtime::core::id::UiId::to_bits(node);
    let group = im
        .parent()
        .map_or(0, pragma_ui_runtime::core::id::UiId::to_bits);
    let (mut clicked, escape) = item_input(im, node);
    // A press outside the open menu of this bar, on this title: the menu it closed was this one
    // (it stays closed) or another one of the bar (this one opens).
    let rect = im.ui().rect(node);
    if let Some((p, closed)) = im.ui().resource::<Overlay>().and_then(|o| o.dismissed)
        && rect.is_some_and(|r| r.contains(p))
        && closed.group == group
        && closed.key != key
    {
        clicked = true;
    }
    let open = open_popup(im.ui());
    let is_open = open.is_some_and(|p| p.key == key);
    let below = im
        .ui()
        .rect(node)
        .map(|r| Vec2::new(r.min.x, r.max.y + 2.0))
        .unwrap_or_default();
    let over_backdrop = im
        .ui()
        .resource::<Overlay>()
        .and_then(|o| o.pointer)
        .zip(im.ui().rect(node))
        .is_some_and(|(p, r)| r.contains(p));
    let hovered = im.ui().state(node).contains(StateFlags::HOVERED) || over_backdrop;
    if escape && is_open {
        close(im.ui_mut());
    } else if clicked {
        if is_open {
            close(im.ui_mut());
        } else {
            open_at(im.ui_mut(), key, below, group);
        }
    } else if hovered && !is_open && open.is_some_and(|p| p.group == group && group != 0) {
        // Moving along an open menu bar switches menus.
        open_at(im.ui_mut(), key, below, group);
    }
    let is_open = open_popup(im.ui()).is_some_and(|p| p.key == key);
    im.state(node, StateFlags::CHECKED, is_open);
    if is_open { build(im, key, f) } else { None }
}

fn open_at(ui: &mut Ui, key: u64, at: Vec2, group: u64) {
    open(ui, OpenPopup { key, at, group });
}

/// An item of a popup menu: `shortcut` is shown on the right, `check` adds a check mark column
/// (checked or not); a disabled item cannot be activated. The popup closes when one is
/// activated.
pub(crate) fn menu_item(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    text: &str,
    shortcut: Option<&str>,
    check: Option<bool>,
    enabled: bool,
) -> Response {
    let s = styles(im);
    let node = im.node_at(NodeKind::Element, at);
    im.style(node, &s.menu_item);
    im.focusable(node);
    im.attach_once(node, ItemInput::default);
    im.state(node, StateFlags::DISABLED, !enabled);
    im.children(node, |im| {
        if let Some(checked) = check {
            let c = im.node();
            im.style(c, &s.menu_check);
            im.state(c, StateFlags::CHECKED, checked);
        }
        let t = im.text_node();
        im.style(t, &s.menu_item_text);
        im.text(t, text);
        if let Some(k) = shortcut {
            let k_node = im.text_node();
            im.style(k_node, &s.menu_shortcut);
            im.text(k_node, k);
        }
    });
    let (clicked, escape) = item_input(im, node);
    let clicked = clicked && enabled;
    if clicked || escape {
        close(im.ui_mut());
    }
    let mut r = Response::new(im.ui(), node);
    r.clicked = clicked;
    r.changed = clicked && check.is_some();
    r
}

/// A drop-down choice of `options`: a button showing the selected one; a click opens a popup
/// list.
pub(crate) fn combo(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    selected: &mut usize,
    options: &[&str],
) -> Response {
    let s = styles(im);
    let node = im.node_at(NodeKind::Element, at);
    im.style(node, &s.combo);
    im.focusable(node);
    im.attach_once(node, ItemInput::default);
    let current = options.get(*selected).copied().unwrap_or("—");
    im.children(node, |im| {
        let t = im.text_node();
        im.style(t, &s.button_text);
        im.text(t, current);
        let icon = im.node();
        im.style(icon, &s.tree_toggle);
        im.state(icon, StateFlags::CHECKED, true);
    });
    let key = pragma_ui_runtime::core::id::UiId::to_bits(node);
    let (clicked, _) = item_input(im, node);
    let is_open = open_popup(im.ui()).is_some_and(|p| p.key == key);
    if clicked {
        if is_open {
            close(im.ui_mut());
        } else {
            let below = im
                .ui()
                .rect(node)
                .map(|r| Vec2::new(r.min.x, r.max.y + 2.0))
                .unwrap_or_default();
            open_at(im.ui_mut(), key, below, 0);
        }
    }
    let mut changed = false;
    let chosen = build(im, key, |im| {
        let mut chosen = None;
        for (i, option) in options.iter().enumerate() {
            let item = im.id(i).node();
            im.style(item, &s.menu_item);
            im.focusable(item);
            im.attach_once(item, ItemInput::default);
            im.state(item, StateFlags::CHECKED, i == *selected);
            im.children(item, |im| {
                let c = im.node();
                im.style(c, &s.menu_check);
                im.state(c, StateFlags::CHECKED, i == *selected);
                let t = im.text_node();
                im.style(t, &s.menu_item_text);
                im.text(t, option);
            });
            let (clicked, escape) = item_input(im, item);
            if clicked {
                chosen = Some(i);
            }
            if escape {
                close(im.ui_mut());
            }
        }
        chosen
    })
    .flatten();
    if let Some(i) = chosen {
        changed = i != *selected;
        *selected = i;
        close(im.ui_mut());
    }
    let mut r = Response::new(im.ui(), node);
    r.clicked = clicked;
    r.changed = changed;
    r
}
