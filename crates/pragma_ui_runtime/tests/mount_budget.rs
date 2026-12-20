#![allow(clippy::unwrap_used, clippy::panic, clippy::arithmetic_side_effects)]
//! Tests progressive paint/tessellation mount budgets.

use pragma_ui_runtime::core::geometry::Size;
use pragma_ui_runtime::core::tree::NodeDesc;
use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
use pragma_ui_runtime::{Ui, UiInput, UiSettings};

#[test]
fn mount_budget_defers_remaining_nodes() -> Result<(), Box<dyn core::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default().with_mount_units_per_frame(2))?;
    let root = ui.spawn(None, NodeDesc::element())?;
    for _ in 0..6 {
        ui.spawn(Some(root), NodeDesc::element())?;
    }
    let input = UiInput::new(0.0, Size::new(320.0, 240.0));
    let first = ui.frame(&pool, &input)?;
    assert_eq!(first.report.counters().mounted, 2);
    assert_eq!(first.report.counters().mounts_deferred, 5);

    let second = ui.frame(&pool, &input)?;
    assert!(second.report.counters().mounted > 0);
    assert!(second.report.counters().mounts_deferred < 5);
    Ok(())
}
