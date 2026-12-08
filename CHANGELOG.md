# Changelog

The format is [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versioning is [SemVer](https://semver.org/).

## [Unreleased]

### Added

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
