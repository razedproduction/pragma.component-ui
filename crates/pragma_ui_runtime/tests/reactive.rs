#![allow(clippy::unwrap_used, clippy::panic, clippy::arithmetic_side_effects)]
//! Integration tests for the reactive runtime.

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use pragma_ui_runtime::core::commands::UiCommands;
use pragma_ui_runtime::core::geometry::Size;
use pragma_ui_runtime::core::tree::NodeDesc;
use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
use pragma_ui_runtime::{ReactiveDependency, Ui, UiInput, UiSettings};
use proptest::prelude::*;

#[test]
fn reactive_memo_flush_and_effect_order() -> Result<(), Box<dyn core::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let owner = ui.spawn(None, NodeDesc::element())?;

    let signal = ui.create_signal(Some(owner), 2i32)?;
    let memo = ui.create_memo(
        Some(owner),
        &[ReactiveDependency::Signal(signal.id())],
        move |runtime| {
            runtime
                .signal_value::<i32>(signal.id())
                .map(|value| value * 10)
        },
    )?;

    let runs = Arc::new(AtomicI32::new(0));
    let runs_effect = Arc::clone(&runs);
    ui.create_effect(
        Some(owner),
        &[ReactiveDependency::Memo(memo.id())],
        move |runtime| {
            if runtime.memo_value::<i32>(memo.id()).is_some() {
                runs_effect.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        },
    )?;

    let input = UiInput::new(0.0, Size::new(320.0, 240.0));
    ui.frame(&pool, &input)?;
    assert_eq!(memo.get(&ui), Some(20));
    assert_eq!(runs.load(Ordering::SeqCst), 1);

    signal.set(&mut ui, 5)?;
    ui.frame(&pool, &input)?;
    assert_eq!(memo.get(&ui), Some(50));
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    ui.despawn(owner)?;
    ui.frame(&pool, &input)?;
    assert!(!ui.tree().contains(owner));
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert_eq!(signal.get(&ui), None);
    assert_eq!(memo.get(&ui), None);
    Ok(())
}

proptest! {
    #[test]
    fn memo_matches_recompute_all(values in proptest::collection::vec(-100i32..100, 1..32)) {
        let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
        let mut ui = Ui::new(UiSettings::default())?;
        let signal = ui.create_signal(None, values.clone())?;
        let memo = ui.create_memo(
            None,
            &[ReactiveDependency::Signal(signal.id())],
            move |runtime| {
                runtime.signal_value::<Vec<i32>>(signal.id()).map(|items| {
                    items.iter().copied().fold(0i32, |sum, value| sum.saturating_add(value))
                })
            },
        )?;
        let input = UiInput::new(0.0, Size::new(320.0, 240.0));
        ui.frame(&pool, &input)?;

        let oracle = values.iter().copied().fold(0i32, |sum, value| sum.saturating_add(value));
        prop_assert_eq!(memo.get(&ui), Some(oracle));
    }
}

#[test]
fn command_signal_write_applies_in_command_order() -> Result<(), Box<dyn core::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default())?;
    let signal = ui.create_signal(None, 1i32)?;

    let mut commands = UiCommands::new();
    commands.set_signal(signal.id(), 2i32);
    commands.set_signal(signal.id(), 3i32);
    ui.apply(commands)?;

    let input = UiInput::new(0.0, Size::new(320.0, 240.0));
    ui.frame(&pool, &input)?;
    assert_eq!(signal.get(&ui), Some(3));
    Ok(())
}

#[test]
fn reactive_settle_limit_reports_warning() -> Result<(), Box<dyn core::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
    let mut ui = Ui::new(UiSettings::default().with_reactive_settle_limit(2))?;
    let signal = ui.create_signal(None, 0i32)?;
    ui.create_effect(
        None,
        &[ReactiveDependency::Signal(signal.id())],
        move |runtime| {
            let value = runtime.signal_value::<i32>(signal.id()).unwrap_or(0);
            runtime.set_signal(signal.id(), value.saturating_add(1))
        },
    )?;

    let input = UiInput::new(0.0, Size::new(320.0, 240.0));
    let output = ui.frame(&pool, &input)?;
    assert!(output.report.has_warnings());
    assert!(output.report.warnings().iter().any(|warning| {
        warning.code() == pragma_ui_runtime::core::report::WarningCode::REACTIVE_SETTLE_LIMIT
    }));
    Ok(())
}
