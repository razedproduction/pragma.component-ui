## What and why

<!-- Briefly: what changes and which roadmap milestone / task it closes. -->

## Checklist

- [ ] `cargo fmt`, `clippy -D warnings`, `cargo test` pass locally
- [ ] `python tools/audit_workspace.py .` is clean
- [ ] New public items are documented, with a doctest example
- [ ] Tests: unit / property tests for invariants; input scripts for interaction; equal results on 1 and N workers
- [ ] No heap allocation added to the steady-state frame; no clock reads (time comes from `UiInput`)
- [ ] Widgets: focusable, spatially navigable, styled only through the theme
- [ ] No `unsafe` outside crates listed in `unsafe_allowed` (`layers.toml`), every block with `// SAFETY:`
- [ ] A new dependency or exception is recorded in `DECISIONS.md`
- [ ] `CHANGELOG.md` is updated (for notable changes)
