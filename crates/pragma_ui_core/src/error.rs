//! The error type of the UI.

use pragma_core::base::BaseError;

/// Every failure of the UI.
///
/// Nothing in the UI panics: a failure is a value of this type, returned from the call that
/// observed it, or a degradation recorded in the frame report (DECISIONS.md #30). The enum is
/// `#[non_exhaustive]`: it gains variants as the tree, style sheets, fonts and layout land
/// (roadmap M1–M4), so match it with a wildcard arm.
///
/// ```
/// use pragma_ui_core::UiError;
/// use pragma_ui_core::pragma_core::base::{BaseError, HandlePool};
///
/// // Errors of pragma_core's handle pools (the UI's ids live in them) convert with `?`.
/// fn stale() -> Result<(), UiError> {
///     let mut pool = HandlePool::new();
///     let id = pool.insert("node")?;
///     pool.remove(id)?;
///     pool.remove(id)?; // the second removal names a stale id
///     Ok(())
/// }
/// let error = stale().unwrap_err();
/// assert!(error.is_stale_id());
/// assert!(!error.is_out_of_memory());
/// match error {
///     UiError::Base(_) => {}
///     _ => {}
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum UiError {
    /// A primitive of pragma_core failed: a stale id, an exhausted pool, out of memory.
    #[error(transparent)]
    Base(#[from] BaseError),
}

impl UiError {
    /// Whether an allocation failed. The UI stays usable: the operation that needed the memory
    /// is not applied (DECISIONS.md #30).
    #[must_use]
    pub fn is_out_of_memory(&self) -> bool {
        matches!(self, Self::Base(BaseError::OutOfMemory { .. }))
    }

    /// Whether an id named something that no longer exists (a removed node, signal or asset).
    #[must_use]
    pub fn is_stale_id(&self) -> bool {
        matches!(self, Self::Base(BaseError::StaleHandle { .. }))
    }
}
