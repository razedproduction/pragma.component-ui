//! `Ui`: the single owner of a UI tree, and its frame (`docs/architecture.md` §3).

use core::any::Any;
use core::fmt;
use core::panic::{AssertUnwindSafe, Location};
use std::collections::VecDeque;
use std::panic::catch_unwind;

use crate::behavior::{Behavior, FocusInput, Phase, UiEvent};
use crate::core::UiError;
use crate::core::commands::{ApplyReceipt, Command, Message, UiCommands};
use crate::core::geometry::{Edges, Size};
use crate::core::id::{NodeId, UiId};
use crate::core::input::UserId;
use crate::core::key::NodeKey;
use crate::core::mesh::UiMesh;
use crate::core::output::CursorIcon;
use crate::core::output::{Consumed, OutputRequest, UiOutput};
use crate::core::report::{SourceLocation, UiReport, UiWarning, WarningKind};
use crate::core::texture::{ImageStore, UiTextures};
use crate::core::tree::{DirtyFlags, NodeDesc, NodeTree};
use crate::cx::{Cx, Op, Stage};
use crate::input::UserState;
use crate::layout::Layout;
use crate::nodes::NodeStore;
use crate::pragma_core::jobs::ThreadPool;
use crate::text::TextSystem;
use crate::{UiInput, UiSettings};

/// A behavior attached to a node.
pub(crate) struct Entry {
    /// `None` while it runs (it is moved out, DECISIONS.md #39).
    behavior: Option<Box<dyn Behavior>>,
    name: &'static str,
    quarantined: bool,
    frame_requested: bool,
    location: SourceLocation,
}

/// The behaviors of the node in one slot.
#[derive(Default)]
pub(crate) struct BehaviorList {
    /// The node they belong to; checked so a reused slot never sees a previous node's list.
    pub(crate) node: Option<NodeId>,
    pub(crate) entries: Vec<Entry>,
}

/// Which behaviors of a node an event is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    All,
    One(u32),
}

/// What a queued event carries.
enum Payload {
    Focus(FocusInput),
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
    pub(crate) settings: UiSettings,
    pub(crate) style_sheet: Option<std::sync::Arc<crate::style::StyleSheet>>,
    pub(crate) style_theme: Option<String>,
    pub(crate) style_input: Option<crate::style::InputModality>,
    pub(crate) style_settings: Vec<String>,
    pub(crate) registered_style_properties: crate::style::RegisteredPropertyRegistry,
    pub(crate) style_sheet_dirty: bool,
    pub(crate) tree: NodeTree,
    pub(crate) behaviors: Vec<BehaviorList>,
    pub(crate) stage: Stage,
    events: VecDeque<Pending>,
    pub(crate) frame_now: Vec<(NodeId, u32)>,
    pub(crate) frame_next: Vec<(NodeId, u32)>,
    pub(crate) submitted: Vec<UiCommands>,
    pub(crate) removed: Vec<NodeId>,
    pub(crate) mesh: UiMesh,
    pub(crate) requests: Vec<OutputRequest>,
    pub(crate) report: UiReport,
    /// Warnings raised between frames (by the owner's calls), reported with the next frame.
    pub(crate) carried: Vec<UiWarning>,
    pub(crate) in_frame: bool,
    pub(crate) consumed: Consumed,
    pub(crate) frame: u64,
    pub(crate) time: f64,
    pub(crate) dt: f32,
    pub(crate) viewport: Size,
    pub(crate) scale_factor: f32,
    pub(crate) safe_area: Edges<f32>,
    // Layout, text and paint (editor slices U2, U3).
    pub(crate) nodes: NodeStore,
    pub(crate) text: TextSystem,
    pub(crate) images: ImageStore,
    pub(crate) layout: Layout,
    /// Physical pixels per logical pixel: the scale factor times the scale mode.
    pub(crate) scale: f32,
    pub(crate) layout_all: bool,
    pub(crate) geometry_dirty: bool,
    pub(crate) paint_all: bool,
    pub(crate) any_repaint: bool,
    pub(crate) assemble_needed: bool,
    pub(crate) assembly: u64,
    pub(crate) scratch: Vec<NodeId>,
    pub(crate) path: Vec<NodeId>,
    pub(crate) geo_stack: Vec<crate::stages::GeoItem>,
    pub(crate) paint_stack: Vec<(NodeId, bool)>,
    pub(crate) hit_list: Vec<NodeId>,
    pub(crate) removed_bounds: Vec<crate::core::mesh::ClipRect>,
    // Input and focus (U4).
    pub(crate) users: Vec<UserState>,
    pub(crate) cursor: CursorIcon,
    // The immediate facade (U4).
    pub(crate) im: crate::immediate::ImState,
    pub(crate) resources: crate::resources::Resources,
    pub(crate) reactive: crate::reactive::ReactiveRuntime,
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
        let settings_text = settings.text;
        #[cfg(feature = "bundled-font")]
        let bundled_font = settings.bundled_font;
        Ok(Self {
            tree: NodeTree::new(settings.limits),
            settings,
            style_sheet: None,
            style_theme: None,
            style_input: None,
            style_settings: Vec::new(),
            registered_style_properties: crate::style::RegisteredPropertyRegistry::default(),
            style_sheet_dirty: false,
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
            nodes: NodeStore::default(),
            text: {
                #[allow(unused_mut)]
                let mut text = TextSystem::new(settings_text);
                #[cfg(feature = "bundled-font")]
                if bundled_font {
                    text.add_font(crate::text::bundled::NOTO_SANS.to_vec())?;
                }
                text
            },
            images: ImageStore::new(),
            layout: Layout::new(),
            scale: 1.0,
            layout_all: true,
            geometry_dirty: true,
            paint_all: false,
            any_repaint: false,
            assemble_needed: true,
            assembly: 0,
            scratch: Vec::new(),
            path: Vec::new(),
            geo_stack: Vec::new(),
            paint_stack: Vec::new(),
            hit_list: Vec::new(),
            removed_bounds: Vec::new(),
            users: Vec::new(),
            cursor: CursorIcon::Default,
            im: crate::immediate::ImState::default(),
            resources: crate::resources::Resources::default(),
            reactive: crate::reactive::ReactiveRuntime::default(),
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

    /// Creates a typed reactive signal owned by `owner`.
    pub fn create_signal<T: Clone + Send + 'static>(
        &mut self,
        owner: Option<NodeId>,
        value: T,
    ) -> Result<crate::Signal<T>, UiError> {
        self.reactive.signal(owner, value)
    }

    /// Creates a memoized typed value with explicit reactive dependencies.
    pub fn create_memo<T: Clone + Send + 'static>(
        &mut self,
        owner: Option<NodeId>,
        deps: &[crate::ReactiveDependency],
        compute: impl Fn(&crate::reactive::ReactiveRuntime) -> Option<T> + Send + 'static,
    ) -> Result<crate::Memo<T>, UiError> {
        self.reactive.memo(owner, deps, compute)
    }

    /// Creates an effect owned by `owner`.
    pub fn create_effect(
        &mut self,
        owner: Option<NodeId>,
        deps: &[crate::ReactiveDependency],
        run: impl Fn(&mut crate::reactive::ReactiveRuntime) -> Result<(), UiError> + Send + 'static,
    ) -> Result<crate::Effect, UiError> {
        self.reactive.effect(owner, deps, run)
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
        let mut signal_write_count = 0usize;
        for command in commands.iter() {
            if let Command::SetSignal { signal, value } = command {
                self.reactive
                    .validate_signal_value(*signal, value.as_ref().type_id())?;
                signal_write_count = signal_write_count.saturating_add(1);
            }
        }
        self.reactive.reserve_signal_writes(signal_write_count)?;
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
        for (signal, value) in receipt.take_signal_writes() {
            let _ = self.reactive.set_signal_box(signal, value);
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

    pub(crate) fn queue_focus(&mut self, node: NodeId, focus: FocusInput) {
        self.queue(Pending {
            node,
            target: Target::All,
            payload: Payload::Focus(focus),
        });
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
    /// (DECISIONS.md #52): when attached to a new renderer. `pragma_renderer` restores the pages
    /// after a lost device by itself (DECISIONS.md #71).
    pub fn invalidate_output(&mut self) {
        self.paint_all = true;
        self.text.mark_all_dirty();
        self.images.mark_all_dirty();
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
        self.frame_impl(pool, input, None::<fn(&mut crate::Im<'_>)>)
    }

    /// Runs one frame with an immediate-mode closure (`docs/architecture.md` §6, DECISIONS.md
    /// #17): `f` runs in stage 3, after this frame's input was dispatched, so a button clicked in
    /// this frame's input reports `clicked()` and its effects show in this frame's mesh.
    ///
    /// # Errors
    ///
    /// As [`frame`](Self::frame).
    pub fn frame_with(
        &mut self,
        pool: &ThreadPool,
        input: &UiInput<'_>,
        f: impl FnOnce(&mut crate::Im<'_>),
    ) -> Result<UiOutput<'_>, UiError> {
        self.frame_impl(pool, input, Some(f))
    }

    fn frame_impl(
        &mut self,
        pool: &ThreadPool,
        input: &UiInput<'_>,
        immediate: Option<impl FnOnce(&mut crate::Im<'_>)>,
    ) -> Result<UiOutput<'_>, UiError> {
        self.frame = self.frame.saturating_add(1);
        let frame_span = self
            .settings
            .profiling
            .then(|| tracing::debug_span!("ui.frame", frame = self.frame));
        let _frame_guard = frame_span.map(|span| span.entered());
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
        self.text.begin_frame(self.frame);
        self.images.clear_frame();
        self.consumed = Consumed::NONE;
        if !fixed.is_empty() {
            self.warn(UiWarning::new(WarningKind::InputSanitized {
                fields: fixed.as_slice().to_vec(),
            }));
        }
        self.time = input.time;
        self.dt = input.dt;
        let scale = self
            .settings
            .scale_mode
            .scale_for(input.scale_factor, input.viewport);
        if input.viewport != self.viewport || scale.to_bits() != self.scale.to_bits() {
            self.layout_all = true;
            if self.style_sheet.is_some() {
                self.style_sheet_dirty = true;
            }
            if scale.to_bits() != self.scale.to_bits() {
                self.paint_all = true;
            }
        }
        self.viewport = input.viewport;
        self.scale_factor = input.scale_factor;
        self.scale = scale;
        self.safe_area = input.safe_area;

        let idle = self.report.warnings().is_empty()
            && self.submitted.is_empty()
            && self.events.is_empty()
            && self.frame_next.is_empty()
            && input.events.is_empty()
            && immediate.is_none()
            && !self.tree.has_dirty()
            && !self.layout_all
            && !self.geometry_dirty
            && !self.paint_all
            && !self.any_repaint
            && !self.style_sheet_dirty
            && !self.reactive.is_dirty()
            && self.removed_bounds.is_empty();

        if !idle {
            // 1. Commands, in the order they were handed over (DECISIONS.md #38).
            let commands_span = self
                .settings
                .profiling
                .then(|| tracing::debug_span!("ui.commands"));
            let _commands_guard = commands_span.map(|span| span.entered());
            self.stage_commands();
            drop(_commands_guard);
            // 2. Input against the frame on screen (DECISIONS.md #14), then queued events and
            //    frame requests.
            self.report.counters_mut().input_events =
                u32::try_from(input.events.len()).unwrap_or(u32::MAX);
            {
                let input_span = self
                    .settings
                    .profiling
                    .then(|| tracing::debug_span!("ui.input"));
                let _input_guard = input_span.map(|span| span.entered());
                self.dispatch_input(input.events);
                self.stage_events();
            }
            // 3. React: the immediate facade's closure (signals and effects join after it,
            //    DECISIONS.md #56).
            if let Some(f) = immediate {
                self.run_immediate(f);
                // Focus changes made by the closure deliver their events now.
                self.stage_events();
            }
            {
                let react_span = self
                    .settings
                    .profiling
                    .then(|| tracing::debug_span!("ui.react"));
                let _react_guard = react_span.map(|span| span.entered());
                match self.reactive.flush(self.settings.reactive_settle_limit) {
                    Ok(_) => {}
                    Err(crate::reactive::ReactiveFlushError::SettleLimit { signal, limit }) => {
                        let kind = WarningKind::ReactiveSettleLimit { signal, limit };
                        if let Some(owner) = self.reactive.signal_owner(signal) {
                            self.warn_node(owner, kind, None);
                        } else {
                            self.warn(UiWarning::new(kind));
                        }
                    }
                    Err(crate::reactive::ReactiveFlushError::Effect(error)) => {
                        self.warn(UiWarning::new(WarningKind::HandlerFailed {
                            behavior: "reactive effect",
                            message: error.to_string(),
                        }));
                    }
                }
            }
            for owner in self.reactive.take_changed() {
                if self.tree.contains(owner) {
                    let _ = self
                        .tree
                        .mark_dirty(owner, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    if let Some(data) = self.nodes.get_mut(owner) {
                        data.repaint = true;
                    }
                }
            }
            // 4. Style, 5. animate registered properties, 6. resolve inherited animation values,
            //    7. layout and paint.
            let styled_span = self
                .settings
                .profiling
                .then(|| tracing::debug_span!("ui.style"));
            let _styled_guard = styled_span.map(|span| span.entered());
            let styled = self.stage_style();
            drop(_styled_guard);

            let animated_span = self
                .settings
                .profiling
                .then(|| tracing::debug_span!("ui.animate"));
            let _animated_guard = animated_span.map(|span| span.entered());
            let animated = self.stage_animate();
            let styled = styled.saturating_add({
                drop(_animated_guard);
                let style_span = self
                    .settings
                    .profiling
                    .then(|| tracing::debug_span!("ui.style"));
                let _style_guard = style_span.map(|span| span.entered());
                self.stage_style()
            });

            let layout_span = self
                .settings
                .profiling
                .then(|| tracing::debug_span!("ui.layout"));
            let _layout_guard = layout_span.map(|span| span.entered());
            let laid_out = self.stage_layout();
            drop(_layout_guard);

            let paint_span = self
                .settings
                .profiling
                .then(|| tracing::debug_span!("ui.paint"));
            let _paint_guard = paint_span.map(|span| span.entered());
            let painted = self.stage_paint(pool);
            drop(_paint_guard);
            let text = self.text.atlas_counters();
            let shaped = self.text.take_shaped();
            let counters = self.report.counters_mut();
            counters.styled = styled;
            counters.laid_out = laid_out;
            counters.animated = animated;
            counters.painted = painted;
            counters.shaped = shaped;
            counters.glyphs_rasterized = text.rasterized;
            counters.glyphs_deferred = text.deferred;
            self.tree.compact_dirty();
        }
        // 8. Output.
        self.in_frame = false;
        self.report.set_idle(idle);
        self.report.counters_mut().nodes = u32::try_from(self.tree.len()).unwrap_or(u32::MAX);
        let textures = UiTextures::new(
            self.text.atlas_pages(),
            self.images.entries(),
            self.images.removed(),
        );
        Ok(
            UiOutput::new(&self.mesh, self.consumed, &self.requests, &self.report)
                .with_textures(textures),
        )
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

    pub(crate) fn warn_node(
        &mut self,
        node: NodeId,
        kind: WarningKind,
        location: Option<SourceLocation>,
    ) {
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
            (_, Payload::Focus(focus)) => {
                let n = self.list(node).map_or(0, |l| l.entries.len());
                for index in 0..u32::try_from(n).unwrap_or(u32::MAX) {
                    self.run_with(
                        node,
                        index,
                        &UiEvent::Focus(*focus),
                        Phase::Target,
                        focus.user,
                    );
                }
            }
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
        self.run_with(node, index, event, Phase::Direct, UserId::PRIMARY);
    }

    /// Runs a handler for an event in a phase; returns whether it stopped propagation.
    pub(crate) fn run_with(
        &mut self,
        node: NodeId,
        index: u32,
        event: &UiEvent<'_>,
        phase: Phase,
        user: UserId,
    ) -> bool {
        let Some(entry) = self.entry_mut(node, index) else {
            return false;
        };
        if entry.quarantined {
            return false;
        }
        let Some(mut behavior) = entry.behavior.take() else {
            return false;
        };
        let (name, location) = (entry.name, entry.location);
        let counters = self.report.counters_mut();
        counters.handlers_run = counters.handlers_run.saturating_add(1);

        self.stage.ops.clear();
        self.stage.reserved.clear();
        self.stage.error = None;
        self.stage.stopped = false;
        let focused = self
            .users
            .get(usize::from(user.get()))
            .and_then(|u| u.focus);
        let result = {
            let mut cx = Cx {
                tree: &mut self.tree,
                stage: &mut self.stage,
                node,
                behavior: index,
                time: self.time,
                dt: self.dt,
                frame: self.frame,
                nodes: &self.nodes,
                phase,
                user,
                focused,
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
        let stopped = core::mem::take(&mut self.stage.stopped);
        if let Some(kind) = failure {
            if let Some(entry) = self.entry_mut(node, index) {
                entry.quarantined = true;
            }
            let counters = self.report.counters_mut();
            counters.handlers_failed = counters.handlers_failed.saturating_add(1);
            self.warn_node(node, kind, Some(location));
            return false;
        }
        stopped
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
        self.stage.stopped = false;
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
                Op::SetText(target, text) => {
                    let _ = self.set_text(target, text);
                }
                Op::SetState(target, flags, on) => {
                    if self.tree.contains(target) {
                        self.set_state_flags(target, flags, on);
                    }
                }
                Op::Selection(target, selection) => {
                    let _ = self.set_text_selection(target, selection);
                }
                Op::Focus {
                    node: target,
                    user,
                    visible,
                } => self.set_focus(user, target, visible),
                Op::Capture { node: target, user } => {
                    if let Some(u) = self.user_mut(user) {
                        u.capture = target;
                    }
                }
                Op::Scroll(target, offset) => self.apply_scroll_offset(target, offset),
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
            Op::RequestFrame { .. }
            | Op::Request(_)
            | Op::SetText(..)
            | Op::SetState(..)
            | Op::Selection(..)
            | Op::Focus { .. }
            | Op::Capture { .. }
            | Op::Scroll(..) => Ok(()),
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
            self.reactive.dispose_owner(node);
            // Node data: its painted area is damaged, its immediate key forgotten, and no user
            // keeps hovering, pressing or focusing it.
            if let Some(d) = self.nodes.get_mut(node) {
                d.owner = None;
                d.content = crate::nodes::Content::None;
                d.text_layout = None;
                d.rules = None;
                if !d.bounds.is_empty() && self.removed_bounds.try_reserve(1).is_ok() {
                    self.removed_bounds.push(d.bounds);
                }
                if let Some(key) = d.im_key.take() {
                    self.im.forget(key, node);
                }
            }
            for u in &mut self.users {
                if u.hover == Some(node) {
                    u.hover = None;
                }
                if u.capture == Some(node) {
                    u.capture = None;
                }
                if u.press.is_some_and(|p| p.node == node) {
                    u.press = None;
                }
                if u.focus == Some(node) {
                    u.focus = None;
                    u.focus_visible = false;
                }
            }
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
