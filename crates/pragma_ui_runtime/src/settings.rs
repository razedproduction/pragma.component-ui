//! `UiSettings`: one value with everything that configures a `Ui` (DECISIONS.md #35).

use crate::core::limits::UiLimits;

/// The settings of a `Ui`: one value, validated and applied atomically. Scale modes, text
/// thresholds, budgets, accessibility and gesture timings join in their milestones, so it is
/// built with methods (DECISIONS.md #55).
///
/// ```
/// use pragma_ui_runtime::UiSettings;
/// use pragma_ui_runtime::core::limits::UiLimits;
///
/// let settings = UiSettings::default().with_limits(UiLimits::default().with_max_nodes(10_000));
/// assert_eq!(settings.limits.max_nodes, 10_000);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiSettings {
    /// Hard limits on the tree and on per-frame work.
    pub limits: UiLimits,
}

impl UiSettings {
    /// Sets [`limits`](Self::limits).
    #[must_use]
    pub const fn with_limits(mut self, limits: UiLimits) -> Self {
        self.limits = limits;
        self
    }
}
