# Changelog

The format is [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), versioning is [SemVer](https://semver.org/).

## [Unreleased]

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
