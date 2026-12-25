# pragma.component-ui roadmap

The principle, as in pragma.core, pragma.component-ecs, pragma.component-rhi and the renderer:
**a vertical slice before breadth**. From M1 on, a headless example (`ui_sim`) runs whole frames
on synthetic input with a per-frame mesh hash, and every later milestone is verified on it; from
M6 it is also drawn through the renderer bridge on a software adapter (lavapipe) against
golden hashes.

Legend: ✅ done · 🚧 in progress · 📋 planned

| Milestone | Version | Essence | Status |
|---|---|---|---|
| M0 | 0.0.1 | Repository foundation and design | ✅ |
| M1 | 0.1.0 | Core: node tree, ids, reactive runtime, commands, the frame skeleton, determinism, reports | 🚧 |
| M2 | 0.2.0 | Layout and paint: flex, stack, anchors, absolute, grid; scaling and snapping; `UiMesh`, caches, layers; replay | 🚧 |
| M3 | 0.3.0 | Text: fonts, fallback, shaping, bidi, line breaking, paragraphs, coverage and MSDF atlases | 🚧 |
| M4 | 0.4.0 | Style and interaction: PSS, cascade, themes, hot reload; input, hit testing, gestures, focus, spatial navigation; animation | 🚧 |
| M5 | 0.5.0 | Views and game widgets: declarative views, the immediate facade, the editing model and IME, the game widget set, the default theme | 🚧 |
| M6 | 0.6.0 | `pragma_ui_renderer` and world-space UI; examples with a window; golden images | 📋 |
| M7 | 0.7.0 | Tools, accessibility, localization: virtualized table and tree, menus, docking, property grid; `pragma_ui_a11y`; localizer and pseudo-localization; color glyphs; the inspector | 📋 |
| M8 | 0.8.0 | `pragma_ui_ecs` and hardening: fuzzing, benchmark gate, replay benchmarks, semver checks | 📋 |
| M9 | 1.0.0 | Stable API, publication | 📋 |

Renderer additions the milestones need are listed in `docs/architecture.md` §17; each is done in
pragma.component-renderer first. M6 also needs the renderer's UI path (renderer M4).

**Editor first.** The ecosystem's first goal is a minimal working editor built on this UI
(pragma.engine `docs/roadmap.md`, engine DECISIONS #4). The UI is its longest chain, so the
[editor slice](#editor-slice) U1–U5 is pulled ahead of the milestone order and starts at once,
headless. Slice items keep the designed public API; only internals may be simpler.

---

## M0 — Foundation and design ✅

- [x] Workspace, edition 2024, pinned toolchain 1.99.0, MSRV 1.88, strict lints (no panics)
- [x] Crates and layers: `pragma_ui_core` (0); `_style`, `_text`, `_layout`, `_paint` (1);
      `_runtime` (2); `_widgets` (3); the `pragma_ui` facade with the feature `widgets` (4)
- [x] `deny.toml`, `layers.toml`, `tools/audit_workspace.py` (from pragma.component-renderer)
- [x] CI: Windows + Linux, fmt, clippy, test, doc, each feature, MSRV, deny, audit
- [x] `UiError`, depending on `pragma_core` 1.x
- [x] Docs: README, architecture (the design), roadmap, DECISIONS, CONTRIBUTING, CHANGELOG
- [x] **Decisions:** games and tools (#8), the hybrid paradigm (#9), Rust with style data (#10),
      neutral output with a renderer bridge (#12), and the design decisions #11, #13–#36
- [x] Reliability and scalability review: #37–#55 (own ids and keys, commands without id
      reservation, transactional handlers, bounded caches and unit budgets, untrusted text, large
      coordinates, users, screen stack, async resources, cascade origins, UI materials, versioned
      formats, warning codes, the test harness, GPU state loss, cross-platform determinism, rope
      buffers, the extension surface); the `pragma_ui_test` crate (3)

## M1 — Core (0.1.0)

Editor slice U1 landed the items checked below (DECISIONS #56–#58); the reactive runtime follows
the immediate facade (DECISIONS #56).

- [x] Geometry, color (sRGB and linear), lengths and units, edges and corners
- [x] Ids: own generational allocator with iteration and `to_bits` (DECISIONS #37); `NodeKey`s
      and key paths
- [x] Node tree: SoA tables, node kinds, parent and sibling links, dirty bits per stage,
      iterative traversal, limits on depth and count; journaled transactions (DECISIONS #58)
- [x] Behaviors: the trait, attachment, ownership and disposal with the node
- [ ] Reactive runtime: signals, memos, effects in an arena; batched, topological, ordered flush;
      settle limit; disposal with the owner node — after U4 (DECISIONS #56)
- [x] `UiCommands` with local ids and receipts, applied in hand-over order (DECISIONS #38);
      `UiInput` (with `UserId`, DECISIONS #44), `UiOutput` and `UiReport` types
- [x] Transactional `Cx`: staged changes committed on success, discarded on panic or error;
      behaviors moved out while running; deferred self-despawn (DECISIONS #39)
- [x] `UiWarning` with stable codes, key paths and source locations (DECISIONS #50, #58)
- [ ] Memory budgets and limits in `UiSettings`; the bounded-cache building block with LRU
      eviction and counters (DECISIONS #40) — U1: hard limits (`UiLimits`); budgets and the
      bounded cache with the first cache (U2)
- [x] `Ui::frame`: the eight stages as a skeleton (stages 4–7 trivially pass-through), dirty-only
      visits, an idle frame that does nothing
- [ ] Determinism contract (DECISIONS #31, #53): time from `UiInput`, ordered flushes, fixed
      chunking, `libm` for transcendental functions — U1: time from `UiInput`, ordered events
      and commits, `libm`, stable hashes; fixed chunking with the first parallel stage (U2)
- [ ] `UiSettings` structure; profiling scopes, counters, `tracing` spans (DECISIONS #35) — U1:
      `UiSettings` and per-frame counters; scopes and spans remain
- [x] Panic containment around behaviors (effects with the reactive runtime), quarantine and
      `retry` (DECISIONS #30)
- [ ] Tests: the reactive runtime against a naive recompute-all oracle (proptest); disposal leaves
      nothing behind; an allocation-free idle frame — U1: disposal and allocation-free idle and
      ticking frames are tested; the reactive oracle comes with the runtime
- [x] `pragma_ui_test`: `UiTester` stepping frames, queries by key path, tree dumps (DECISIONS #51)
- [x] Tests: a panicking handler leaves the tree exactly as before it ran
- [ ] Example `ui_sim`: a tree driven by signals and commands, a per-frame report hash equal on 1
      and N workers — U1: commands, behaviors and per-frame mesh and report hashes equal on 1
      and 4 workers (`--verify` in CI); signals join with the reactive runtime

## M2 — Layout and paint (0.2.0)

- [ ] Layout modes: `flex`, `stack`, `anchors`, `absolute` with collision handling; `grid`
- [ ] The measure protocol and per-width caches; layout boundaries; incremental relayout; parallel
      boundaries in fixed chunks
- [ ] Scale modes (`Constant`, `Reference`), physical pixel snapping, safe areas, RTL mirroring
      (DECISIONS #22)
- [ ] Scroll containers: `f64` offsets and extents, window-relative `f32` content, clipping
      (DECISIONS #43)
- [ ] Progressive mounting and per-frame unit budgets (DECISIONS #41)
- [ ] `DrawList` primitives; tessellation with feathered AA: rounded rectangles, borders, shadows,
      gradients, images, 9-slice; error-bounded corners (DECISIONS #23)
- [ ] `UiMesh` (versioned, DECISIONS #49): vertices, indices, batches with texture, clip and kind
      (including `Material`, DECISIONS #48); batch merging; per-node caches; layers moved without
      retessellation; damage list; `invalidate_output` (DECISIONS #52)
- [ ] Images: `add_image` with decoded RGBA, small images packed into atlases, external textures
- [ ] `UiRecorder` and replay; per-frame mesh hashes (DECISIONS #31)
- [ ] Tests: layout against Taffy on the shared subset (proptest); snapping never gaps or overlaps
      adjacent boxes; tessellation invariants (no degenerate batches, clip respected); mesh hashes
      equal on the Windows and Linux runners
- [ ] Benchmarks: full and incremental layout of 10 000 nodes, tessellation of 10 000 primitives

## M3 — Text (0.3.0)

- [ ] Fonts from bytes (`read-fonts`, DECISIONS #62), families, faces, collections; fallback chains per script;
      parsing on the executor; fuzzed against hostile files
- [ ] Itemization: bidi, scripts, fallback by coverage per grapheme cluster
- [ ] Shaping with HarfRust (DECISIONS #62); OpenType features from styles; shape cache
- [ ] Line breaking, alignment, line height, truncation with ellipsis, max lines; rich spans with
      inline images; text measure in the layout protocol
- [ ] Coverage rasterizer (subpixel positions, gamma-aware) and MSDF generator, both own, with
      oracles; automatic mode by size and transform (DECISIONS #20)
- [ ] Atlases: skyline packer, pages per kind with CPU copies, dirty rectangles, LRU eviction
      under a budget, rasterization on the pool within a unit budget, glyphs drawn when ready
- [ ] Untrusted text: length, cluster and shaping limits; the user-content sanitizer; bidi
      isolation (DECISIONS #42)
- [ ] Tests: Unicode line-break and bidi conformance suites; shaping of complex-script samples
      against reference glyph sequences; atlas packer oracle (no overlap)

## M4 — Style and interaction (0.4.0)

- [ ] Typed style properties and the computed style; inheritance; the Rust style API
- [ ] PSS parser (own, fuzzed, line and column errors, `@pss 1;`), selectors, specificity,
      variables, `@theme`, `@when` conditions, transitions and `@keyframes` (DECISIONS #18, #49)
- [ ] Cascade origins with user (accessibility) overrides on top; registered custom properties
      (DECISIONS #47)
- [ ] Cascade with matched-rule sharing and dependency bits; hot reload keeping the previous sheet
- [ ] Input: `UiInput` events, hit testing (transforms, clips, hit shapes, spatial index),
      capture and bubble, pointer capture, consumed flags, output requests (DECISIONS #24)
- [ ] Gestures: click, double click, long press, drag, pan with inertia, pinch
- [ ] Focus: sequential and spatial navigation, links, wrapping, memory, scopes and traps,
      modality and `:focus-visible`, scroll into view, all per user (DECISIONS #25, #44)
- [ ] Animation: transitions, keyframes, tweens, springs, paint-only fast path, reduced motion
      (DECISIONS #26)
- [ ] Tests: the cascade against a naive matcher; navigation scripts over generated grids;
      input scripts asserting events and focus

## M5 — Views and game widgets (0.5.0)

- [ ] Views: elements, `show`, `for … keyed`, `dynamic`, components; the builder API; the `view!`
      macro (DECISIONS #16)
- [ ] The immediate facade with call-site and explicit keys, reconciliation, no-op frames when
      unchanged (DECISIONS #17)
- [ ] The editing model on a rope buffer (DECISIONS #54): grapheme-aware cursor and selection,
      clipboard requests, IME composition, undo and redo, filters, password masking; virtualized
      lines in the text area
- [ ] `ScreenStack`: push, pop, replace, modals, `Cancel` to go back, focus restoration,
      transitions, lifecycle hooks (DECISIONS #45)
- [ ] `Resource<T>`: async values on the executor with placeholders, cancellation on disposal
      (DECISIONS #46)
- [ ] `Virtualizer` as a public primitive (DECISIONS #43)
- [ ] Game widget set and containers, overlays and text input (architecture §14)
- [ ] The default theme: dark and light, density variables, colorblind-safe accents
- [ ] `UiEvents` to the game; typed messages and callbacks
- [ ] Tests: keyed reconciliation equals a rebuild (proptest); widget behavior scripts with mouse,
      touch and gamepad actions
- [ ] `ui_sim`: HUD, menu navigated by actions, text field, inventory with drag and drop

## M6 — Renderer bridge and world-space UI (0.6.0)

- [ ] Renderer additions upstream (architecture §17): UI batch kinds, UI into render-to-texture
- [ ] `pragma_ui_renderer`: `UiMesh` to the UI path, atlas pages by asset commands, images,
      viewport nodes, world panels, UI materials, recovery after device loss (DECISIONS #12, #48,
      #52)
- [ ] World-anchored elements: projection, culling, distance scaling, edge clamping with
      indicators, decluttering (DECISIONS #29)
- [ ] World panels: roots rendered to textures, input from ray hits, `pointer_from_ray`
- [ ] `examples/` workspace with `winit` and a bundled open font: real input, IME, DPI changes,
      resize (DECISIONS #36)
- [ ] Golden images on lavapipe in CI

## M7 — Tools, accessibility, localization (0.7.0)

- [ ] Virtualization: list, table (sortable, resizable columns), tree with lazy children
      (DECISIONS #33)
- [ ] Menus, menu bar, context menu, combo box with search, color picker, property grid
      (`Inspect`), drag and drop between widgets, docking within a root
- [ ] `pragma_ui_a11y`: AccessKit `TreeUpdate`, incremental, roles and actions from behaviors
      (DECISIONS #27)
- [ ] Accessibility settings: scale, contrast and colorblind themes, hit-target minimum,
      hold-to-confirm
- [ ] `Localizer` hook, reactive keys, live language switching, pseudo-localization (DECISIONS #28)
- [ ] Color glyphs: `COLR` v0, `CBDT`, `sbix`
- [ ] The inspector overlay (DECISIONS #35)
- [ ] Benchmark: a 1 000 000-row table scrolled

## M8 — ECS bridge and hardening (0.8.0)

- [ ] `pragma_ui_ecs`: components and resources bound to signals, UI events to ECS events
      (DECISIONS #13)
- [ ] cargo-fuzz targets: PSS parser, font parsing, shaping input, layout trees, input scripts
- [ ] Benchmarks with a gate in CI (as pragma.core); replay benchmarks of recorded sessions
- [ ] Soak test: a long recorded session replayed with flat memory and no growth of caches past
      their budgets (DECISIONS #40)
- [ ] `cargo semver-checks` in CI
- [ ] Budgets of DECISIONS #32 met and gated

## M9 — 1.0.0

- [ ] API review: `#[non_exhaustive]` where enums grow, names, docs with examples on every item
- [ ] Publication to crates.io (`publish = true`), docs.rs metadata

## Editor slice

Stages E0–E3 of pragma.engine `docs/roadmap.md`. Each item is the named milestone's item, done
earlier; the milestone stays open until its remaining items land.

**U1 (E0) — from M1** ✅
- [x] Geometry and color, ids, the node tree, behaviors, `UiCommands`, `UiInput`, `UiOutput`,
      `UiReport`, the transactional `Cx`, panic containment, the `Ui::frame` skeleton
- [x] `UiTester` (`pragma_ui_test`) and `ui_sim` with a mesh hash from the first frame
      (`ui_sim --verify`: every frame equal on 1 and 4 workers, in CI)
- [x] **Proposal, decided by DECISIONS #56: accepted.** The reactive runtime (signals, memos,
      effects) lands after the immediate facade (U4) and before views (M5); U1 builds the hooks
      it binds to

**U2 (E2) — from M2** ✅ (DECISIONS #59)
- [x] `flex`, `stack`, `absolute` (anchors and grid later); the measure protocol and its cache
- [x] Scroll containers; physical pixel snapping; the `Constant` scale mode
- [x] `DrawList`: rounded rectangles, borders, images, 9-slice (shadows and gradients later);
      `UiMesh` with batches, clips and the damage list

**U3 (E2) — from M3** ✅ (DECISIONS #60)
- [x] Fonts from bytes; one bundled open font covering Latin and Cyrillic; shaping with
      HarfRust (DECISIONS #62); simple line breaking, alignment, truncation with ellipsis; text measure
- [x] The coverage rasterizer and a glyph atlas with eviction under a budget
- [ ] Later in M3: fallback chains, bidi, MSDF, rich spans

**U4 (E2) — from M4 and M5** ✅ (DECISIONS #61)
- [x] `UiInput` events, hit testing (without transforms first), capture and bubble, pointer
      capture, click, double click and drag; sequential keyboard focus with `:focus-visible`
- [x] Styles through the Rust API and theme constants (PSS, cascade and hot reload later)
- [x] **The immediate facade** with call-site and explicit keys, reconciliation, no-op frames
- [x] Widgets: label, button, checkbox, slider and drag value, single-line text field (on the
      rope buffer of DECISIONS #54, without IME first), collapsing header, scroll area
- [x] The default dark theme
- [x] `ui_sim --verify` covers layout, text, paint and input; `ui_gallery` renders every widget
      headless (CI artifact `ui-e2-media`: screenshots and a video of a scripted session)

**U4b (E2) — from M6**
- [x] `pragma_ui_renderer`: `UiMesh` to the renderer's UI path, atlas pages by UI texture
      commands with dirty-rectangle updates, unchanged frames not re-sent (DECISIONS #63); the
      gallery rendered on lavapipe (`ui_gallery_gpu`; on WARP too until DECISIONS #71)

**U5 (E3) — from M7 and M6** ✅ (DECISIONS #64–#68)
- [x] Tree with lazy children, virtualized list, menu bar and context menu (and a combo)
- [x] Property grid over the UI's own `Inspect` protocol, which the runtime's type registry maps
      onto one to one through the editor's adapter (engine DECISIONS #7: one reflection
      mechanism, no UI-only one); edits are events for undoable commands
- [x] Docking within a root: splits and tabs, tabs dragged between docks, the layout as data
- [x] Viewport nodes from M6: a renderer texture inside the UI, input forwarded to its owner in
      the texture's pixels, pointer capture, hover and focus
- [x] `editor_mock` and `editor_mock_gpu` (lavapipe): a mock editor and a scripted session
      (CI artifact `ui-e3-media`)

## Review records

### Native Vulkan (DECISIONS #71)

**Commits:** branch `codex/ui-native-renderer`, everything after `c6692d1`.

**API impact.** None in signatures: `UiBridge`, `BridgeReport`, `BridgeError` and the core crates are
unchanged. One rule changed: after a lost device the bridge is told nothing, and
`UiBridge::invalidate` is for another renderer only (calling it after `Renderer::recover` leaks the
restored pages). The examples lose `--adapter warp`.

**What consumers do.** Pin the renderer at the revision this repository pins, turn on its `native`
feature, open the device with `Instance::try_new(&desc, Provider::Native)`, and add
pragma.component-rhi to `allow-git`.

**Checks run** (Linux, 4 cores): fmt, clippy, tests and docs of the workspace with all features;
the same tests on 1.88; every feature alone; `cargo deny`; the audit with the new graph check, which
rejects the old lock file. On lavapipe (Mesa llvmpipe) through native Vulkan under the validation
layer 1.3.275 with synchronization checks: `tests/gpu.rs` and both examples, no message. The steps of
the new CI jobs were run by hand; the workflow itself has not run, since it starts on pull requests
and on `main` only.

**Pictures** (before: `0c6a5d81` through wgpu on lavapipe; every frame of both sessions):

| | frames | equal | pixels that differ, at most per frame | largest step |
|---|---|---|---|---|
| `ui_gallery_gpu`, 1 and 4 workers | 134 | 42 | 2 | 1 of 255 |
| `editor_mock_gpu`, 1 and 4 workers | 338 | 4 | 6 | 1 of 255 |

The provider is not the cause: the new renderer through wgpu and through native Vulkan gives the same
bytes in all 472 frames. What changed is the renderer, whose shaders are now compiled from Slang;
the pixels sampled lie on the anti-aliased rims of rounded corners, where a last-bit difference in
the arithmetic crosses a rounding step. Nothing to fix in the UI. Counters (frames sent, pages,
bytes, batches) are the same, and so is the distance to the software rasterizer (0.942 and 1.847 of
255 on average).

| Checked | Where |
|---|---|
| texture pages: create, partial update, resize, removal | `tests/gpu.rs` `texture_pages_live_and_die` |
| scissor, blending, sRGB | `tests/gpu.rs` `scissor_blending_and_srgb` |
| text | both examples, every frame against the software rasterizer |
| atlases and meshes after a simulated device loss | `tests/gpu.rs` `a_lost_device_comes_back`; both examples lose the device in frame 86 of the second run, whose pixels equal the first run's |

**CPU cost** (lavapipe, 4 runs each, alternating, nothing else running; medians per frame):

| | bridge before | bridge after | apply and render before | after |
|---|---|---|---|---|
| gallery | 143–150 µs | 146–148 µs | 353–408 µs | 268–298 µs |
| mock editor | 415–433 µs | 415–426 µs | 653–760 µs | 527–569 µs |

The bridge costs the same; its code did not change. The longest `render` of the mock grew from about
7 ms to about 23 ms: it is the first frame of a run, never a later one.

**CI time.** WARP took 590 s, 383 s of it the mock. Rendering and reading back a frame took about
0.44 s on WARP against 0.025 s on lavapipe, and every frame is drawn twice; both examples were also
built with link-time optimization in one job. There is a job per example now. Measured here: 77 s for a
clean build, 21 s for the validated gallery and 63 s for the validated mock, so each job should
stay under four minutes. Building without link-time optimization was tried and dropped: the software
rasterizer gets five times slower.

**Gaps**

- Nothing is drawn on Windows in CI, and the Direct3D 12 path is not covered anywhere. (It is drawn there again since
  DECISIONS #72; Direct3D 12 is gone.)
- naga is still in the tree. `pragma_rhi` depends on it unconditionally; removing it needs a feature
  there.
- Only an offscreen surface was drawn to; windows are the engine's to check.

**Open questions**

| Question | Proposed answer |
|---|---|
| `UiRenderer::apply_pages` in the renderer takes the queued page commands and returns at the first device loss, so the rest would be lost (found by reading, not reproduced) | **Answered** (DECISIONS #72): reproduced, and fixed in the renderer at `44de4b4`; `tests/gpu.rs` `pages_survive_a_device_lost_in_their_upload` |
| UI pages are now kept twice on the CPU, by the UI and by the renderer | an opt-out per page in the renderer, for owners who can resend; not needed before a real memory budget is missed |
| naga in the default graph | a default-on `validate` feature in `pragma_rhi` that a release build can turn off |
| CI on a real Windows Vulkan driver | not now: accept by hand below, as the renderer does |

#### Acceptance on the GTX 650 under Windows

- [x] Accepted on 2026-12-24, see below. It needs an NVIDIA driver with Vulkan 1.2. PowerShell, from a checkout of the branch;
      about 10 minutes at most, most of it the first build:

```powershell
cargo build --release -p pragma_ui_renderer --examples
$env:PRAGMA_UI_GPU = "GTX 650"
cargo test --release -p pragma_ui_renderer --test gpu
cargo run --release -p pragma_ui_renderer --example ui_gallery_gpu -- --adapter "GTX 650" --size 1920x1080 --out target/gtx650/gallery
cargo run --release -p pragma_ui_renderer --example editor_mock_gpu -- --adapter "GTX 650" --size 1920x1080 --out target/gtx650/mock
```

Every command has to end without an error. Then look at the 1920 by 1080 pictures in
`target/gtx650/gallery/GTX_650` and `target/gtx650/mock/GTX_650` (`compare_*.png`: the renderer, the
software rasterizer, their difference times four), and keep the `time:` lines. With the Vulkan SDK
installed, the same two examples with `--validation` instead of `--out …` must print no message.

**Result** (2026-12-24, at `0cc7b68`; Windows 10, 8 logical cores). The coordinator read the changes of the
libraries, tools, CI and GPU tests and found no error in them, and confirmed the first open question by reading the renderer.

- `tests/gpu.rs`: 3 passed. Both examples end without an error at 1920 by 1080 and at their usual size, with equal frames on
  1 and 4 workers and after a lost device. No message with synchronization validation.
- **Pictures**: right to the eye. The mean difference to the software rasterizer is that of lavapipe: 0.944 and 1.851 of 255 at the usual
  size (lavapipe: 0.942 and 1.847). It lies on the edges of glyphs and shapes, which the renderer blends in linear light, and in the
  mock's viewport texture, which it filters. At 1920 by 1080: 0.277 and 1.295.
- **Time**, medians per frame at 1920 by 1080: gallery bridge 0.22 ms and `render` 0.35 ms, mock editor 0.74 and 0.76 ms. The longest
  `render` took 38 ms. This is CPU time; the time on the GPU was not measured.
- Not checked: a window, its resizing and minimizing. That comes with the engine.

#### What the consumers change

(Done in both since. The next move is under [Vulkan only](#vulkan-only-what-the-consumers-change).)

Read at pragma.component-editor `6c619417` and pragma.engine `d156a986`; neither was changed. A
scratch copy of the engine with the pins below compiles, all targets, **without a change to its
code**, and its tests pass, all of them on the null backend. That is the trap: see the first risk.

**pragma.component-editor.** Only the pin of `pragma_ui` in `Cargo.toml` and the lock file. It does not
know the renderer.

**pragma.engine**, pins, all in one commit:

- `pragma_renderer`: `0c6a5d81` → `fc9af58c157786f5eaf1a283ee4c2f840b24f3e6`, features `3d`, `2d`
  and `native`.
- `pragma_rhi`: `"1.0.0"` from crates.io → git `9deafd4d059f5ce30651aab5b105dde17ace40d1` with
  `default-features = false, features = ["native"]`. Its default features bring wgpu back, which then
  conflicts over the version of naga.
- `pragma_ui`, `pragma_ui_renderer` and `pragma_editor`: the merges of this branch and of the
  editor's own pin. `pragma_math` stays.
- `deny.toml`: pragma.component-rhi in `allow-git`.

**pragma.engine**, code:

- `crates/pragma_engine_renderer/src/lib.rs`, the `RenderBackend::Window` arm:
  `Instance::new` with `VULKAN | DX12` → `Instance::try_new(&desc, Provider::Native)`, and
  `adapters` → `try_adapters`, with `ProviderError` in `RenderModuleError`.
- `crates/pragma_engine/examples/clear.rs`: the same two calls.
- `crates/pragma_engine_ui`: nothing; it never calls `UiBridge::invalidate`, which is now right.
- `crates/pragma-editor`, `crates/sandbox`: nothing in their calls. Hashes of captures change by the
  steps described above.
- CI: every WARP step and the job `win32-warp` go; Windows can no longer open a window there.

**Risky steps**, the worst first:

1. `Instance::new` does not know the native provider. Left as it is, everything compiles, the tests
   on the null backend pass, and the window fails at the start with `NoAdapter`.
2. A native surface reports `Outdated` from every `acquire_frame` until its size is the window's,
   where wgpu showed a scaled picture (RHI `docs/migration-2.0.md`, L-33). The renderer handles it;
   `clear.rs` drives the surface itself and has to configure again with
   `SurfaceCapabilities::current_size`. Check resizing and minimizing by hand.
3. `PresentMode::Mailbox` (without vsync) is not offered by every Vulkan driver; check the fallback.
4. The engine never calls `Renderer::recover`: a lost device ends the program, as before. When it
   does, it must not call `UiBridge::invalidate`.
5. The Windows build of the engine loses its only automatic run with a window.

### Vulkan only (DECISIONS #72)

**Commits:** branch `codex/ui-vulkan-only`, everything after `5af9723`.

- [x] Renderer `6bd7baa`, RHI 2.0.0 at `99f00d2`, math `e0c633d`: one revision each
- [x] No wgpu, `gpu-allocator`, `pollster` or `d3d12` in the lock file, checked by the audit
- [x] UI pages survive a device that is lost while they are uploaded
- [x] Pictures equal byte for byte
- [x] CI draws on Windows with lavapipe
- [x] The run on the GTX 650 (results and commands below)

**API impact.** None. No public signature changed, and nothing in `crates/*/src`, the examples or
`tools/` had to change to compile: they already opened `Provider::Native`, and no code named wgpu.
An application that names `pragma_rhi` itself has to move its pin along.

**naga is not gone.** The lock file keeps its 131 packages. `pragma_rhi` 2.0 depends on naga 30.0.1 with
`spv-in` whatever its features, to read SPIR-V, and `pragma_rhi_vk` with `spv-out`. So `[graph]` cannot forbid
it; it still allows it through the RHI only. The new names in `forbidden` were tried on the lock file of
`c6692d1`, which the audit refuses for `gpu-allocator` and `pollster` too.

**The lost device.** `tests/gpu.rs` `pages_survive_a_device_lost_in_their_upload` loses the device after the
renderer began its frame and before the UI path uploads, with every kind of page command that `UiBridge` records in that
frame: a dirty rectangle, a page of another size, a new atlas page, a new image, a removed image. Nothing is sent
again. The picture, the next partial update and the live textures are those of a renderer that lost nothing. At
`fc9af58` the test fails (the updated rectangle is missing), which reproduces the open question of the previous
record. The rule about `UiBridge::invalidate` holds: called after such a recovery it draws the same picture and leaves
all five pages behind, which the test checks.

**Pictures**, `fc9af58` against `6bd7baa` on lavapipe (Mesa 25.2.8), every frame read back:

| | frames | 1 worker, differ | 4 workers, differ |
|---|---:|---:|---:|
| `ui_gallery_gpu`, and 3 frames at scale 2 | 134 | 0 | 0 |
| `editor_mock_gpu` | 338 | 0 | 0 |

The 495 PNG files of both examples are equal byte for byte, at the usual size and at 1920 by 1080, and so are the printed
counters of every frame (sent, pages, bytes, batches, triangles).

**CPU cost** (lavapipe, 4 runs each, alternating, nothing else running; the range of the medians per frame):

| | bridge before | bridge after | apply and render before | after |
|---|---|---|---|---|
| gallery | 124–125 µs | 123–126 µs | 167–202 µs | 186–238 µs |
| mock editor | 352–360 µs | 356–360 µs | 369–425 µs | 492–512 µs |

The bridge costs the same. **`render` of the mock got about 0.1 ms slower, and the cause is in the renderer**, not in the RHI
and not on the GPU: on Null it is 0.24 against 0.32 ms. Median of 9 runs on Null, twice, by the commit of the renderer:

| `fc9af58` | `a8bd2b7` | `a016bb4` (RHI 2.0) | `44de4b4` (the fix for lost pages) | `6bd7baa` | `6bd7baa` with `#[inline]` |
|---|---|---|---|---|---|
| 241, 250 µs | 239, 262 µs | 237–249 µs | 321, 333 µs | 315–378 µs | 242, 281 µs |

- **Cause.** `UiRenderer::prepare` writes each vertex with `ByteWriter::f32s` (`crates/pragma_renderer_core/src/gpu.rs:512`),
  which has no `#[inline]`. Until `44de4b4` the compiler inlined it into the loop all the same; since then it calls it
  per vertex. Callgrind counts 5.19 G instructions for the program at `a016bb4` and 5.88 G at `6bd7baa`, 0.47 G of
  them in `f32s`, which was no function of its own before.
- **To see it:** `cargo run --release -p pragma_ui_renderer --example editor_mock_gpu`, the line `time: render`, with the
  renderer pinned to `a016bb4` and to `44de4b4`.
- **Proposed fix, in the renderer:** `#[inline]` on `ByteWriter::f32s`. Tried in a scratch copy: last column. Nothing was
  done about it here.

**CI time**, in seconds:

| | `5af9723` (PR, `main`) | `e54bb3c` | `24966d7` | `ae085a2` |
|---|---:|---:|---:|---:|
| The whole run | 274, 276 | 171 | 174 | 142 |
| `windows-latest` | 270, 273 | 168 | 145 | 129 |
| `windows-pictures`, new | | 149 | 170 | 107 |
| The longest job on Linux | 167, 166 | 96 | 119 | 134 |
| All jobs together | 1,010, 993 | 840 | 886 | 798 |

The steps of the other jobs did not change, so what they gained is the runners' doing. `windows-pictures` was a release
build at first and once outlasted `windows-latest`. Since `ae085a2` it builds without optimization and does not run the
software rasterizer, which needs it. It had no cache of its own in these runs; once `main` has written one it should be shorter.

**Checks run.** Here (Linux, 4 cores): fmt; clippy, 201 tests with doctests, and rustdoc, all features; the same tests on 1.88; clippy
of every feature alone; `cargo deny`; the audit; the headless examples on Null. On lavapipe under the
validation layer 1.3.275 with synchronization checks, no message: `tests/gpu.rs` and both examples. On GitHub: the whole
workflow, three times, through a push trigger for this branch that the last commit removes; `ae085a2` is the last commit it ran on, and
what follows changes text and the trigger only. On Windows, lavapipe (LLVM 21, without
AVX) gave the same distance to the software rasterizer as on Linux in the first two runs: 0.942 of 255.

**`deny.toml`.** No source and no ban could go: all three siblings are still unpublished. Three licenses that nothing in the
tree has are gone from the allow list (`Apache-2.0 WITH LLVM-exception`, `BSD-3-Clause`, `ISC`); they were unused before this
branch, too.

**Gaps**

- The session had no real GPU, the coordinator's run is below; the commands below were run on Linux with lavapipe in their bash form, not in PowerShell.
- On Windows CI draws without the validation layer, without AVX and without a window, not the mock editor, and
  does not compare the gallery with the software rasterizer. Text is compared there between the two runs only.
- The time on the GPU was not measured.

**Open questions**

| Question | Proposed answer |
|---|---|
| `render` is about 0.1 ms slower for the mock since renderer `44de4b4` | the one-line fix above in the renderer; the pin here can follow with its next move. Not a reason to wait |
| naga in every build | unchanged: a feature of `pragma_rhi`, if a release build ever needs it |

#### Vulkan only: accepted on the GTX 650 — 2026-12-25

Windows 10, driver 475.14, 8 logical cores, `a8bb18c` against `5af9723`, by the coordinator, who also read the change.

- **Pictures** at 1920 by 1080: 495 files of both examples, 0 differ. Equal on 1 and 4 workers, the latter with a lost device. The mean
  difference to the software rasterizer is that of the previous record: 0.277 (gallery) and 1.295 (mock editor) of 255.
- **CPU time**, medians of three alternating runs: bridge 217 and 216 µs (gallery), 742 and 741 µs (mock); `render` 351 and 352 µs (gallery),
  757 and 753 µs (mock). The slower `render` of the mock that the session measured on Linux does not show here.
- **Tests:** `tests/gpu.rs` 4 passed on the GPU; 201 tests of the workspace and the audit pass on Windows.
- **Synchronization validation:** `tests/gpu.rs` and both examples without a message.
- Not checked: a window. That comes with the engine.

#### Vulkan only on the GTX 650: commands

PowerShell, from the root of a clean clone, with Python and the Vulkan SDK (for step 4). Close other programs that draw.

```powershell
git fetch origin main codex/ui-vulkan-only
# The end is built last: the tests below use it.
$steps = [ordered]@{ base = "5af9723"; end = "origin/codex/ui-vulkan-only" }
$examples = "ui_gallery_gpu", "editor_mock_gpu"
foreach ($s in $steps.Keys) {
  git switch --detach $steps[$s]
  cargo build --release -p pragma_ui_renderer --examples
  New-Item -ItemType Directory -Force target\steps\$s, target\vk | Out-Null
  foreach ($e in $examples) { Copy-Item target\release\examples\$e.exe target\steps\$s }
}

# 1. Pictures at 1920 by 1080: 0 files may differ. Each program also compares 1 and 4 workers and loses the device.
foreach ($s in "base", "end") { foreach ($e in $examples) {
  & target\steps\$s\$e.exe --adapter "GTX 650" --size 1920x1080 --out target/vk/$s/$e > target\vk\$s.$e.txt
  if ($LASTEXITCODE) { "FAILED: $s $e" }
} }
$base = (Resolve-Path target\vk\base).Path; $end = (Resolve-Path target\vk\end).Path
$files = @(Get-ChildItem -Recurse -File $base)
$bad = @($files | Where-Object { (Get-FileHash $_.FullName).Hash -ne (Get-FileHash ($end + $_.FullName.Substring($base.Length))).Hash })
"$($files.Count) files (495 expected), $($bad.Count) differ"; $bad.FullName
Select-String "adapter:|equal on|against" target\vk\end.*.txt | ForEach-Object Line

# 2. Times, in turn.
foreach ($run in 1, 2, 3) { foreach ($s in "base", "end") { foreach ($e in $examples) {
  & target\steps\$s\$e.exe --adapter "GTX 650" --size 1920x1080 > target\vk\time.$e.$s.$run.txt
} } }
Select-String "time: (bridge|render)" target\vk\time.*.txt | ForEach-Object { "$($_.Filename): $($_.Line)" }

# 3. The tests on the GPU.
$env:PRAGMA_UI_GPU = "GTX 650"
cargo test --release -p pragma_ui_renderer --test gpu

# 4. The same under the validation layer: each must end with "no message" and synchronization checks on.
python tools/validated.py -- cargo test --release -p pragma_ui_renderer --test gpu
foreach ($e in $examples) { & target\steps\end\$e.exe --adapter "GTX 650" --size 1920x1080 --validation | Select-Object -Last 1 }
Remove-Item Env:PRAGMA_UI_GPU
```

To look at: `compare_*.png` in `target\vk\end\ui_gallery_gpu\GTX_650` and `target\vk\end\editor_mock_gpu\GTX_650`.

#### Vulkan only: what the consumers change

Read at pragma.component-editor `09c9f8d4` and pragma.engine `530187f6`, both already on native Vulkan; neither was changed.
Scratch copies with the pins below build **without a change to their code**, and their tests pass, all features, on Null: 112
in the editor, 80 in the engine. The lock file of the engine then has one revision each of math, RHI, renderer and UI. The engine's
windows were not opened.

**pragma.component-editor.** Only the pin of `pragma_ui` in `Cargo.toml`, from `5af97230` to the merge of this branch, and the lock
file. It does not know the renderer.

**pragma.engine**, pins, all in one commit, after the editor's:

- `pragma_renderer`: `fc9af58c` → `6bd7baaa5d5441f9809f7da2988941c359704501`, features as they are.
- `pragma_rhi`: `9deafd4d` with `version = "=1.2.0"` → `99f00d2987da745e64bf9158c67af78c07febaaf` with `version = "=2.0.0"`. It has to
  move with the renderer, or two versions of the RHI are in the tree. `default-features = false, features = ["native"]` may stay.
- `pragma_ui`, `pragma_ui_renderer`: the merge of this branch. `pragma_editor`: the merge of its own pin. `pragma_math` stays.
- `deny.toml`: nothing. `layers.toml`: may take the longer `forbidden` list from here; naga stays under `only_through`.

**pragma.engine**, code: nothing has to change. Comments that are no longer true:

- `Cargo.toml`: that the default features of `pragma_rhi` and `pragma_renderer` would build wgpu.
- `crates/pragma_engine_renderer/src/lib.rs`, the `RenderBackend::Window` arm: "`Instance::new` knows no native provider". It
  opens Vulkan now. `Instance::try_new` with `Provider::Native` stays right.
- Its `docs/roadmap.md` lists the renderer's bug with UI pages as known; it is fixed. `Gpu::recover` still must not call
  `UiBridge::invalidate`, and does not.

**Risks**, the worst first:

1. `Instance::new` opens a GPU where it opened none: with the default mask GPUs come first and Null last. A program that relied on
   it for a headless run now draws on the GPU; use `InstanceDescriptor::null()`. The engine's own calls ask for Null or for no
   backend.
2. A lost device in the frame of an upload is now survived in full; run the engine's `--lose-device` once with the new pins, with
   the validation layer.
3. The engine can open a window on Windows in CI again, with the driver step of the job `windows-pictures`. Optional, and not
   tried.

## Out of scope

Windowing and OS input, GPU code, image and font file loading by path, system font discovery,
localization data and formats, a markup language before 1.0, a visual UI editor, a web or HTML
renderer (DECISIONS #1, #10). These belong to engines and tools built on top.

## Risks

| Risk | Mitigation |
|---|---|
| Text is the largest surface (Unicode, fonts, IME) and the most hostile input | pure-Rust established crates for shaping and Unicode data; own rasterizers checked against oracles; conformance suites; fuzzing of fonts and strings from M3 |
| An own layout engine diverges from CSS behavior users expect | Taffy as an oracle on the shared subset; a documented subset; anchors for what CSS lacks |
| Reactive graphs become hard to debug | the inspector's signal graph, settle-limit warnings naming signals, deterministic order |
| The immediate facade reconciles too much in large panels | keyed calls, no-op frames when unchanged, guidance to use views for large game screens |
| Renderer UI path not ready when M6 starts | M1–M5 are headless and verified by mesh hashes; the bridge waits for renderer M4; examples can draw meshes with `pragma_rhi` directly meanwhile |
| Scope creep ("the UI could also load images, do markup, be an editor") | "Out of scope" + DECISIONS #1, #10 |
| Gamepad navigation feels wrong on irregular layouts | geometry scoring plus explicit links and container memory; navigation scripts in tests |
| Long sessions grow memory | every cache bounded with eviction (DECISIONS #40); a soak replay in M8 checks flat memory |
| A big screen or theme switch spikes a frame | unit budgets and progressive mounting (DECISIONS #41) |
| Extensions added later break users | registries, default trait methods, `#[non_exhaustive]`, versioned formats (DECISIONS #49, #55) |
