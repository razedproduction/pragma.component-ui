# PSS v1 supported subset

PSS is pragma UI's own stylesheet language. It borrows familiar CSS syntax, but it is not a
browser CSS implementation. Unsupported at-rules, selectors, properties, and values should be
reported; do not assume an unlisted CSS feature works.

## Minimal sheet

Every sheet starts with a version header:

```css
@pss 1;

button {
    background-color: #e53935;
    color: white;
}
```

The engine example is in `pragma.engine/crates/pragma_engine_ui/styles/example.pss`. It is embedded
with `include_str!`, so editing it requires rebuilding the engine.

## Selectors

Supported simple selectors:

- Type: `button`, `label` (matches the node's style type).
- Universal: `*`.
- Class: `.toolbar`.
- Name: `#save` (matches the PSS style name, not a document or HTML id).
- Compound selectors: `button.primary:hover`.
- Descendant and direct-child combinators: `.panel button`, `.panel > button`.
- Comma-separated selector lists: `button, .action`.
- Pseudo-classes: `:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, `:disabled`,
  `:checked`, `:selected`, `:first-child`, `:last-child`, `:nth-child(an+b)`.

Specificity is compared as `(name, class/pseudo, type)`; later source order breaks ties. Attribute
selectors, sibling combinators, pseudo-elements, selector escapes, and the rest of browser CSS
selectors are unsupported.

## At-rules and variables

- `@theme name { --accent: #e53935; }` defines custom properties for an explicitly selected theme.
  A theme block may contain only custom properties.
- `var(--accent)` substitutes a custom property. `var(--accent, fallback)` supplies a fallback;
  nested fallbacks are supported. Cycles and excessive recursion are errors.
- Custom properties cascade by specificity and source order and inherit from ancestors.
- The style crate exposes a Rust `RegisteredPropertyRegistry` for typed custom-property syntax,
  initial values, inheritance metadata, and interpolation metadata. Registered values can be
  computed along a selector path with `StyleSheet::registered_values_for`. The runtime accepts
  registrations through `Ui::register_style_property` and exposes computed node values through
  `Ui::registered_style_property`. `Ui::set_registered_style_property` applies a typed per-node
  override after PSS declarations; inherited overrides flow to descendants, and can be removed
  with `Ui::clear_registered_style_property`. The registry can interpolate numbers, colors in
  linear light, and lengths with matching units.
- `RegisteredPropertyTransition` is a deterministic transition primitive driven by the caller's
  frame time. It supports linear, ease-in, ease-out and ease-in-out timing, retargets from its
  current sampled value, and snaps to the target when reduced motion is requested. PSS can parse
  `transition: --property 200ms ease-in, --other 0.5s linear;` for registered custom properties.
  The runtime validates and samples these declarations. Animated registered values flow through
  `var()` into typed style properties; built-in properties cannot yet be targeted directly by a
  transition declaration.
- `@keyframes name { from { --value: ...; } 50% { --value: ...; } to { --value: ...; } }` stores
  strictly increasing, unique stops from 0% through 100%; `from` and `to` are aliases for 0% and
  100%. Stops may contain only custom-property declarations. `StyleSheet::sample_keyframes`
  samples a registered property, interpolates between its authored stops, and holds the nearest
  value outside that range. Runtime nodes can use `animation: name 1s ease-in` (also `linear`,
  `ease-out`, `ease-in-out`) and an optional final delay (`animation: pulse 1s ease-in 200ms`;
  negative delays are accepted) to play one keyframe animation. It runs once, holds its final value,
  and overrides a transition when both animate the same registered property. Missing property
  stops hold the nearest authored value. Keyframe values resolve `var()` against the animated
  node's cascaded custom properties and selected theme.
- The typed properties `color` and `font-size` also inherit from the computed parent style.
  A matching declaration on the child overrides the inherited value. Other typed properties do
  not inherit in PSS v1.
- When a computed inherited value changes, the runtime restyles descendants in the same frame.
- Comments are skipped between tokens. Inside declaration values they are retained as literal
  text and can make a typed value invalid; avoid putting comments inside a color or length value.
  Variable substitution does not expand `var()` text inside quoted strings or comment bodies.
- `@when` supports one predicate per block; nested blocks combine with logical AND:

```css
@theme dark { --accent: #e53935; }

@when width < 720px {
    @when input(gamepad) {
        button { background: var(--accent, #b71c1c); }
    }
}
```

Supported conditions are `width`, `height`, and `aspect-ratio` comparisons (`<`, `<=`, `==`, `>=`,
`>`); `input(mouse|touch|gamepad|keyboard)`; and `setting(name)`. Width and height are logical
pixels. Input modality is only matched when the host sets it. Setting names are enabled through the
runtime API.

## Typed properties

PSS v1 currently converts these declarations to the existing typed `Style` model:

An omitted typed property keeps the node's Rust base-style value unless it is inherited: `color`
and `font-size` inherit from the computed parent. There are no separate PSS typed defaults.

| Property | Accepted values |
|---|---|
| `background`, `background-color` | `transparent`, `black`, `white`, `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r, g, b)`, `rgba(r, g, b, a)` |
| `color`, `border-color` | Same color forms |
| `border-radius` | Nonnegative number, optionally with `px`; applies the same radius to all corners |
| `border-width` | Nonnegative number, optionally with `px`; applies the same width to all edges |
| `font-size` | Nonnegative number, optionally with `px` |
| `gap`, `row-gap`, `column-gap` | Nonnegative `px`, `%`, `em`, `rem`, `vw`, `vh`, `vmin`, or unitless zero |
| `width`, `height`, `min-width`, `min-height`, `max-width`, `max-height` | The length forms above, or `auto` |
| `padding`, `margin` | One to four nonnegative lengths, using the usual top/right/bottom/left order |
| `display` | `none`, `flex`, `block` (`flex` and `block` both map to the runtime's visible layout mode) |
| `flex-direction` | `row`, `column`, `row-reverse`, `column-reverse` |

Negative lengths, `calc()`, `vmax`, named colors other than the three listed above, gradients,
font families/weights, grid, outlines, and direct built-in animation properties are not converted
yet. Unknown properties remain parseable so a bad declaration can be skipped without losing the
rest of the sheet; the runtime reports conversion errors through `UiReport`.

## Current cascade behavior and limits

- Typed PSS declarations start from the node's Rust base style and override matching base
  properties by specificity and source order.
- A matching PSS interaction rule such as `button:hover` takes precedence over the widget's Rust
  state patches for that node. Without a matching interaction rule, Rust state patches remain
  active.
- `Ui::set_user_style_override` applies a paint-only `StylePatch` after PSS and all interaction
  states; `clear_user_style_override` removes it. This supports highest-priority paint overrides
  such as accessibility colors. It does not yet override layout or text size.
- `color` and `font-size` are the only inherited typed properties today; custom properties also
  inherit. Cascade origins and accessibility/user overrides are not implemented.
- Replacing a sheet parses first; a parse failure keeps the last valid sheet. There is no file
  watcher or asynchronous hot reload in the UI runtime.
- Transitions and keyframes currently animate registered custom properties only. Animation lists,
  iteration counts/directions, fill modes, and direct built-in property animation are not
  implemented. Tweens and springs are also not implemented.

This document describes the current implementation, not the complete M4 target. Update it with
tests whenever the supported language changes.
