# Changelog

The format is [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versioning is [SemVer](https://semver.org/).

## [Unreleased]

### Added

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
