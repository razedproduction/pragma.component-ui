//! `UiSettings`: one value with everything that configures a `Ui` (DECISIONS.md #35).

use crate::core::limits::UiLimits;
use crate::layout::ScaleMode;
use crate::text::TextSettings;

/// The settings of a `Ui`: one value, validated and applied atomically. Text thresholds,
/// accessibility and more budgets join in their milestones, so it is built with methods
/// (DECISIONS.md #55).
///
/// ```
/// use pragma_ui_runtime::UiSettings;
/// use pragma_ui_runtime::core::limits::UiLimits;
/// use pragma_ui_runtime::layout::ScaleMode;
///
/// let settings = UiSettings::default()
///     .with_limits(UiLimits::default().with_max_nodes(10_000))
///     .with_scale_mode(ScaleMode::Constant { scale: 1.25 });
/// assert_eq!(settings.limits.max_nodes, 10_000);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct UiSettings {
    /// Hard limits on the tree and on per-frame work.
    pub limits: UiLimits,
    /// How logical pixels map to physical pixels on top of the display scale (DECISIONS.md #22).
    pub scale_mode: ScaleMode,
    /// Text budgets: shape cache, atlas pages, glyphs rasterized per frame (DECISIONS.md #40, #41).
    pub text: TextSettings,
    /// The largest distance in physical pixels between a rounded corner and its polygon.
    pub tessellation_tolerance: f32,
    /// The longest time between two clicks of a double click, in seconds.
    pub double_click_time: f64,
    /// How far a pressed pointer moves, in logical pixels, before it drags.
    pub drag_threshold: f32,
    /// Logical pixels scrolled per wheel line.
    pub wheel_line: f32,
    /// Whether the bundled font is added by `Ui::new` (feature `bundled-font`).
    pub bundled_font: bool,
    /// Maximum reactive settle passes in one frame.
    pub reactive_settle_limit: usize,
    /// Whether frame and stage profiling spans are emitted through `tracing`.
    pub profiling: bool,
    /// Maximum mount/work units processed by paint and tessellation in one frame.
    pub mount_units_per_frame: u32,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            limits: UiLimits::default(),
            scale_mode: ScaleMode::default(),
            text: TextSettings::default(),
            tessellation_tolerance: 0.25,
            double_click_time: 0.4,
            drag_threshold: 4.0,
            wheel_line: 40.0,
            bundled_font: true,
            reactive_settle_limit: 64,
            profiling: false,
            mount_units_per_frame: 1024,
        }
    }
}

impl UiSettings {
    /// Sets [`limits`](Self::limits).
    #[must_use]
    pub const fn with_limits(mut self, limits: UiLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets [`scale_mode`](Self::scale_mode).
    #[must_use]
    pub const fn with_scale_mode(mut self, scale_mode: ScaleMode) -> Self {
        self.scale_mode = scale_mode;
        self
    }

    /// Sets [`text`](Self::text).
    #[must_use]
    pub const fn with_text(mut self, text: TextSettings) -> Self {
        self.text = text;
        self
    }

    /// Sets [`bundled_font`](Self::bundled_font).
    #[must_use]
    pub const fn with_bundled_font(mut self, on: bool) -> Self {
        self.bundled_font = on;
        self
    }

    /// Sets [`double_click_time`](Self::double_click_time).
    #[must_use]
    pub const fn with_double_click_time(mut self, seconds: f64) -> Self {
        self.double_click_time = seconds;
        self
    }

    /// Sets [`drag_threshold`](Self::drag_threshold).
    #[must_use]
    pub const fn with_drag_threshold(mut self, px: f32) -> Self {
        self.drag_threshold = px;
        self
    }

    /// Sets [`reactive_settle_limit`](Self::reactive_settle_limit).
    #[must_use]
    pub const fn with_reactive_settle_limit(mut self, limit: usize) -> Self {
        self.reactive_settle_limit = limit;
        self
    }

    /// Enables or disables frame and stage `tracing` spans.
    #[must_use]
    pub const fn with_profiling(mut self, enabled: bool) -> Self {
        self.profiling = enabled;
        self
    }

    /// Sets [`mount_units_per_frame`](Self::mount_units_per_frame).
    #[must_use]
    pub const fn with_mount_units_per_frame(mut self, units: u32) -> Self {
        self.mount_units_per_frame = units;
        self
    }
}
