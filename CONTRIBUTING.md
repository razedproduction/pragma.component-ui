# Contributing

## Before a PR

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo doc --workspace --no-deps --all-features
python tools/audit_workspace.py .
cargo deny check
```

CI also runs, and you may want to locally when touching features or dependencies:

```bash
cargo hack clippy --workspace --each-feature --no-dev-deps -- -D warnings
cargo +1.88 test --workspace --all-features --all-targets   # MSRV
```

The headless examples, as CI runs them:

```bash
cargo run -p pragma_ui --example ui_sim -- --verify                          # 1 vs 4 workers
cargo run --release -p pragma_ui --example ui_gallery -- target/ui_gallery   # PNG screenshots
```

Replays with mesh hashes (from M2), golden images (M6), fuzzing, benchmarks with the gate and
semver checks (M8) join this list in their milestones, with the same tools as pragma.core and
pragma.component-rhi.

## Module contract

A new crate, module, behavior or widget is considered done when it has:

1. **A place in a layer**: an entry in `layers.toml`, dependencies only on lower layers. A layer-1
   crate depends on `pragma_ui_core` only, never on a sibling; shared types go into the core.
2. **A typed error**: a `#[non_exhaustive]` enum via `thiserror`, no `unwrap`/`expect`/`panic!`/indexing.
   A failure that should not stop the game is a reported degradation (DECISIONS #30), not an error.
3. **Tests**: unit tests, property tests for invariants against a naive oracle, and for
   interaction an input script; results equal on 1 and N workers.
4. **Documentation**: `//!` in `lib.rs` and an example on every public type; `missing_docs` is clean.
5. **A benchmark** (`criterion`), if it runs every frame.
6. **No allocation per steady-state frame**, if it runs every frame.

## Widgets

- Use only the public API of `pragma_ui_runtime` — that is what third-party widgets get.
- Style through the theme's classes and variables; no colors or sizes hard-coded in Rust.
- Every interactive widget is focusable, reachable by spatial navigation, works with
  `Confirm`/`Cancel` actions, and exposes a role for accessibility.
- Read time only from the frame's input; never from a clock.

## `pragma_renderer`

Something the bridge needs from the renderer is added there first (DECISIONS #34), by its
process; the bridge never reaches around the renderer to `pragma_rhi`.

## `unsafe`

Forbidden everywhere (`#![forbid(unsafe_code)]`, DECISIONS #6). Allowing it anywhere needs a
decision record first; then the crate goes into `unsafe_allowed` in `layers.toml`, every file
gets a budget in `[unsafe_budget]`, every block a `// SAFETY:` comment.

## Dependencies

- Pure Rust only (`deny.toml`). Before adding one, run `cargo tree -e build -i cc` and the audit.
- The version goes only into `[workspace.dependencies]`; in the crate, `{ workspace = true }`.
- Reach `pragma_core` through `pragma_ui_core::pragma_core` outside the core crate.
- A new dependency or an exception to the rules means a row in `DECISIONS.md`.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/): `feat(layout): ...`, `fix(text): ...`,
`docs: ...`, `ci: ...`, `refactor(style): ...`. A breaking change is `feat(layout)!: ...` plus
an entry in `CHANGELOG.md`.

Notable changes go under `## [Unreleased]` in `CHANGELOG.md` in the same PR.
