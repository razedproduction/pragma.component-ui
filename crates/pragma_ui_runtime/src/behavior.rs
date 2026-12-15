//! Behaviors: the extension point of the tree (`docs/architecture.md` §4, DECISIONS.md #15).
//!
//! A behavior is state plus event handling attached to a node. Widgets are functions that build
//! nodes and attach behaviors; a game's own behaviors are equal citizens. A behavior is owned by
//! its node and dropped with it. While it handles an event it is moved out of its slot, and every
//! change it makes is staged in its [`Cx`](crate::Cx) and committed only when it returns `Ok`
//! (DECISIONS.md #39): a panic or an error discards the changes and quarantines the behavior
//! (DECISIONS.md #30) until [`Ui::retry`](crate::Ui::retry).

use core::any::Any;
use core::fmt;
use std::borrow::Cow;

use crate::Cx;
use crate::core::geometry::Vec2;
use crate::core::id::NodeId;
use crate::core::input::{KeyEvent, Modifiers, NavEvent, PointerButton, PointerId, UserId};

/// State and event handling attached to a node.
///
/// Everything a `Ui` holds is `Send + 'static` (DECISIONS.md #11), so behaviors are too. New
/// methods will come with default implementations (DECISIONS.md #55).
///
/// ```
/// use pragma_ui_runtime::{Behavior, Cx, HandlerResult, UiEvent};
///
/// /// Counts the frames it has seen, asking for the next one each time.
/// #[derive(Default)]
/// struct FrameCounter(u32);
///
/// impl Behavior for FrameCounter {
///     fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
///         match event {
///             UiEvent::Attached | UiEvent::Frame => {
///                 self.0 += u32::from(matches!(event, UiEvent::Frame));
///                 cx.request_frame();
///             }
///             _ => {}
///         }
///         Ok(())
///     }
/// }
/// ```
pub trait Behavior: Any + Send {
    /// The name in warnings, tree dumps and the inspector. Defaults to the type name.
    fn name(&self) -> &'static str {
        core::any::type_name::<Self>()
    }

    /// Handles an event. Changes go through `cx` and are committed when this returns `Ok`.
    ///
    /// # Errors
    ///
    /// Any [`HandlerError`]: the staged changes are discarded and the behavior is quarantined,
    /// as on a panic. Prefer returning errors to panicking: under `panic = "abort"` a panic
    /// cannot be caught.
    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult;
}

impl fmt::Debug for dyn Behavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Behavior({})", self.name())
    }
}

/// An event delivered to a behavior.
///
/// Input events travel along the path from the root to their target (`docs/architecture.md`
/// §11, DECISIONS.md #24, #61): the **capture** phase from the root down, the **target**, then
/// the **bubble** phase back up; [`Cx::phase`] tells which, and [`Cx::stop_propagation`] ends
/// the trip. Pointer events follow the pointer (or its capture), keys, text and navigation follow
/// the user's focus. `#[non_exhaustive]`: gestures and IME join in later milestones.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum UiEvent<'a> {
    /// The behavior was attached to its node: the first event it gets.
    Attached,
    /// A frame it asked for with [`Cx::request_frame`]; time is in [`Cx::time`] and
    /// [`Cx::dt`].
    Frame,
    /// A message sent to the node, by [`Cx::send`], [`Ui::send`](crate::Ui::send) or a command
    /// buffer.
    Message(&'a (dyn Any + Send)),
    /// A raw pointer event.
    Pointer(PointerInput),
    /// A press and release on the same node without dragging: a click, or a double click.
    Click(ClickInput),
    /// A drag: the pointer moved past the threshold while pressed.
    Drag(DragInput),
    /// A wheel or touchpad scroll, in logical pixels.
    Wheel(WheelInput),
    /// A key, to the focused node and its ancestors.
    Key(&'a KeyEvent),
    /// Text typed, to the focused node and its ancestors.
    Text(&'a str),
    /// A navigation action (gamepad, remote), to the focused node and its ancestors.
    Navigate(&'a NavEvent),
    /// The node gained or lost a user's focus (target only).
    Focus(FocusInput),
}

/// The kind of a [`PointerInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerAction {
    /// A button went down.
    Down(PointerButton),
    /// A button went up.
    Up(PointerButton),
    /// The pointer moved.
    Move,
    /// The pointer entered the node (target only, no propagation).
    Enter,
    /// The pointer left the node (target only, no propagation).
    Leave,
    /// The platform cancelled the pointer (a touch taken by a gesture).
    Cancel,
}

/// A raw pointer event.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PointerInput {
    /// What happened.
    pub action: PointerAction,
    /// The position in logical pixels of the root.
    pub position: Vec2,
    /// The deepest node under the pointer that takes input (or the capturing node).
    pub target: NodeId,
    /// The user.
    pub user: UserId,
    /// The pointer.
    pub pointer: PointerId,
    /// Modifier keys.
    pub modifiers: Modifiers,
}

/// A click.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ClickInput {
    /// 1 for a click, 2 for a double click, and so on.
    pub count: u32,
    /// The button.
    pub button: PointerButton,
    /// Where it was released.
    pub position: Vec2,
    /// The user.
    pub user: UserId,
    /// Modifier keys.
    pub modifiers: Modifiers,
}

/// The phase of a drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DragPhase {
    /// The pointer moved past the threshold.
    Start,
    /// It moved again.
    Move,
    /// It was released.
    End,
}

/// A drag of the node the pointer pressed (which has the pointer captured meanwhile).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct DragInput {
    /// The phase.
    pub phase: DragPhase,
    /// Where the press was.
    pub start: Vec2,
    /// Where the pointer is.
    pub position: Vec2,
    /// The movement since the previous drag event.
    pub delta: Vec2,
    /// The button.
    pub button: PointerButton,
    /// The user.
    pub user: UserId,
    /// Modifier keys.
    pub modifiers: Modifiers,
}

/// A scroll.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct WheelInput {
    /// Logical pixels to scroll content by (positive: towards the end).
    pub delta: Vec2,
    /// The pointer position.
    pub position: Vec2,
    /// The user.
    pub user: UserId,
    /// Modifier keys.
    pub modifiers: Modifiers,
}

/// A focus change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FocusInput {
    /// Gained (`true`) or lost.
    pub gained: bool,
    /// Whether it came from the keyboard or a gamepad (`:focus-visible`).
    pub visible: bool,
    /// The user.
    pub user: UserId,
}

/// The phase of an input event on its path (`docs/architecture.md` §11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Phase {
    /// Not an input event (attach, frame, message).
    #[default]
    Direct,
    /// On the way down, from the root to the target's parent.
    Capture,
    /// At the target.
    Target,
    /// On the way up, from the target's parent to the root.
    Bubble,
}

impl<'a> UiEvent<'a> {
    /// The message, if this is a message of type `T`.
    ///
    /// ```
    /// use pragma_ui_runtime::UiEvent;
    ///
    /// let payload: Box<dyn std::any::Any + Send> = Box::new(5_u32);
    /// let event = UiEvent::Message(&*payload);
    /// assert_eq!(event.message::<u32>(), Some(&5));
    /// assert_eq!(event.message::<i64>(), None);
    /// ```
    #[must_use]
    pub fn message<T: Any>(&self) -> Option<&'a T> {
        match *self {
            Self::Message(m) => m.downcast_ref(),
            _ => None,
        }
    }
}

/// The result of a handler.
pub type HandlerResult = Result<(), HandlerError>;

/// A failure reported by a handler: its staged changes are discarded, the behavior quarantined,
/// and the message recorded as warning `UI0002`.
///
/// Any error type converts with `?`:
///
/// ```
/// use pragma_ui_runtime::{HandlerError, HandlerResult};
///
/// fn parse(text: &str) -> HandlerResult {
///     let _n: u32 = text.parse()?;
///     Ok(())
/// }
/// assert!(parse("12").is_ok());
/// assert_eq!(parse("x").unwrap_err().message(), "invalid digit found in string");
/// assert_eq!(HandlerError::new("no save slot").message(), "no save slot");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandlerError {
    message: Cow<'static, str>,
}

impl HandlerError {
    /// An error with a message.
    #[must_use]
    pub fn new(message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for HandlerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl<E: std::error::Error> From<E> for HandlerError {
    fn from(e: E) -> Self {
        Self::new(e.to_string())
    }
}
