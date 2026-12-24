//! `ui_sim`: the headless vertical slice of the pragma UI (roadmap M1, DECISIONS.md #36).
//!
//! A HUD and a menu built from command buffers recorded on a loader thread; a simulation that
//! sends the HUD its values every frame; menu rows spawned and despawned by a behavior's
//! transactions; and a faulty behavior whose panic is contained, its changes discarded, until it
//! is retried; and an immediate-mode debug panel of widgets (editor slices U2–U4) driven by
//! synthetic pointer, text and keyboard input, so that layout, text shaping and rasterization,
//! tessellation on the pool, input dispatch and focus run every frame. Every frame prints its
//! mesh hash and report hash; `--verify` runs the same session on 1 and 4 workers and fails if
//! any frame differs (DECISIONS.md #31).
//!
//! ```text
//! cargo run -p pragma_ui --example ui_sim             # print the frames
//! cargo run -p pragma_ui --example ui_sim -- --verify # 1 vs 4 workers
//! ```

use std::process::ExitCode;

use pragma_ui::core::input::{InputEvent, Key, KeyEvent, PointerButton, PointerEvent, UserId};
use pragma_ui::prelude::*;

/// The debug panel's state, edited through the immediate facade (editor slices U2–U4).
struct Panel {
    paused: bool,
    speed: f32,
    filter: String,
    resets: u32,
    button: Option<NodeId>,
    field: Option<NodeId>,
}

impl Panel {
    fn build(&mut self, im: &mut Im<'_>, frame: u64, hp: u32) {
        im.root(|im| {
            im.window("Simulation / Симуляция", |im| {
                im.label(&format!("frame {frame} · HP {hp}"));
                im.checkbox("Paused", &mut self.paused);
                im.slider("Speed", &mut self.speed, 0.0..=4.0);
                self.field = Some(im.text_field(&mut self.filter).node);
                let b = im.button("Reset");
                if b.clicked {
                    self.resets = self.resets.saturating_add(1);
                    self.speed = 1.0;
                }
                self.button = Some(b.node);
                // Rows come and go with the frame: keyed reconciliation every frame.
                let rows = usize::try_from(frame % 6).unwrap_or(0);
                im.scroll_area(80.0, |im| {
                    for i in 0..rows {
                        im.id(i).small(&format!("entity {i}"));
                    }
                });
            });
        });
    }
}

/// Synthetic input for a frame: the pointer visits the button and the field, clicks, types.
fn input_for(frame: u64, ui: &Ui, panel: &Panel) -> Vec<InputEvent> {
    let center = |n: Option<NodeId>| n.and_then(|n| ui.rect(n)).map(Rect::center);
    let mut ev = Vec::new();
    match frame % 40 {
        5 => {
            if let Some(c) = center(panel.button) {
                ev.push(PointerEvent::moved(c).into());
            }
        }
        10 => {
            if let Some(c) = center(panel.button) {
                ev.push(PointerEvent::pressed(c, PointerButton::Primary).into());
                ev.push(PointerEvent::released(c, PointerButton::Primary).into());
            }
        }
        20 => {
            if let Some(c) = center(panel.field) {
                ev.push(PointerEvent::moved(c).into());
                ev.push(PointerEvent::pressed(c, PointerButton::Primary).into());
                ev.push(PointerEvent::released(c, PointerButton::Primary).into());
            }
        }
        21..=24 => ev.push(InputEvent::Text {
            user: UserId::PRIMARY,
            text: "ж".into(),
        }),
        30 => ev.push(KeyEvent::pressed(Key::Tab).into()),
        _ => {}
    }
    ev
}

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
    let hp = ui.create_signal(None, 100_u32)?;
    let hp_memo = ui.create_memo(
        None,
        &[ReactiveDependency::Signal(hp.id())],
        move |runtime| runtime.signal_value::<u32>(hp.id()),
    )?;

    let mut panel = Panel {
        paused: false,
        speed: 1.0,
        filter: String::new(),
        resets: 0,
        button: None,
        field: None,
    };
    let mut lines = Vec::new();
    let mut recorder = UiRecorder::new();
    for frame in 0..frames {
        // The simulation, on its own thread, records what the UI should show.
        let sim = std::thread::spawn(move || {
            let mut c = UiCommands::new();
            let computed_hp = 100_u32.saturating_sub(u32::try_from(frame % 100).unwrap_or(0));
            c.send(
                KeyPath::from_keys([NodeKey::name("hud"), NodeKey::name("health")]),
                Health(computed_hp),
            );
            c.set_signal(hp.id(), computed_hp);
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
        let events = input_for(frame, &ui, &panel);
        let input = UiInput::new(time, Size::new(1920.0, 1080.0))
            .with_dt(1.0 / 60.0)
            .with_events(&events);
        let computed_hp = 100_u32.saturating_sub(u32::try_from(frame % 100).unwrap_or(0));
        let reactive_hp = hp_memo.get(&ui).unwrap_or(computed_hp);
        let out = ui.frame_with(&pool, &input, |im| panel.build(im, frame, reactive_hp))?;
        let line = (
            out.report.frame(),
            out.mesh_hash(),
            out.report.content_hash(),
            out.report.counters().nodes,
            out.report.warnings().len(),
        );
        recorder.record(line.0, time, line.1, line.2)?;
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
    if recorder.frames().len() as u64 != frames {
        return Err("ui_sim recorder did not cover every frame".into());
    }
    if frames >= 60 && (panel.resets == 0 || panel.filter.is_empty()) {
        return Err("the scripted input did not reach the panel".into());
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
