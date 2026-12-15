//! What a frame gives back to the engine (`docs/architecture.md` §3, §11, DECISIONS.md #24).
//!
//! [`UiOutput`] borrows from the UI — the mesh, the requests and the report — so returning it
//! allocates nothing. Requests are data for the engine to act on (cursor, IME, clipboard, URLs,
//! haptics): the UI has no platform code.

use crate::geometry::Rect;
use crate::input::UserId;
use crate::mesh::UiMesh;
use crate::report::UiReport;
use crate::texture::UiTextures;

/// A mouse cursor shape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CursorIcon {
    /// The platform's default arrow.
    #[default]
    Default,
    /// A hand over something clickable.
    Pointer,
    /// A text beam.
    Text,
    /// An open hand over something draggable.
    Grab,
    /// A closed hand while dragging.
    Grabbing,
    /// Four arrows.
    Move,
    /// Not allowed.
    NotAllowed,
    /// Busy.
    Wait,
    /// A crosshair.
    Crosshair,
    /// Resizing horizontally.
    ResizeHorizontal,
    /// Resizing vertically.
    ResizeVertical,
    /// Resizing along the top-left to bottom-right diagonal.
    ResizeNwse,
    /// Resizing along the top-right to bottom-left diagonal.
    ResizeNesw,
    /// No cursor.
    Hidden,
}

/// A request from the UI to the engine.
///
/// ```
/// use pragma_ui_core::output::{CursorIcon, OutputRequest};
///
/// let r = OutputRequest::Cursor(CursorIcon::Pointer);
/// assert!(matches!(r, OutputRequest::Cursor(CursorIcon::Pointer)));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OutputRequest {
    /// Show this cursor.
    Cursor(CursorIcon),
    /// Enable or disable the input method; `area` is where the candidate window should appear,
    /// in logical pixels.
    Ime {
        /// The user.
        user: UserId,
        /// Whether text input with an input method is wanted.
        enabled: bool,
        /// The caret area.
        area: Rect,
    },
    /// Put text on the clipboard.
    ClipboardWrite(String),
    /// Read the clipboard; the engine answers with a text input event.
    ClipboardRead {
        /// The user.
        user: UserId,
    },
    /// Open a URL in the platform's browser.
    OpenUrl(String),
    /// A haptic hint for a user's gamepad.
    Haptic {
        /// The user.
        user: UserId,
        /// The strength in `0.0..=1.0`.
        strength: f32,
        /// The duration in seconds.
        duration: f32,
    },
}

/// Which input the UI used, so the game does not also act on it (a click on a button must not
/// fire the weapon).
///
/// ```
/// use pragma_ui_core::output::Consumed;
///
/// let c = Consumed::NONE.with_pointer(true);
/// assert!(c.pointer && !c.keyboard && !c.navigation);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Consumed {
    /// The pointer is over UI that takes input.
    pub pointer: bool,
    /// A text field has keyboard focus.
    pub keyboard: bool,
    /// The UI used a navigation action this frame.
    pub navigation: bool,
}

impl Consumed {
    /// Nothing consumed.
    pub const NONE: Self = Self {
        pointer: false,
        keyboard: false,
        navigation: false,
    };

    /// Sets [`pointer`](Self::pointer).
    #[must_use]
    pub const fn with_pointer(mut self, v: bool) -> Self {
        self.pointer = v;
        self
    }

    /// Sets [`keyboard`](Self::keyboard).
    #[must_use]
    pub const fn with_keyboard(mut self, v: bool) -> Self {
        self.keyboard = v;
        self
    }

    /// Sets [`navigation`](Self::navigation).
    #[must_use]
    pub const fn with_navigation(mut self, v: bool) -> Self {
        self.navigation = v;
        self
    }
}

/// The result of a frame, borrowed from the UI until the next frame.
///
/// ```
/// use pragma_ui_core::mesh::UiMesh;
/// use pragma_ui_core::output::{Consumed, UiOutput};
/// use pragma_ui_core::report::UiReport;
///
/// let (mesh, report) = (UiMesh::new(), UiReport::new());
/// let out = UiOutput::new(&mesh, Consumed::NONE, &[], &report);
/// assert!(out.mesh.is_empty() && out.requests.is_empty());
/// assert_eq!(out.mesh_hash(), mesh.content_hash());
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct UiOutput<'a> {
    /// The mesh to draw (unchanged from the previous frame when nothing changed; then its
    /// damage list is empty).
    pub mesh: &'a UiMesh,
    /// The input the UI used.
    pub consumed: Consumed,
    /// Requests to the engine, in the order they were made.
    pub requests: &'a [OutputRequest],
    /// What the frame did: counters and warnings.
    pub report: &'a UiReport,
    /// The textures batches refer to, with their dirty rectangles.
    pub textures: UiTextures<'a>,
}

impl<'a> UiOutput<'a> {
    /// An output from its parts.
    #[must_use]
    pub const fn new(
        mesh: &'a UiMesh,
        consumed: Consumed,
        requests: &'a [OutputRequest],
        report: &'a UiReport,
    ) -> Self {
        Self {
            mesh,
            consumed,
            requests,
            report,
            textures: UiTextures::EMPTY,
        }
    }

    /// Sets [`textures`](Self::textures).
    #[must_use]
    pub const fn with_textures(mut self, textures: UiTextures<'a>) -> Self {
        self.textures = textures;
        self
    }

    /// The mesh's [`content_hash`](UiMesh::content_hash).
    #[must_use]
    pub fn mesh_hash(&self) -> u64 {
        self.mesh.content_hash()
    }
}
