//! The runtime's behavior, driven through `UiTester` (DECISIONS.md #51): transactional
//! handlers, panic containment and quarantine, disposal, commands, events and determinism.
// Test code: a panic is a test failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use pragma_ui_test::pragma_ui_runtime::core::UiError;
use pragma_ui_test::pragma_ui_runtime::core::commands::UiCommands;
use pragma_ui_test::pragma_ui_runtime::core::geometry::Size;
use pragma_ui_test::pragma_ui_runtime::core::id::NodeId;
use pragma_ui_test::pragma_ui_runtime::core::key::{KeyPath, NodeKey};
use pragma_ui_test::pragma_ui_runtime::core::limits::UiLimits;
use pragma_ui_test::pragma_ui_runtime::core::output::{CursorIcon, OutputRequest};
use pragma_ui_test::pragma_ui_runtime::core::report::WarningCode;
use pragma_ui_test::pragma_ui_runtime::core::tree::NodeDesc;
use pragma_ui_test::pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
use pragma_ui_test::pragma_ui_runtime::{
    Behavior, Cx, HandlerError, HandlerResult, Ui, UiEvent, UiInput, UiSettings,
};
use pragma_ui_test::{TestError, TesterConfig, UiTester};

/// What a scripted behavior does on a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Do {
    /// Spawn `n` keyed children, then panic.
    SpawnThenPanic(u64),
    /// Spawn `n` keyed children, then fail.
    SpawnThenFail(u64),
    /// Spawn children `0..n` (keys `#0..#n`).
    Spawn(u64),
    /// Spawn a child with a key that already exists (the commit is rejected).
    SpawnDuplicate,
    /// Despawn its own node, then keep staging.
    DespawnSelf,
    /// Send `Do::Ping` to itself (an event loop, bounded by the per-frame budget).
    Ping,
    /// Request a cursor.
    Cursor,
}

/// A behavior that follows `Do` messages, counts events and remembers spawned ids.
#[derive(Default)]
struct Script {
    attached: u32,
    messages: u32,
    spawned: Vec<NodeId>,
    dropped: Option<Arc<AtomicUsize>>,
}

impl Script {
    fn counting(drops: &Arc<AtomicUsize>) -> Self {
        let mut s = Self::default();
        s.dropped = Some(drops.clone());
        s
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        if let Some(d) = &self.dropped {
            d.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Behavior for Script {
    fn name(&self) -> &'static str {
        "Script"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if matches!(event, UiEvent::Attached) {
            self.attached += 1;
            return Ok(());
        }
        let Some(&action) = event.message::<Do>() else {
            return Ok(());
        };
        self.messages += 1;
        let me = cx.node();
        match action {
            Do::SpawnThenPanic(n) | Do::SpawnThenFail(n) | Do::Spawn(n) => {
                for i in 0..n {
                    let child = cx.spawn(Some(me), NodeDesc::element().with_key(i))?;
                    cx.attach(child, Script::default());
                    self.spawned.push(child);
                }
                cx.set_key(me, Some(NodeKey::name("renamed")));
                match action {
                    Do::SpawnThenPanic(_) => panic!("scripted panic"),
                    Do::SpawnThenFail(_) => return Err(HandlerError::new("scripted failure")),
                    _ => {}
                }
            }
            Do::SpawnDuplicate => {
                cx.spawn(Some(me), NodeDesc::element().with_key("dup"))?;
                cx.spawn(Some(me), NodeDesc::element().with_key("dup"))?;
            }
            Do::DespawnSelf => {
                cx.despawn_self();
                cx.request(OutputRequest::Cursor(CursorIcon::Default));
            }
            Do::Ping => cx.send(me, Do::Ping),
            Do::Cursor => cx.request(OutputRequest::Cursor(CursorIcon::Pointer)),
        }
        Ok(())
    }
}

/// `menu` with `menu/play` carrying a `Script`.
fn menu() -> Result<(UiTester, NodeId), TestError> {
    let mut t = UiTester::new()?;
    let menu = t
        .ui_mut()
        .spawn(None, NodeDesc::element().with_key("menu"))?;
    let play = t
        .ui_mut()
        .spawn(Some(menu), NodeDesc::element().with_key("play"))?;
    t.ui_mut().attach(play, Script::default())?;
    t.step()?;
    Ok((t, play))
}

#[test]
fn a_panicking_handler_leaves_the_tree_exactly_as_before() -> Result<(), TestError> {
    let (mut t, play) = menu()?;
    let before = t.dump();
    let nodes = t.ui().tree().len();
    t.send("menu/play", Do::SpawnThenPanic(3))?;
    t.step()?;

    assert_eq!(t.dump(), before.replace("{Script}", "{Script!}"));
    assert_eq!(t.ui().tree().len(), nodes);
    assert!(t.find("menu/renamed").is_err());
    // The ids it was handed are not live.
    let script = t.behavior::<Script>("menu/play")?;
    assert_eq!(script.spawned.len(), 3);
    assert!(script.spawned.iter().all(|&id| !t.ui().tree().contains(id)));
    assert!(t.ui().is_quarantined(play));
    let w = t.expect_warning(WarningCode::HANDLER_PANICKED)?;
    assert_eq!(w.node, Some(play));
    assert!(w.to_string().contains("scripted panic"), "{w}");
    assert!(w.location.is_some(), "the attach site is recorded");
    Ok(())
}

#[test]
fn a_failing_handler_is_discarded_and_quarantined_until_retry() -> Result<(), TestError> {
    let (mut t, play) = menu()?;
    let before = t.dump();
    t.send("menu/play", Do::SpawnThenFail(2))?;
    t.step()?;
    assert_eq!(t.dump(), before.replace("{Script}", "{Script!}"));
    let w = t.expect_warning(WarningCode::HANDLER_FAILED)?;
    assert!(w.to_string().contains("scripted failure"));

    // Quarantined: messages are not delivered.
    t.send("menu/play", Do::Spawn(1))?;
    t.step()?;
    assert_eq!(t.behavior::<Script>("menu/play")?.messages, 1);

    assert_eq!(t.ui_mut().retry(play)?, 1);
    t.send("menu/play", Do::Spawn(2))?;
    t.step()?;
    assert_eq!(
        t.dump(),
        "menu [element]\n  renamed [element] {Script}\n    #0 [element] {Script}\n    #1 [element] {Script}\n"
    );
    // The children got `Attached` in the same frame.
    assert_eq!(t.behavior::<Script>("menu/renamed/#1")?.attached, 1);
    Ok(())
}

#[test]
fn an_invalid_commit_applies_nothing() -> Result<(), TestError> {
    let (mut t, _) = menu()?;
    let before = t.dump();
    let nodes = t.ui().tree().len();
    t.send("menu/play", Do::SpawnDuplicate)?;
    t.step()?;
    assert_eq!(t.dump(), before.replace("{Script}", "{Script!}"));
    assert_eq!(t.ui().tree().len(), nodes);
    let w = t.expect_warning(WarningCode::COMMIT_REJECTED)?;
    assert!(w.to_string().contains("duplicate key `dup`"), "{w}");
    Ok(())
}

#[test]
fn self_despawn_is_deferred_and_disposes_everything() -> Result<(), TestError> {
    let drops = Arc::new(AtomicUsize::new(0));
    let mut t = UiTester::new()?;
    let root = t
        .ui_mut()
        .spawn(None, NodeDesc::element().with_key("root"))?;
    let mut ids = vec![root];
    for i in 0..3_u64 {
        let child = t
            .ui_mut()
            .spawn(Some(root), NodeDesc::element().with_key(i))?;
        let grandchild = t.ui_mut().spawn(Some(child), NodeDesc::element())?;
        for node in [child, grandchild] {
            t.ui_mut().attach(node, Script::counting(&drops))?;
        }
        ids.extend([child, grandchild]);
    }
    t.ui_mut().attach(root, Script::counting(&drops))?;
    t.step()?;
    t.send("root", Do::DespawnSelf)?;
    t.step()?;

    assert!(t.ui().tree().is_empty());
    assert_eq!(
        drops.load(Ordering::SeqCst),
        7,
        "every behavior was dropped"
    );
    assert!(ids.iter().all(|&id| !t.ui().tree().contains(id)));
    assert_eq!(t.ui().report().counters().nodes_despawned, 7);
    // The request staged after the self-despawn was committed with it.
    assert_eq!(t.requests(), [OutputRequest::Cursor(Default::default())]);
    t.expect_no_warnings()?;
    // Nothing is left behind: the next frame is idle.
    assert!(t.step()?.idle);
    Ok(())
}

#[test]
fn an_event_loop_is_bounded_per_frame() -> Result<(), TestError> {
    let config = TesterConfig::default().with_settings(
        UiSettings::default().with_limits(UiLimits::default().with_max_events_per_frame(10)),
    );
    let mut t = UiTester::with_config(config)?;
    let node = t
        .ui_mut()
        .spawn(None, NodeDesc::element().with_key("loop"))?;
    t.ui_mut().attach(node, Script::default())?;
    t.send("loop", Do::Ping)?;
    let frame = t.step()?;
    assert_eq!(frame.warnings, 1);
    t.expect_warning(WarningCode::EVENT_BUDGET_EXCEEDED)?;
    assert_eq!(t.ui().report().counters().events_delivered, 10);
    // The loop continues next frame, within the budget again.
    t.step()?;
    assert_eq!(t.ui().report().counters().events_delivered, 10);
    Ok(())
}

/// A behavior whose `Drop` panics.
struct BadDrop;

impl Behavior for BadDrop {
    fn on_event(&mut self, _: &mut Cx<'_>, _: &UiEvent<'_>) -> HandlerResult {
        Ok(())
    }
}

impl Drop for BadDrop {
    fn drop(&mut self) {
        panic!("drop panic");
    }
}

#[test]
fn a_panic_in_drop_is_contained() -> Result<(), TestError> {
    let mut t = UiTester::new()?;
    let node = t.ui_mut().spawn(None, NodeDesc::element())?;
    t.ui_mut().attach(node, BadDrop)?;
    t.step()?;
    t.ui_mut().despawn(node)?;
    assert!(t.ui().tree().is_empty());
    // Raised between frames, the warning is reported with the next frame.
    t.step()?;
    let w = t.expect_warning(WarningCode::DROP_PANICKED)?;
    assert!(w.to_string().contains("drop panic"), "{w}");
    Ok(())
}

#[test]
fn submitted_buffers_apply_at_stage_one_atomically() -> Result<(), TestError> {
    let mut t = UiTester::new()?;
    let mut good = UiCommands::new();
    let hud = good.spawn_root(NodeDesc::element().with_key("hud"));
    good.spawn(hud, NodeDesc::element().with_key("health"));
    t.ui_mut().submit(good);

    let mut bad = UiCommands::new();
    bad.spawn(
        KeyPath::parse("hud").unwrap(),
        NodeDesc::element().with_key("ammo"),
    );
    bad.despawn(KeyPath::parse("hud/missing").unwrap());
    t.ui_mut().submit(bad);

    // Built on another thread: commands are `Send`.
    let late = std::thread::spawn(|| {
        let mut c = UiCommands::new();
        c.spawn(
            KeyPath::parse("hud").unwrap(),
            NodeDesc::element().with_key("map"),
        );
        c
    })
    .join()
    .unwrap();
    t.ui_mut().submit(late);

    t.step()?;
    assert_eq!(
        t.dump(),
        "hud [element]\n  health [element]\n  map [element]\n"
    );
    let w = t.expect_warning(WarningCode::COMMANDS_REJECTED)?;
    assert!(w.to_string().contains("command 1"), "{w}");
    assert_eq!(t.ui().report().counters().command_buffers, 3);
    Ok(())
}

#[test]
fn apply_returns_a_receipt_and_rejects_atomically() -> Result<(), TestError> {
    let mut t = UiTester::new()?;
    let mut cmds = UiCommands::new();
    let a = cmds.spawn_root(NodeDesc::element().with_key("a"));
    let b = cmds.spawn(a, NodeDesc::element().with_key("b"));
    let receipt = t.apply(cmds)?;
    assert_eq!(t.find("a/b")?, receipt.get(b).unwrap());

    let mut dup = UiCommands::new();
    dup.spawn_root(NodeDesc::element().with_key("c"));
    dup.spawn_root(NodeDesc::element().with_key("a"));
    let err = t.apply(dup).unwrap_err();
    assert!(matches!(
        err,
        TestError::Ui(UiError::CommandFailed { index: 1, .. })
    ));
    assert!(t.find("c").is_err());
    Ok(())
}

/// Advances every frame it is given and keeps going.
#[derive(Default)]
struct Ticker {
    frames: u32,
    last_time: f64,
}

impl Behavior for Ticker {
    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if matches!(event, UiEvent::Frame) {
            self.frames += 1;
            self.last_time = cx.time();
        }
        if self.frames < 5 {
            cx.request_frame();
            cx.request_frame(); // twice: still one frame event
        }
        Ok(())
    }
}

#[test]
fn frame_requests_tick_until_they_stop() -> Result<(), TestError> {
    let mut t = UiTester::new()?;
    let node = t
        .ui_mut()
        .spawn(None, NodeDesc::element().with_key("ticker"))?;
    t.ui_mut().attach(node, Ticker::default())?;
    t.step()?; // `Attached` requests the first frame
    for _ in 0..5 {
        assert!(!t.step()?.idle);
    }
    let ticker = t.behavior::<Ticker>("ticker")?;
    assert_eq!(ticker.frames, 5);
    assert_eq!(ticker.last_time, 5.0 * f64::from(1.0_f32 / 60.0));
    assert!(t.step()?.idle, "no more requests: idle");
    t.expect_no_warnings()?;
    Ok(())
}

#[test]
fn output_requests_come_from_committed_handlers_only() -> Result<(), TestError> {
    let (mut t, _) = menu()?;
    t.send("menu/play", Do::Cursor)?;
    t.step()?;
    assert_eq!(t.requests(), [OutputRequest::Cursor(CursorIcon::Pointer)]);
    t.step()?;
    assert!(t.requests().is_empty(), "requests last one frame");
    Ok(())
}

#[test]
fn non_finite_input_is_sanitized_and_reported() -> Result<(), Box<dyn std::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let input = UiInput::new(f64::NAN, Size::new(f32::INFINITY, 720.0)).with_scale_factor(0.0);
    let out = ui.frame(&pool, &input)?;
    let w = &out.report.warnings()[0];
    assert_eq!(w.code(), WarningCode::INPUT_SANITIZED);
    assert!(
        w.to_string().contains("time, viewport, scale_factor"),
        "{w}"
    );
    assert_eq!(ui.time(), 0.0);
    assert_eq!(ui.viewport(), Size::new(0.0, 720.0));
    assert_eq!(ui.scale_factor(), 1.0);
    Ok(())
}

#[test]
fn stale_ids_are_errors_not_panics() -> Result<(), TestError> {
    let mut t = UiTester::new()?;
    let node = t.ui_mut().spawn(None, NodeDesc::element())?;
    t.ui_mut().despawn(node)?;
    let ui = t.ui_mut();
    assert!(ui.despawn(node).unwrap_err().is_stale_id());
    assert!(
        ui.attach(node, Ticker::default())
            .unwrap_err()
            .is_stale_id()
    );
    assert!(ui.send(node, 1_u8).unwrap_err().is_stale_id());
    assert!(ui.retry(node).unwrap_err().is_stale_id());
    assert!(ui.behavior::<Ticker>(node).is_none());
    // A new node in the same slot is not reachable through the old id.
    let fresh = ui.spawn(None, NodeDesc::element())?;
    assert_ne!(fresh, node);
    assert!(ui.attach(node, Ticker::default()).is_err());
    Ok(())
}

#[test]
fn ui_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Ui>();
    assert_send::<UiCommands>();
}

/// The same scenario — structural changes from handlers, commands, panics, frame requests —
/// on `workers` workers; returns every frame's summary and the final dump.
/// Every frame's (mesh hash, report hash, idle), and the final dump.
type Session = (Vec<(u64, u64, bool)>, String);

fn scenario(workers: usize) -> Result<Session, TestError> {
    let mut t = UiTester::with_config(TesterConfig::default().with_workers(workers))?;
    let root = t
        .ui_mut()
        .spawn(None, NodeDesc::element().with_key("root"))?;
    t.ui_mut().attach(root, Script::default())?;
    let ticker = t
        .ui_mut()
        .spawn(Some(root), NodeDesc::element().with_key("ticker"))?;
    t.ui_mut().attach(ticker, Ticker::default())?;
    for frame in 0..40_u64 {
        match frame % 7 {
            0 => t.ui_mut().send(root, Do::Spawn(frame % 4))?,
            3 => t.ui_mut().send(root, Do::SpawnThenPanic(2))?,
            5 => {
                let mut c = UiCommands::new();
                c.spawn(root, NodeDesc::element().with_key(1000 + frame));
                t.ui_mut().submit(c);
            }
            6 => {
                t.ui_mut().retry(root)?;
            }
            _ => {}
        }
        t.step()?;
    }
    let frames = t
        .frames()
        .iter()
        .map(|f| (f.mesh_hash, f.report_hash, f.idle))
        .collect();
    Ok((frames, t.dump()))
}

#[test]
fn frames_are_equal_on_one_and_many_workers() -> Result<(), TestError> {
    let one = scenario(1)?;
    let many = scenario(4)?;
    assert_eq!(one, many);
    // And between runs.
    assert_eq!(one, scenario(1)?);
    Ok(())
}
