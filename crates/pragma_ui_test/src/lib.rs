//! A headless test harness for UIs built with the pragma UI (DECISIONS.md #51).
//!
//! **Status: editor slice U1.** [`UiTester`] owns a [`Ui`] and a one-worker pool (or N), steps
//! frames deterministically on a fixed time step, finds nodes by key path, sends them messages,
//! collects every warning, and dumps the tree as text for snapshot tests. Each frame's mesh and
//! report hashes are kept, so a test can check that a scenario gives the same frames on 1 and N
//! workers. Queries by role, text or selector, scripted pointer, keyboard, gamepad and IME input
//! per user, and assertions on focus, styles and boxes grow with their milestones (roadmap
//! M2–M5).
//!
//! Nothing here panics: failed expectations are [`TestError`]s, so a test returns
//! `Result<(), TestError>` and uses `?`.
//!
//! ```
//! use pragma_ui_test::UiTester;
//! use pragma_ui_test::pragma_ui_runtime::core::tree::NodeDesc;
//! use pragma_ui_test::pragma_ui_runtime::{Behavior, Cx, HandlerResult, UiEvent};
//!
//! struct Fragile;
//! impl Behavior for Fragile {
//!     fn name(&self) -> &'static str { "Fragile" }
//!     fn on_event(&mut self, _: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
//!         if event.message::<&str>() == Some(&"break") {
//!             panic!("broken");
//!         }
//!         Ok(())
//!     }
//! }
//!
//! let mut t = UiTester::new()?;
//! let menu = t.ui_mut().spawn(None, NodeDesc::element().with_key("menu"))?;
//! let play = t.ui_mut().spawn(Some(menu), NodeDesc::element().with_key("play"))?;
//! t.ui_mut().attach(play, Fragile)?;
//! t.step()?;
//! t.expect_no_warnings()?;
//! assert_eq!(t.dump(), "menu [element]\n  play [element] {Fragile}\n");
//!
//! t.send("menu/play", "break")?;
//! t.step()?;
//! let w = t.expect_warning(pragma_ui_test::pragma_ui_runtime::core::report::WarningCode::HANDLER_PANICKED)?;
//! assert_eq!(w.path.as_ref().map(ToString::to_string).as_deref(), Some("menu/play"));
//! assert_eq!(t.dump(), "menu [element]\n  play [element] {Fragile!}\n"); // `!`: quarantined
//! # Ok::<(), pragma_ui_test::TestError>(())
//! ```
#![forbid(unsafe_code)]

use core::any::Any;
use core::fmt::Write as _;

use pragma_ui_runtime::core::UiError;
use pragma_ui_runtime::core::commands::{ApplyReceipt, UiCommands};
use pragma_ui_runtime::core::geometry::{Rect, Size, Vec2};
use pragma_ui_runtime::core::hash::StableHasher;
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::InputEvent;
use pragma_ui_runtime::core::input::{
    Key, KeyEvent, Modifiers, PointerButton, PointerEvent, UserId, WheelDelta, WheelEvent,
};
use pragma_ui_runtime::core::output::OutputRequest;
use pragma_ui_runtime::core::report::{UiWarning, WarningCode};
use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
use pragma_ui_runtime::{Behavior, Im, Ui, UiInput, UiSettings};

/// The runtime this crate is built on.
pub use pragma_ui_runtime;

/// A failed expectation or operation in a test.
///
/// ```
/// use pragma_ui_test::{TestError, UiTester};
///
/// let t = UiTester::new()?;
/// assert!(matches!(t.find("nowhere"), Err(TestError::NotFound { .. })));
/// # Ok::<(), TestError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TestError {
    /// No node at this key path.
    #[error("no node at `{path}`")]
    #[non_exhaustive]
    NotFound {
        /// The key path.
        path: String,
    },
    /// The node has no behavior of the expected type.
    #[error("no behavior `{expected}` on `{path}`")]
    #[non_exhaustive]
    NoBehavior {
        /// The key path.
        path: String,
        /// The expected behavior type.
        expected: &'static str,
    },
    /// Warnings were recorded where none were expected.
    #[error("{count} unexpected warnings, the first: {first}")]
    #[non_exhaustive]
    UnexpectedWarnings {
        /// How many.
        count: usize,
        /// The first, formatted.
        first: String,
    },
    /// The node is not on screen (not laid out, hidden or despawned).
    #[error("node {node} is not on screen")]
    #[non_exhaustive]
    NotOnScreen {
        /// The node.
        node: String,
    },
    /// No warning with this code was recorded.
    #[error("no warning {code} was recorded")]
    #[non_exhaustive]
    MissingWarning {
        /// The code.
        code: WarningCode,
    },
    /// The UI returned an error.
    #[error(transparent)]
    Ui(#[from] UiError),
    /// The thread pool could not be created.
    #[error("thread pool: {message}")]
    #[non_exhaustive]
    Pool {
        /// The pool's error.
        message: String,
    },
}

/// How a [`UiTester`] runs its UI.
///
/// ```
/// use pragma_ui_test::{TesterConfig, UiTester};
/// use pragma_ui_test::pragma_ui_runtime::core::geometry::Size;
///
/// let config = TesterConfig::default().with_workers(4).with_viewport(Size::new(800.0, 600.0));
/// let t = UiTester::with_config(config)?;
/// assert_eq!(t.ui().frame_number(), 0);
/// # Ok::<(), pragma_ui_test::TestError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TesterConfig {
    /// The UI's settings.
    pub settings: UiSettings,
    /// Pool workers; results must not depend on it (DECISIONS.md #31).
    pub workers: usize,
    /// The viewport of every frame.
    pub viewport: Size,
    /// The time step in seconds; frame `n` has time `n × dt`.
    pub dt: f32,
}

impl Default for TesterConfig {
    fn default() -> Self {
        Self {
            settings: UiSettings::default(),
            workers: 1,
            viewport: Size::new(1280.0, 720.0),
            dt: 1.0 / 60.0,
        }
    }
}

impl TesterConfig {
    /// Sets [`settings`](Self::settings).
    #[must_use]
    pub fn with_settings(mut self, settings: UiSettings) -> Self {
        self.settings = settings;
        self
    }

    /// Sets [`workers`](Self::workers).
    #[must_use]
    pub const fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers;
        self
    }

    /// Sets [`viewport`](Self::viewport).
    #[must_use]
    pub const fn with_viewport(mut self, viewport: Size) -> Self {
        self.viewport = viewport;
        self
    }

    /// Sets [`dt`](Self::dt).
    #[must_use]
    pub const fn with_dt(mut self, dt: f32) -> Self {
        self.dt = dt;
        self
    }
}

/// What one step produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameSummary {
    /// The frame number.
    pub frame: u64,
    /// Whether the frame was idle.
    pub idle: bool,
    /// The mesh's content hash.
    pub mesh_hash: u64,
    /// The report's content hash.
    pub report_hash: u64,
    /// The number of distinct warnings in the frame.
    pub warnings: usize,
}

/// A headless, deterministic driver of a [`Ui`] for tests.
pub struct UiTester {
    ui: Ui,
    pool: ThreadPool,
    config: TesterConfig,
    input: Vec<InputEvent>,
    warnings: Vec<UiWarning>,
    frames: Vec<FrameSummary>,
}

impl core::fmt::Debug for UiTester {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("UiTester")
            .field("ui", &self.ui)
            .field("config", &self.config)
            .field("warnings", &self.warnings.len())
            .finish_non_exhaustive()
    }
}

impl UiTester {
    /// A tester with the default configuration: default settings, one worker, a 1280×720
    /// viewport, 60 frames per second.
    ///
    /// # Errors
    ///
    /// [`TestError::Pool`] or [`TestError::Ui`] if the pool or the UI cannot be created.
    pub fn new() -> Result<Self, TestError> {
        Self::with_config(TesterConfig::default())
    }

    /// A tester with a configuration.
    ///
    /// # Errors
    ///
    /// As [`new`](Self::new).
    pub fn with_config(config: TesterConfig) -> Result<Self, TestError> {
        let pool = ThreadPool::new(PoolConfig::default().with_workers(config.workers.max(1)))
            .map_err(|e| TestError::Pool {
                message: e.to_string(),
            })?;
        Ok(Self {
            ui: Ui::new(config.settings.clone())?,
            pool,
            config,
            input: Vec::new(),
            warnings: Vec::new(),
            frames: Vec::new(),
        })
    }

    /// The UI.
    #[must_use]
    pub fn ui(&self) -> &Ui {
        &self.ui
    }

    /// The UI, to build trees and attach behaviors.
    pub fn ui_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }

    /// The time the next frame will have.
    #[must_use]
    pub fn next_time(&self) -> f64 {
        f64::from(self.config.dt) * self.frames.len() as f64
    }

    /// Queues an input event for the next frame.
    pub fn push_input(&mut self, event: impl Into<InputEvent>) {
        self.input.push(event.into());
    }

    /// Runs one frame with the queued input, at time `frame index × dt`.
    ///
    /// # Errors
    ///
    /// [`TestError::Ui`] if the frame fails.
    pub fn step(&mut self) -> Result<FrameSummary, TestError> {
        self.step_impl(None::<fn(&mut Im<'_>)>)
    }

    /// Runs one frame with the queued input and an immediate-mode closure (stage 3 of the
    /// frame, after the input was dispatched).
    ///
    /// # Errors
    ///
    /// [`TestError::Ui`] if the frame fails.
    pub fn step_with(&mut self, f: impl FnOnce(&mut Im<'_>)) -> Result<FrameSummary, TestError> {
        self.step_impl(Some(f))
    }

    fn step_impl(
        &mut self,
        f: Option<impl FnOnce(&mut Im<'_>)>,
    ) -> Result<FrameSummary, TestError> {
        let time = self.next_time();
        let input = UiInput::new(time, self.config.viewport)
            .with_dt(self.config.dt)
            .with_events(&self.input);
        let output = match f {
            Some(f) => self.ui.frame_with(&self.pool, &input, f)?,
            None => self.ui.frame(&self.pool, &input)?,
        };
        let summary = FrameSummary {
            frame: output.report.frame(),
            idle: output.report.is_idle(),
            mesh_hash: output.mesh_hash(),
            report_hash: output.report.content_hash(),
            warnings: output.report.warnings().len(),
        };
        self.warnings
            .extend(output.report.warnings().iter().cloned());
        self.input.clear();
        self.frames.push(summary);
        Ok(summary)
    }

    // --- scripted input -------------------------------------------------------------------

    /// Queues a pointer move to `p` (logical pixels).
    pub fn move_to(&mut self, p: Vec2) {
        self.push_input(PointerEvent::moved(p));
    }

    /// Queues a primary-button press and release at `p`.
    pub fn click_at(&mut self, p: Vec2) {
        self.push_input(PointerEvent::moved(p));
        self.push_input(PointerEvent::pressed(p, PointerButton::Primary));
        self.push_input(PointerEvent::released(p, PointerButton::Primary));
    }

    /// Queues a click at the center of a node as displayed.
    ///
    /// # Errors
    ///
    /// [`TestError::NotOnScreen`] when the node is not displayed.
    pub fn click(&mut self, node: NodeId) -> Result<(), TestError> {
        let p = self.center(node)?;
        self.click_at(p);
        Ok(())
    }

    /// Queues a drag with the primary button from `from` to `to` in `steps` moves (one frame
    /// sees them all).
    pub fn drag(&mut self, from: Vec2, to: Vec2, steps: u32) {
        self.push_input(PointerEvent::moved(from));
        self.push_input(PointerEvent::pressed(from, PointerButton::Primary));
        let steps = steps.max(1);
        for i in 1..=steps {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f32 / steps as f32;
            self.push_input(PointerEvent::moved(from.lerp(to, t)));
        }
        self.push_input(PointerEvent::released(to, PointerButton::Primary));
    }

    /// Queues a key press and release.
    pub fn key(&mut self, key: Key) {
        self.push_input(KeyEvent::pressed(key));
        self.push_input(KeyEvent::released(key));
    }

    /// Queues a key press with modifiers.
    pub fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        self.push_input(KeyEvent::pressed(key).with_modifiers(modifiers));
    }

    /// Queues typed text for the primary user.
    pub fn type_text(&mut self, text: &str) {
        self.push_input(InputEvent::Text {
            user: UserId::PRIMARY,
            text: text.to_owned(),
        });
    }

    /// Queues a wheel scroll of `lines` lines at `p` (positive: towards the end).
    pub fn wheel(&mut self, p: Vec2, lines: f32) {
        self.push_input(WheelEvent::new(p, WheelDelta::Lines(Vec2::new(0.0, lines))));
    }

    /// The center of a node as displayed.
    ///
    /// # Errors
    ///
    /// [`TestError::NotOnScreen`] when the node is not displayed.
    pub fn center(&self, node: NodeId) -> Result<Vec2, TestError> {
        self.ui
            .rect(node)
            .map(Rect::center)
            .ok_or(TestError::NotOnScreen {
                node: node.to_string(),
            })
    }

    /// Runs `n` frames.
    ///
    /// # Errors
    ///
    /// As [`step`](Self::step).
    pub fn step_n(&mut self, n: usize) -> Result<(), TestError> {
        for _ in 0..n {
            self.step()?;
        }
        Ok(())
    }

    /// Every frame stepped so far.
    #[must_use]
    pub fn frames(&self) -> &[FrameSummary] {
        &self.frames
    }

    /// The node at a key path.
    ///
    /// # Errors
    ///
    /// [`TestError::NotFound`].
    pub fn find(&self, path: &str) -> Result<NodeId, TestError> {
        self.ui.find(path).ok_or_else(|| TestError::NotFound {
            path: path.to_owned(),
        })
    }

    /// The first behavior of type `T` on the node at a key path.
    ///
    /// # Errors
    ///
    /// [`TestError::NotFound`], [`TestError::NoBehavior`].
    pub fn behavior<T: Behavior>(&self, path: &str) -> Result<&T, TestError> {
        let node = self.find(path)?;
        self.ui
            .behavior::<T>(node)
            .ok_or_else(|| TestError::NoBehavior {
                path: path.to_owned(),
                expected: core::any::type_name::<T>(),
            })
    }

    /// Sends a message to the node at a key path, for the next frame.
    ///
    /// # Errors
    ///
    /// [`TestError::NotFound`].
    pub fn send(&mut self, path: &str, message: impl Any + Send) -> Result<(), TestError> {
        let node = self.find(path)?;
        self.ui.send(node, message)?;
        Ok(())
    }

    /// Applies a command buffer now.
    ///
    /// # Errors
    ///
    /// [`TestError::Ui`] with [`UiError::CommandFailed`].
    pub fn apply(&mut self, commands: UiCommands) -> Result<ApplyReceipt, TestError> {
        Ok(self.ui.apply(commands)?)
    }

    /// Every warning recorded since the tester was created (or since
    /// [`take_warnings`](Self::take_warnings)).
    #[must_use]
    pub fn warnings(&self) -> &[UiWarning] {
        &self.warnings
    }

    /// Takes the recorded warnings.
    pub fn take_warnings(&mut self) -> Vec<UiWarning> {
        core::mem::take(&mut self.warnings)
    }

    /// Succeeds if no warning was recorded.
    ///
    /// # Errors
    ///
    /// [`TestError::UnexpectedWarnings`].
    pub fn expect_no_warnings(&self) -> Result<(), TestError> {
        match self.warnings.first() {
            None => Ok(()),
            Some(first) => Err(TestError::UnexpectedWarnings {
                count: self.warnings.len(),
                first: first.to_string(),
            }),
        }
    }

    /// The first recorded warning with a code.
    ///
    /// # Errors
    ///
    /// [`TestError::MissingWarning`].
    pub fn expect_warning(&self, code: WarningCode) -> Result<&UiWarning, TestError> {
        self.warnings
            .iter()
            .find(|w| w.code() == code)
            .ok_or(TestError::MissingWarning { code })
    }

    /// The requests of the last frame.
    #[must_use]
    pub fn requests(&self) -> &[OutputRequest] {
        self.ui.requests()
    }

    /// The tree as text, one node per line, indented by depth: the key (`_` if none), the kind
    /// in brackets, and the behaviors in braces with `!` after a quarantined one. Ids are left
    /// out, so dumps are stable snapshots.
    #[must_use]
    pub fn dump(&self) -> String {
        dump(&self.ui)
    }

    /// A stable hash of [`dump`](Self::dump).
    #[must_use]
    pub fn dump_hash(&self) -> u64 {
        let mut h = StableHasher::new();
        h.write_str(&self.dump());
        h.finish()
    }
}

/// The text dump of a UI's tree (see [`UiTester::dump`]).
///
/// ```
/// use pragma_ui_test::dump;
/// use pragma_ui_test::pragma_ui_runtime::core::tree::{NodeDesc, NodeKind};
/// use pragma_ui_test::pragma_ui_runtime::{Ui, UiSettings};
///
/// let mut ui = Ui::new(UiSettings::default())?;
/// let hud = ui.spawn(None, NodeDesc::element().with_key("hud"))?;
/// ui.spawn(Some(hud), NodeDesc::new(NodeKind::Text))?;
/// assert_eq!(dump(&ui), "hud [element]\n  _ [text]\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn dump(ui: &Ui) -> String {
    let tree = ui.tree();
    let mut out = String::new();
    for root in tree.roots() {
        for node in tree.subtree(root) {
            let depth = tree.depth(node).unwrap_or(0) as usize;
            for _ in 0..depth {
                out.push_str("  ");
            }
            match tree.key(node) {
                Some(key) => {
                    let _ = write!(out, "{key}");
                }
                None => out.push('_'),
            }
            let kind = tree.kind(node).map_or("?", |k| k.name());
            let _ = write!(out, " [{kind}]");
            let mut behaviors = ui.behaviors(node).peekable();
            if behaviors.peek().is_some() {
                out.push_str(" {");
                for (i, (name, quarantined)) in behaviors.enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(short_name(name));
                    if quarantined {
                        out.push('!');
                    }
                }
                out.push('}');
            }
            out.push('\n');
        }
    }
    out
}

/// `a::b::Name<c::D>` → `Name<c::D>`: the last path segment before any generics.
fn short_name(name: &str) -> &str {
    let head = name
        .find('<')
        .map_or(name, |i| name.get(..i).unwrap_or(name));
    match head.rfind("::") {
        Some(i) => name.get(i.saturating_add(2)..).unwrap_or(name),
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(short_name("a::b::Name"), "Name");
        assert_eq!(short_name("a::Name<b::C>"), "Name<b::C>");
        assert_eq!(short_name("Name"), "Name");
    }
}
