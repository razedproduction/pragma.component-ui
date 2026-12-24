# pragma.component-ui

[![CI](https://github.com/razedproduction/pragma.component-ui/actions/workflows/ci.yml/badge.svg)](https://github.com/razedproduction/pragma.component-ui/actions/workflows/ci.yml)
![MSRV](https://img.shields.io/badge/MSRV-1.88-orange)
![License](https://img.shields.io/badge/license-MIT-blue)

**pragma.component-ui** is a pure-Rust UI framework for games and tools built on
[pragma.core](https://github.com/razedproduction/pragma.core): HUDs, menus and inventories driven
by a gamepad, and dense editor panels with tables, trees and text editing, on one retained tree,
one style system and one widget library.

It is built to be **fast and fault-tolerant**: an unchanged UI costs almost nothing per frame, a
change costs what it touches, and a broken style sheet, a missing font or a panicking handler
degrades the UI, never the game. It draws nothing itself: it produces a triangle mesh that
[pragma.component-renderer](https://github.com/razedproduction/pragma.component-renderer) — or
any renderer — draws.

## The pragma ecosystem

pragma.component-ui is a component of the **pragma** ecosystem. Every pragma component is built
on top of pragma.core and owns no threads of its own: components run their work as tasks of the
core's pool and frame graph, so one engine has one scheduler.

| Component | Crate | What it is |
|---|---|---|
| [pragma.core](https://github.com/razedproduction/pragma.core) | [`pragma_core`](https://crates.io/crates/pragma_core) | Threads, jobs, the frame graph, async tasks |
| [pragma.component-ecs](https://github.com/razedproduction/pragma.component-ecs) | [`pragma_ecs`](https://crates.io/crates/pragma_ecs) | Entity Component System: systems run as frame-graph tasks |
| [pragma.component-rhi](https://github.com/razedproduction/pragma.component-rhi) | [`pragma_rhi`](https://crates.io/crates/pragma_rhi) | Render Hardware Interface (native Vulkan; wgpu optional, not used here) |
| [pragma.component-renderer](https://github.com/razedproduction/pragma.component-renderer) | `pragma_renderer` | 3D and 2D renderer |
| [pragma.component-audio](https://github.com/razedproduction/pragma.component-audio) | `pragma_audio` | Spatial audio: mixer, HRTF, occlusion, reflections, pathing |
| **pragma.component-ui** (this repository) | `pragma_ui` | UI for games and tools: tree, reactive state, styles, layout, text, widgets |

## Status

**0.0.1 — editor slices U1–U5 (M1–M7 in progress).** The headless core of U1 (ids, the node
tree with transactions, commands, behaviors with transactional handlers, reports) now draws:
flex, stack and absolute layout with pixel snapping (U2); HarfRust shaping, line breaking,
an own coverage rasterizer and a glyph atlas, with a bundled Noto Sans for Latin and Cyrillic
(U3); input dispatch, focus, typed styles, the immediate facade and the first widgets in a dark
theme (U4). The output is a `UiMesh` of textured triangles in batches with scissor rectangles,
ready for the renderer's UI path. `ui_sim --verify` checks every frame on 1 and 4 workers;
`ui_gallery` renders the widgets headless to PNG (CI uploads them with a video as the
`ui-e2-media` artifact):

```text
cargo run --release -p pragma_ui --example ui_gallery -- target/ui_gallery
```

The renderer bridge `pragma_ui_renderer` (U4b) hands the output to
[pragma_renderer](https://github.com/razedproduction/pragma.component-renderer)'s UI path:
`UiBridge::update` records the texture pages (created once, then only their dirty rectangles)
and the frame (only when it changed) as renderer commands. `ui_gallery_gpu` draws the same
gallery and session through the real renderer on an offscreen surface — native Vulkan, lavapipe
under the validation layer in CI, uploaded as the `ui-u4b-media` artifact — and compares every
frame with the software rasterizer:

```text
cargo run --release -p pragma_ui_renderer --example ui_gallery_gpu -- --adapter lavapipe --out target/ui-u4b
```

`--adapter any` takes the first Vulkan 1.2 device, a discrete GPU before others, and
`--adapter <part of its name>` a certain one; without the option the renderer's null backend
checks the mesh hashes only. `--size 1920x1080` sets the size, `--validation` runs under the
Khronos validation layer with synchronization checks and fails on any message. WARP has no Vulkan,
so Windows needs a GPU with a Vulkan driver (DECISIONS #71).

The editor shell (U5) adds a menu bar and context menus in an overlay, a virtualized list, a tree
with lazy children, a property grid over the UI's own `Inspect` protocol (edits come back as
events for undoable commands), docking with splits, tabs and tab drag and drop (the layout is
data, saved as text), and viewport nodes that show a renderer texture and forward input in its
pixels. `editor_mock` assembles them into a mock editor with a scripted session — software
rasterized, and through the real renderer as `editor_mock_gpu` (CI artifact `ui-e3-media`):

```text
cargo run --release -p pragma_ui_renderer --example editor_mock_gpu -- --adapter lavapipe --out target/ui-e3
```

See the [roadmap](docs/roadmap.md) and the [architecture](docs/architecture.md).

## Design at a glance

- **Hybrid.** A retained node tree is the authority — styles, layout and meshes are cached and
  updated incrementally, focus and animations live between frames. On top: **declarative views
  over signals**, where a change marks only the nodes that read it, and an **immediate-mode
  facade** for tools and debug panels that reconciles into the same tree with the same widgets.
- **Styles are data.** **PSS**, a CSS subset with selectors, pseudo-classes, variables, themes,
  conditions on input modality and screen size, transitions and keyframes; hot-reloaded, keeping
  the previous sheet on an error. The same properties as a typed Rust API.
- **Layout for games and tools.** Flexbox, a CSS grid subset, stacks, HUD-style **anchors** and
  absolute popups; incremental up to layout boundaries, parallel, right-to-left aware; reference
  resolution scaling and pixel snapping for crisp lines at any scale.
- **Text end to end, in pure Rust.** Fonts from bytes, fallback chains per script, shaping with
  HarfRust (complex scripts), bidi, line breaking, rich paragraphs; **crisp coverage glyphs** for
  screen text and **MSDF glyphs** for scaled and world-space text; editing with IME.
- **Gamepad first.** Abstract navigation actions, **spatial navigation** scored from geometry,
  focus memory, scopes and traps, `:focus-visible` by input modality — every screen works without
  a pointer, without per-screen code.
- **World-space UI.** Nameplates and markers anchored to world positions (with off-screen
  indicators), and full interactive panels rendered into textures in the world.
- **Fault-tolerant.** Typed errors, no panics. Panics in handlers are caught, their staged changes
  discarded and their behavior quarantined; bad fonts and images fall back; NaN is clamped; reactive loops are bounded;
  nothing blocks the frame.
- **Fast.** Zero heap allocations per steady-state frame; an idle 10 000-node UI in ≤ 20 µs;
  animations of transform and opacity move cached meshes; virtualized lists and tables with a
  million rows cost what their visible rows cost.
- **Deterministic and replayable.** Time is an input; sessions are recorded and replayed with
  per-frame mesh hashes, equal on 1 and N workers and on Windows and Linux.
- **Bounded.** Every cache has a budget, expensive work is metered per frame, player text is
  limited and sanitized, handlers are transactions — a long session or a hostile string cannot
  grow memory or stall a frame.
- **Testable.** `pragma_ui_test` drives a UI headless by key paths, roles and text with scripted
  mouse, touch, keyboard and gamepad input; warnings have stable codes.
- **Scales when needed.** Virtualized data, `f64` scroll coordinates, rope text buffers, local
  multiplayer focus, a screen stack, async resources, custom UI materials and registries for
  third-party properties and widgets — see the [scalability map](docs/architecture.md#23-scalability-map).
- **Renderer- and ECS-neutral.** Output is a `UiMesh` and atlas images; bridges connect
  [pragma_renderer](https://github.com/razedproduction/pragma.component-renderer) and
  [pragma_ecs](https://github.com/razedproduction/pragma.component-ecs).

## Crates

| Layer | Crate | What it is | Facade feature |
|---|---|---|---|
| 0 | `pragma_ui_core` | Geometry, ids, node tree, commands, input and draw data (reactive runtime: DECISIONS #56) | always |
| 1 | `pragma_ui_style` | Style model, PSS sheets, cascade, themes, transitions | always |
| 1 | `pragma_ui_text` | Fonts, shaping, bidi, line breaking, glyph atlases, editing | always |
| 1 | `pragma_ui_layout` | Flex, grid, stack, anchors, absolute | always |
| 1 | `pragma_ui_paint` | Draw lists → batched, cached `UiMesh` | always |
| 2 | `pragma_ui_runtime` | `Ui`: the frame, views, immediate facade, input, focus, animation | always |
| 3 | `pragma_ui_widgets` | Game and tool widgets, the default theme | `widgets` |
| 3 | `pragma_ui_test` | Test harness: deterministic frames, queries, scripted input, snapshots | — |
| 3 | `pragma_ui_a11y` | AccessKit tree export (M7) | — |
| 4 | `pragma_ui` | Facade: re-exports and features | — |
| 5 | `pragma_ui_renderer` | The `pragma_renderer` bridge: `UiMesh` and texture pages to the UI path (U4b) | — |
| 5 | `pragma_ui_ecs` | Optional `pragma_ecs` bridge (M8) | — |

## Building

```bash
cargo test --workspace --all-features
```

The toolchain is pinned in `rust-toolchain.toml` (1.99.0); the minimum supported Rust version is
1.88, the same as the rest of the ecosystem. See [CONTRIBUTING.md](CONTRIBUTING.md) for the full
check list.

## Reliability

The same rules as pragma.core, checked in CI on every PR:

- **Pure Rust.** No C/C++ compiled into the dependency tree (`cargo deny`, `tools/audit_workspace.py`);
  FreeType, HarfBuzz and fontconfig bindings are banned by name.
- **No panics in the library.** `unwrap`/`expect`/`panic!`/unchecked indexing are denied by lints;
  failures are typed `#[non_exhaustive]` errors or reported degradations.
- **No `unsafe`.** `#![forbid(unsafe_code)]` in every crate ([DECISIONS #6](DECISIONS.md)). The only
  `unsafe` is a counting test allocator, budgeted in `layers.toml` (#57).
- **Layered.** Crates depend only on lower layers (`layers.toml`).

## Platforms

Windows and Linux, x86_64. The library has no platform code: input arrives and requests leave as
data, so CI runs everything headless.

## Documentation

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Decision log](DECISIONS.md)
- [Changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md)

## License

[MIT](LICENSE) © 2026 razed
