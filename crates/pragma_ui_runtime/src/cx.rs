//! `Cx`: the transactional context of a handler (DECISIONS.md #39).

use core::any::Any;
use core::panic::Location;

use crate::Behavior;
use crate::core::UiError;
use crate::core::commands::Message;
use crate::core::id::NodeId;
use crate::core::key::NodeKey;
use crate::core::output::OutputRequest;
use crate::core::report::SourceLocation;
use crate::core::tree::{NodeDesc, NodeTree};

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

    /// Staging that cannot fail at the call: if the stage cannot grow, the failure is kept
    /// and the whole handler's changes are rejected at the commit.
    fn push_or_flag(&mut self, op: Op) {
        if let Err(e) = self.push(op) {
            self.stage.error.get_or_insert(e);
        }
    }
}
