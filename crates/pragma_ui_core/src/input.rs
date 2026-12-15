//! What the engine gives the UI each frame (`docs/architecture.md` §11, DECISIONS.md #24, #44).
//!
//! [`UiInput`] is plain data: time, the viewport, the scale factor, safe-area insets and the
//! frame's [`InputEvent`]s. The engine owns the window and the input mapping, so events arrive
//! normalized — pointers with ids, logical and physical keys, text, IME, and abstract
//! **navigation actions** the engine maps from gamepads, keyboards or remotes. Every event carries
//! the [`UserId`] of the player it belongs to. The UI never reads a clock: all time comes from
//! here (DECISIONS.md #31).

use core::ops::{BitOr, BitOrAssign};

use crate::geometry::{Edges, Size, Vec2};

/// The player an event belongs to; focus, hover and capture are per user (DECISIONS.md #44).
///
/// ```
/// use pragma_ui_core::input::UserId;
///
/// assert_eq!(UserId::default(), UserId::PRIMARY);
/// assert_eq!(UserId::new(2).get(), 2);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(u8);

impl UserId {
    /// The first (and, in most games, only) user.
    pub const PRIMARY: Self = Self(0);

    /// The user with this number.
    #[must_use]
    pub const fn new(n: u8) -> Self {
        Self(n)
    }

    /// The user's number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// A pointer: the mouse, or one touch or pen contact, numbered by the engine.
///
/// ```
/// use pragma_ui_core::input::PointerId;
///
/// assert_eq!(PointerId::MOUSE.get(), 0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PointerId(u32);

impl PointerId {
    /// The mouse.
    pub const MOUSE: Self = Self(0);

    /// The pointer with this number.
    #[must_use]
    pub const fn new(n: u32) -> Self {
        Self(n)
    }

    /// The pointer's number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// The device behind a pointer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerKind {
    /// A mouse.
    #[default]
    Mouse,
    /// A finger on a touch screen.
    Touch,
    /// A pen or stylus.
    Pen,
}

/// A pointer button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerButton {
    /// The primary button (left mouse button, touch contact, pen tip).
    Primary,
    /// The secondary button (right mouse button, pen barrel button).
    Secondary,
    /// The middle button.
    Middle,
    /// The "back" side button.
    Back,
    /// The "forward" side button.
    Forward,
    /// Another button, numbered by the engine.
    Other(u16),
}

/// What happened to a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerPhase {
    /// It moved.
    Moved,
    /// A button went down (a touch or pen contact began).
    Pressed(PointerButton),
    /// A button went up (a contact ended).
    Released(PointerButton),
    /// It left the window.
    Left,
    /// The platform cancelled it (a touch taken over by a system gesture).
    Cancelled,
}

/// Keyboard modifiers: a bit set.
///
/// ```
/// use pragma_ui_core::input::Modifiers;
///
/// let m = Modifiers::CTRL | Modifiers::SHIFT;
/// assert!(m.contains(Modifiers::CTRL) && !m.contains(Modifiers::ALT));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    /// None.
    pub const NONE: Self = Self(0);
    /// Shift.
    pub const SHIFT: Self = Self(1);
    /// Control.
    pub const CTRL: Self = Self(1 << 1);
    /// Alt (Option).
    pub const ALT: Self = Self(1 << 2);
    /// Meta (Windows, Command).
    pub const META: Self = Self(1 << 3);

    /// Whether every modifier of `other` is held.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether none is held.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl BitOr for Modifiers {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// A pointer event in logical pixels of the root it is for.
///
/// ```
/// use pragma_ui_core::geometry::Vec2;
/// use pragma_ui_core::input::{PointerButton, PointerEvent, PointerKind, PointerPhase, UserId};
///
/// let e = PointerEvent::pressed(Vec2::new(10.0, 20.0), PointerButton::Primary)
///     .with_kind(PointerKind::Touch)
///     .with_user(UserId::new(1));
/// assert_eq!(e.phase, PointerPhase::Pressed(PointerButton::Primary));
/// assert_eq!(e.pressure, 1.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PointerEvent {
    /// The user.
    pub user: UserId,
    /// The pointer.
    pub pointer: PointerId,
    /// The device.
    pub kind: PointerKind,
    /// What happened.
    pub phase: PointerPhase,
    /// The position.
    pub position: Vec2,
    /// The pressure in `0.0..=1.0` (1.0 for devices without pressure).
    pub pressure: f32,
    /// The held modifiers.
    pub modifiers: Modifiers,
}

impl PointerEvent {
    /// A mouse event of the primary user.
    #[must_use]
    pub const fn new(phase: PointerPhase, position: Vec2) -> Self {
        Self {
            user: UserId::PRIMARY,
            pointer: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            phase,
            position,
            pressure: 1.0,
            modifiers: Modifiers::NONE,
        }
    }

    /// The mouse moved to `position`.
    #[must_use]
    pub const fn moved(position: Vec2) -> Self {
        Self::new(PointerPhase::Moved, position)
    }

    /// `button` went down at `position`.
    #[must_use]
    pub const fn pressed(position: Vec2, button: PointerButton) -> Self {
        Self::new(PointerPhase::Pressed(button), position)
    }

    /// `button` went up at `position`.
    #[must_use]
    pub const fn released(position: Vec2, button: PointerButton) -> Self {
        Self::new(PointerPhase::Released(button), position)
    }

    /// The event for another user.
    #[must_use]
    pub const fn with_user(mut self, user: UserId) -> Self {
        self.user = user;
        self
    }

    /// The event for another pointer.
    #[must_use]
    pub const fn with_pointer(mut self, pointer: PointerId) -> Self {
        self.pointer = pointer;
        self
    }

    /// The event from another device.
    #[must_use]
    pub const fn with_kind(mut self, kind: PointerKind) -> Self {
        self.kind = kind;
        self
    }

    /// The event with a pressure.
    #[must_use]
    pub const fn with_pressure(mut self, pressure: f32) -> Self {
        self.pressure = pressure;
        self
    }

    /// The event with modifiers.
    #[must_use]
    pub const fn with_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }
}

/// How far a wheel or a touchpad scrolled. Positive values scroll the content towards its end
/// (down, right), as a scroll bar moving down does; engines whose platform reports the opposite
/// sign (winit's `MouseScrollDelta`) negate it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum WheelDelta {
    /// In lines (a mouse wheel's notches).
    Lines(Vec2),
    /// In logical pixels (a touchpad).
    Pixels(Vec2),
}

/// A wheel or touchpad scroll.
///
/// ```
/// use pragma_ui_core::geometry::Vec2;
/// use pragma_ui_core::input::{WheelDelta, WheelEvent};
///
/// let e = WheelEvent::new(Vec2::new(5.0, 5.0), WheelDelta::Lines(Vec2::new(0.0, -1.0)));
/// assert!(matches!(e.delta, WheelDelta::Lines(_)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct WheelEvent {
    /// The user.
    pub user: UserId,
    /// The pointer position.
    pub position: Vec2,
    /// The scroll amount.
    pub delta: WheelDelta,
    /// The held modifiers.
    pub modifiers: Modifiers,
}

impl WheelEvent {
    /// A scroll of the primary user.
    #[must_use]
    pub const fn new(position: Vec2, delta: WheelDelta) -> Self {
        Self {
            user: UserId::PRIMARY,
            position,
            delta,
            modifiers: Modifiers::NONE,
        }
    }

    /// The event for another user.
    #[must_use]
    pub const fn with_user(mut self, user: UserId) -> Self {
        self.user = user;
        self
    }

    /// The event with modifiers.
    #[must_use]
    pub const fn with_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }
}

/// A logical key: what the key means in the current layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Key {
    /// A key that produces a character in the current layout.
    Character(char),
    /// Enter or Return.
    Enter,
    /// Tab.
    Tab,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Space.
    Space,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Arrow up.
    ArrowUp,
    /// Arrow down.
    ArrowDown,
    /// Arrow left.
    ArrowLeft,
    /// Arrow right.
    ArrowRight,
    /// Shift.
    Shift,
    /// Control.
    Control,
    /// Alt.
    Alt,
    /// Meta.
    Meta,
    /// The context menu key.
    ContextMenu,
    /// A function key: `F(1)` is F1.
    F(u8),
    /// A key the engine could not identify.
    Unidentified,
}

/// A physical key: a platform scan code, independent of the layout (for key bindings).
///
/// ```
/// use pragma_ui_core::input::PhysicalKey;
///
/// assert_eq!(PhysicalKey::new(30).code(), 30);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalKey(u32);

impl PhysicalKey {
    /// A key from its scan code.
    #[must_use]
    pub const fn new(code: u32) -> Self {
        Self(code)
    }

    /// The scan code.
    #[must_use]
    pub const fn code(self) -> u32 {
        self.0
    }
}

/// A key went down or up.
///
/// ```
/// use pragma_ui_core::input::{Key, KeyEvent, Modifiers};
///
/// let e = KeyEvent::pressed(Key::Character('s')).with_modifiers(Modifiers::CTRL);
/// assert!(e.pressed && !e.repeat);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct KeyEvent {
    /// The user.
    pub user: UserId,
    /// The logical key.
    pub key: Key,
    /// The physical key, if the engine knows it.
    pub physical: Option<PhysicalKey>,
    /// Down (`true`) or up.
    pub pressed: bool,
    /// Whether this is an auto-repeat.
    pub repeat: bool,
    /// The held modifiers.
    pub modifiers: Modifiers,
}

impl KeyEvent {
    /// `key` went down, for the primary user.
    #[must_use]
    pub const fn pressed(key: Key) -> Self {
        Self {
            user: UserId::PRIMARY,
            key,
            physical: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    /// `key` went up, for the primary user.
    #[must_use]
    pub const fn released(key: Key) -> Self {
        let mut e = Self::pressed(key);
        e.pressed = false;
        e
    }

    /// The event for another user.
    #[must_use]
    pub const fn with_user(mut self, user: UserId) -> Self {
        self.user = user;
        self
    }

    /// The event with a physical key.
    #[must_use]
    pub const fn with_physical(mut self, physical: PhysicalKey) -> Self {
        self.physical = Some(physical);
        self
    }

    /// The event with modifiers.
    #[must_use]
    pub const fn with_modifiers(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// The event as an auto-repeat.
    #[must_use]
    pub const fn as_repeat(mut self) -> Self {
        self.repeat = true;
        self
    }
}

/// An abstract navigation action, mapped by the engine from a gamepad, a keyboard or a remote
/// (DECISIONS.md #24, #25).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NavAction {
    /// Move focus up.
    Up,
    /// Move focus down.
    Down,
    /// Move focus left.
    Left,
    /// Move focus right.
    Right,
    /// Activate the focused element.
    Confirm,
    /// Go back, close, cancel.
    Cancel,
    /// The next tab or group.
    NextTab,
    /// The previous tab or group.
    PrevTab,
    /// Scroll a page up.
    PageUp,
    /// Scroll a page down.
    PageDown,
    /// Open a menu.
    Menu,
}

/// A navigation action went down or up.
///
/// ```
/// use pragma_ui_core::input::{NavAction, NavEvent};
///
/// let e = NavEvent::pressed(NavAction::Confirm);
/// assert!(e.pressed);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct NavEvent {
    /// The user.
    pub user: UserId,
    /// The action.
    pub action: NavAction,
    /// Down (`true`) or up.
    pub pressed: bool,
    /// Whether this is an auto-repeat (a held stick or D-pad).
    pub repeat: bool,
}

impl NavEvent {
    /// `action` went down, for the primary user.
    #[must_use]
    pub const fn pressed(action: NavAction) -> Self {
        Self {
            user: UserId::PRIMARY,
            action,
            pressed: true,
            repeat: false,
        }
    }

    /// `action` went up, for the primary user.
    #[must_use]
    pub const fn released(action: NavAction) -> Self {
        let mut e = Self::pressed(action);
        e.pressed = false;
        e
    }

    /// The event for another user.
    #[must_use]
    pub const fn with_user(mut self, user: UserId) -> Self {
        self.user = user;
        self
    }

    /// The event as an auto-repeat.
    #[must_use]
    pub const fn as_repeat(mut self) -> Self {
        self.repeat = true;
        self
    }
}

/// An input-method event (composition of CJK text and the like).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImeEvent {
    /// The input method was enabled.
    Enabled,
    /// The text being composed changed; `cursor` is a byte range in `text`.
    Preedit {
        /// The composed text.
        text: String,
        /// The cursor or selection in the composed text, as a byte range.
        cursor: Option<(usize, usize)>,
    },
    /// The composition finished with this text.
    Commit(String),
    /// The input method was disabled.
    Disabled,
}

/// One input event of a frame.
///
/// ```
/// use pragma_ui_core::input::{InputEvent, NavAction, NavEvent, UserId};
///
/// let e = InputEvent::from(NavEvent::pressed(NavAction::Down).with_user(UserId::new(1)));
/// assert_eq!(e.user(), Some(UserId::new(1)));
/// assert_eq!(InputEvent::WindowFocus(false).user(), None);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum InputEvent {
    /// A pointer event.
    Pointer(PointerEvent),
    /// A wheel or touchpad scroll.
    Wheel(WheelEvent),
    /// A key event.
    Key(KeyEvent),
    /// Text typed by a user (after the layout and dead keys).
    Text {
        /// The user.
        user: UserId,
        /// The text.
        text: String,
    },
    /// An input-method event.
    Ime {
        /// The user.
        user: UserId,
        /// The event.
        event: ImeEvent,
    },
    /// A navigation action.
    Navigate(NavEvent),
    /// The window gained (`true`) or lost focus.
    WindowFocus(bool),
}

impl InputEvent {
    /// The user the event belongs to; `None` for window events.
    #[must_use]
    pub fn user(&self) -> Option<UserId> {
        match self {
            Self::Pointer(e) => Some(e.user),
            Self::Wheel(e) => Some(e.user),
            Self::Key(e) => Some(e.user),
            Self::Text { user, .. } | Self::Ime { user, .. } => Some(*user),
            Self::Navigate(e) => Some(e.user),
            Self::WindowFocus(_) => None,
        }
    }
}

impl From<PointerEvent> for InputEvent {
    fn from(e: PointerEvent) -> Self {
        Self::Pointer(e)
    }
}

impl From<WheelEvent> for InputEvent {
    fn from(e: WheelEvent) -> Self {
        Self::Wheel(e)
    }
}

impl From<KeyEvent> for InputEvent {
    fn from(e: KeyEvent) -> Self {
        Self::Key(e)
    }
}

impl From<NavEvent> for InputEvent {
    fn from(e: NavEvent) -> Self {
        Self::Navigate(e)
    }
}

/// Everything the engine gives the UI for one frame. Borrowing the events keeps a frame free of
/// allocations.
///
/// ```
/// use pragma_ui_core::geometry::Size;
/// use pragma_ui_core::input::{InputEvent, NavAction, NavEvent, UiInput};
///
/// let events = [InputEvent::from(NavEvent::pressed(NavAction::Confirm))];
/// let input = UiInput::new(1.5, Size::new(1280.0, 720.0))
///     .with_dt(1.0 / 60.0)
///     .with_scale_factor(2.0)
///     .with_events(&events);
/// assert_eq!(input.events.len(), 1);
///
/// let (clean, fixed) = UiInput::new(f64::NAN, Size::new(-1.0, 720.0)).sanitized();
/// assert_eq!((clean.time, clean.viewport), (0.0, Size::new(0.0, 720.0)));
/// assert_eq!(fixed, ["time", "viewport"]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct UiInput<'a> {
    /// The time in seconds, from any origin the engine chooses; never decreasing between frames.
    pub time: f64,
    /// The time since the previous frame in seconds.
    pub dt: f32,
    /// The size of the screen roots in logical pixels.
    pub viewport: Size,
    /// Physical pixels per logical pixel (the display scale).
    pub scale_factor: f32,
    /// Insets of the area that is safe to draw in (notches, TV overscan), in logical pixels.
    pub safe_area: Edges<f32>,
    /// The frame's events, in the order they happened.
    pub events: &'a [InputEvent],
}

impl<'a> UiInput<'a> {
    /// An input at `time` for a viewport, with no events, `dt = 0`, scale 1 and no insets.
    #[must_use]
    pub const fn new(time: f64, viewport: Size) -> Self {
        Self {
            time,
            dt: 0.0,
            viewport,
            scale_factor: 1.0,
            safe_area: Edges::new(0.0, 0.0, 0.0, 0.0),
            events: &[],
        }
    }

    /// Sets [`dt`](Self::dt).
    #[must_use]
    pub const fn with_dt(mut self, dt: f32) -> Self {
        self.dt = dt;
        self
    }

    /// Sets [`scale_factor`](Self::scale_factor).
    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }

    /// Sets [`safe_area`](Self::safe_area).
    #[must_use]
    pub const fn with_safe_area(mut self, safe_area: Edges<f32>) -> Self {
        self.safe_area = safe_area;
        self
    }

    /// Sets [`events`](Self::events).
    #[must_use]
    pub const fn with_events<'b>(self, events: &'b [InputEvent]) -> UiInput<'b> {
        UiInput {
            time: self.time,
            dt: self.dt,
            viewport: self.viewport,
            scale_factor: self.scale_factor,
            safe_area: self.safe_area,
            events,
        }
    }

    /// The input with non-finite and out-of-range values replaced (time and `dt` by 0, negative
    /// sizes and insets by 0, a non-positive scale by 1), and the names of the fields that were
    /// replaced (at most five, so the list never allocates beyond a fixed array).
    #[must_use]
    pub fn sanitized(self) -> (Self, FixedFields) {
        let mut fixed = FixedFields::default();
        let mut s = self;
        if !s.time.is_finite() {
            s.time = 0.0;
            fixed.push("time");
        }
        if !s.dt.is_finite() || s.dt < 0.0 {
            s.dt = 0.0;
            fixed.push("dt");
        }
        let viewport = s.viewport.sanitized();
        if viewport != s.viewport {
            s.viewport = viewport;
            fixed.push("viewport");
        }
        if !s.scale_factor.is_finite() || s.scale_factor <= 0.0 {
            s.scale_factor = 1.0;
            fixed.push("scale_factor");
        }
        let safe = s
            .safe_area
            .map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 });
        if safe != s.safe_area {
            s.safe_area = safe;
            fixed.push("safe_area");
        }
        (s, fixed)
    }
}

/// The names of fields replaced by [`UiInput::sanitized`]: a fixed-size list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixedFields {
    names: [&'static str; 5],
    len: u8,
}

impl FixedFields {
    fn push(&mut self, name: &'static str) {
        if let Some(slot) = self.names.get_mut(usize::from(self.len)) {
            *slot = name;
            self.len = self.len.saturating_add(1);
        }
    }

    /// The names.
    #[must_use]
    pub fn as_slice(&self) -> &[&'static str] {
        self.names.get(..usize::from(self.len)).unwrap_or(&[])
    }

    /// Whether nothing was replaced.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<const N: usize> PartialEq<[&'static str; N]> for FixedFields {
    fn eq(&self, other: &[&'static str; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}
