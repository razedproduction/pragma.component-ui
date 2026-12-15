//! Steady-state frames allocate nothing (DECISIONS.md #32): an idle frame of a 10 000-node UI,
//! and frames where behaviors tick every frame (frame requests, handler transactions) without
//! structural changes.
//!
//! A separate test binary with a counting global allocator; the only `unsafe` of the workspace,
//! in a test file, with a budget in `layers.toml` (DECISIONS.md #57), as pragma.core's
//! `pragma_graph/tests/alloc.rs`.
// Test code: a panic is a test failure.
#![allow(clippy::unwrap_used, clippy::panic, clippy::arithmetic_side_effects)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use pragma_ui_runtime::core::geometry::Size;
use pragma_ui_runtime::core::tree::NodeDesc;
use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
use pragma_ui_runtime::{Behavior, Cx, HandlerResult, Ui, UiEvent, UiInput, UiSettings};

/// The system allocator, counting allocations while `COUNTING` is raised.
struct Counting;

static COUNTING: AtomicBool = AtomicBool::new(false);
/// The tests count globally, so they run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

fn count() {
    if COUNTING.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: all methods delegate to `System` with the same arguments and only add a counter, so
// the `GlobalAlloc` contract is upheld exactly as it is by `System`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the `alloc` contract is passed through from the caller unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: see `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: `ptr` was allocated by this allocator (that is, by `System`); the contract is
        // passed through as is.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by `System` through this allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Asks for every frame and stages a little work in each: a frame request and a key change of
/// its own node to the key it already has (a no-op commit that still runs a transaction).
struct Ticker(u64);

impl Behavior for Ticker {
    fn on_event(&mut self, cx: &mut Cx<'_>, _: &UiEvent<'_>) -> HandlerResult {
        self.0 += 1;
        cx.request_frame();
        let me = cx.node();
        let key = cx.tree().key(me);
        cx.set_key(me, key);
        Ok(())
    }
}

/// A UI of `nodes` nodes in rows of 100, with a `Ticker` on every `tick_every`-th row.
fn build(nodes: usize, tick_every: Option<usize>) -> Ui {
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    let root = ui
        .spawn(None, NodeDesc::element().with_key("root"))
        .unwrap();
    let mut row = root;
    for i in 1..nodes {
        if i % 100 == 1 {
            row = ui
                .spawn(Some(root), NodeDesc::element().with_key(i as u64))
                .unwrap();
            if tick_every.is_some_and(|n| (i / 100) % n == 0) {
                ui.attach(row, Ticker(0)).unwrap();
            }
        } else {
            ui.spawn(Some(row), NodeDesc::element()).unwrap();
        }
    }
    ui
}

/// Runs `frames` frames after a warm-up and returns the allocations made during them.
fn allocations(ui: &mut Ui, pool: &ThreadPool, frames: u32) -> usize {
    let viewport = Size::new(1920.0, 1080.0);
    for i in 0..10 {
        let input = UiInput::new(f64::from(i) / 60.0, viewport).with_dt(1.0 / 60.0);
        ui.frame(pool, &input).unwrap();
    }
    ALLOCATIONS.store(0, Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    for i in 10..10 + frames {
        let input = UiInput::new(f64::from(i) / 60.0, viewport).with_dt(1.0 / 60.0);
        let out = ui.frame(pool, &input).unwrap();
        assert!(!out.report.has_warnings());
    }
    COUNTING.store(false, Ordering::SeqCst);
    ALLOCATIONS.load(Ordering::SeqCst)
}

#[test]
fn steady_state_frames_do_not_allocate() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let pool = ThreadPool::new(PoolConfig::default().with_workers(2)).unwrap();

    // Idle: nothing to do, nothing touched.
    let mut idle = build(10_000, None);
    assert_eq!(
        allocations(&mut idle, &pool, 100),
        0,
        "idle frames allocated"
    );
    assert!(idle.report().is_idle());

    // Ticking: 20 behaviors run a transaction every frame.
    let mut ticking = build(10_000, Some(5));
    assert_eq!(
        allocations(&mut ticking, &pool, 100),
        0,
        "ticking frames allocated"
    );
    assert!(!ticking.report().is_idle());
    assert_eq!(ticking.report().counters().handlers_run, 20);
}

/// An immediate-mode panel of styled nodes with text, laid out and painted once: frames that
/// repeat the same calls allocate nothing (reconciliation finds every node, equal styles and
/// texts change nothing, no stage has work).
#[test]
fn unchanged_immediate_frames_do_not_allocate() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    use pragma_ui_runtime::style::{Style, StyleRules};
    use std::sync::Arc;

    let pool = ThreadPool::new(PoolConfig::default().with_workers(2)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    let panel = Arc::new(StyleRules::new(Style::new().column().padding(8.0).gap(4.0)));
    let row = Arc::new(StyleRules::new(Style::new().row().gap(4.0)));
    const LABELS: [&str; 5] = ["alpha", "beta", "gamma", "дельта", "epsilon"];
    let viewport = Size::new(800.0, 600.0);
    let run = |ui: &mut Ui, frame: u32| {
        let input = UiInput::new(f64::from(frame) / 60.0, viewport).with_dt(1.0 / 60.0);
        let out = ui
            .frame_with(&pool, &input, |im| {
                let root = im.id("panel").node();
                im.style(root, &panel);
                im.children(root, |im| {
                    for (i, label) in LABELS.iter().enumerate() {
                        let r = im.id(i).node();
                        im.style(r, &row);
                        im.children(r, |im| {
                            let t = im.text_node();
                            im.text(t, label);
                        });
                    }
                });
            })
            .unwrap();
        assert!(!out.report.has_warnings());
        (
            out.report.counters().laid_out,
            out.report.counters().tessellated,
        )
    };
    for i in 0..10 {
        run(&mut ui, i);
    }
    ALLOCATIONS.store(0, Ordering::SeqCst);
    COUNTING.store(true, Ordering::SeqCst);
    let mut work = (0, 0);
    for i in 10..110 {
        let (l, t) = run(&mut ui, i);
        work = (work.0 + l, work.1 + t);
    }
    COUNTING.store(false, Ordering::SeqCst);
    assert_eq!(work, (0, 0));
    assert_eq!(
        ALLOCATIONS.load(Ordering::SeqCst),
        0,
        "unchanged immediate frames allocated"
    );
}
