# M4 implementation plan: style and interaction

This document turns [M4 in the UI roadmap](roadmap.md) into reviewable tasks. Work from top
to bottom unless a task says otherwise. Keep the roadmap as the official scope; update its M4 status
when the corresponding acceptance criteria here are met.

Status is recorded as of 2026-12-19:

- `[x]` implemented and checked;
- `[ ]` still to do. A **Partial** note means there is useful code, but the roadmap requirement is
  not complete.

PSS is its own small language for UI styles, not a promise of browser CSS compatibility. Maintain a
documented supported subset and reject unsupported syntax clearly.

## 0. Keep the working example

- [x] Add an example PSS sheet that colors buttons red in `pragma.engine`.
- [x] Load the example sheet when the engine UI module starts; allow callers to supply another
  source string.
- [x] Verify the engine workspace builds and the UI integration tests pass.
- [x] Add a compiling UI crate example showing PSS, a class/state selector, and a Rust typed style.
- [ ] Decide whether the engine example should remain compile-time embedded or become a runtime
  asset. Document that choice and how to rebuild/reload after edits.

## 1. Lock down the style model and supported subset

Do this before expanding syntax, so the parser and runtime agree on what each declaration means.

- [x] List every currently supported PSS property, value grammar, and current inheritance behavior
  in [`pss-v1.md`](pss-v1.md).
- [x] Specify current computed-style behavior: Rust base style, custom-property inheritance,
  invalid values, and the precedence of PSS and Rust interaction patches.
- [x] Document the supported units and color forms; unsupported values are diagnosed and skipped.
- [x] Add a compiling example for setting typed Rust styles alongside a PSS sheet.
- [x] Add per-property tests for representative valid/invalid values, unchanged baselines, and
  inherited color/font-size behavior.
- [ ] Add property-level tests for typed inheritance when an inheritable property set is defined.

Current state: declaration conversion already handles a useful subset of color, border, text,
layout, and display properties. Runtime conversion errors now appear as `UiReport` warnings with
property name and PSS line/column. `color` and `font-size` inherit from computed parent styles;
other typed properties remain non-inherited.

## 2. Finish and harden the PSS parser

- [x] Parse the `@pss 1;` header, rules, grouped selectors, `@theme`, nested `@when`, and report
  syntax errors with line and column.
- [x] Parse type, class, name, pseudo-state, structural, child, and descendant selectors with
  specificity and source order.
- [x] Parse custom properties and resolve `var()` with fallbacks; detect cycles and bound
  recursion.
- [ ] Review the grammar against the supported-subset document; test comments, whitespace,
  escaping, strings, delimiters, and malformed nesting at token boundaries. **In progress:** block
  comments now shield delimiters inside declaration values; comments in `@when` expressions are
  skipped; quoted values and unmatched closing parentheses have regression tests.
- [x] Make variable substitution skip quoted strings and comments, and require `var(` to start at
  a token boundary.
- [x] Add fuzz targets for stylesheet parsing and variable resolution; seed them with valid and
  near-valid examples. The isolated harness and run commands are documented in [`fuzz/README.md`](../fuzz/README.md).
- [ ] Run fuzzing in CI for a bounded duration and preserve every discovered regression as a unit
  test. **CI added:** Linux runs each PSS target for 30 seconds and uploads crash artifacts on
  failure; the first successful CI campaign and regression review remain pending.
- [x] Add generated mutation tests that malformed input never panics and errors always identify a
  valid source location.

## 3. Complete cascade, inheritance, and custom properties

- [x] Choose the winning declaration by selector specificity and then source order.
- [x] Cascade and inherit custom properties along the selector path, including theme variables.
- [x] Support theme selection and `@when` conditions for viewport, input modality, and settings.
- [x] Define cascade origins and their precedence, including user/accessibility overrides above
  author and inline styles: framework defaults → theme → game (Rust baseline and PSS) → platform
  → user. Theme currently provides custom properties, and a platform style source is reserved but
  not implemented.
- [ ] Implement the chosen origin model and test ties across origins, specificity, and source
  order. **Partial:** `Ui::set_user_style_override` applies paint `StylePatch` values after PSS and
  all interaction patches. Platform-origin styles, text scaling/layout overrides, and a general
  origin-aware declaration store remain open.
- [ ] Add registered custom properties with declared syntax, initial values, and inheritance
  behavior as required by DECISIONS #47. **Partial:** the style crate now exposes a typed
  registry with syntax validation, initial values, inheritance and interpolation metadata, and
  resolves registered values along PSS selector paths; `Ui` registers properties, exposes each
  node's computed value, accepts typed per-node Rust overrides, and reports invalid values through
  `UiReport`. Deterministic interpolation, PSS transitions and one-pass keyframe animation are
  implemented for registered values; broader animation grammar and direct built-in property
  animation remain open.
- [x] Implement and test inheritance for the typed properties marked inheritable in section 1
  (`color` and `font-size`).
- [x] Report invalid property values through `UiReport` with the originating PSS line and column;
  skip only the invalid declaration.
- [x] Compare the production cascade against a simple reference matcher over generated selector
  paths and stylesheets.

## 4. Make stylesheet replacement reliable and efficient

- [x] Parse a replacement sheet before installing it, so a syntax error leaves the previous valid
  sheet active.
- [x] Restyle existing nodes after the active sheet or relevant environment changes.
- [x] Add a real reload path for the chosen source type: the host supplies a string through
  `Ui::reload_style_sheet`; file and asset loading remain the host's responsibility, outside the
  core parser.
- [x] Test successful reload, failed reload, theme changes, viewport changes, and unchanged frames.
- [ ] Share matched-rule results where equivalent nodes have the same selector/environment inputs.
- [ ] Track dependency bits so input, viewport, theme, or tree changes restyle only affected nodes.
- [ ] Measure a representative large UI before and after the sharing/invalidation work; record
  allocations and style-stage time.

## 5. Finish PSS transitions and animation

Parser support depends on the style model and cascade above. Keep animation state out of the
stylesheet parser where possible.

- [ ] Specify the supported transition properties, timing functions, interruption behavior, and
  reduced-motion behavior. **Partial:** currently limited to registered custom properties; timing
  supports linear, ease-in, ease-out and ease-in-out; retargeting starts from the current sample,
  and reduced motion snaps to the target. Direct built-in property transitions and a broader timing
  grammar remain open.
- [x] Parse and validate PSS transition declarations for registered properties; reject unknown
  properties, unsupported timing keywords, malformed durations, and malformed entries.
- [x] Implement transitions for registered custom properties with deterministic frame-time input
  and tests for start, completion, interruption, reduced motion, and descendant inheritance.
- [x] Specify and parse the supported `@keyframes` subset: registered custom-property declarations
  at strictly increasing, unique stops from `from`/0% through `to`/100%; reject invalid and
  duplicate stops.
- [ ] Implement keyframe sampling and composition with transitions and the computed style.
  **Partial:** runtime supports one `animation: name duration timing` per node, deterministic
  frame-time sampling, optional signed delays, final-value retention, inherited values, and keyframe priority over a
  transition on the same registered property. Remaining work includes animation lists,
  iterations/directions/fill modes, direct built-in property animation,
  and comprehensive composition tests.
- [ ] Add tweens and springs with bounded updates and deterministic tests.
- [x] Keep registered custom-property paint animation on a paint-only path; verify a color-driven
  background transition does not trigger layout while the animation is running.

## 6. Complete transformed hit testing and input routing

M4 extends the U4 input behavior; keep the U4 behavior working while adding geometry support.

- [x] Preserve the existing pointer/keyboard events, capture and bubble, pointer capture, consumed
  flags, output requests, click, double-click, drag, and sequential focus behavior.
- [ ] Define coordinate conversion and event ordering for nested transforms, clips, and hit shapes.
- [ ] Implement hit testing through transforms and clips, with tests for nested and overlapping
  nodes.
- [ ] Add configurable hit shapes and verify pointer capture continues routing outside the hit
  shape until release/cancel.
- [ ] Add a spatial index for larger trees; compare its results with a simple linear hit-test
  oracle.
- [ ] Test consumed flags and output requests for pointer and keyboard events, including canceled
  and captured sequences.

## 7. Finish gestures

- [x] Keep current click, double-click, and drag behavior covered by input tests.
- [ ] Specify cancellation rules when a pointer disappears, loses focus, or a target is removed.
- [ ] Implement long press with deterministic thresholds and cancellation tests.
- [ ] Implement pan and inertia, including bounds, cancellation, and reduced-motion behavior.
- [ ] Implement pinch with multiple pointers and tests for ordering, cancellation, and target
  removal.
- [ ] Add scripted input tests for combined gestures and competing handlers.

## 8. Finish per-user focus and navigation

- [x] Preserve sequential keyboard navigation and `:focus-visible` behavior from U4.
- [ ] Model focus state per user and input modality; test independent users.
- [ ] Implement spatial navigation and links, including deterministic tie-breaking and wrapping.
- [ ] Add focus memory, scopes, and traps, with nested-scope and removal tests.
- [ ] Scroll a focused node into view through nested scroll containers.
- [ ] Add generated-grid navigation scripts that assert focus order, wrapping, scopes, and traps.

## 9. Final M4 acceptance and documentation

- [ ] Run the complete UI workspace test suite and doctests.
- [ ] Run parser fuzzing and save regression cases; record the fuzz corpus/revision used for
  release review.
- [ ] Verify the cascade reference tests, input scripts, navigation scripts, and animation tests
  in CI.
- [ ] Review public APIs, error reporting, supported-subset docs, and migration notes.
- [ ] Update `pragma.component-ui-main/docs/roadmap.md` only for requirements that meet their acceptance
  criteria.
- [ ] Update `pragma.engine/docs/roadmap.md` to say PSS is available only after the engine example
  and integration are part of the engine's intended supported workflow.

## Suggested milestones

1. **M4a — reliable styles:** sections 1–4. This makes the current PSS slice predictable,
   diagnosable, tested, and efficient.
2. **M4b — interaction completeness:** sections 6–8. This completes the geometry, gestures, and
   per-user focus work beyond U4.
3. **M4c — motion and release:** sections 5 and 9. This adds animation and closes M4 with CI and
   documentation evidence.

These are ordering milestones, not delivery-date promises. Keep each unchecked item small enough
for one focused change with a test that demonstrates its acceptance condition.
