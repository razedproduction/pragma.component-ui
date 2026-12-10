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
/// Input events (pointer, keys, navigation, focus) join with dispatch and focus in roadmap M4,
/// which is why the enum is `#[non_exhaustive]`.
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
