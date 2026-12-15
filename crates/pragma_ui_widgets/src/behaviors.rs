//! The behaviors of the built-in widgets: retained state and event handling, built only on the
//! runtime's public API (CONTRIBUTING.md, "Widgets").

use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::{Key, KeyEvent, Modifiers, NavAction, PointerButton};
use pragma_ui_runtime::core::output::OutputRequest;
use pragma_ui_runtime::text::editing::{EditKey, TextEditor};
use pragma_ui_runtime::{
    Behavior, Cx, DragPhase, HandlerResult, Phase, PointerAction, TextSelection, UiEvent,
};

fn is_activation(event: &UiEvent<'_>) -> bool {
    match event {
        UiEvent::Key(k) => k.pressed && !k.repeat && matches!(k.key, Key::Enter | Key::Space),
        UiEvent::Navigate(n) => n.pressed && !n.repeat && n.action == NavAction::Confirm,
        _ => false,
    }
}

/// Clicks, and activation by Enter, Space or the `Confirm` action while focused: buttons,
/// check boxes, collapsing headers.
#[derive(Debug, Clone, Default)]
pub struct Pressable {
    /// The frame of the last activation.
    pub activated: u64,
    /// The frame of the last double click.
    pub double_clicked: u64,
    /// How many activations so far.
    pub count: u64,
}

impl Behavior for Pressable {
    fn name(&self) -> &'static str {
        "Pressable"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        let at_me = matches!(cx.phase(), Phase::Target | Phase::Bubble);
        if !at_me
            || cx
                .state(cx.node())
                .contains(pragma_ui_runtime::style::StateFlags::DISABLED)
        {
            return Ok(());
        }
        match event {
            UiEvent::Click(c) if c.button == PointerButton::Primary => {
                self.activated = cx.frame();
                self.count = self.count.wrapping_add(1);
                if c.count >= 2 {
                    self.double_clicked = cx.frame();
                }
                cx.stop_propagation();
            }
            e if is_activation(e) && cx.is_focused() => {
                self.activated = cx.frame();
                self.count = self.count.wrapping_add(1);
                cx.stop_propagation();
            }
            _ => {}
        }
        Ok(())
    }
}

/// A slider: the pointer sets the value from its position on the track; arrows and
/// `Left`/`Right` step it while focused.
#[derive(Debug, Clone, Default)]
pub struct SliderInput {
    /// The track, whose width maps to the range.
    pub track: Option<NodeId>,
    /// The fraction `0..=1` set this frame by the pointer.
    pub set: Option<(u64, f32)>,
    /// Steps requested this frame by keys (`-n..n`).
    pub steps: (u64, i32),
    /// Whether a drag is in progress.
    pub dragging: bool,
}

impl SliderInput {
    fn fraction(&self, cx: &Cx<'_>, x: f32) -> Option<f32> {
        let r = cx.rect(self.track?)?;
        let w = r.width().max(1.0);
        Some(((x - r.min.x) / w).clamp(0.0, 1.0))
    }
}

impl Behavior for SliderInput {
    fn name(&self) -> &'static str {
        "SliderInput"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if !matches!(cx.phase(), Phase::Target | Phase::Bubble) {
            return Ok(());
        }
        match event {
            UiEvent::Pointer(p) if p.action == PointerAction::Down(PointerButton::Primary) => {
                if let Some(f) = self.fraction(cx, p.position.x) {
                    self.set = Some((cx.frame(), f));
                }
                cx.stop_propagation();
            }
            UiEvent::Drag(d) => {
                self.dragging = d.phase != DragPhase::End;
                if let Some(f) = self.fraction(cx, d.position.x) {
                    self.set = Some((cx.frame(), f));
                }
                cx.stop_propagation();
            }
            UiEvent::Key(k) if k.pressed && cx.is_focused() => {
                let step = match k.key {
                    Key::ArrowLeft | Key::ArrowDown => -1,
                    Key::ArrowRight | Key::ArrowUp => 1,
                    _ => 0,
                };
                if step != 0 {
                    self.add_step(cx.frame(), step);
                    cx.stop_propagation();
                }
            }
            UiEvent::Navigate(n) if n.pressed && cx.is_focused() => {
                let step = match n.action {
                    NavAction::Left => -1,
                    NavAction::Right => 1,
                    _ => 0,
                };
                if step != 0 {
                    self.add_step(cx.frame(), step);
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl SliderInput {
    fn add_step(&mut self, frame: u64, step: i32) {
        if self.steps.0 == frame {
            self.steps.1 = self.steps.1.saturating_add(step);
        } else {
            self.steps = (frame, step);
        }
    }
}

/// A drag value: horizontal drags change the value; arrows step it while focused.
#[derive(Debug, Clone, Default)]
pub struct DragInput {
    /// Pixels dragged this frame.
    pub delta: (u64, f32),
    /// Steps requested this frame by keys.
    pub steps: (u64, i32),
    /// Whether a drag is in progress.
    pub dragging: bool,
}

impl Behavior for DragInput {
    fn name(&self) -> &'static str {
        "DragInput"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if !matches!(cx.phase(), Phase::Target | Phase::Bubble) {
            return Ok(());
        }
        match event {
            UiEvent::Drag(d) => {
                self.dragging = d.phase != DragPhase::End;
                let frame = cx.frame();
                if self.delta.0 == frame {
                    self.delta.1 += d.delta.x;
                } else {
                    self.delta = (frame, d.delta.x);
                }
                cx.stop_propagation();
            }
            UiEvent::Key(k) if k.pressed && cx.is_focused() => {
                let step = match k.key {
                    Key::ArrowLeft | Key::ArrowDown => -1,
                    Key::ArrowRight | Key::ArrowUp => 1,
                    _ => 0,
                };
                if step != 0 {
                    let frame = cx.frame();
                    self.steps = if self.steps.0 == frame {
                        (frame, self.steps.1.saturating_add(step))
                    } else {
                        (frame, step)
                    };
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Opens and closes a collapsing section on activation.
#[derive(Debug, Clone, Default)]
pub struct Collapsible {
    /// Whether the body is shown.
    pub open: bool,
    /// The frame of the last toggle.
    pub toggled: u64,
}

impl Behavior for Collapsible {
    fn name(&self) -> &'static str {
        "Collapsible"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if !matches!(cx.phase(), Phase::Target | Phase::Bubble) {
            return Ok(());
        }
        let toggle = match event {
            UiEvent::Click(c) => c.button == PointerButton::Primary,
            e => is_activation(e) && cx.is_focused(),
        };
        if toggle {
            self.open = !self.open;
            self.toggled = cx.frame();
            let me = cx.node();
            cx.set_state(me, pragma_ui_runtime::style::StateFlags::CHECKED, self.open);
            cx.stop_propagation();
        }
        Ok(())
    }
}

/// Drags a scroll container's vertical scroll bar.
#[derive(Debug, Clone, Default)]
pub struct ScrollBarDrag {
    dragging: bool,
}

impl Behavior for ScrollBarDrag {
    fn name(&self) -> &'static str {
        "ScrollBarDrag"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        let me = cx.node();
        match event {
            UiEvent::Pointer(p) if p.action == PointerAction::Down(PointerButton::Primary) => {
                // A press on the scroll bar strip (the right 12 px) starts a bar drag.
                if let Some(r) = cx.rect(me)
                    && p.position.x >= r.max.x - 12.0
                {
                    self.dragging = true;
                    cx.stop_propagation();
                }
            }
            UiEvent::Drag(d) if self.dragging => {
                if let Some((content, view)) = cx.scroll_extent(me)
                    && view.height > 0.0
                {
                    let ratio = f64::from(content.height / view.height);
                    let [x, y] = cx.scroll(me);
                    cx.set_scroll(me, [x, y + f64::from(d.delta.y) * ratio]);
                }
                if d.phase == DragPhase::End {
                    self.dragging = false;
                }
                cx.stop_propagation();
            }
            UiEvent::Pointer(p) if matches!(p.action, PointerAction::Up(_)) => {
                self.dragging = false;
            }
            _ => {}
        }
        Ok(())
    }
}

/// Editing a single line of text on the rope buffer (DECISIONS.md #54): typing, selection with
/// the pointer and the keyboard, clipboard requests, undo and redo. IME composition joins in
/// roadmap M5.
#[derive(Debug, Clone)]
pub struct TextEditing {
    /// The editor.
    pub editor: TextEditor,
    /// The text node that shows the text.
    pub text_node: Option<NodeId>,
    /// The frame of the last change by the user.
    pub changed: u64,
    /// Whether the field has focus.
    pub focused: bool,
}

impl TextEditing {
    /// Editing `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self {
            editor: TextEditor::new(text),
            text_node: None,
            changed: 0,
            focused: false,
        }
    }

    fn sync(&self, cx: &mut Cx<'_>) {
        if let Some(t) = self.text_node {
            let sel = self.editor.selection();
            let selection = if sel.is_empty() {
                TextSelection::caret(self.editor.cursor())
            } else {
                let anchor = if self.editor.cursor() == sel.start {
                    sel.end
                } else {
                    sel.start
                };
                TextSelection::new(anchor, self.editor.cursor(), true)
            };
            cx.set_text_selection(t, self.focused.then_some(selection));
        }
    }

    fn key(&mut self, cx: &mut Cx<'_>, k: &KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(Modifiers::CTRL) || k.modifiers.contains(Modifiers::META);
        let shift = k.modifiers.contains(Modifiers::SHIFT);
        let edit = match k.key {
            Key::ArrowLeft if ctrl => EditKey::WordLeft,
            Key::ArrowRight if ctrl => EditKey::WordRight,
            Key::ArrowLeft => EditKey::Left,
            Key::ArrowRight => EditKey::Right,
            Key::Home => EditKey::Home,
            Key::End => EditKey::End,
            Key::Backspace if ctrl => EditKey::BackspaceWord,
            Key::Backspace => EditKey::Backspace,
            Key::Delete => EditKey::Delete,
            Key::Character(c) if ctrl => match c.to_ascii_lowercase() {
                'a' => EditKey::SelectAll,
                'c' => EditKey::Copy,
                'x' => EditKey::Cut,
                'v' => EditKey::Paste,
                'z' if shift => EditKey::Redo,
                'z' => EditKey::Undo,
                'y' => EditKey::Redo,
                _ => return false,
            },
            _ => return false,
        };
        let out = self.editor.apply(edit, shift);
        if let Some(text) = out.copy {
            cx.request(OutputRequest::ClipboardWrite(text));
        }
        if out.paste {
            cx.request(OutputRequest::ClipboardRead { user: cx.user() });
        }
        if out.changed {
            self.changed = cx.frame();
            if let Some(t) = self.text_node {
                cx.set_text(t, self.editor.text().to_owned());
            }
        }
        true
    }
}

impl Behavior for TextEditing {
    fn name(&self) -> &'static str {
        "TextEditing"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if !matches!(cx.phase(), Phase::Target | Phase::Bubble) {
            return Ok(());
        }
        match event {
            UiEvent::Focus(f) => {
                self.focused = f.gained;
                let me = cx.node();
                cx.set_state(me, pragma_ui_runtime::style::StateFlags::CHECKED, f.gained);
                if f.gained && f.visible {
                    self.editor.apply(EditKey::SelectAll, false);
                }
                self.sync(cx);
            }
            UiEvent::Pointer(p) if p.action == PointerAction::Down(PointerButton::Primary) => {
                if let Some(t) = self.text_node
                    && let Some(at) = cx.text_hit(t, p.position)
                {
                    let select = p.modifiers.contains(Modifiers::SHIFT);
                    self.editor.set_cursor(at, select);
                    self.focused = true;
                    self.sync(cx);
                }
            }
            UiEvent::Click(c) if c.count == 2 => {
                self.editor.apply(EditKey::WordLeft, false);
                self.editor.apply(EditKey::WordRight, true);
                self.sync(cx);
            }
            UiEvent::Drag(d) => {
                if let Some(t) = self.text_node
                    && let Some(at) = cx.text_hit(t, d.position)
                {
                    self.editor.set_cursor(at, true);
                    self.sync(cx);
                }
                cx.stop_propagation();
            }
            UiEvent::Text(text) if cx.is_focused() => {
                if self.editor.insert(text) {
                    self.changed = cx.frame();
                    if let Some(t) = self.text_node {
                        cx.set_text(t, self.editor.text().to_owned());
                    }
                }
                self.sync(cx);
                cx.stop_propagation();
            }
            UiEvent::Key(k) if k.pressed && cx.is_focused() && self.key(cx, k) => {
                self.sync(cx);
                cx.stop_propagation();
            }
            _ => {}
        }
        Ok(())
    }
}

// -------------------------------------------------------------------------------------------
// Editor widgets (editor slice U5).

/// A click on an item: the frame, the click count and where.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ItemClick {
    /// The frame of the click.
    pub frame: u64,
    /// The button.
    pub button: PointerButton,
    /// 1 for a click, 2 for a double click; 1 for activation by a key.
    pub count: u32,
    /// Where, in logical pixels (the item's center for a key).
    pub position: pragma_ui_runtime::core::geometry::Vec2,
}

/// A drag of an item, as of one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ItemDrag {
    /// The frame of the last drag event.
    pub frame: u64,
    /// The phase of the last drag event.
    pub phase: DragPhase,
    /// Where the press was.
    pub start: pragma_ui_runtime::core::geometry::Vec2,
    /// Where the pointer is.
    pub position: pragma_ui_runtime::core::geometry::Vec2,
    /// The movement during this frame.
    pub delta: pragma_ui_runtime::core::geometry::Vec2,
}

/// Clicks, keys and drags of an item in a list, tree, menu, tab bar or splitter: the widget
/// reads what happened this frame.
#[derive(Debug, Clone, Default)]
pub struct ItemInput {
    /// The last click of any button (or activation by Enter, Space, `Confirm`).
    pub click: Option<ItemClick>,
    /// The last navigation key while focused: the frame and the key.
    pub key: Option<(u64, Key)>,
    /// The last drag.
    pub drag: Option<ItemDrag>,
}

impl ItemInput {
    /// The drag in progress (started and not ended), as of its last event.
    #[must_use]
    pub fn dragging(&self) -> Option<ItemDrag> {
        self.drag.filter(|d| d.phase != DragPhase::End)
    }
}

impl ItemInput {
    /// The click of this frame, if any.
    #[must_use]
    pub fn clicked(&self, frame: u64) -> Option<ItemClick> {
        self.click.filter(|c| c.frame == frame)
    }

    /// The drag of this frame, if any.
    #[must_use]
    pub fn dragged(&self, frame: u64) -> Option<ItemDrag> {
        self.drag.filter(|d| d.frame == frame)
    }

    /// The navigation key of this frame, if any.
    #[must_use]
    pub fn key(&self, frame: u64) -> Option<Key> {
        self.key.filter(|k| k.0 == frame).map(|k| k.1)
    }
}

impl Behavior for ItemInput {
    fn name(&self) -> &'static str {
        "ItemInput"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if !matches!(cx.phase(), Phase::Target | Phase::Bubble)
            || cx
                .state(cx.node())
                .contains(pragma_ui_runtime::style::StateFlags::DISABLED)
        {
            return Ok(());
        }
        let frame = cx.frame();
        match event {
            UiEvent::Click(c) => {
                self.click = Some(ItemClick {
                    frame,
                    button: c.button,
                    count: c.count,
                    position: c.position,
                });
                cx.stop_propagation();
            }
            e if is_activation(e) && cx.is_focused() => {
                let center = cx.rect(cx.node()).map(|r| r.center()).unwrap_or_default();
                self.click = Some(ItemClick {
                    frame,
                    button: PointerButton::Primary,
                    count: 1,
                    position: center,
                });
                cx.stop_propagation();
            }
            UiEvent::Key(k) if k.pressed && cx.is_focused() => {
                if matches!(
                    k.key,
                    Key::ArrowUp
                        | Key::ArrowDown
                        | Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::Home
                        | Key::End
                        | Key::Escape
                ) {
                    self.key = Some((frame, k.key));
                    cx.stop_propagation();
                }
            }
            UiEvent::Drag(d) => {
                let delta = match self.drag {
                    Some(prev) if prev.frame == frame && d.phase != DragPhase::Start => {
                        pragma_ui_runtime::core::geometry::Vec2::new(
                            prev.delta.x + d.delta.x,
                            prev.delta.y + d.delta.y,
                        )
                    }
                    _ => d.delta,
                };
                self.drag = Some(ItemDrag {
                    frame,
                    phase: d.phase,
                    start: d.start,
                    position: d.position,
                    delta,
                });
                cx.stop_propagation();
            }
            _ => {}
        }
        Ok(())
    }
}

/// The transparent layer under an open popup: a press on it (outside the popup) closes the
/// popup and is consumed.
#[derive(Debug, Clone, Default)]
pub struct Backdrop {
    /// The frame of the last press.
    pub pressed: u64,
    /// Where the pointer is over the backdrop (a menu bar under it switches menus by this).
    pub pointer: Option<pragma_ui_runtime::core::geometry::Vec2>,
}

impl Behavior for Backdrop {
    fn name(&self) -> &'static str {
        "Backdrop"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if let UiEvent::Pointer(p) = event {
            match p.action {
                PointerAction::Down(_) => {
                    self.pressed = cx.frame();
                    self.pointer = Some(p.position);
                    cx.stop_propagation();
                }
                PointerAction::Move | PointerAction::Enter => self.pointer = Some(p.position),
                PointerAction::Leave => self.pointer = None,
                _ => {}
            }
        }
        Ok(())
    }
}

/// Input forwarded by a viewport node to the owner of its texture, in the texture's pixels
/// (the top-left texel is the origin; positions outside while the pointer is captured are
/// outside `0..size`).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ViewportEvent {
    /// The pointer moved over the viewport (or anywhere while captured).
    PointerMove {
        /// Where, in texture pixels.
        position: pragma_ui_runtime::core::geometry::Vec2,
    },
    /// A button went down over the viewport: the viewport takes the focus and captures the
    /// pointer until every button is up.
    PointerDown {
        /// The button.
        button: PointerButton,
        /// Where, in texture pixels.
        position: pragma_ui_runtime::core::geometry::Vec2,
        /// Modifier keys.
        modifiers: Modifiers,
    },
    /// A button went up.
    PointerUp {
        /// The button.
        button: PointerButton,
        /// Where, in texture pixels.
        position: pragma_ui_runtime::core::geometry::Vec2,
        /// Modifier keys.
        modifiers: Modifiers,
    },
    /// The wheel, in logical pixels of scroll (positive: down, right).
    Wheel {
        /// The scroll.
        delta: pragma_ui_runtime::core::geometry::Vec2,
        /// Where, in texture pixels.
        position: pragma_ui_runtime::core::geometry::Vec2,
    },
    /// A key while the viewport has the focus.
    Key(KeyEvent),
    /// Text typed while the viewport has the focus.
    Text(String),
    /// The pointer entered.
    Enter,
    /// The pointer left (and is not captured).
    Leave,
    /// The viewport gained (`true`) or lost the focus.
    Focus(bool),
}

/// The most events a viewport keeps between frames when its widget is not called (a hidden
/// tab): older ones are dropped.
pub const VIEWPORT_EVENT_LIMIT: usize = 256;

/// Forwards pointer, wheel, key and text input over a viewport node to the owner of its
/// texture ([`ViewportEvent`]): pixel coordinates of the texture, pointer capture while a
/// button is down, hover and focus.
#[derive(Debug, Clone, Default)]
pub struct ViewportInput {
    /// The texture's size in pixels, set by the widget every frame.
    pub texture_size: (u32, u32),
    /// Events since the widget last took them.
    pub events: Vec<ViewportEvent>,
    /// The pointer in texture pixels, while over the viewport or captured.
    pub pointer: Option<pragma_ui_runtime::core::geometry::Vec2>,
    /// Buttons down (a bit per button), while the pointer is captured.
    pub buttons: u8,
    /// Whether it has the focus.
    pub focused: bool,
    /// Whether the pointer is over it.
    pub hovered: bool,
}

fn button_bit(b: PointerButton) -> u8 {
    match b {
        PointerButton::Primary => 1,
        PointerButton::Secondary => 2,
        PointerButton::Middle => 4,
        _ => 8,
    }
}

impl ViewportInput {
    fn push(&mut self, e: ViewportEvent) {
        if self.events.len() >= VIEWPORT_EVENT_LIMIT {
            let _ = self.events.remove(0);
        }
        if self.events.try_reserve(1).is_ok() {
            self.events.push(e);
        }
    }

    /// Logical pixels of the UI to texture pixels.
    fn to_texture(
        &self,
        cx: &Cx<'_>,
        p: pragma_ui_runtime::core::geometry::Vec2,
    ) -> pragma_ui_runtime::core::geometry::Vec2 {
        let Some(r) = cx.content_rect(cx.node()) else {
            return p;
        };
        #[allow(clippy::cast_precision_loss)]
        let (tw, th) = (self.texture_size.0 as f32, self.texture_size.1 as f32);
        let (w, h) = (r.width().max(1.0), r.height().max(1.0));
        pragma_ui_runtime::core::geometry::Vec2::new(
            (p.x - r.min.x) / w * tw,
            (p.y - r.min.y) / h * th,
        )
    }
}

impl Behavior for ViewportInput {
    fn name(&self) -> &'static str {
        "ViewportInput"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        let me = cx.node();
        match event {
            UiEvent::Focus(f) if cx.phase() == Phase::Target => {
                self.focused = f.gained;
                cx.set_state(me, pragma_ui_runtime::style::StateFlags::CHECKED, f.gained);
                self.push(ViewportEvent::Focus(f.gained));
            }
            UiEvent::Pointer(p) if p.target == me => {
                let at = self.to_texture(cx, p.position);
                match p.action {
                    PointerAction::Enter => {
                        self.hovered = true;
                        self.push(ViewportEvent::Enter);
                    }
                    PointerAction::Leave => {
                        self.hovered = false;
                        if self.buttons == 0 {
                            self.pointer = None;
                            self.push(ViewportEvent::Leave);
                        }
                    }
                    PointerAction::Move => {
                        self.pointer = Some(at);
                        self.push(ViewportEvent::PointerMove { position: at });
                    }
                    PointerAction::Down(button) => {
                        if !cx.is_focused() {
                            cx.focus(me, false);
                        }
                        cx.capture_pointer();
                        self.buttons |= button_bit(button);
                        self.pointer = Some(at);
                        self.push(ViewportEvent::PointerDown {
                            button,
                            position: at,
                            modifiers: p.modifiers,
                        });
                    }
                    PointerAction::Up(button) => {
                        self.buttons &= !button_bit(button);
                        if self.buttons == 0 {
                            cx.release_pointer();
                        }
                        self.push(ViewportEvent::PointerUp {
                            button,
                            position: at,
                            modifiers: p.modifiers,
                        });
                    }
                    PointerAction::Cancel => {
                        self.buttons = 0;
                        cx.release_pointer();
                    }
                    _ => {}
                }
                cx.stop_propagation();
            }
            UiEvent::Wheel(w) if matches!(cx.phase(), Phase::Target | Phase::Bubble) => {
                let at = self.to_texture(cx, w.position);
                self.push(ViewportEvent::Wheel {
                    delta: w.delta,
                    position: at,
                });
                cx.stop_propagation();
            }
            UiEvent::Key(k) if cx.phase() == Phase::Target && cx.is_focused() => {
                // Tab still moves the focus out of the viewport.
                if k.key != Key::Tab {
                    self.push(ViewportEvent::Key(**k));
                    cx.stop_propagation();
                }
            }
            UiEvent::Text(t) if cx.phase() == Phase::Target && cx.is_focused() => {
                self.push(ViewportEvent::Text((*t).to_owned()));
                cx.stop_propagation();
            }
            // Drags and clicks are the press and release already forwarded.
            UiEvent::Drag(_) | UiEvent::Click(_) => cx.stop_propagation(),
            _ => {}
        }
        Ok(())
    }
}
