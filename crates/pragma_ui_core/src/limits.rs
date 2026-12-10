//! Hard limits on the structure of a UI (DECISIONS.md #30, #40).

/// Hard limits on the tree and on per-frame work, part of the UI's settings.
///
/// Exceeding a structural limit is an error for the operation that would exceed it (the existing
/// UI stays); exceeding a per-frame limit defers the rest of the work to the next frame and
/// records a warning.
///
/// ```
/// use pragma_ui_core::limits::UiLimits;
///
/// let limits = UiLimits::default().with_max_nodes(50_000).with_max_depth(64);
/// assert_eq!(limits.max_nodes, 50_000);
/// assert_eq!(limits.max_depth, 64);
/// assert_eq!(UiLimits::default().max_events_per_frame, 4096);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct UiLimits {
    /// The maximum number of nodes, counting ids handed out by transactions not yet committed.
    pub max_nodes: u32,
    /// The maximum number of levels: a root is at depth 0, its children at depth 1, and no node
    /// may be at depth `max_depth` or more.
    pub max_depth: u32,
    /// The maximum number of events delivered to behaviors in one frame; the rest wait for the
    /// next frame (a guard against handlers that keep sending each other events).
    pub max_events_per_frame: u32,
    /// The maximum number of distinct warnings kept in one frame's report; further ones are only
    /// counted.
    pub max_warnings_per_frame: u32,
}

impl Default for UiLimits {
    fn default() -> Self {
        Self {
            max_nodes: 1 << 20,
            max_depth: 256,
            max_events_per_frame: 4096,
            max_warnings_per_frame: 64,
        }
    }
}

impl UiLimits {
    /// Sets [`max_nodes`](Self::max_nodes).
    #[must_use]
    pub const fn with_max_nodes(mut self, max_nodes: u32) -> Self {
        self.max_nodes = max_nodes;
        self
    }

    /// Sets [`max_depth`](Self::max_depth).
    #[must_use]
    pub const fn with_max_depth(mut self, max_depth: u32) -> Self {
        self.max_depth = max_depth;
        self
    }

    /// Sets [`max_events_per_frame`](Self::max_events_per_frame).
    #[must_use]
    pub const fn with_max_events_per_frame(mut self, max: u32) -> Self {
        self.max_events_per_frame = max;
        self
    }

    /// Sets [`max_warnings_per_frame`](Self::max_warnings_per_frame).
    #[must_use]
    pub const fn with_max_warnings_per_frame(mut self, max: u32) -> Self {
        self.max_warnings_per_frame = max;
        self
    }
}
