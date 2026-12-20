//! What a frame did: counters and warnings (`docs/architecture.md` §18, §19, DECISIONS.md #30,
//! #35, #50).
//!
//! Failures that should not stop the game are **degradations**: the frame goes on and records a
//! [`UiWarning`] with a stable [`WarningCode`], the node it concerns (its id and key path) and a
//! source location. A frame keeps at most `UiLimits::max_warnings_per_frame` distinct warnings —
//! repeats of the same code on the same node are counted, not stored — so a broken handler
//! called every frame cannot flood memory.

use core::fmt;
use core::panic::Location;

use crate::UiError;
use crate::hash::StableHasher;
use crate::id::{NodeId, UiId};
use crate::key::KeyPath;

/// The stable code of a warning, `UI0001` and up. Codes never change meaning, so tests can
/// assert on them and telemetry can aggregate them.
///
/// ```
/// use pragma_ui_core::report::WarningCode;
///
/// assert_eq!(WarningCode::HANDLER_PANICKED.to_string(), "UI0001");
/// assert_eq!(WarningCode::HANDLER_PANICKED.number(), 1);
/// assert_eq!(WarningCode::STYLE_DECLARATION_INVALID.to_string(), "UI0008");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WarningCode(u16);

impl WarningCode {
    /// A behavior's handler panicked; its changes were discarded and it was quarantined.
    pub const HANDLER_PANICKED: Self = Self(1);
    /// A behavior's handler returned an error; its changes were discarded and it was
    /// quarantined.
    pub const HANDLER_FAILED: Self = Self(2);
    /// A handler's staged changes were invalid when committed (a duplicate key, a stale id);
    /// none of them were applied and the behavior was quarantined.
    pub const COMMIT_REJECTED: Self = Self(3);
    /// A submitted command buffer failed; none of its commands were applied.
    pub const COMMANDS_REJECTED: Self = Self(4);
    /// More events than `UiLimits::max_events_per_frame` were pending; the rest wait for the
    /// next frame.
    pub const EVENT_BUDGET_EXCEEDED: Self = Self(5);
    /// Dropping a behavior (with its node) panicked.
    pub const DROP_PANICKED: Self = Self(6);
    /// The frame's input had non-finite or out-of-range values; they were replaced.
    pub const INPUT_SANITIZED: Self = Self(7);
    /// A PSS declaration could not be applied to the typed style.
    pub const STYLE_DECLARATION_INVALID: Self = Self(8);
    /// The reactive graph exceeded its bounded settle limit.
    pub const REACTIVE_SETTLE_LIMIT: Self = Self(9);

    /// The number of the code.
    #[must_use]
    pub const fn number(self) -> u16 {
        self.0
    }
}

impl fmt::Display for WarningCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "UI{:04}", self.0)
    }
}

/// Where a warning comes from.
///
/// ```
/// use pragma_ui_core::report::SourceLocation;
///
/// let here = SourceLocation::caller();
/// assert!(here.to_string().contains(".rs:"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SourceLocation {
    /// A place in Rust code, such as the call that attached a behavior.
    Code {
        /// The file.
        file: &'static str,
        /// The line.
        line: u32,
        /// The column.
        column: u32,
    },
}

impl SourceLocation {
    /// The location of the caller (through `#[track_caller]` chains).
    #[must_use]
    #[track_caller]
    pub fn caller() -> Self {
        Self::from(Location::caller())
    }
}

impl From<&'static Location<'static>> for SourceLocation {
    fn from(l: &'static Location<'static>) -> Self {
        Self::Code {
            file: l.file(),
            line: l.line(),
            column: l.column(),
        }
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code { file, line, column } => write!(f, "{file}:{line}:{column}"),
        }
    }
}

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WarningKind {
    /// [`WarningCode::HANDLER_PANICKED`].
    HandlerPanicked {
        /// The behavior's name.
        behavior: &'static str,
        /// The panic message.
        message: String,
    },
    /// [`WarningCode::HANDLER_FAILED`].
    HandlerFailed {
        /// The behavior's name.
        behavior: &'static str,
        /// The error message.
        message: String,
    },
    /// [`WarningCode::COMMIT_REJECTED`].
    CommitRejected {
        /// The behavior's name.
        behavior: &'static str,
        /// Why the commit failed.
        error: UiError,
    },
    /// [`WarningCode::COMMANDS_REJECTED`].
    CommandsRejected {
        /// Why the buffer failed.
        error: UiError,
    },
    /// [`WarningCode::EVENT_BUDGET_EXCEEDED`].
    EventBudgetExceeded {
        /// How many events wait for the next frame.
        deferred: u32,
    },
    /// [`WarningCode::DROP_PANICKED`].
    DropPanicked {
        /// The behavior's name.
        behavior: &'static str,
        /// The panic message.
        message: String,
    },
    /// [`WarningCode::INPUT_SANITIZED`].
    InputSanitized {
        /// The fields that were replaced.
        fields: Vec<&'static str>,
    },
    /// A PSS declaration was unsupported or had an invalid value; its source location is in PSS
    /// line and column coordinates.
    StyleDeclarationInvalid {
        /// The property name.
        property: String,
        /// The source value.
        value: String,
        /// One-based line in the stylesheet.
        line: usize,
        /// One-based column in the stylesheet.
        column: usize,
    },
    /// [`WarningCode::REACTIVE_SETTLE_LIMIT`].
    ReactiveSettleLimit {
        /// The signal whose value was still pending when the limit was reached.
        signal: crate::id::SignalId,
        /// The configured number of settle passes.
        limit: usize,
    },
}

impl WarningKind {
    /// The stable code.
    #[must_use]
    pub const fn code(&self) -> WarningCode {
        match self {
            Self::HandlerPanicked { .. } => WarningCode::HANDLER_PANICKED,
            Self::HandlerFailed { .. } => WarningCode::HANDLER_FAILED,
            Self::CommitRejected { .. } => WarningCode::COMMIT_REJECTED,
            Self::CommandsRejected { .. } => WarningCode::COMMANDS_REJECTED,
            Self::EventBudgetExceeded { .. } => WarningCode::EVENT_BUDGET_EXCEEDED,
            Self::DropPanicked { .. } => WarningCode::DROP_PANICKED,
            Self::InputSanitized { .. } => WarningCode::INPUT_SANITIZED,
            Self::StyleDeclarationInvalid { .. } => WarningCode::STYLE_DECLARATION_INVALID,
            Self::ReactiveSettleLimit { .. } => WarningCode::REACTIVE_SETTLE_LIMIT,
        }
    }
}

impl fmt::Display for WarningKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HandlerPanicked { behavior, message } => {
                write!(f, "behavior `{behavior}` panicked: {message}")
            }
            Self::HandlerFailed { behavior, message } => {
                write!(f, "behavior `{behavior}` failed: {message}")
            }
            Self::CommitRejected { behavior, error } => {
                write!(f, "changes of behavior `{behavior}` rejected: {error}")
            }
            Self::CommandsRejected { error } => write!(f, "command buffer rejected: {error}"),
            Self::EventBudgetExceeded { deferred } => {
                write!(f, "event budget exceeded: {deferred} events deferred")
            }
            Self::DropPanicked { behavior, message } => {
                write!(f, "dropping behavior `{behavior}` panicked: {message}")
            }
            Self::InputSanitized { fields } => {
                write!(f, "input sanitized: {}", fields.join(", "))
            }
            Self::StyleDeclarationInvalid {
                property,
                value,
                line,
                column,
            } => write!(
                f,
                "invalid PSS declaration `{property}: {value}` at {line}:{column}"
            ),
            Self::ReactiveSettleLimit { signal, limit } => write!(
                f,
                "reactive settle limit exceeded: signal {signal} after {limit} passes"
            ),
        }
    }
}

/// A degradation recorded in the report (DECISIONS.md #50).
///
/// ```
/// use pragma_ui_core::id::{NodeId, UiId};
/// use pragma_ui_core::key::KeyPath;
/// use pragma_ui_core::report::{SourceLocation, UiWarning, WarningCode, WarningKind};
///
/// let w = UiWarning::new(WarningKind::HandlerFailed { behavior: "Pressable", message: "no".into() })
///     .with_node(NodeId::from_parts(3, 0), Some(KeyPath::parse("menu/play")?))
///     .with_location(SourceLocation::caller());
/// assert_eq!(w.code(), WarningCode::HANDLER_FAILED);
/// assert!(w.to_string().starts_with("UI0002 at menu/play: behavior `Pressable` failed: no"));
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiWarning {
    /// What went wrong.
    pub kind: WarningKind,
    /// The node it concerns.
    pub node: Option<NodeId>,
    /// The node's key path, if the node and its ancestors have keys.
    pub path: Option<KeyPath>,
    /// Where in code or data it comes from.
    pub location: Option<SourceLocation>,
    /// How many more times the same code was recorded for the same node in this frame.
    pub repeats: u32,
}

impl UiWarning {
    /// A warning about nothing in particular.
    #[must_use]
    pub const fn new(kind: WarningKind) -> Self {
        Self {
            kind,
            node: None,
            path: None,
            location: None,
            repeats: 0,
        }
    }

    /// The warning about a node.
    #[must_use]
    pub fn with_node(mut self, node: NodeId, path: Option<KeyPath>) -> Self {
        self.node = Some(node);
        self.path = path;
        self
    }

    /// The warning with a source location.
    #[must_use]
    pub const fn with_location(mut self, location: SourceLocation) -> Self {
        self.location = Some(location);
        self
    }

    /// The stable code.
    #[must_use]
    pub const fn code(&self) -> WarningCode {
        self.kind.code()
    }
}

impl fmt::Display for UiWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code())?;
        match (&self.path, self.node) {
            (Some(path), _) => write!(f, " at {path}")?,
            (None, Some(node)) => write!(f, " at {node}")?,
            (None, None) => {}
        }
        write!(f, ": {}", self.kind)?;
        if let Some(location) = &self.location {
            write!(f, " ({location})")?;
        }
        if self.repeats > 0 {
            write!(f, " (+{} repeats)", self.repeats)?;
        }
        Ok(())
    }
}

/// Counters of one frame (DECISIONS.md #35).
///
/// ```
/// use pragma_ui_core::report::FrameCounters;
///
/// let c = FrameCounters::default();
/// assert_eq!(c.nodes, 0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FrameCounters {
    /// Nodes in the tree after the frame.
    pub nodes: u32,
    /// Command buffers applied at stage 1.
    pub command_buffers: u32,
    /// Input events received.
    pub input_events: u32,
    /// Events delivered to behaviors.
    pub events_delivered: u32,
    /// Handler calls (behaviors run).
    pub handlers_run: u32,
    /// Handlers that panicked or failed, and commits that were rejected.
    pub handlers_failed: u32,
    /// Nodes spawned.
    pub nodes_spawned: u32,
    /// Nodes despawned (counting subtrees).
    pub nodes_despawned: u32,
    /// Nodes visited by the style stage.
    pub styled: u32,
    /// Nodes visited by the layout stage.
    pub laid_out: u32,
    /// Nodes visited by the animation stage.
    pub animated: u32,
    /// Nodes visited by the paint stage.
    pub painted: u32,
    /// Text measurements made by layout (cache misses).
    pub measured: u32,
    /// Nodes whose draw lists were tessellated.
    pub tessellated: u32,
    /// Batches in the mesh.
    pub batches: u32,
    /// Vertices in the mesh.
    pub vertices: u32,
    /// Paragraphs shaped (shape cache misses).
    pub shaped: u32,
    /// Glyphs rasterized into the atlas.
    pub glyphs_rasterized: u32,
    /// Glyphs deferred to a later frame by the atlas budgets (DECISIONS.md #41).
    pub glyphs_deferred: u32,
    /// Input events dispatched to behaviors (handler runs for input).
    pub input_dispatched: u32,
    /// Nodes mounted or paint/tessellated within the frame's mount budget.
    pub mounted: u32,
    /// Nodes left for progressive mounting on a later frame.
    pub mounts_deferred: u32,
}

impl FrameCounters {
    fn hash_into(&self, h: &mut StableHasher) {
        for v in [
            self.nodes,
            self.command_buffers,
            self.input_events,
            self.events_delivered,
            self.handlers_run,
            self.handlers_failed,
            self.nodes_spawned,
            self.nodes_despawned,
            self.styled,
            self.laid_out,
            self.animated,
            self.painted,
            self.measured,
            self.tessellated,
            self.batches,
            self.vertices,
            self.shaped,
            self.glyphs_rasterized,
            self.glyphs_deferred,
            self.input_dispatched,
            self.mounted,
            self.mounts_deferred,
        ] {
            h.write_u32(v);
        }
    }
}

/// The report of a frame: its number and time, counters, warnings.
///
/// ```
/// use pragma_ui_core::report::{UiReport, UiWarning, WarningCode, WarningKind};
///
/// let mut report = UiReport::new();
/// report.begin_frame(1, 0.016);
/// let w = UiWarning::new(WarningKind::EventBudgetExceeded { deferred: 3 });
/// report.push_warning(w.clone(), 8);
/// report.push_warning(w, 8); // a repeat: counted, not stored again
/// assert_eq!(report.warnings().len(), 1);
/// assert_eq!(report.warnings()[0].repeats, 1);
/// assert_eq!(report.count(WarningCode::EVENT_BUDGET_EXCEEDED), 2);
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiReport {
    frame: u64,
    time: f64,
    idle: bool,
    counters: FrameCounters,
    warnings: Vec<UiWarning>,
    dropped: u32,
}

impl UiReport {
    /// An empty report.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            frame: 0,
            time: 0.0,
            idle: false,
            counters: FrameCounters {
                nodes: 0,
                command_buffers: 0,
                input_events: 0,
                events_delivered: 0,
                handlers_run: 0,
                handlers_failed: 0,
                nodes_spawned: 0,
                nodes_despawned: 0,
                styled: 0,
                laid_out: 0,
                animated: 0,
                painted: 0,
                measured: 0,
                tessellated: 0,
                batches: 0,
                vertices: 0,
                shaped: 0,
                glyphs_rasterized: 0,
                glyphs_deferred: 0,
                input_dispatched: 0,
                mounted: 0,
                mounts_deferred: 0,
            },
            warnings: Vec::new(),
            dropped: 0,
        }
    }

    /// Starts the report of a new frame: counters and warnings are cleared, the memory kept.
    pub fn begin_frame(&mut self, frame: u64, time: f64) {
        self.frame = frame;
        self.time = time;
        self.idle = false;
        self.counters = FrameCounters::default();
        self.warnings.clear();
        self.dropped = 0;
    }

    /// The frame number, from 1.
    #[must_use]
    pub const fn frame(&self) -> u64 {
        self.frame
    }

    /// The frame's time from its input.
    #[must_use]
    pub const fn time(&self) -> f64 {
        self.time
    }

    /// Whether the frame had nothing to do (no commands, events or dirty nodes).
    #[must_use]
    pub const fn is_idle(&self) -> bool {
        self.idle
    }

    /// Marks the frame idle or not.
    pub fn set_idle(&mut self, idle: bool) {
        self.idle = idle;
    }

    /// The counters.
    #[must_use]
    pub const fn counters(&self) -> &FrameCounters {
        &self.counters
    }

    /// The counters, for the frame to update.
    pub fn counters_mut(&mut self) -> &mut FrameCounters {
        &mut self.counters
    }

    /// The frame's distinct warnings, in the order they first occurred.
    #[must_use]
    pub fn warnings(&self) -> &[UiWarning] {
        &self.warnings
    }

    /// Whether the frame recorded any warning.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty() || self.dropped > 0
    }

    /// Warnings not stored because the frame's limit was reached.
    #[must_use]
    pub const fn dropped_warnings(&self) -> u32 {
        self.dropped
    }

    /// How many times `code` was recorded in this frame, repeats included (dropped ones are not
    /// counted by code).
    #[must_use]
    pub fn count(&self, code: WarningCode) -> u32 {
        self.warnings
            .iter()
            .filter(|w| w.code() == code)
            .fold(0_u32, |n, w| n.saturating_add(w.repeats).saturating_add(1))
    }

    /// Records a warning: a repeat of a stored warning's code and node is counted on it;
    /// beyond `max` distinct warnings, it is only counted as dropped.
    pub fn push_warning(&mut self, warning: UiWarning, max: u32) {
        if let Some(w) = self
            .warnings
            .iter_mut()
            .find(|w| w.code() == warning.code() && w.node == warning.node)
        {
            w.repeats = w.repeats.saturating_add(1);
            return;
        }
        let full = u32::try_from(self.warnings.len()).unwrap_or(u32::MAX) >= max;
        if full || self.warnings.try_reserve(1).is_err() {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        self.warnings.push(warning);
    }

    /// A stable hash of the frame number, counters and warning codes and nodes, equal on every
    /// platform and worker count (DECISIONS.md #31).
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        let mut h = StableHasher::new();
        h.write_u64(self.frame);
        h.write_f64(self.time);
        h.write_u8(u8::from(self.idle));
        self.counters.hash_into(&mut h);
        h.write_u64(u64::try_from(self.warnings.len()).unwrap_or(u64::MAX));
        for w in &self.warnings {
            h.write_u32(u32::from(w.code().number()));
            h.write_u64(w.node.map_or(u64::MAX, UiId::to_bits));
            h.write_u32(w.repeats);
        }
        h.write_u32(self.dropped);
        h.finish()
    }
}
