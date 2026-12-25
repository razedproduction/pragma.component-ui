# Changelog

The format is [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versioning is [SemVer](https://semver.org/).

## [Unreleased]

### Changed

- **`pragma_renderer` pinned to `6bd7baaa`** (DECISIONS #72), which brings `pragma_rhi` 2.0.0 at
  `99f00d29`: native Vulkan and Null, no other provider. The API of `pragma_ui_renderer` and the
  pictures are unchanged. An application that names `pragma_rhi` moves its pin along.
- UI pages survive a device that is lost while they are uploaded (fixed in the renderer).
- **The GPU is reached through native Vulkan** (DECISIONS #71): wgpu is built nowhere. The API of
  `pragma_ui_renderer` is unchanged. An application turns on the renderer's `native` feature and
  opens `Provider::Native` with `Instance::try_new`, or `Backends::VULKAN` with `Instance::new`.
- After a lost device `UiBridge` is told nothing: `Renderer::recover` restores pages and layers.
  `UiBridge::invalidate` is for another renderer only; after a recovery it would leak pages. To
  resend to the same renderer, `release` and update.
- `ui_gallery_gpu` and `editor_mock_gpu`: `--adapter` takes `any` or a part of a device's name
  (`warp` is gone), new `--size` and `--validation`, a lost device in the second run, the time of
  every part of the frame.
- CI draws on lavapipe: on Linux under the validation layer, a job per example, and on Windows
  without it, the pixel tests and the gallery (artifact `ui-windows-media`). The artifacts `ui-u4b-media` and `ui-e3-media` hold `lavapipe/`
  only.
- `pragma_renderer` pinned to renderer `main` after its PR #6 (`0c6a5d81`, DECISIONS #70): cheaper,
  bounded debug lines; the UI path's API is unchanged.
- `pragma_renderer` pinned to the merge of renderer slice R3 (`5497e5ef`, DECISIONS #69) instead
  of R2's; the UI path's API is unchanged.

### Added

- Pixel tests of the bridge (`tests/gpu.rs`, on the device `PRAGMA_UI_GPU` names), and a check of
  `Cargo.lock` against `[graph]` in `layers.toml` in the audit (DECISIONS #71). One test loses the
  device while the bridge's pages are uploaded (DECISIONS #72).
- Editor slice U5 (roadmap M7 and M6, DECISIONS #64–#68): the editor shell widgets.
  - Viewport nodes: `ExternalTexture`, `TextureRef::External`, `DrawCmd::External`,
    `Ui::set_external_texture`; `UiBridge::set_external` maps a handle to `UiTexture::Asset` or a
    page; the `viewport` widget with `ViewportInput`/`ViewportEvent` (texture pixels, focus, pointer
    capture, wheel, keys, text) and its physical size.
  - Popups in an overlay root: `menu_bar`, `menu`, `menu_item`, `menu_item_with`, `menu_check`,
    `menu_separator`, `open_context_menu`/`context_menu`, `combo`, `close_popup`; `app_root`;
    `ItemInput` and `Backdrop` behaviors; `row_text`.
  - `virtual_list` (rows in view only) and `tree_view` over a `TreeModel` with lazy children and
    `TreeState`; `scroll_list_to_end`.
  - `Inspect` and the property grid: `PropertyTree`, `Property` (bool, int, uint, float, text, enum
    with fields, vector, color, group, list, optional, entity; units, tooltips, hidden, read-only,
    refused-change errors), `PropertyEdit` with `Preview`/`Commit` phases, `GridResponse`.
  - Docking: `DockLayout`/`DockNode` as data with text save and load, `drop_tab`, `remove_tab`,
    `normalize`; the `dock` widget with tab activation, splitter drags and tab drag and drop.
  - Theme constants and styles for them (`row_height`, `indent`, `selected`, `splitter`,
    `property_name_width`, `error`).
  - The examples `editor_mock` (software rasterizer) and `editor_mock_gpu` (the renderer on WARP
    and lavapipe): a mock editor and a scripted session; CI uploads them as `ui-e3-media`.
  - Input scripts for every new widget (`pragma_ui_widgets/tests/editor.rs`).

- Editor slice U4b (roadmap M6, DECISIONS #63): the renderer bridge `pragma_ui_renderer`.
  - `UiBridge`: a `UiOutput` to a layer of the renderer's UI path (renderer slice R2) — atlas pages
    as `Coverage` pages and images as `Rgba8Srgb` pages, created, re-created on resize, updated by
    dirty rectangle only and freed on eviction; the mesh as one `UiFrame` with a scissor per
    batch, not re-sent while unchanged; `invalidate` after a device loss, `release`;
    `BridgeReport` with sent frames, pages and bytes uploaded; `BridgeError`.
  - Tests of the mapping without a GPU (a command recorder that mirrors the renderer's pages) and
    a widget session through the bridge.
  - The example `ui_gallery_gpu`: the widget gallery and its scripted session through the real
    renderer on an offscreen surface (WARP, lavapipe), compared with the software rasterizer,
    equal on 1 and 4 workers; CI uploads its images and video as the `ui-u4b-media` artifact.
  - `ui_gallery`'s application and script moved to `examples/ui_gallery/scene.rs`, shared by both
    examples.
- Dependencies: `pragma_renderer` as a git dependency pinned to its R2 merge (`2d` only), allowed
  in `deny.toml` with pragma_math.

- Editor slices U2–U4 (roadmap M2–M5, DECISIONS #59–#62):
  - Layout (U2): `flex` (direction, wrap, grow/shrink with freezing, basis, justify, align,
    gaps), `stack`, `absolute`; min/max sizes, margins, padding, borders; the measure protocol
    (`LayoutHost`) with per-pass and per-width caches; scroll containers laid out unbounded with
    `f64` offsets; physical pixel snapping; `ScaleMode::Constant`.
  - Paint (U2): `DrawList` (rounded rectangles with borders, images, 9-slice, glyph runs,
    polygons, polylines); tessellation with feathered anti-aliasing and error-bound corners on the
    pool in fixed chunks; `UiMesh` assembly with one texture per batch, scissor clips, culling and
    a coalesced damage list; atlas pages and images in `UiOutput::textures`.
  - Text (U3): fonts from bytes (`read-fonts`); HarfRust shaping with a bounded cache; UAX #14 line
    breaking, alignment, line height, max lines, truncation with an ellipsis, measurement, carets
    and hit testing; an own coverage rasterizer with four subpixel positions; the glyph atlas with
    a skyline packer, LRU page recycling and a per-frame budget; the bundled Noto Sans (Latin and
    Cyrillic, OFL) behind the feature `bundled-font`.
  - Interaction (U4): hit testing against the displayed frame, capture and bubble, pointer
    capture, click, double click and drag, wheel scrolling, per-user hover and press, sequential
    keyboard focus with `:focus-visible`, cursor requests and consumed input.
  - Style (U4): `Style`, `StylePatch`, `StyleRules`, `StateFlags`, `Icon`.
  - The immediate facade (U4): `Ui::frame_with`, `Im` with call-site and explicit keys,
    reconciliation and no-op frames; typed resources on `Ui`.
  - The editing model: `Rope` and the single-line `TextEditor` (graphemes, words, filters,
    undo/redo).
  - Widgets (U4): label, heading, button, check box, slider, drag value, text field, collapsing
    header, scroll area, panels; the default dark `Theme`.
  - `pragma_ui_test`: `step_with`, scripted pointer, key, text and wheel input.
  - Examples: `ui_sim` now drives an immediate panel of widgets with synthetic input (still
    `--verify`); `ui_gallery` draws every widget with a software rasterizer into PNG frames,
    uploaded by CI with an MP4 and a GIF as the `ui-e2-media` artifact.
  - Tests: layout cases, snapping never gaps (proptest), tessellation invariants (proptest) and
    coverage, the rasterizer against polygon areas (proptest), the atlas packer never overlaps
    (proptest), the rope against `String` (proptest), the bounded cache under budget (proptest),
    widget input scripts, keyed reconciliation, allocation-free unchanged immediate frames.
- Dependencies: `harfrust` (DECISIONS #62: `rustybuzz` is unmaintained), `unicode-linebreak`, `unicode-segmentation`; `png` for development.

- Editor slice U1 (roadmap M1, DECISIONS #56–#58):
  - `pragma_ui_core`: geometry (`Vec2`, `Size`, `Rect`, `Affine2`, `Edges`, `Corners`), colors
    (`Color` in sRGB, `LinearColor`), `Length` units; the UI's own `IdAllocator` and `NodeId`
    with iteration and `to_bits`; `NodeKey`s and `KeyPath`s; `NodeTree` with SoA tables, links,
    per-stage dirty bits and an allocation-free dirty queue, iterative traversals, depth and
    count limits, and journaled transactions; `UiCommands` with local ids, key paths, receipts
    and atomic application; `UiInput` and its events per `UserId`; `UiOutput` with consumed input
    and requests; the versioned `UiMesh` format with a stable content hash; `UiReport` with
    counters and `UiWarning`s with stable codes (`UI0001`–`UI0007`), key paths and source
    locations; `UiLimits`; `StableHasher`.
  - `pragma_ui_runtime`: `Ui` with `apply`/`submit` of command buffers, `Behavior`s
    (`Attached`, `Frame` and `Message` events), the transactional `Cx`, panic and error
    containment with quarantine and `retry`, a per-frame event budget, and `frame` running the
    eight stages as a skeleton (dirty-only visits, idle frames that do nothing); `UiSettings`.
  - `pragma_ui_test`: `UiTester` (deterministic steps, queries by key path, messages, warning
    expectations, tree dumps and hashes), `TesterConfig`, `TestError`.
  - `pragma_ui`: a `prelude`; the headless example `ui_sim` with per-frame mesh and report hashes,
    checked on 1 and 4 workers by `--verify` in CI.
  - Tests: the tree against a naive model with random transactions (proptest), the id allocator
    against a naive model, a panicking handler leaving the tree exactly as before, disposal,
    determinism on 1 and 4 workers, and allocation-free idle and ticking frames of a 10 000-node
    UI (a counting allocator, DECISIONS #57).
- Decisions #56 (the reactive runtime after the immediate facade: accepted), #57 (`unsafe` in the
  allocation test only), #58 (the settled U1 API).
- Dependencies: `libm` (DECISIONS #53); `proptest` for development.

- Design review for reliability and scalability, decisions #37–#55: the UI's own ids with
  iteration and `to_bits`, keys and key paths (#37); transactional handlers that discard staged
  changes on a panic (#39); bounded caches with budgets (#40) and work budgets in units with
  progressive mounting (#41); limits and a sanitizer for untrusted text (#42); `f64` scroll
  coordinates and a public `Virtualizer` (#43); several users with their own focus (#44); a screen
  stack (#45); async resources in views (#46); cascade origins with accessibility overrides and
  registered custom properties (#47); custom UI materials (#48); versioned formats (#49); stable
  warning codes (#50); the test harness (#51); recovery after the renderer's device loss (#52);
  cross-platform determinism with `libm` (#53); rope text buffers (#54); the extension surface
  (#55). Architecture §18a (budgets) and §23 (scalability map).
- Workspace: the `pragma_ui_test` crate (layer 3).

### Changed

- `UiSettings` gains scale mode, text budgets, tessellation tolerance and gesture settings and is
  no longer `Eq`; `FrameCounters` gains layout, text and paint counters; `UiOutput` carries
  textures; `UiError::InvalidData`; `TextureRef` and `BatchKind` gain atlas, image and text
  variants; `WheelDelta` documents its sign (positive scrolls towards the end).

- `UiError` gains variants for the tree and commands (`StaleId`, `OutOfMemory`,
  `CapacityExhausted`, `TooManyNodes`, `TooDeep`, `DuplicateKey`, `InvalidKey`, `PathNotFound`,
  `UnknownLocalId`, `CommandFailed`, `InvalidOperation`); `is_stale_id` and `is_out_of_memory`
  cover the UI's own ids.

- Command buffers no longer reserve ids at record time: ids are allocated when a buffer is
  applied, in the order the owner hands buffers over, with local ids and receipts (#38, folded
  into #11), as pragma_ecs #23 does — reservation from several threads would break determinism.
- Ids no longer live in `pragma_core`'s `HandlePool` (#37, folded into #2 and #15).

## [0.0.1] - 2026-12-08

The repository foundation and the design (M0).

### Added

- Workspace: `pragma_ui_core` (layer 0); `pragma_ui_style`, `pragma_ui_text`, `pragma_ui_layout`,
  `pragma_ui_paint` (layer 1); `pragma_ui_runtime` (layer 2); `pragma_ui_widgets` (layer 3); the
  `pragma_ui` facade with the feature `widgets` (layer 4). Edition 2024, toolchain 1.99.0,
  MSRV 1.88, the ecosystem's lints.
- `UiError`, converting from `pragma_core`'s `BaseError`; `pragma_core` 1.x re-exported.
- `deny.toml` (with FreeType, HarfBuzz, fontconfig and Dear ImGui bindings banned), `layers.toml`,
  `tools/audit_workspace.py`; CI on Windows and Linux (fmt, clippy, tests, docs, each facade
  feature, MSRV, cargo-deny, audit).
- Documentation: README, architecture (the design), roadmap, decision log #1–#36, contributing.
