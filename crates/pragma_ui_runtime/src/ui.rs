//! `Ui`: the single owner of a UI tree, and its frame (`docs/architecture.md` §3).

use core::any::Any;
use core::fmt;
use core::panic::{AssertUnwindSafe, Location};
use std::collections::VecDeque;
use std::panic::catch_unwind;

use crate::behavior::{Behavior, UiEvent};
use crate::core::UiError;
use crate::core::commands::{ApplyReceipt, Message, UiCommands};
use crate::core::geometry::{Edges, Size};
use crate::core::id::{NodeId, UiId};
use crate::core::key::NodeKey;
use crate::core::mesh::UiMesh;
use crate::core::output::{Consumed, OutputRequest, UiOutput};
use crate::core::report::{SourceLocation, UiReport, UiWarning, WarningKind};
use crate::core::tree::{DirtyFlags, NodeDesc, NodeTree};
use crate::cx::{Cx, Op, Stage};
use crate::pragma_core::jobs::ThreadPool;
use crate::{UiInput, UiSettings};

/// A behavior attached to a node.
struct Entry {
    /// `None` while it runs (it is moved out, DECISIONS.md #39).
    behavior: Option<Box<dyn Behavior>>,
    name: &'static str,
    quarantined: bool,
    frame_requested: bool,
    location: SourceLocation,
}

/// The behaviors of the node in one slot.
#[derive(Default)]
struct BehaviorList {
    /// The node they belong to; checked so a reused slot never sees a previous node's list.
    node: Option<NodeId>,
    entries: Vec<Entry>,
}

/// Which behaviors of a node an event is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    All,
    One(u32),
}

/// What a queued event carries.
enum Payload {
    Attached,
    Message(Message),
}

struct Pending {
    node: NodeId,
    target: Target,
    payload: Payload,
}

/// The single owner of a UI: the tree, the behaviors, and the frame (DECISIONS.md #11, #14).
///
/// `Ui` is driven by one thread at a time (`&mut self`) and is `Send`, so an engine may run its
/// frame as a pool task. Other threads change it only through [`UiCommands`] handed over by the
/// owner ([`apply`](Self::apply) at once, [`submit`](Self::submit) for the next frame).
///
/// [`frame`](Self::frame) runs the eight stages of DECISIONS.md #14. In this release stages 3–7
/// (react, style, layout, animate, paint) only visit and clear the dirty nodes; they fill in
/// with their milestones. A frame with nothing to do touches nothing and allocates nothing.
///
/// ```
/// use pragma_ui_runtime::core::geometry::Size;
/// use pragma_ui_runtime::core::tree::NodeDesc;
/// use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
/// use pragma_ui_runtime::{Behavior, Cx, HandlerResult, Ui, UiEvent, UiInput, UiSettings};
///
/// struct Clicks(u32);
/// impl Behavior for Clicks {
///     fn on_event(&mut self, _cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
///         if event.message::<&str>() == Some(&"click") {
///             self.0 += 1;
///         }
///         Ok(())
///     }
/// }
///
/// let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
/// let mut ui = Ui::new(UiSettings::default())?;
/// let button = ui.spawn(None, NodeDesc::element().with_key("play"))?;
/// ui.attach(button, Clicks(0))?;
/// ui.send(button, "click")?;
///
/// let input = UiInput::new(0.0, Size::new(1280.0, 720.0));
/// let output = ui.frame(&pool, &input)?;
/// assert!(!output.report.has_warnings());
/// assert_eq!(ui.behavior::<Clicks>(button).map(|c| c.0), Some(1));
///
/// // Nothing changed: an idle frame.
/// let output = ui.frame(&pool, &input)?;
/// assert!(output.report.is_idle());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Ui {
    settings: UiSettings,
    tree: NodeTree,
    behaviors: Vec<BehaviorList>,
    stage: Stage,
    events: VecDeque<Pending>,
    frame_now: Vec<(NodeId, u32)>,
    frame_next: Vec<(NodeId, u32)>,
    submitted: Vec<UiCommands>,
    removed: Vec<NodeId>,
    mesh: UiMesh,
    requests: Vec<OutputRequest>,
    report: UiReport,
    /// Warnings raised between frames (by the owner's calls), reported with the next frame.
    carried: Vec<UiWarning>,
    in_frame: bool,
    consumed: Consumed,
    frame: u64,
    time: f64,
    dt: f32,
    viewport: Size,
    scale_factor: f32,
    safe_area: Edges<f32>,
}

impl fmt::Debug for Ui {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ui")
            .field("frame", &self.frame)
            .field("tree", &self.tree)
            .field("pending_events", &self.events.len())
            .field("submitted", &self.submitted.len())
            .finish_non_exhaustive()
    }
}

/// The message of a panic payload.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic with a non-string payload".to_owned()
    }
}

/// Drops a value, catching a panic in its `Drop`; returns the panic message.
fn drop_caught<T>(value: T) -> Option<String> {
    match catch_unwind(AssertUnwindSafe(move || drop(value))) {
        Ok(()) => None,
        Err(payload) => {
            let message = panic_message(&*payload);
            // The payload's own drop could panic again; leak nothing, but never unwind here.
            let _ = catch_unwind(AssertUnwindSafe(move || drop(payload)));
            Some(message)
        }
    }
}

impl Ui {
    /// An empty UI.
    ///
    /// # Errors
    ///
    /// None yet; the signature leaves room for settings validation and initial allocations
    /// (`UiError::OutOfMemory`).
    pub fn new(settings: UiSettings) -> Result<Self, UiError> {
        Ok(Self {
            tree: NodeTree::new(settings.limits),
            settings,
            behaviors: Vec::new(),
            stage: Stage::default(),
            events: VecDeque::new(),
            frame_now: Vec::new(),
            frame_next: Vec::new(),
            submitted: Vec::new(),
            removed: Vec::new(),
            mesh: UiMesh::new(),
            requests: Vec::new(),
            report: UiReport::new(),
            carried: Vec::new(),
            in_frame: false,
            consumed: Consumed::NONE,
            frame: 0,
            time: 0.0,
            dt: 0.0,
            viewport: Size::ZERO,
            scale_factor: 1.0,
            safe_area: Edges::all(0.0),
        })
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &UiSettings {
        &self.settings
    }

    /// Replaces the settings. New limits apply to new operations; existing nodes stay.
    pub fn set_settings(&mut self, settings: UiSettings) {
        self.tree.set_limits(settings.limits);
        self.settings = settings;
    }

    /// The tree, for queries.
    #[must_use]
    pub fn tree(&self) -> &NodeTree {
        &self.tree
    }

    /// The node at a key path in its text form (`menu/buttons/play`).
    #[must_use]
    pub fn find(&self, path: &str) -> Option<NodeId> {
        self.tree.find(path)
    }

    /// The number of the last frame (0 before the first).
    #[must_use]
    pub fn frame_number(&self) -> u64 {
        self.frame
    }

    /// The time of the last frame's input.
    #[must_use]
    pub fn time(&self) -> f64 {
        self.time
    }

    /// The viewport of the last frame's input.
    #[must_use]
    pub fn viewport(&self) -> Size {
        self.viewport
    }

    /// The scale factor of the last frame's input.
    #[must_use]
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// The safe-area insets of the last frame's input.
    #[must_use]
    pub fn safe_area(&self) -> Edges<f32> {
        self.safe_area
    }

    /// The report of the last frame.
    #[must_use]
    pub fn report(&self) -> &UiReport {
        &self.report
    }

    /// The mesh of the last frame.
    #[must_use]
    pub fn mesh(&self) -> &UiMesh {
        &self.mesh
    }

    /// The requests of the last frame.
    #[must_use]
    pub fn requests(&self) -> &[OutputRequest] {
        &self.requests
    }

    // ---------------------------------------------------------------------------------------
    // Changes from the owner (between frames, or from the thread that owns the `Ui`).

    /// Applies a command buffer now, atomically, and returns the ids of its spawns. Its
    /// messages are delivered in the next frame.
    ///
    /// # Errors
    ///
    /// [`UiError::CommandFailed`]: nothing of the buffer was applied.
    pub fn apply(&mut self, commands: UiCommands) -> Result<ApplyReceipt, UiError> {
        let mut receipt = commands.apply(&mut self.tree)?;
        let count = receipt.ids().len();
        self.report.counters_mut().nodes_spawned = self
            .report
            .counters()
            .nodes_spawned
            .saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
        for (node, message) in receipt.take_messages() {
            self.queue(Pending {
                node,
                target: Target::All,
                payload: Payload::Message(message),
            });
        }
        self.drop_removed();
        Ok(receipt)
    }

    /// Hands a command buffer over for stage 1 of the next frame. Buffers apply in the order
    /// they were submitted; a failing buffer applies nothing and is reported as warning
    /// `UI0004`.
    pub fn submit(&mut self, commands: UiCommands) {
        self.submitted.push(commands);
    }

    /// Spawns a node now: a child of `parent`, or a new root for `None`.
    ///
    /// # Errors
    ///
    /// As [`NodeTree::spawn`].
    pub fn spawn(&mut self, parent: Option<NodeId>, desc: NodeDesc) -> Result<NodeId, UiError> {
        self.tree.spawn(parent, desc)
    }

    /// Despawns a node and its subtree now; their behaviors are dropped.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`].
    pub fn despawn(&mut self, node: NodeId) -> Result<(), UiError> {
        self.tree.despawn(node)?;
        self.drop_removed();
        Ok(())
    }

    /// Sets or clears a node's key now.
    ///
    /// # Errors
    ///
    /// As [`NodeTree::set_key`].
    pub fn set_key(&mut self, node: NodeId, key: Option<NodeKey>) -> Result<(), UiError> {
        self.tree.set_key(node, key)
    }

    /// Moves a node now.
    ///
    /// # Errors
    ///
    /// As [`NodeTree::move_node`].
    pub fn move_node(
        &mut self,
        node: NodeId,
        parent: Option<NodeId>,
        before: Option<NodeId>,
    ) -> Result<(), UiError> {
        self.tree.move_node(node, parent, before)
    }

    /// Attaches a behavior to a node; it gets [`UiEvent::Attached`] in the next frame.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`], [`UiError::OutOfMemory`].
    #[track_caller]
    pub fn attach(&mut self, node: NodeId, behavior: impl Behavior) -> Result<(), UiError> {
        let location = SourceLocation::from(Location::caller());
        self.attach_boxed(node, Box::new(behavior), location)
    }

    fn attach_boxed(
        &mut self,
        node: NodeId,
        behavior: Box<dyn Behavior>,
        location: SourceLocation,
    ) -> Result<(), UiError> {
        if !self.tree.contains(node) {
            return Err(UiError::stale(node));
        }
        let slot = node.index() as usize;
        let oom = |_| UiError::out_of_memory("behavior lists");
        if self.behaviors.len() <= slot {
            let grow = slot.saturating_add(1).saturating_sub(self.behaviors.len());
            self.behaviors.try_reserve(grow).map_err(oom)?;
            self.behaviors
                .resize_with(slot.saturating_add(1), BehaviorList::default);
        }
        let list = self
            .behaviors
            .get_mut(slot)
            .ok_or(UiError::out_of_memory("behavior lists"))?;
        if list.node != Some(node) {
            list.node = Some(node);
            list.entries.clear();
        }
        list.entries.try_reserve(1).map_err(oom)?;
        let index = u32::try_from(list.entries.len())
            .map_err(|_| UiError::capacity_exhausted("behaviors of a node", u32::MAX))?;
        list.entries.push(Entry {
            name: behavior.name(),
            behavior: Some(behavior),
            quarantined: false,
            frame_requested: false,
            location,
        });
        self.queue(Pending {
            node,
            target: Target::One(index),
            payload: Payload::Attached,
        });
        Ok(())
    }

    /// Sends a message to the behaviors of a node; delivered in the next frame.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`].
    pub fn send(&mut self, node: NodeId, message: impl Any + Send) -> Result<(), UiError> {
        if !self.tree.contains(node) {
            return Err(UiError::stale(node));
        }
        self.queue(Pending {
            node,
            target: Target::All,
            payload: Payload::Message(Box::new(message)),
        });
        Ok(())
    }

    fn queue(&mut self, pending: Pending) {
        self.events.push_back(pending);
    }

    /// The behaviors of a node: their names and whether each is quarantined, in attach order.
    pub fn behaviors(&self, node: NodeId) -> impl Iterator<Item = (&'static str, bool)> + '_ {
        self.list(node)
            .into_iter()
            .flat_map(|l| l.entries.iter().map(|e| (e.name, e.quarantined)))
    }

    fn list(&self, node: NodeId) -> Option<&BehaviorList> {
        self.behaviors
            .get(node.index() as usize)
            .filter(|l| l.node == Some(node) && self.tree.contains(node))
    }

    /// The first behavior of type `T` on a node.
    #[must_use]
    pub fn behavior<T: Behavior>(&self, node: NodeId) -> Option<&T> {
        self.list(node)?.entries.iter().find_map(|e| {
            let b: &dyn Any = e.behavior.as_deref()?;
            b.downcast_ref::<T>()
        })
    }

    /// The first behavior of type `T` on a node, mutably. Changing it from outside a handler is
    /// not a transaction; use messages for changes that must be atomic.
    #[must_use]
    pub fn behavior_mut<T: Behavior>(&mut self, node: NodeId) -> Option<&mut T> {
        if !self.tree.contains(node) {
            return None;
        }
        let list = self
            .behaviors
            .get_mut(node.index() as usize)
            .filter(|l| l.node == Some(node))?;
        list.entries.iter_mut().find_map(|e| {
            let b: &mut dyn Any = e.behavior.as_deref_mut()?;
            b.downcast_mut::<T>()
        })
    }

    /// Whether any behavior of a node is quarantined.
    #[must_use]
    pub fn is_quarantined(&self, node: NodeId) -> bool {
        self.behaviors(node).any(|(_, q)| q)
    }

    /// Lifts the quarantine of a node's behaviors (DECISIONS.md #30) and returns how many were
    /// lifted. They get events again from the next one on.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`].
    pub fn retry(&mut self, node: NodeId) -> Result<usize, UiError> {
        if !self.tree.contains(node) {
            return Err(UiError::stale(node));
        }
        let Some(list) = self
            .behaviors
            .get_mut(node.index() as usize)
            .filter(|l| l.node == Some(node))
        else {
            return Ok(0);
        };
        let mut lifted = 0_usize;
        for e in &mut list.entries {
            if e.quarantined {
                e.quarantined = false;
                lifted = lifted.saturating_add(1);
            }
        }
        Ok(lifted)
    }

    /// Marks every node for repainting, so the next frame's mesh is complete and fully damaged
    /// (DECISIONS.md #52): after the renderer lost its device, or when attached to a new one.
    pub fn invalidate_output(&mut self) {
        let mut slots = core::mem::take(&mut self.removed);
        slots.clear();
        slots.extend(self.tree.iter());
        for &node in &slots {
            let _ = self.tree.mark_dirty(node, DirtyFlags::PAINT);
        }
        slots.clear();
        self.removed = slots;
    }

    // ---------------------------------------------------------------------------------------
    // The frame.

    /// Runs one frame (DECISIONS.md #14): 1 commands, 2 input and events, 3 react, 4 style,
    /// 5 layout, 6 animate, 7 paint, 8 output.
    ///
    /// The `pool` is the engine's; the parallel stages run on it in fixed chunks, so the result
    /// is the same on any number of workers (DECISIONS.md #2, #31).
    ///
    /// # Errors
    ///
    /// None yet: everything that goes wrong inside a frame degrades and is reported in
    /// [`UiOutput::report`] (DECISIONS.md #30). The signature leaves room for failures that
    /// must stop the caller.
    pub fn frame(
        &mut self,
        pool: &ThreadPool,
        input: &UiInput<'_>,
    ) -> Result<UiOutput<'_>, UiError> {
        // The stages that use the pool arrive with layout, text and paint (roadmap M2, M3).
        let _ = pool;
        self.frame = self.frame.saturating_add(1);
        let (input, fixed) = input.sanitized();
        self.report.begin_frame(self.frame, input.time);
        self.in_frame = true;
        let carried = core::mem::take(&mut self.carried);
        let max = self.settings.limits.max_warnings_per_frame;
        for warning in carried {
            self.report.push_warning(warning, max);
        }
        self.requests.clear();
        self.mesh.clear_damage();
        self.consumed = Consumed::NONE;
        if !fixed.is_empty() {
            self.warn(UiWarning::new(WarningKind::InputSanitized {
                fields: fixed.as_slice().to_vec(),
            }));
        }
        self.time = input.time;
        self.dt = input.dt;
        self.viewport = input.viewport;
        self.scale_factor = input.scale_factor;
        self.safe_area = input.safe_area;

        let idle = self.report.warnings().is_empty()
            && self.submitted.is_empty()
            && self.events.is_empty()
            && self.frame_next.is_empty()
            && input.events.is_empty()
            && !self.tree.has_dirty();

        if !idle {
            // 1. Commands, in the order they were handed over (DECISIONS.md #38).
            self.stage_commands();
            // 2. Input and events: queued events, then frame requests. Input dispatch (hit
            //    testing, focus) arrives with roadmap M4; until then input is only counted.
            self.report.counters_mut().input_events =
                u32::try_from(input.events.len()).unwrap_or(u32::MAX);
            self.stage_events();
            // 3. React: signals, memos and effects arrive after the immediate facade
            //    (DECISIONS.md #56); the facade's closures will run here.
            // 4–7. Dirty-only visits; the work of each stage arrives with its milestone.
            let counters = self.report.counters_mut();
            counters.styled = count(self.tree.visit_dirty(DirtyFlags::STYLE, |_| {}));
            counters.laid_out = count(self.tree.visit_dirty(DirtyFlags::LAYOUT, |_| {}));
            counters.animated = count(self.tree.visit_dirty(DirtyFlags::ANIMATE, |_| {}));
            counters.painted = count(self.tree.visit_dirty(DirtyFlags::PAINT, |_| {}));
            self.tree.compact_dirty();
        }
        // 8. Output.
        self.in_frame = false;
        self.report.set_idle(idle);
        self.report.counters_mut().nodes = u32::try_from(self.tree.len()).unwrap_or(u32::MAX);
        Ok(UiOutput::new(
            &self.mesh,
            self.consumed,
            &self.requests,
            &self.report,
        ))
    }

    fn warn(&mut self, warning: UiWarning) {
        if self.in_frame {
            let max = self.settings.limits.max_warnings_per_frame;
            self.report.push_warning(warning, max);
        } else if u32::try_from(self.carried.len()).unwrap_or(u32::MAX)
            < self.settings.limits.max_warnings_per_frame
        {
            self.carried.push(warning);
        }
    }

    fn warn_node(&mut self, node: NodeId, kind: WarningKind, location: Option<SourceLocation>) {
        let path = self.tree.key_path(node);
        let mut w = UiWarning::new(kind).with_node(node, path);
        w.location = location;
        self.warn(w);
    }

    fn stage_commands(&mut self) {
        if self.submitted.is_empty() {
            return;
        }
        let buffers = core::mem::take(&mut self.submitted);
        for buffer in buffers {
            let counters = self.report.counters_mut();
            counters.command_buffers = counters.command_buffers.saturating_add(1);
            if let Err(error) = self.apply(buffer) {
                self.warn(UiWarning::new(WarningKind::CommandsRejected { error }));
            }
        }
    }

    fn stage_events(&mut self) {
        // Frame requests made in the previous frame are due now; requests made while this
        // frame's events run go to the next frame.
        core::mem::swap(&mut self.frame_now, &mut self.frame_next);
        let budget = self.settings.limits.max_events_per_frame;
        let mut delivered = 0_u32;
        while let Some(pending) = self.events.pop_front() {
            if delivered >= budget {
                self.events.push_front(pending);
                let deferred = u32::try_from(self.events.len()).unwrap_or(u32::MAX);
                self.warn(UiWarning::new(WarningKind::EventBudgetExceeded {
                    deferred,
                }));
                break;
            }
            delivered = delivered.saturating_add(1);
            self.dispatch(pending);
        }
        let mut now = core::mem::take(&mut self.frame_now);
        for &(node, index) in &now {
            if let Some(e) = self.entry_mut(node, index) {
                e.frame_requested = false;
            }
            self.run(node, index, &UiEvent::Frame);
        }
        now.clear();
        self.frame_now = now;
        let counters = self.report.counters_mut();
        counters.events_delivered = counters.events_delivered.saturating_add(delivered);
    }

    fn dispatch(&mut self, pending: Pending) {
        let Pending {
            node,
            target,
            payload,
        } = pending;
        match (target, &payload) {
            (Target::One(index), Payload::Attached) => self.run(node, index, &UiEvent::Attached),
            (target, Payload::Message(message)) => {
                let event = UiEvent::Message(&**message);
                match target {
                    Target::One(index) => self.run(node, index, &event),
                    Target::All => {
                        let n = self.list(node).map_or(0, |l| l.entries.len());
                        for index in 0..u32::try_from(n).unwrap_or(u32::MAX) {
                            self.run(node, index, &event);
                        }
                    }
                }
            }
            (Target::All, Payload::Attached) => {}
        }
        if let Payload::Message(message) = payload
            && let Some(panic) = drop_caught(message)
        {
            self.warn_node(
                node,
                WarningKind::DropPanicked {
                    behavior: "a message",
                    message: panic,
                },
                None,
            );
        }
    }

    fn entry_mut(&mut self, node: NodeId, index: u32) -> Option<&mut Entry> {
        if !self.tree.contains(node) {
            return None;
        }
        self.behaviors
            .get_mut(node.index() as usize)
            .filter(|l| l.node == Some(node))?
            .entries
            .get_mut(index as usize)
    }

    /// Runs one behavior's handler as a transaction (DECISIONS.md #39) with panic containment
    /// (DECISIONS.md #30).
    fn run(&mut self, node: NodeId, index: u32, event: &UiEvent<'_>) {
        let Some(entry) = self.entry_mut(node, index) else {
            return;
        };
        if entry.quarantined {
            return;
        }
        let Some(mut behavior) = entry.behavior.take() else {
            return;
        };
        let (name, location) = (entry.name, entry.location);
        let counters = self.report.counters_mut();
        counters.handlers_run = counters.handlers_run.saturating_add(1);

        self.stage.ops.clear();
        self.stage.reserved.clear();
        self.stage.error = None;
        let result = {
            let mut cx = Cx {
                tree: &mut self.tree,
                stage: &mut self.stage,
                node,
                behavior: index,
                time: self.time,
                dt: self.dt,
                frame: self.frame,
            };
            catch_unwind(AssertUnwindSafe(|| behavior.on_event(&mut cx, event)))
        };
        // Put the behavior back before committing: a self-despawn then drops it with its node.
        if let Some(entry) = self.entry_mut(node, index) {
            entry.behavior = Some(behavior);
        }
        let failure = match result {
            Ok(Ok(())) => self
                .commit(node)
                .err()
                .map(|error| WarningKind::CommitRejected {
                    behavior: name,
                    error,
                }),
            Ok(Err(error)) => {
                self.discard();
                Some(WarningKind::HandlerFailed {
                    behavior: name,
                    message: error.message().to_owned(),
                })
            }
            Err(payload) => {
                self.discard();
                let message = panic_message(&*payload);
                let _ = drop_caught(payload);
                Some(WarningKind::HandlerPanicked {
                    behavior: name,
                    message,
                })
            }
        };
        if let Some(kind) = failure {
            if let Some(entry) = self.entry_mut(node, index) {
                entry.quarantined = true;
            }
            let counters = self.report.counters_mut();
            counters.handlers_failed = counters.handlers_failed.saturating_add(1);
            self.warn_node(node, kind, Some(location));
        }
    }

    /// Throws away the staged changes: reserved ids are freed, staged behaviors and messages
    /// dropped (their panics caught).
    fn discard(&mut self) {
        for id in self.stage.reserved.drain(..) {
            let _ = self.tree.unreserve(id);
        }
        let ops = core::mem::take(&mut self.stage.ops);
        let mut ops = ops;
        for op in ops.drain(..) {
            let _ = drop_caught(op);
        }
        self.stage.ops = ops;
        self.stage.error = None;
    }

    /// Commits the staged changes atomically: every structural change applies inside a tree
    /// transaction, and only when all of them succeed are behaviors attached, messages queued,
    /// frames requested and output requests made.
    fn commit(&mut self, node: NodeId) -> Result<(), UiError> {
        if let Some(error) = self.stage.error.take() {
            self.discard();
            return Err(error);
        }
        if self.stage.ops.is_empty() {
            return Ok(());
        }
        let mut ops = core::mem::take(&mut self.stage.ops);
        if let Err(error) = self.apply_structure(&ops) {
            self.stage.ops = ops;
            self.discard();
            return Err(error);
        }
        // Everything structural is in; the rest cannot fail except by running out of memory,
        // which drops the affected item and reports it.
        let mut spawned = 0_u32;
        for op in ops.drain(..) {
            match op {
                Op::Spawn { .. } => spawned = spawned.saturating_add(1),
                Op::Despawn(_) | Op::SetKey(..) | Op::Move { .. } => {}
                Op::Attach {
                    node: target,
                    behavior,
                    location,
                } => {
                    if self.tree.contains(target)
                        && let Err(error) = self.attach_boxed(target, behavior, location)
                    {
                        self.warn_node(
                            node,
                            WarningKind::CommitRejected {
                                behavior: "attach",
                                error,
                            },
                            Some(location),
                        );
                    }
                }
                Op::Send {
                    node: target,
                    message,
                } => {
                    if self.tree.contains(target) {
                        self.queue(Pending {
                            node: target,
                            target: Target::All,
                            payload: Payload::Message(message),
                        });
                    }
                }
                Op::RequestFrame {
                    node: target,
                    behavior,
                } => {
                    if let Some(e) = self.entry_mut(target, behavior)
                        && !e.frame_requested
                    {
                        e.frame_requested = true;
                        self.frame_next.push((target, behavior));
                    }
                }
                Op::Request(request) => self.requests.push(request),
            }
        }
        self.stage.ops = ops;
        self.stage.reserved.clear();
        let counters = self.report.counters_mut();
        counters.nodes_spawned = counters.nodes_spawned.saturating_add(spawned);
        self.drop_removed();
        Ok(())
    }

    /// Applies the structural ops inside a tree transaction; rolls back on the first failure.
    fn apply_structure(&mut self, ops: &[Op]) -> Result<(), UiError> {
        self.tree.begin()?;
        let result = ops.iter().try_for_each(|op| match op {
            Op::Spawn { id, parent, desc } => self.tree.insert(*id, *parent, *desc),
            Op::Despawn(id) => self.tree.despawn(*id),
            Op::SetKey(id, key) => self.tree.set_key(*id, *key),
            Op::Move {
                node,
                parent,
                before,
            } => self.tree.move_node(*node, *parent, *before),
            Op::Attach { node, .. } | Op::Send { node, .. } => {
                // The target must exist once the structural changes before it are applied.
                if self.tree.contains(*node) {
                    Ok(())
                } else {
                    Err(UiError::stale(*node))
                }
            }
            Op::RequestFrame { .. } | Op::Request(_) => Ok(()),
        });
        match result {
            Ok(()) => {
                self.tree.commit();
                Ok(())
            }
            Err(e) => {
                self.tree.rollback();
                Err(e)
            }
        }
    }

    /// Drops the behaviors of freed nodes, catching panics in their `Drop`.
    fn drop_removed(&mut self) {
        let mut removed = core::mem::take(&mut self.removed);
        removed.clear();
        removed.extend(self.tree.drain_removed());
        let counters = self.report.counters_mut();
        counters.nodes_despawned = counters
            .nodes_despawned
            .saturating_add(u32::try_from(removed.len()).unwrap_or(u32::MAX));
        for &node in &removed {
            let Some(list) = self
                .behaviors
                .get_mut(node.index() as usize)
                .filter(|l| l.node == Some(node))
            else {
                continue;
            };
            list.node = None;
            let mut entries = core::mem::take(&mut list.entries);
            for entry in entries.drain(..) {
                let name = entry.name;
                if let Some(message) = drop_caught(entry) {
                    self.warn(UiWarning::new(WarningKind::DropPanicked {
                        behavior: name,
                        message,
                    }));
                }
            }
            // Keep the list's memory for the next node in this slot.
            if let Some(list) = self.behaviors.get_mut(node.index() as usize) {
                list.entries = entries;
            }
        }
        removed.clear();
        self.removed = removed;
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
