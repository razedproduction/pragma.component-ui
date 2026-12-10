//! `ui_sim`: the headless vertical slice of the pragma UI (roadmap M1, DECISIONS.md #36).
//!
//! A HUD and a menu built from command buffers recorded on a loader thread; a simulation that
//! sends the HUD its values every frame; menu rows spawned and despawned by a behavior's
//! transactions; and a faulty behavior whose panic is contained, its changes discarded, until it
//! is retried. Every frame prints its mesh hash and report hash; `--verify` runs the same
//! session on 1 and 4 workers and fails if any frame differs (DECISIONS.md #31).
//!
//! ```text
//! cargo run -p pragma_ui --example ui_sim             # print the frames
//! cargo run -p pragma_ui --example ui_sim -- --verify # 1 vs 4 workers
//! ```

use std::process::ExitCode;

use pragma_ui::prelude::*;

/// A value the simulation sends to the HUD.
#[derive(Debug, Clone, Copy)]
struct Health(u32);

/// Shows the last health value it received (text arrives with roadmap M3).
#[derive(Default)]
struct HealthBar {
    value: u32,
    updates: u32,
}

impl Behavior for HealthBar {
    fn name(&self) -> &'static str {
        "HealthBar"
    }

    fn on_event(&mut self, _cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if let Some(Health(v)) = event.message::<Health>() {
            self.value = *v;
            self.updates = self.updates.saturating_add(1);
        }
        Ok(())
    }
}

/// Keeps `wanted` rows under its node: spawns and despawns them in its transactions.
#[derive(Default)]
struct Rows {
    rows: Vec<NodeId>,
}

impl Behavior for Rows {
    fn name(&self) -> &'static str {
        "Rows"
    }

    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        let Some(&wanted) = event.message::<usize>() else {
            return Ok(());
        };
        while self.rows.len() < wanted {
            let key = u64::try_from(self.rows.len()).unwrap_or(u64::MAX);
            let row = cx.spawn(Some(cx.node()), NodeDesc::element().with_key(key))?;
            self.rows.push(row);
        }
        while self.rows.len() > wanted {
            if let Some(row) = self.rows.pop() {
                cx.despawn(row);
            }
        }
        Ok(())
    }
}

/// Spawns a node and then panics, until frame 50; then it despawns itself. The panicking
/// handlers' spawns must never appear.
struct Faulty;

impl Behavior for Faulty {
    fn name(&self) -> &'static str {
        "Faulty"
    }

    // The panic is the point: it shows containment.
    #[allow(clippy::panic)]
    fn on_event(&mut self, cx: &mut Cx<'_>, event: &UiEvent<'_>) -> HandlerResult {
        if let Some(&n) = event.message::<u64>() {
            cx.spawn(Some(cx.node()), NodeDesc::element().with_key("leak"))?;
            if n < 50 {
                panic!("faulty behavior, frame {n}");
            }
            cx.despawn_self();
        }
        Ok(())
    }
}

/// The screens, recorded on a loader thread as plain `Send` data (DECISIONS.md #38).
fn screens() -> UiCommands {
    let mut c = UiCommands::new();
    let hud = c.spawn_root(NodeDesc::element().with_key("hud"));
    c.spawn(hud, NodeDesc::element().with_key("health"));
    let menu = c.spawn_root(NodeDesc::element().with_key("menu"));
    c.spawn(menu, NodeDesc::element().with_key("list"));
    c.spawn(menu, NodeDesc::element().with_key("faulty"));
    c
}

/// One frame of the session: (frame, mesh hash, report hash, nodes, warnings).
type FrameLine = (u64, u64, u64, u32, usize);

fn run(
    workers: usize,
    frames: u64,
    print: bool,
) -> Result<Vec<FrameLine>, Box<dyn std::error::Error>> {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(workers))?;
    let mut ui = Ui::new(UiSettings::default())?;

    let loader = std::thread::spawn(screens);
    let commands = loader.join().map_err(|_| "the loader thread panicked")?;
    ui.apply(commands)?;
    let health = ui.find("hud/health").ok_or("no hud/health")?;
    let list = ui.find("menu/list").ok_or("no menu/list")?;
    let faulty = ui.find("menu/faulty").ok_or("no menu/faulty")?;
    ui.attach(health, HealthBar::default())?;
    ui.attach(list, Rows::default())?;

    let mut lines = Vec::new();
    for frame in 0..frames {
        // The simulation, on its own thread, records what the UI should show.
        let sim = std::thread::spawn(move || {
            let mut c = UiCommands::new();
            let hp = 100_u32.saturating_sub(u32::try_from(frame % 100).unwrap_or(0));
            c.send(
                KeyPath::from_keys([NodeKey::name("hud"), NodeKey::name("health")]),
                Health(hp),
            );
            c
        });
        ui.submit(sim.join().map_err(|_| "the simulation thread panicked")?);
        if frame % 10 == 0 {
            ui.send(list, usize::try_from(frame % 7).unwrap_or(0))?;
        }
        if frame % 15 == 5 {
            if ui.tree().contains(faulty) && ui.behaviors(faulty).next().is_none() {
                ui.attach(faulty, Faulty)?;
            }
            if ui.tree().contains(faulty) {
                ui.retry(faulty)?;
                ui.send(faulty, frame)?;
            }
        }

        let time = f64::from(u32::try_from(frame).unwrap_or(u32::MAX)) / 60.0;
        let input = UiInput::new(time, Size::new(1920.0, 1080.0)).with_dt(1.0 / 60.0);
        let out = ui.frame(&pool, &input)?;
        let line = (
            out.report.frame(),
            out.mesh_hash(),
            out.report.content_hash(),
            out.report.counters().nodes,
            out.report.warnings().len(),
        );
        if print {
            println!(
                "frame {:3}  mesh {:016x}  report {:016x}  nodes {:3}  warnings {}",
                line.0, line.1, line.2, line.3, line.4
            );
            for w in out.report.warnings() {
                println!("           {w}");
            }
        }
        lines.push(line);
    }
    if ui.find("menu/faulty/leak").is_some() {
        return Err("a discarded spawn leaked into the tree".into());
    }
    Ok(lines)
}

fn main() -> ExitCode {
    // The faulty behavior's panics are caught by the UI; a game's hook would log them with the
    // task context (pragma.core's crash-context integration). Keep them to one line here.
    std::panic::set_hook(Box::new(|info| eprintln!("  (contained) {info}")));
    let verify = std::env::args().any(|a| a == "--verify");
    let result = if verify {
        run(1, 120, false).and_then(|one| {
            let many = run(4, 120, false)?;
            if one == many {
                println!("ui_sim: 120 frames equal on 1 and 4 workers");
                Ok(())
            } else {
                Err("frames differ between 1 and 4 workers".into())
            }
        })
    } else {
        run(1, 60, true).map(|_| ())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ui_sim: {e}");
            ExitCode::FAILURE
        }
    }
}
