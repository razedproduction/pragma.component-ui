//! The error type of the UI.

use pragma_core::base::BaseError;

use crate::id::UiId;
use crate::key::{KeyPath, NodeKey};

/// Every failure of the UI.
///
/// Nothing in the UI panics: a failure is a value of this type, returned from the call that
/// observed it, or a degradation recorded in the frame report (DECISIONS.md #30). The enum is
/// `#[non_exhaustive]`: it gains variants as style sheets, fonts and layout land (roadmap
/// M2–M4), so match it with a wildcard arm.
///
/// ```
/// use pragma_ui_core::UiError;
/// use pragma_ui_core::id::{IdAllocator, NodeId};
///
/// fn stale() -> Result<(), UiError> {
///     let mut ids = IdAllocator::<NodeId>::new();
///     let id = ids.allocate()?;
///     ids.free(id)?;
///     ids.free(id)?; // the second free names a stale id
///     Ok(())
/// }
/// let error = stale().unwrap_err();
/// assert!(error.is_stale_id());
/// assert!(!error.is_out_of_memory());
/// assert_eq!(error.to_string(), "stale or unknown NodeId (index 0, generation 0)");
/// match error {
///     UiError::StaleId { kind, .. } => assert_eq!(kind, "NodeId"),
///     _ => {}
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum UiError {
    /// A primitive of pragma_core failed.
    #[error(transparent)]
    Base(#[from] BaseError),

    /// An id names something that no longer exists (a despawned node) or never existed.
    #[error("stale or unknown {kind} (index {index}, generation {generation})")]
    #[non_exhaustive]
    StaleId {
        /// The id type, such as `"NodeId"`.
        kind: &'static str,
        /// The slot index of the id.
        index: u32,
        /// The generation of the id.
        generation: u32,
    },

    /// An allocation failed (`try_reserve`). The operation was not applied and the UI stays
    /// usable (DECISIONS.md #30, #40).
    #[error("out of memory growing {what}")]
    #[non_exhaustive]
    OutOfMemory {
        /// What was growing.
        what: &'static str,
    },

    /// An index space or a hard limit is exhausted.
    #[error("{what}: capacity of {limit} exhausted")]
    #[non_exhaustive]
    CapacityExhausted {
        /// What ran out.
        what: &'static str,
        /// The limit.
        limit: u32,
    },

    /// The tree would exceed `UiLimits::max_nodes`.
    #[error("too many nodes: the limit is {limit}")]
    #[non_exhaustive]
    TooManyNodes {
        /// The limit from the settings.
        limit: u32,
    },

    /// A node would be deeper than `UiLimits::max_depth`.
    #[error("tree too deep: the limit is {limit}")]
    #[non_exhaustive]
    TooDeep {
        /// The limit from the settings.
        limit: u32,
    },

    /// A sibling already has this key; keys are unique among siblings (DECISIONS.md #37).
    #[error("duplicate key `{key}` among siblings")]
    #[non_exhaustive]
    DuplicateKey {
        /// The key.
        key: NodeKey,
    },

    /// A key or a key path is malformed.
    #[error("invalid key: {reason}")]
    #[non_exhaustive]
    InvalidKey {
        /// What is wrong.
        reason: &'static str,
    },

    /// No node is at this key path.
    #[error("no node at key path `{path}`")]
    #[non_exhaustive]
    PathNotFound {
        /// The path.
        path: KeyPath,
    },

    /// A command named a local id that its buffer did not create before that command.
    #[error("unknown local id {local}")]
    #[non_exhaustive]
    UnknownLocalId {
        /// The local id.
        local: u32,
    },

    /// A command of a buffer failed; the buffer was not applied at all.
    #[error("command {index} of the buffer failed: {error}")]
    #[non_exhaustive]
    CommandFailed {
        /// The index of the command in its buffer.
        index: usize,
        /// Why it failed.
        error: Box<UiError>,
    },

    /// Data handed to the UI was rejected: a font that does not parse, an image whose pixels
    /// do not match its size.
    #[error("invalid {what}: {reason}")]
    #[non_exhaustive]
    InvalidData {
        /// What was rejected.
        what: &'static str,
        /// Why.
        reason: &'static str,
    },

    /// A structural change that would break the tree (a node moved into its own subtree, a
    /// root given a sibling position).
    #[error("invalid tree operation: {reason}")]
    #[non_exhaustive]
    InvalidOperation {
        /// What is wrong.
        reason: &'static str,
    },
}

impl UiError {
    /// The error for a stale id.
    #[must_use]
    pub fn stale<I: UiId>(id: I) -> Self {
        Self::StaleId {
            kind: I::KIND,
            index: id.index(),
            generation: id.generation(),
        }
    }

    /// The error for a failed allocation of `what`; for crates growing their own tables.
    #[must_use]
    pub const fn out_of_memory(what: &'static str) -> Self {
        Self::OutOfMemory { what }
    }

    /// The error for an exhausted capacity of `what`.
    #[must_use]
    pub const fn capacity_exhausted(what: &'static str, limit: u32) -> Self {
        Self::CapacityExhausted { what, limit }
    }

    /// The error for an operation that would break an invariant.
    #[must_use]
    pub const fn invalid_operation(reason: &'static str) -> Self {
        Self::InvalidOperation { reason }
    }

    /// [`UiError::InvalidData`].
    #[must_use]
    pub const fn invalid_data(what: &'static str, reason: &'static str) -> Self {
        Self::InvalidData { what, reason }
    }

    /// Whether an allocation failed. The UI stays usable: the operation that needed the memory
    /// is not applied (DECISIONS.md #30).
    #[must_use]
    pub fn is_out_of_memory(&self) -> bool {
        matches!(
            self,
            Self::OutOfMemory { .. } | Self::Base(BaseError::OutOfMemory { .. })
        )
    }

    /// Whether an id named something that no longer exists (a removed node, signal or asset).
    #[must_use]
    pub fn is_stale_id(&self) -> bool {
        matches!(
            self,
            Self::StaleId { .. } | Self::Base(BaseError::StaleHandle { .. })
        )
    }
}
