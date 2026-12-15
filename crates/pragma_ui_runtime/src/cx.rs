//! `Cx`: the transactional context of a handler (DECISIONS.md #39).

use core::any::Any;
use core::panic::Location;

use crate::Behavior;
use crate::behavior::Phase;
use crate::core::UiError;
use crate::core::commands::Message;
use crate::core::geometry::{Rect, Size, Vec2};
use crate::core::id::NodeId;
use crate::core::input::UserId;
use crate::core::key::NodeKey;
use crate::core::output::OutputRequest;
use crate::core::report::SourceLocation;
use crate::core::tree::{NodeDesc, NodeTree};
use crate::nodes::{NodeStore, TextSelection};
use crate::style::StateFlags;

/// A staged change.
pub(crate) enum Op {
    Spawn {
        id: NodeId,
        parent: Option<NodeId>,
        desc: NodeDesc,
    },
    Despawn(NodeId),
    SetKey(NodeId, Option<NodeKey>),
    Move {
        node: NodeId,
        parent: Option<NodeId>,
        before: Option<NodeId>,
    },
    Attach {
        node: NodeId,
        behavior: Box<dyn Behavior>,
        location: SourceLocation,
    },
    Send {
        node: NodeId,
        message: Message,
    },
    RequestFrame {
        node: NodeId,
        behavior: u32,
    },
    Request(OutputRequest),
    SetText(NodeId, String),
    SetState(NodeId, StateFlags, bool),
    Selection(NodeId, Option<TextSelection>),
    Focus {
        node: Option<NodeId>,
        user: UserId,
        visible: bool,
    },
    Capture {
        node: Option<NodeId>,
        user: UserId,
    },
    Scroll(NodeId, [f64; 2]),
}

/// The staged changes of one handler; reused between handlers, so a handler that stages the
/// same amount every frame allocates nothing.
#[derive(Default)]
pub(crate) struct Stage {
    pub(crate) ops: Vec<Op>,
    /// Ids reserved by `Cx::spawn`, freed again if the stage is discarded.
    pub(crate) reserved: Vec<NodeId>,
    /// A failure while staging, which rejects the commit.
    pub(crate) error: Option<UiError>,
    /// The handler stopped the event's propagation.
    pub(crate) stopped: bool,
}

/// The context of a handler: read access to the tree as it was before the handler ran, and
/// **staged** changes, committed atomically when the handler returns `Ok` and discarded if it
/// fails or panics (DECISIONS.md #39).
///
/// Ids of nodes spawned through `Cx` are real ids, handed out at once (the handler runs on the
/// owner's thread, in a deterministic order), so a behavior can keep them; until the commit
/// they name nothing in the tree.
///
/// ```
/// use pragma_ui_runtime::core::tree::NodeDesc;
/// use pragma_ui_runtime::{Behavior, Cx, HandlerResult, UiEvent};
///
/// /// Adds a row under its node for every `"add"` message, and removes itself on `"close"`.
/// struct List { rows: Vec<pragma_ui_runtime::core::id::NodeId> }
///
/// impl Behavior for List {
///     fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
///         match event.message::<&str>() {
///             Some(&"add") => {
///                 let row = cx.spawn(Some(cx.node()), NodeDesc::element())?;
///                 self.rows.push(row); // a real id, live after the commit
///             }
///             Some(&"close") => cx.despawn_self(), // deferred to the commit
///             _ => {}
///         }
///         Ok(())
///     }
/// }
/// ```
pub struct Cx<'a> {
    pub(crate) tree: &'a mut NodeTree,
    pub(crate) stage: &'a mut Stage,
    pub(crate) node: NodeId,
    pub(crate) behavior: u32,
    pub(crate) time: f64,
    pub(crate) dt: f32,
    pub(crate) frame: u64,
    pub(crate) nodes: &'a NodeStore,
    pub(crate) phase: Phase,
    pub(crate) user: UserId,
    pub(crate) focused: Option<NodeId>,
}

impl core::fmt::Debug for Cx<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Cx")
            .field("node", &self.node)
            .field("frame", &self.frame)
            .field("staged", &self.stage.ops.len())
            .finish()
    }
}

impl Cx<'_> {
    /// The node of the running behavior.
    #[must_use]
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// The tree as it was before this handler ran (staged changes are not visible).
    #[must_use]
    pub fn tree(&self) -> &NodeTree {
        self.tree
    }

    /// The frame's time in seconds, from `UiInput` (never a clock, DECISIONS.md #31).
    #[must_use]
    pub fn time(&self) -> f64 {
        self.time
    }

    /// The time since the previous frame in seconds.
    #[must_use]
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// The frame number, from 1 (0 before the first frame).
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The number of staged changes.
    #[must_use]
    pub fn staged(&self) -> usize {
        self.stage.ops.len()
    }

    fn push(&mut self, op: Op) -> Result<(), UiError> {
        self.stage
            .ops
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("a handler's staged changes"))?;
        self.stage.ops.push(op);
        Ok(())
    }

    /// Stages a spawn: a child of `parent` (`None`: a new root). The id is handed out now and
    /// names the node after the commit.
    ///
    /// # Errors
    ///
    /// [`UiError::TooManyNodes`] or [`UiError::OutOfMemory`] when no id can be reserved. Other
    /// failures (a stale parent, a duplicate key) are found at the commit, which then applies
    /// nothing.
    pub fn spawn(&mut self, parent: Option<NodeId>, desc: NodeDesc) -> Result<NodeId, UiError> {
        self.stage
            .reserved
            .try_reserve(1)
            .map_err(|_| UiError::out_of_memory("a handler's staged changes"))?;
        let id = self.tree.reserve()?;
        self.stage.reserved.push(id);
        self.push(Op::Spawn { id, parent, desc })?;
        Ok(id)
    }

    /// Stages a despawn of a node and its subtree.
    pub fn despawn(&mut self, node: NodeId) {
        self.push_or_flag(Op::Despawn(node));
    }

    /// Stages a despawn of this behavior's own node; like every change, it happens at the
    /// commit, after the handler returned.
    pub fn despawn_self(&mut self) {
        self.despawn(self.node);
    }

    /// Stages a key change.
    pub fn set_key(&mut self, node: NodeId, key: Option<NodeKey>) {
        self.push_or_flag(Op::SetKey(node, key));
    }

    /// Stages a move of `node` under `parent` (`None`: among the roots), before `before`
    /// (`None`: last).
    pub fn move_node(&mut self, node: NodeId, parent: Option<NodeId>, before: Option<NodeId>) {
        self.push_or_flag(Op::Move {
            node,
            parent,
            before,
        });
    }

    /// Stages attaching a behavior to a node (an existing one, or one spawned by this handler).
    /// It gets [`UiEvent::Attached`](crate::UiEvent::Attached) after the commit. The caller's
    /// location is recorded for warnings about the behavior.
    #[track_caller]
    pub fn attach(&mut self, node: NodeId, behavior: impl Behavior) {
        let location = SourceLocation::from(Location::caller());
        self.push_or_flag(Op::Attach {
            node,
            behavior: Box::new(behavior),
            location,
        });
    }

    /// Stages a message to the behaviors of a node, delivered after the commit, in this frame.
    pub fn send(&mut self, node: NodeId, message: impl Any + Send) {
        self.push_or_flag(Op::Send {
            node,
            message: Box::new(message),
        });
    }

    /// Asks for a [`UiEvent::Frame`](crate::UiEvent::Frame) for this behavior in the next
    /// frame (once, however often it is called).
    pub fn request_frame(&mut self) {
        let (node, behavior) = (self.node, self.behavior);
        self.push_or_flag(Op::RequestFrame { node, behavior });
    }

    /// Stages a request to the engine (cursor, clipboard, IME…), put into this frame's
    /// `UiOutput` at the commit.
    pub fn request(&mut self, request: OutputRequest) {
        self.push_or_flag(Op::Request(request));
    }

    // --- input --------------------------------------------------------------------------

    /// The phase of the input event being handled ([`Phase::Direct`] for other events).
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The user of the input event being handled.
    #[must_use]
    pub fn user(&self) -> UserId {
        self.user
    }

    /// Stops the event here: no later phase or ancestor gets it, and the runtime's default
    /// action (scrolling, focus traversal) does not run. Discarded if the handler fails.
    pub fn stop_propagation(&mut self) {
        self.stage.stopped = true;
    }

    /// Whether the node has the event's user's focus.
    #[must_use]
    pub fn is_focused(&self) -> bool {
        self.focused == Some(self.node)
    }

    /// Moves the event's user's focus to `node` (`visible`: show a focus ring).
    pub fn focus(&mut self, node: NodeId, visible: bool) {
        let user = self.user;
        self.push_or_flag(Op::Focus {
            node: Some(node),
            user,
            visible,
        });
    }

    /// Clears the event's user's focus.
    pub fn blur(&mut self) {
        let user = self.user;
        self.push_or_flag(Op::Focus {
            node: None,
            user,
            visible: false,
        });
    }

    /// Routes the user's pointer events to this node until released, wherever the pointer is
    /// (a press captures implicitly until the release).
    pub fn capture_pointer(&mut self) {
        let (node, user) = (self.node, self.user);
        self.push_or_flag(Op::Capture {
            node: Some(node),
            user,
        });
    }

    /// Releases a pointer capture.
    pub fn release_pointer(&mut self) {
        let user = self.user;
        self.push_or_flag(Op::Capture { node: None, user });
    }

    // --- reading the frame on screen ----------------------------------------------------

    /// A node's border box in logical pixels, as displayed (the last frame's layout).
    #[must_use]
    pub fn rect(&self, node: NodeId) -> Option<Rect> {
        self.nodes.rect(node)
    }

    /// A node's content box in logical pixels, as displayed.
    #[must_use]
    pub fn content_rect(&self, node: NodeId) -> Option<Rect> {
        self.nodes.content_rect(node)
    }

    /// A node's interaction state.
    #[must_use]
    pub fn state(&self, node: NodeId) -> StateFlags {
        self.nodes.state(node)
    }

    /// A text node's text.
    #[must_use]
    pub fn text(&self, node: NodeId) -> Option<&str> {
        self.nodes.text(node)
    }

    /// The byte index nearest to `p` in a text node's displayed layout.
    #[must_use]
    pub fn text_hit(&self, node: NodeId, p: Vec2) -> Option<usize> {
        self.nodes.text_hit(node, p)
    }

    /// A scroll container's offset.
    #[must_use]
    pub fn scroll(&self, node: NodeId) -> [f64; 2] {
        self.nodes.scroll(node)
    }

    /// A scroll container's content extent and viewport size.
    #[must_use]
    pub fn scroll_extent(&self, node: NodeId) -> Option<(Size, Size)> {
        self.nodes.scroll_extent(node)
    }

    // --- staged node changes ------------------------------------------------------------

    /// Sets a text node's text.
    pub fn set_text(&mut self, node: NodeId, text: impl Into<String>) {
        self.push_or_flag(Op::SetText(node, text.into()));
    }

    /// Sets or clears state flags (`:checked`, `:disabled`, …).
    pub fn set_state(&mut self, node: NodeId, flags: StateFlags, on: bool) {
        self.push_or_flag(Op::SetState(node, flags, on));
    }

    /// Sets the selection and caret an editable text node draws.
    pub fn set_text_selection(&mut self, node: NodeId, selection: Option<TextSelection>) {
        self.push_or_flag(Op::Selection(node, selection));
    }

    /// Scrolls a scroll container to an offset (clamped to its extent at layout).
    pub fn set_scroll(&mut self, node: NodeId, offset: [f64; 2]) {
        self.push_or_flag(Op::Scroll(node, offset));
    }

    /// Staging that cannot fail at the call: if the stage cannot grow, the failure is kept
    /// and the whole handler's changes are rejected at the commit.
    fn push_or_flag(&mut self, op: Op) {
        if let Err(e) = self.push(op) {
            self.stage.error.get_or_insert(e);
        }
    }
}
