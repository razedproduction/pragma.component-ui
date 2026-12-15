//! The bridge's errors.

use pragma_renderer::core::AssetError;
use pragma_renderer::d2::UiError;

/// Why [`UiBridge::update`](crate::UiBridge::update) failed. Commands recorded before the failure
/// stay recorded; the bridge's state matches them, so the next update continues correctly.
///
/// ```
/// use pragma_ui_renderer::BridgeError;
/// use pragma_renderer::d2::UiError;
///
/// let e = BridgeError::from(UiError::NotFinite("positions"));
/// assert_eq!(e.to_string(), "the UI frame is invalid: positions contains a value that is not finite");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BridgeError {
    /// The mesh did not form a valid renderer frame (a value that is not finite, an index out of
    /// range). The layer keeps its previous frame.
    #[error("the UI frame is invalid: {0}")]
    Frame(#[from] UiError),
    /// A texture page's pixels did not form a renderer image.
    #[error("a UI texture page is invalid: {0}")]
    Image(#[from] AssetError),
}
