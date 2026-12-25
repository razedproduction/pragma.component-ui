# Architecture

Status: **design, with the editor slices U1–U4 implemented** (parts of M1–M5): the plain data of
§2's core crate, the node tree (§4), commands, input and output data, reports (§18), behaviors
with transactional handlers and panic containment, the frame (§3) with flex, stack and absolute
layout and snapping (§8), text from font bytes to glyph quads with a bundled font (§9), draw
lists, tessellation and `UiMesh` assembly (§10), input dispatch and sequential focus (§11, §12),
styles through the Rust API (§7), the immediate facade (§6) and the first widgets with the dark
theme (§14); the settled APIs are in DECISIONS #58–#61 (#60 amends §9: one bundled font, behind
a feature). Everything else is design; each section names the milestone that implements it
(`docs/roadmap.md`). The reasons are in `DECISIONS.md`. API sketches are illustrative: names and
signatures are settled in the milestone that implements them and recorded there.

The goals, in order of priority when they conflict:

1. **Fault tolerance.** A broken style sheet, a missing font or image, a panicking event handler,
   a hostile string or a layout with NaN in it degrades the UI; it never panics, aborts or hangs
   the game.
2. **Speed.** An unchanged UI costs almost nothing per frame; a change costs in proportion to what
   it touches; steady-state frames allocate nothing on the heap; heavy work (shaping, layout of
   large subtrees, tessellation) runs in parallel on the engine's pool.
3. **Games and tools on one base.** HUDs, menus and inventories driven by a gamepad, and dense
   editor panels with tables, trees and text editing, are the same tree, the same styles and the
   same widgets (DECISIONS #8).
4. **The ecosystem's rules.** Pure Rust, no `unsafe`, no panics, typed errors, own no threads,
   layered crates, determinism, every property checked in CI (as pragma.core, pragma_ecs,
   pragma_rhi, the renderer and audio).

## 1. Place in the stack

```
engine / game             window, OS input, game loop, font and image files, localization data
pragma_ui_ecs             optional bridge: ECS data ⇄ signals and UI events          (M8)
pragma_ui_renderer        bridge: UiMesh → pragma_renderer's UI path, world panels    (M6)
pragma_ui                 facade: feature `widgets`                                    <- this repository
  ├─ pragma_ui_widgets    game and tool widgets, the default theme
  ├─ pragma_ui_test       test harness: UiTester, queries, scripted input, snapshots
  ├─ pragma_ui_runtime    Ui: the frame, views, immediate facade, input, focus, animation
  ├─ pragma_ui_style      style model, PSS sheets, cascade, themes, transitions
  ├─ pragma_ui_text       fonts, shaping, bidi, line breaking, glyph atlases, editing
  ├─ pragma_ui_layout     flex, grid, stack, anchors, absolute
  ├─ pragma_ui_paint      draw lists → UiMesh
  └─ pragma_ui_core       geometry, ids, tree, signals, commands, input and draw data
pragma_core (1.x)         thread pool, frame graph, async tasks
```

The UI owns no threads (DECISIONS #2). The engine creates the `pragma_core` `ThreadPool` and
`Executor` and passes them in: style resolution, layout of independent subtrees, shaping and
tessellation run as `parallel_for` on the pool; font parsing and atlas page building on the
executor's blocking pool.

The UI **draws nothing itself** (DECISIONS #12). It produces a `UiMesh` — indexed, textured
triangles in batches with clip rectangles — and atlas pages as plain images. The
`pragma_ui_renderer` bridge hands both to `pragma_renderer`'s UI path (renderer DECISIONS #35);
any other renderer needs only the same few hundred lines. The core crates know nothing of an ECS
either (DECISIONS #13).

What the component does **not** do (DECISIONS #1): open windows or poll the OS for input (the
engine translates its events into `UiInput`), touch the GPU, decode image or font files from
disk paths (the engine passes bytes and decoded images), find system fonts, own localization
data, or provide a visual UI editor.

## 2. Crates and layers

| Layer | Crate | Contents |
|---|---|---|
| 0 | `pragma_ui_core` | geometry, color, units; `NodeId`, the node tree and dirty flags; the reactive runtime (signals, memos, effects); `UiCommands`; `UiInput` and `UiOutput`; `DrawList` primitives and the `UiMesh` format; `UiError`, `UiReport` |
| 1 | `pragma_ui_style` | typed style properties, PSS parsing, selectors and specificity, the cascade and computed styles, variables and themes, conditions, transitions and keyframes as data, hot reload |
| 1 | `pragma_ui_text` | font faces and collections, fallback chains, shaping, bidi, line breaking, rich paragraphs, the glyph cache and atlases (coverage and MSDF), the editing model |
| 1 | `pragma_ui_layout` | the layout engine: flex, grid, stack, anchors, absolute; scroll content; RTL; snapping; the measure protocol |
| 1 | `pragma_ui_paint` | tessellation of `DrawList`s with anti-aliasing; batching; clipping; per-node and per-layer mesh caches |
| 2 | `pragma_ui_runtime` | `Ui`, the frame pipeline, behaviors, declarative views, the immediate facade, input dispatch, hit testing, gestures, focus and navigation, animation, world anchors, settings, the inspector |
| 3 | `pragma_ui_widgets` | game widgets, tool widgets, the default theme |
| 3 | `pragma_ui_test` | the test harness: `UiTester`, queries, scripted input per user, snapshots (from M1) |
| 3 | `pragma_ui_a11y` | AccessKit tree export (M7) |
| 4 | `pragma_ui` | facade: re-exports, prelude, features |
| 5 | `pragma_ui_renderer` | the `pragma_renderer` bridge (M6) |
| 5 | `pragma_ui_ecs` | the `pragma_ecs` bridge (M8) |

The layer-1 crates depend only on the core, never on each other: they meet on core data types
(lengths, colors, `DrawList`, glyph runs) and on traits the runtime implements (layout's
`Measure` is implemented with text). The widget library uses only the runtime's public API, so a
third-party widget crate has exactly the access the built-in widgets have. All crates share one
version (lockstep); users depend on the facade.

## 3. The frame

```
 engine thread                       Ui (single owner, &mut self)
 ─────────────                       ───────────────────────────────────────────────────────────
 any thread: UiCommands  ────────►  1. commands  apply queued commands (spawn, set, bind, assets)
 engine: UiInput (events, time) ─►  2. input     hit-test against the frame on screen; dispatch;
                                                 focus, navigation, gestures; handlers write signals
                                    3. react     flush signals: memos, effects, bound properties,
                                                 view updates, immediate-mode closures
                                    4. style     recompute styles of dirty nodes            [pool]
                                    5. layout    relayout dirty subtrees; shape dirty text  [pool]
                                    6. animate   advance transitions, keyframes, springs (time = input)
                                    7. paint     re-tessellate dirty nodes; rebuild changed batches [pool]
 renderer ◄── UiOutput ───────────  8. output    UiMesh + damage, atlas page updates, cursor, IME,
                                                 clipboard, consumed input, a11y update, UiReport
```

```rust
// Sketch (M1–M5).
let mut ui = Ui::new(UiSettings::default())?;
let health = ui.signal(100_u32);                        // reactive state owned by the UI
ui.mount(ui.root(), view! {                             // declarative view, §5
    hud(class = "top-left") {
        label(text = health.map(|h| format!("HP {h}")))
        progress(value = health.map(|h| h as f32 / 100.0))
    }
})?;

// Every frame:
let output = ui.frame(&pool, UiInput { time, dt, viewport, scale, events: &events })?;
renderer.draw_ui(&output);                              // through pragma_ui_renderer, §17
if !output.consumed.pointer { game.handle_pointer(&events); }
```

- **Single owner.** `Ui` owns its tree and is driven by one thread (`&mut self`), like the
  renderer and the RHI device. It is `Send`, so an engine may run `frame` as a pool task, in
  parallel with simulation or rendering of the previous frame.
- **Commands from any thread** (DECISIONS #11, #38). `UiCommands` is plain `Send` data: spawn
  and despawn nodes, set properties and classes, write signals, add fonts and images. Ids are
  **not** reserved at record time — that would make them depend on thread timing. A buffer names
  its new nodes by local ids or key paths; `Ui::apply(buffer)` allocates real ids in buffer order
  and returns a receipt. Buffers apply in the order the owner hands them over. A loader thread can
  build a whole screen in a buffer and hand it over.
- **Handlers are transactions** (DECISIONS #39). A handler, behavior or effect stages its changes
  in a `Cx`; they commit when it returns successfully and are discarded if it panics or fails, so
  the tree is never half-changed. Everything a `Ui` holds is `Send + 'static`.
- **Input is hit-tested against the displayed frame** (DECISIONS #14). The user clicked what they
  saw — the previous frame's layout, which is what the renderer is presenting. Handlers run
  before the reactive flush, so their effects appear in the same frame; no second layout pass,
  no one-frame lag on visual feedback.
- **Work follows dirtiness.** Each node carries dirty bits per stage. A stage visits only dirty
  nodes (style and layout invalidate upwards to the nearest boundary, §8); a frame with nothing
  dirty skips stages 4–7 and returns the previous `UiMesh` with an empty damage list.
- **Several roots.** A `Ui` has one tree with several roots: screen layers (HUD, menus, modals,
  tooltips, debug), world panels (§15). Each root has its own viewport and scale; layers order by
  z-index.

### 3.1 Determinism contract (M1, DECISIONS #31)

The output of a frame is a pure function of its inputs, so that sessions can be recorded,
replayed, compared between builds and used as tests:

- **Inputs**: commands, `UiInput` (events, time, delta, viewport, scale factor, safe area),
  settings, font and image data. The UI never reads a clock: animation time, double-click and
  long-press windows, caret blinking and tooltip delays all use `UiInput::time`.
- **Order is defined everywhere**: effects run in creation order within a topological level;
  event dispatch, focus traversal and spatial navigation break ties by tree order; hash maps that
  are iterated have deterministic hashers.
- **Parallelism never changes results**: work is split into fixed chunks by node order and merged
  in order; floating-point reductions are not reordered by worker count.
- **Recorded events**: style sheet and font reloads, quarantines, clipboard contents received,
  async resource completions (§5), unit budgets (§18a) — everything that enters from outside goes
  through inputs or commands.
- **Across platforms** (DECISIONS #53): transcendental functions come from the pure-Rust `libm`
  crate, no FMA contraction is relied on, so the same version gives the same mesh hashes on
  Windows and Linux.

## 4. The node tree (M1, DECISIONS #15)

The retained tree is the authority: everything on screen is a node.

- **Nodes are data.** A node has a kind — `Element` (a box), `Text`, `Image`, `Viewport` (an
  external texture, e.g. a 3D view or a minimap), `Custom` (paints itself) — a style (classes, a
  name, inline properties), computed style and layout results, a paint cache, and a list of
  behaviors. Nodes live in SoA tables keyed by generational `NodeId`s from the UI's own
  allocator (DECISIONS #37: iteration, `to_bits` for recordings and accessibility, no
  `pragma_core` type in the API); a stale id returns `UiError` (or `None`), never a wrong node.
- **Keys and key paths.** A node may have a `NodeKey` (a `u64` or a static string, unique among
  siblings); `main_menu/buttons/play` is a key path. Commands, tests, the inspector and warnings
  address nodes by key path, which survives rebuilds that change ids.
- **Behaviors are the extension point.** A behavior is a trait object attached to a node that
  receives its events and keeps its state (`Pressable`, `Draggable`, `Scrollable`, `Focusable`,
  `TextEditing`, a game's own). A widget is a function that builds nodes and attaches behaviors;
  it is not a special node kind, so styling, layout, animation and the inspector treat built-in
  and third-party widgets alike.
- **Custom painting** (`CustomPaint` trait objects) writes into the node's `DrawList`; custom
  layout (`CustomLayout`) takes part in the measure protocol. Both are rare, so dynamic dispatch
  costs nothing measurable; per-node work in stages 4–7 never goes through a trait.
- **Ownership and disposal.** Signals, effects, behaviors and timers created while building a node
  are owned by it and disposed with it: closing a screen frees everything it created, without
  reference cycles or leaks.
- **Limits**: a maximum depth and node count from settings; traversals are iterative with
  explicit stacks, so a deep tree is an error, not a stack overflow.
- **Re-entrancy** (DECISIONS #39): a behavior is moved out of its slot while it runs; despawning
  a node from its own handler is deferred to the commit; `Ui::frame` takes `&mut self` and cannot
  be re-entered.

## 5. Reactive state and declarative views (signals after the immediate facade, M5 views; DECISIONS #9, #16, #56)

```rust
// Sketch (M5).
fn inventory(cx: &mut Cx, items: Signal<Vec<Item>>, selected: Signal<Option<ItemId>>) -> View {
    view! {
        grid(class = "inventory") {
            for item in items keyed(|i| i.id) {               // keyed list: moves, not rebuilds
                slot(class:selected = selected.map(move |s| *s == Some(item.id)),
                     on:press = move |_| selected.set(Some(item.id))) {
                    image(src = item.icon)
                    label(text = item.count.to_string(), class = "count")
                }
            }
        }
        show(when = selected.map(Option::is_some)) { item_details(selected) }
    }
}
```

- **Signals** (`Signal<T>`), **memos** (derived, cached, recomputed only when a dependency
  changed and only if read) and **effects** live in an arena owned by the `Ui`, addressed by
  generational ids, so they are `Copy` and `'static` handles without `Rc<RefCell<_>>`.
- **Fine-grained bindings.** A node property bound to a signal or memo subscribes to it; a change
  marks only that property's node dirty, at the stage the property affects (paint for a color,
  layout for a text or a width). Changing the health bar's value does not visit the rest of the
  HUD.
- **Glitch-free, batched flush.** Writes during a frame are collected; stage 3 recomputes memos
  in topological order and runs effects once, in creation order (§3.1). Writing a signal inside
  its own effect is bounded (a settle limit per frame, reported when exceeded), never a loop.
- **Views** are values that build nodes: elements, `show` (conditional), `for … keyed` (lists
  reconciled by key: moved, inserted, removed — never rebuilt wholesale), `dynamic` (a subtree
  rebuilt when a signal changes), components (functions). The `view!` macro is sugar over a
  builder API that works without it.
- **Async resources** (DECISIONS #46): `Resource<T>` loads on the `Executor` (thumbnails,
  leaderboards, save lists), is read in views as Pending / Ready / Failed with placeholders, is
  cancelled when its owner node is disposed, and completes at a frame boundary (recorded).
- **Game state stays the game's.** The UI does not mirror the world: the game writes the signals
  the UI shows (directly on the UI thread, or by `UiCommands` from systems on other threads), and
  UI events reach the game as typed messages (`UiEvents`, drained once per frame) or callbacks.

## 6. The immediate facade (M5, DECISIONS #17)

```rust
// Sketch (M5): a debug panel, rebuilt from code every frame.
ui.immediate(debug_root, |im| {
    im.window("Physics", |im| {
        im.checkbox("Draw contacts", &mut settings.draw_contacts);
        im.slider("Time scale", &mut settings.time_scale, 0.0..=4.0);
        for body in bodies.iter().take(100) {
            im.label(format_args!("{}: {:.2} m/s", body.name, body.speed));
        }
        if im.button("Reset").clicked() { world.reset(); }
    });
});
```

- **Immediate calls, retained result.** Each call names a node by an explicit key or by its call
  site (`#[track_caller]` location plus an iteration index); the facade **reconciles** the calls
  against the retained subtree it produced last frame: unchanged nodes keep their computed style,
  layout and paint caches. A frame whose calls produce the same content as before does no
  layout and no tessellation.
- **The same nodes, styles and widgets.** An immediate button is the retained button widget; the
  default theme, focus, gamepad navigation, animation and accessibility apply unchanged.
- **Where it is meant for**: debug and tool panels, inspectors, prototypes — code that already
  has the data at hand each frame. Game screens are better as views (§5), where cost follows
  changes, not calls.

## 7. Styling: PSS (M4, DECISIONS #10, #18)

Styles are data. **PSS** (pragma style sheets) is a CSS subset with the same model as the typed
Rust API; a property set in code and in a sheet is the same property.

```css
/* Sketch (M4). */
@theme dark {
    --accent: #4fc3f7;
    --panel: rgba(16, 18, 24, 0.92);
    --radius: 6px;
}
.panel        { background: var(--panel); border-radius: var(--radius); padding: 12px; gap: 8px; }
button        { transition: background 120ms ease-out, scale 80ms; }
button:hover  { background: color-mix(var(--accent) 20%, var(--panel)); }
button:active { scale: 0.97; }
button:focus-visible { outline: 2px solid var(--accent); }
@when input(gamepad) { .hint-mouse { display: none; } }
@when width < 720px  { .sidebar { display: none; } }
```

- **Selectors**: type (`button`), class (`.panel`), name (`#inventory`), pseudo-classes
  (`:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, `:disabled`, `:checked`,
  `:selected`, `:first-child`, `:last-child`, `:nth-child(an+b)`), descendant and child
  combinators. CSS specificity and source order. No sibling combinators and no `:has()`: they
  make invalidation non-local (DECISIONS #18).
- **Properties**: box model (size, min/max, margin, padding, border widths), layout (§8),
  background (color, linear and radial gradients, image, 9-slice), border color and radius, box
  shadow, outline, opacity, transform (translate, scale, rotate; does not affect layout), text
  (font family, size, weight, style, line height, letter spacing, alignment, decoration,
  overflow with ellipsis, wrap), color, cursor, pointer events, z-index, visibility, transitions
  and animations.
- **Units**: `px` (logical), `%`, `em`, `rem`, `vw`, `vh`, `vmin`, `fr` (grid); colors in sRGB
  notation, blended in linear space.
- **Variables and themes**: custom properties (`--name`) inherit down the tree; a `@theme` block
  is a named set of them; switching a theme rewrites variables, and only properties that use
  them recompute.
- **Conditions** (`@when`): input modality (mouse, touch, gamepad, keyboard), size classes by
  root width and height, aspect ratio, settings flags (reduced motion, high contrast). They are
  evaluated per root, so a world panel and the HUD can differ.
- **Cascade cost**: computed styles are cached per node; a node's matched rules are cached by
  (type, classes, name, state bits, parent's match key) in a shared table, so a list of 1 000
  identical rows matches once. Changing a class or a state bit invalidates that node and, only if
  some selector can see it, its descendants (rule dependency bits per class and state).
- **Hot reload**: `Ui::reload_style_sheet(id, source)` reparses in the background; on success the
  affected nodes restyle next frame; on an error the previous sheet stays and the error, with
  line and column, goes to the report. The parser is the component's own, fuzzed, and never
  panics.
- **Origins** (DECISIONS #47), in increasing priority: framework defaults, theme, game,
  platform, **user** — accessibility overrides (text scale, contrast, reduced motion) win over
  game styles without `!important`.
- **Registered properties** (DECISIONS #47): crates register custom properties with a type, an
  initial value, inheritance and an interpolation; they validate and animate like built-ins.
- **Versioned** (DECISIONS #49): a sheet starts with `@pss 1;`; themes declare the properties
  they require and are checked on load.
- **Typed Rust styles**: the same properties as typed setters (`style.padding(px(12.0))`), for
  inline styles and for code-generated themes; PSS is not required.

## 8. Layout (M2, DECISIONS #21, #22)

One engine with several **layout modes** chosen per container:

| Mode | For | Semantics |
|---|---|---|
| `flex` | most UI: rows, columns, toolbars, menus | CSS flexbox: direction, wrap, grow/shrink/basis, justify, align, gap |
| `grid` | inventories, settings pages, tables, dashboards | CSS grid subset: fixed, `fr`, `auto`, `minmax` tracks, explicit placement, spans, auto-flow rows/columns, gap; no named areas, no subgrid before 1.0 |
| `stack` | overlays, badges, layered widgets | children on top of each other, each aligned in the parent |
| `anchors` | HUDs | each child anchored to the parent's edges or center with offsets and a pivot; stretch between anchors (game-engine style rect transforms) |
| `absolute` | popups, tooltips, drag previews, world anchors | position relative to a containing node or the root, with collision handling (flip, shift to stay on screen) |

- **The measure protocol.** Leaves with intrinsic size (text, images, custom nodes) answer
  `measure(available, constraints) -> Size`; text measurement shapes and breaks lines once per
  distinct width and caches the result, so flex's min/max-content probes do not reshape.
- **Incremental.** A change marks a node's layout dirty and propagates up to the first **layout
  boundary** — a node whose size does not depend on its content (fixed size, or a scroll
  container's viewport) — so typing in a text field relays out the field, not the screen.
  Results are cached per node with the constraints they were computed for.
- **Parallel.** Independent dirty boundaries are laid out in parallel on the pool, in fixed
  chunks by tree order; the results do not depend on the number of workers.
- **Scroll containers** lay out their content unbounded on the scroll axis and expose content
  size; virtualized containers (§14) lay out only the visible range.
- **Large coordinates** (DECISIONS #43): scroll offsets and content extents are `f64`; content is
  positioned and tessellated relative to the visible window in `f32`, so huge scroll areas do not
  lose precision (a 3·10⁷ px table would have a 2 px step in `f32`).
- **Right-to-left**: `direction: rtl` (inherited, set by the locale) mirrors flex direction,
  grid columns, anchors and text alignment; icons opt into mirroring.
- **Scaling and pixels** (DECISIONS #22): layout runs in logical pixels; each root has a scale =
  display scale × user UI scale × the root's **scale mode** (`Constant`, or `Reference { width,
  height, match_width_or_height }` for HUDs authored at a reference resolution). After layout,
  edges are **snapped** to physical pixels (positions and sizes rounded consistently so that
  adjacent boxes never gap or overlap), so 1 px borders stay crisp at any scale.
- **Safe areas**: the root's safe-area insets (notches, TV overscan) are inputs; anchors and
  padding can refer to them (`padding: safe(12px)`).
- **Robust by construction**: NaN and infinite inputs are clamped and reported; min/max
  conflicts resolve as CSS does; the number of measure calls per node and frame is bounded.

## 9. Text (M3, DECISIONS #19, #20)

The renderer leaves fonts out of scope (renderer DECISIONS #1); this component owns the whole
path from font bytes to positioned glyph quads, in pure Rust.

- **Fonts are data.** The engine passes font bytes (`add_font(bytes) -> FontId`, TrueType,
  OpenType, collections) through commands; parsing runs on the executor and is hardened against
  hostile files (fuzzed). **Font families** group faces by weight, width and style;
  **fallback chains** per family and script (e.g. a Latin face → a CJK face → an emoji face) are
  set by the game. No system font discovery and no bundled font in the library crates (the
  examples bundle one); with no font, text renders as placeholder boxes.
- **Shaping** with HarfRust (the HarfBuzz project's pure-Rust port, DECISIONS #62): ligatures, kerning, mark
  positioning, complex scripts (Arabic, Devanagari, Thai…), OpenType features from styles
  (`font-feature-settings: "tnum"` for tabular digits in timers).
- **Itemization**: `unicode-bidi` for bidirectional text, script runs, font fallback by
  coverage per grapheme cluster (`unicode-segmentation`), `unicode-linebreak` for break
  opportunities. Results are cached by (text, style, width).
- **Paragraphs**: rich text with spans (font, size, color, decoration, inline images and icons,
  links), alignment, line height, wrapping, truncation with an ellipsis, maximum lines.
- **Glyph rendering, two modes** (DECISIONS #20):
  - **Coverage glyphs** for screen text at small and medium sizes: rasterized at the exact pixel
    size with 4 horizontal subpixel positions, grayscale anti-aliasing, gamma-aware blending. Crisp
    and readable — the mode for the bulk of UI text.
  - **MSDF glyphs** (multi-channel signed distance fields) for text that is large, scaled by
    animation or transforms, or on world panels (§15): one glyph image serves every size, and
    edges stay sharp in 3D. This is the renderer UI path's MSDF text (renderer DECISIONS #35).
  - The choice is automatic by pixel size and transform (a threshold in settings), overridable
    per node (`text-rendering: crisp | scalable`).
  - **Color glyphs** (emoji: `COLR` v0, `CBDT`, `sbix`) as RGBA images in a color atlas (M7).
  - The rasterizer and the MSDF generator are the component's own (no C, no `unsafe`), checked
    against oracles (coverage sums, distance-field sign consistency).
- **Atlases**: glyphs and small images packed into atlas pages (skyline packer), one page format
  per kind (coverage `R8`, MSDF `Rgba8`, color `Rgba8`). Pages are plain images with dirty
  rectangles, which the bridge uploads; least-recently-used glyphs are evicted when a page is
  full and a new page would exceed the budget. Rasterization of new glyphs runs on the pool; a
  glyph not ready yet is drawn the next frame (never waited for; DECISIONS #30).
- **Untrusted text** (DECISIONS #42): limits on string length, combining marks per cluster,
  shaping work per paragraph and line count (excess truncated with a warning); an opt-in sanitizer
  for player content that neutralizes bidi overrides, control and invisible characters; user
  strings are bidi-isolated from their surroundings.
- **The editing model**: a **rope** buffer (DECISIONS #54) with grapheme-aware cursor movement (by character, word,
  line, bidi-aware visual order), selection, clipboard requests through `UiOutput`, **IME
  composition** (preedit text, candidate window position reported to the engine), undo and redo
  with coalescing, input filters (numeric, max length), password masking. Single-line and
  multi-line editors share it; multi-line editors virtualize lines and shape only the visible
  ones, so megabyte logs and consoles stay responsive. Syntax highlighting is a growth path (§20).

## 10. Paint and draw data (M2, DECISIONS #12, #23)

- **Draw lists.** Painting a node produces primitives in its `DrawList`: rounded rectangles
  (fill: solid, linear or radial gradient, image), borders (per-side widths and colors), box
  shadows (offset, blur, spread, inset), images and 9-slice images, glyph runs, lines and
  polylines, and custom meshes. A node repaints only when a paint-affecting property changed.
- **Tessellation** turns primitives into triangles with **feathered anti-aliasing** (a one
  physical pixel alpha ramp along edges, the technique of immediate-mode UI libraries), so the
  output needs only textured, vertex-colored triangles — exactly what the renderer's UI path
  draws. Rounded corners are tessellated by an error bound in pixels; shadows by a feathered
  ring approximating a Gaussian; gradients by vertex colors with subdivided stops.
- **The `UiMesh` format**: one vertex buffer (`position: [f32; 2]`, `uv: [f32; 2]`,
  `color: [u8; 4]` premultiplied sRGB, `kind: u8`), one `u32` index buffer, and **batches** —
  index range, texture (atlas page, image, external texture), clip rectangle in physical pixels,
  kind (solid/image, coverage text, MSDF text, color glyph, `Material(id)`). Batches are merged
  while texture, clip and kind agree, in painter's order. The format carries a version; kinds and
  attributes are `#[non_exhaustive]` (DECISIONS #49).
- **Custom UI materials** (DECISIONS #48): a node may paint with a registered `UiMaterialId` and a
  small typed parameter block (rarity shine, dissolve, animated bars); the bridge maps it to a
  renderer material, a renderer without one draws the plain image and reports it.
- **Clipping**: rectangular clip by scissor rectangles in batches; rounded clip and clip under
  rotation by geometric clipping for solid primitives, and by the parent's bounding rectangle
  otherwise (a rounded-mask clip is a renderer addition, §17).
- **Caching**: each node keeps its tessellated vertices; a **layer** (a subtree with a transform
  or opacity animation, or marked `will-change`) keeps its mesh and is moved by transforming
  vertices, not by re-tessellating. The frame's mesh is assembled from caches; the **damage
  list** (changed batches and their rectangles) lets the bridge upload only what changed. An
  unchanged frame produces the same mesh with no work.
- **Parallel**: dirty nodes are tessellated in parallel in fixed chunks; assembly is in order.

## 11. Input and events (M4, DECISIONS #24)

- **`UiInput` is plain data from the engine**: pointer events (id, kind — mouse, touch, pen —
  position, buttons, pressure), wheel (lines or pixels), keys (logical key, physical code,
  modifiers, repeat), text input, IME events (preedit, commit), **navigation actions**
  (`Up/Down/Left/Right`, `Confirm`, `Cancel`, `Next/PrevTab`, `PageUp/Down`, `Menu`, scroll axes)
  that the engine maps from gamepad, keyboard or remote, focus gain and loss of the window. A
  `winit` translation lives in the examples workspace.
- **Hit testing** against the displayed frame's geometry (§3), in reverse paint order, respecting
  transforms, clip, `pointer-events: none`, and per-node hit shapes (rounded corners by default;
  circles for radial menus). A spatial index of hit boxes is rebuilt only for changed layers.
- **Dispatch**: capture phase from the root, target, bubble phase back; any handler may stop
  propagation; **pointer capture** keeps a drag on its node when the pointer leaves it.
- **Gestures** from raw events: press/click with a slop, double click, long press, drag with a
  threshold, pan with inertia (scroll views), pinch and two-finger scroll on touch; all timing
  from `UiInput::time`.
- **Several users** (DECISIONS #44): every event carries a `UserId`; hover, capture, focus,
  modality and navigation memory are per user, and a root or subtree may be owned by a user
  (split-screen halves, character-select columns). One user by default.
- **Consumed input**: `UiOutput::consumed` says whether the pointer was over UI that takes input,
  whether a text field has keyboard focus, and which navigation actions the UI used, so the game
  does not shoot when the player clicks a button.
- **Output requests**: cursor icon, IME enable and candidate rectangle, clipboard read and write,
  open-URL requests, haptic hints for gamepads — all as data in `UiOutput` for the engine to act
  on.

## 12. Focus and navigation (M4, DECISIONS #25)

Games are played with gamepads; the UI must be fully usable without a pointer.

- **Focus** is one node per `Ui` (plus one per world panel with its own input). Focusable nodes
  are those with a `Focusable` behavior and not disabled or hidden.
- **Sequential navigation** (Tab, `NextTab`) follows tree order or explicit `tab-index`.
- **Spatial navigation** (D-pad, stick, arrow keys): from the focused node's rectangle, candidates
  in the direction are scored by distance along the axis, overlap on the cross axis and
  alignment; ties by tree order. Explicit links (`nav-up: #play`) override; **wrapping** and
  **memory** (a container returns focus to the child focused last, as inventories and tab bars
  expect) are per container.
- **Focus scopes and traps**: a modal or a popup traps navigation inside itself and restores the
  previous focus when closed; a scope can be the default target when nothing is focused, so the
  first gamepad input lands somewhere sensible.
- **Modality**: the last input kind sets `:focus-visible` and the `input(...)` condition, so focus
  rings and button prompts appear for gamepad and keyboard and disappear for the mouse.
- **Scroll into view**: focusing a node scrolls its scroll containers (smoothly, unless reduced
  motion) to reveal it.

### 12.1 Screen stack (M5, DECISIONS #45)

Each root may host a `ScreenStack`: push, pop, replace and modal layers; `Cancel` pops by
default; focus is saved when a screen is covered and restored when it is revealed; enter and exit
transitions; hooks `on_enter`, `on_exit`, `on_cover`, `on_reveal`; screens built lazily and
optionally kept alive while covered. Menu flows (main → options → controls → back) need no
per-game focus or back handling.

## 13. Animation (M4, DECISIONS #26)

- **Transitions** from style (`transition: background 120ms ease-out`) interpolate between
  computed values when a property changes, including from state changes (`:hover`).
- **Keyframe animations** (`@keyframes`, iteration count, direction, fill mode) from PSS, and
  **tweens** and **springs** from code (`ui.animate(node, Property::Opacity, 0.0, Spring::default())`)
  with completion callbacks.
- **Interpolated properties**: lengths, colors (in linear space), transforms, opacity, shadows,
  gradients with the same stops. Discrete properties switch at the midpoint or at the end.
- **Cheap animations**: `transform`, `opacity` and colors are paint-only; on a layer (§10) they
  move cached vertices, so a sliding menu costs neither layout nor tessellation. Animating a
  layout property (width, padding) relays out its boundary only.
- **Time is an input**: animations advance by `UiInput::time` (§3.1). **Reduced motion** (a
  setting) turns movement into fades or instant changes.

## 14. Widgets (M5 game set, M7 tool set; DECISIONS #8, #33)

Every widget is a function building nodes with behaviors, styled by the default theme, focusable
and navigable, usable from views and from the immediate facade.

| Set | Widgets | Milestone |
|---|---|---|
| Basics | label, rich text, image, icon, button, icon button, toggle, checkbox, radio group, slider (with steps), progress bar and ring, spinner | M5 |
| Containers | panel, scroll view (with inertia and gamepad scrolling), tabs, accordion, split pane, window (movable, resizable) | M5 |
| Overlays | popup, tooltip (delay, follow, collision), modal with focus trap, toast notifications, context popover | M5 |
| Text input | text field (single line, password, numeric), text area (multi-line), with IME | M5 |
| Game | key-binding prompt glyphs (from a glyph table per input device), radial menu, carousel / selector (‹ value ›), inventory grid with drag and drop, hold-to-confirm button, dialogue box with typewriter text | M5 |
| Tools | virtualized list, table (sortable columns, resizable, millions of rows), tree view (lazy children), menu bar and menus, context menu, combo box with search, color picker, property grid (fields from an `Inspect` trait), drag and drop between widgets, **docking** (tabs, splits, floating windows inside the root) | M7 |

- **Virtualization** (DECISIONS #33, #43): `Virtualizer` is a public runtime primitive —
  visible index range, fixed or measured item extents (cached, estimated for unmeasured items),
  recycling by key, scroll anchoring when content above changes. The list, table, tree and item
  grid are built on it, and so can a game's chat log or asset browser; a million rows cost what the
  visible rows cost.
- **The default theme** is a PSS sheet with dark and light themes, sized for both a TV at 3 m and
  a desktop at 60 cm (density variables), colorblind-safe accent colors, and focus rings that meet
  WCAG contrast.

## 15. World-space UI (M6, DECISIONS #29)

Two kinds:

- **World-anchored screen elements** — nameplates, health bars over enemies, quest markers,
  damage numbers. A node with `anchor: world(position)` is placed each frame by projecting a
  world position with the view-projection matrix the engine passes in `UiInput` (per camera).
  Options: hide when behind the camera or beyond a distance, scale with distance, **clamp to the
  screen edge** with an arrow (off-screen indicators), declutter overlapping markers by priority.
  Only positions change per frame: these are layers (§10), not relayouts.
- **Panels in the world** — a terminal on a wall, a diegetic wrist menu, VR-style panels. A root
  is rendered into a texture (the renderer's render-to-texture views, through the bridge) and
  shown on a mesh or a sprite by the game. Input arrives as panel coordinates: the engine casts a
  ray, finds the UV on the panel, and passes it as pointer events for that root (or uses
  `Ui::pointer_from_ray` for flat quad panels). Text on panels defaults to MSDF (§9).

## 16. Accessibility and localization (M7, DECISIONS #27, #28)

- **Screen readers**: the optional `pragma_ui_a11y` crate exports the tree as an AccessKit
  `TreeUpdate` (pure Rust) incrementally from the dirty set; roles, names, values, states and
  actions come from behaviors (`Pressable` → button, `TextEditing` → text input). The engine owns
  the platform adapter, as it owns the window.
- **Game accessibility settings** in the runtime: UI and text scale (relayout, not zoom), high
  contrast and colorblind themes (theme variables), reduced motion (§13), minimum hit-target
  size, hold-to-confirm instead of rapid presses, subtitles' readable defaults (background,
  size) in the theme.
- **Localization** is a hook, not a library: text can be a **key with arguments** resolved by the
  game's `Localizer` (Fluent, gettext, a spreadsheet — the game's choice). Changing the language
  re-resolves keys reactively, switches font fallback and direction, and relays out.
- **Pseudo-localization** (a debug setting) lengthens and accents every localized string to find
  clipped and hard-coded text before translators do.

## 17. Rendering integration (M6, DECISIONS #12, #34)

The `pragma_ui_renderer` bridge (layer 5) connects a `Ui` to `pragma_renderer`:

| UI output | Renderer input |
|---|---|
| `UiMesh` batches of screen roots | the 2D crate's UI path: indexed textured triangle lists with per-batch scissor rectangles, in display space after post, at native resolution (renderer DECISIONS #35) |
| atlas pages and their dirty rectangles | `Coverage` UI texture pages, created once and updated by dirty rectangle (`update_ui_texture`, renderer DECISIONS #55; DECISIONS #63) |
| images given to the UI | `Rgba8Srgb` UI texture pages (the bridge keeps a mapping `ImageId` → `UiTextureId`) |
| `Viewport` nodes (a 3D view, a minimap) | sampled renderer textures from render-to-texture views |
| world panel roots | render-to-texture targets; the game puts the texture on a mesh or sprite |

The bridge is a call per frame (`UiBridge::update(&mut commands, &output, layout_size)`, U4b)
plus setup; it holds no frame logic and does not re-send an unchanged frame. A different renderer implements the same mapping.

The GPU is reached through native Vulkan: the application opens `pragma_rhi`'s
`Provider::Native` and hands the adapter to the renderer; the bridge sees neither. `pragma_rhi`
has no other provider but Null (DECISIONS #71, #72; `tools/audit_workspace.py` checks `Cargo.lock`
against `[graph]` in `layers.toml`).

**GPU state loss** (DECISIONS #52, #71, #72): `Renderer::recover` restores the texture pages and the
layers under the ids they had, also when the device goes while pages are uploaded, so after a lost
device the bridge and the `Ui` do nothing. To send everything again to the **same** renderer, call
`UiBridge::release` and then `update`: the old pages are freed and the CPU copies the UI keeps are
sent anew. For **another** renderer the bridge forgets the one before with `UiBridge::invalidate`.
`invalidate` after a recovery of the same renderer would leak the pages, since nothing frees the
restored ones.

### Renderer additions (planned upstream work)

Extended in pragma.component-renderer first, by its own process, before the milestone that needs
them:

| Addition | Needed by | Notes |
|---|---|---|
| UI batch kinds: coverage text (`R8` atlas), MSDF text, color glyphs, premultiplied alpha | M6 | the renderer's UI path has textured triangles and MSDF text; the batch kind selects the fragment path |
| Per-batch transform and opacity | M6 (cached layers moved on the GPU instead of on the CPU) | until then the UI transforms vertices itself |
| UI drawn into render-to-texture targets (world panels) | M6 | the overlay path drawn into a non-surface target |
| Custom UI materials: a material per UI batch with a parameter block (DECISIONS #48) | M6 | without it `Material` batches draw as plain images |
| Rounded-rectangle clip masks | after 1.0 | stencil (renderer §13 lists stencil reference) or an SDF test per batch |
| Backdrop blur (frosted glass panels) | after 1.0 | a pass reading `Output` under the panel's rectangle |

## 18. Failure model (DECISIONS #30)

Every failure is a typed `UiError` (`#[non_exhaustive]`) returned from the call that observed it,
or a **degradation** recorded in the `UiReport`. From the game's point of view:

| Failure | Reaction |
|---|---|
| a style sheet does not parse (or a property value is invalid) | the previous sheet stays (an invalid declaration is skipped as in CSS); an error with line and column in the report |
| a font is malformed or missing glyphs | the font is rejected with an error; text falls back along the chain; uncovered characters render as placeholder boxes |
| an image is missing or not ready | a placeholder (theme-defined) is drawn; layout uses the declared size |
| an event handler, effect, behavior or custom paint panics | the panic is caught and its **staged changes are discarded** (DECISIONS #39); the owning behavior or effect is **quarantined** (disabled, the node marked in the inspector), the frame continues; `Ui::retry` re-enables it. Under `panic = "abort"` nothing can be caught, so handlers should return `Result`, which is reported the same way |
| NaN or infinite values from game data (sizes, positions, animation targets) | clamped to zero or the last good value; a warning |
| a reactive cycle or an effect that keeps writing | the settle limit stops it for the frame; a warning naming the signal |
| too deep, too many nodes, a too-long string | the operation is refused with an error; existing UI stays |
| an atlas page is full and the budget is reached | least-recently-used glyphs are evicted; if one frame needs more, the excess glyphs are drawn next frame and counted |
| out of memory | `try_reserve` → `UiError::OutOfMemory`; the operation is not applied, the UI stays usable |
| a cache reaches its budget | least-recently-used entries are evicted (DECISIONS #40); hit rates in the report |
| hostile player text (zalgo, bidi spoofing, huge strings) | limits truncate it, the sanitizer neutralizes it (DECISIONS #42); a warning |
| a sheet, theme or recording of an unknown version | refused with an error naming the version (DECISIONS #49) |
| the renderer lost its device | nothing to do here: `Renderer::recover` restores pages and layers (DECISIONS #71) |

No call blocks: font parsing, atlas rasterization and style reloads complete asynchronously and
are installed at the start of a later frame. Diagnostics are counters and a bounded ring of
warnings in the report, not log spam; `tracing` spans per stage. Every warning is a `UiWarning`
with a **stable code** (`UI0123`), the node's key path and a source location (DECISIONS #50), so
tests can assert "no warnings" and telemetry can aggregate them.

## 18a. Budgets: memory and work (DECISIONS #40, #41)

- **Memory**: every cache is bounded — shaping, line breaks and measures, matched rules,
  tessellation, glyph atlases, images — by bytes per kind in `UiSettings::budgets`, evicted
  least-recently-used by frame; nodes, signals and command buffers have hard limits and grow
  through `try_reserve`. The report shows usage, hits, misses and evictions per kind.
- **Work**: expensive work is metered in units — glyphs rasterized, paragraphs shaped, nodes
  mounted per frame. What exceeds the budget continues next frame: a glyph appears a frame later,
  a 50 000-node screen mounts progressively (`mount_progressive`) behind a placeholder, a theme
  switch restyles over a few frames. Units, not time, so the result is identical on every machine
  and in replays.

## 19. Settings, profiling, replay and debugging (DECISIONS #31, #32, #35)

- **`UiSettings`** (M1 structure): UI scale, scale modes, text rendering thresholds, atlas and
  glyph budgets, accessibility (§16), double-click and long-press timings, limits; applied without
  a stall — changes mark what they affect dirty.
- **Profiling** (M1): stage scopes with stable names, counters in every `UiReport` (nodes
  restyled, laid out, shaped, tessellated; batches; vertices; atlas uploads; signals flushed),
  `tracing` spans, an optional `puffin` feature.
- **Recording and replay** (M2): a `UiRecorder` stores commands and inputs; a replay must produce
  the same per-frame **mesh hash** on 1 and N workers. Replays are regression tests and CPU
  benchmarks whose work is identical between builds.
- **The test harness** (M1, grows each milestone; DECISIONS #51): the public crate
  `pragma_ui_test` — `UiTester` steps frames deterministically, finds nodes by key path, role,
  text or selector, drives mouse, touch, keyboard, gamepad actions and IME per user, asserts
  focus, styles, boxes, warnings and output requests, and dumps the laid-out tree as text for
  snapshot tests. The component's own tests use it, so games get the same tool.
- **The inspector** (M7): an overlay built with the immediate facade — the tree with selectors and
  computed styles, layout boxes (margin, padding, content), dirty-flash per stage, focus and
  navigation graph, event log, signal graph, per-node costs. Toggled by the game.

## 20. Growth paths

| Technique | Needs in the base (already designed) |
|---|---|
| Markup files (UXML/XAML-like) with hot reload, after 1.0 (DECISIONS #10) | views as data (builder API), PSS, keyed reconciliation |
| A visual UI editor | markup, the inspector, the immediate facade for the editor's own panels |
| Code editor widget (syntax highlighting) | the rope buffer and virtualized lines (§9), rich spans |
| SVG and vector icons | `DrawList` paths and tessellation (§10); a pure-Rust SVG parser by a later decision |
| Rich media (video in UI) | `Viewport` nodes with external textures |
| GPU tessellation, SDF shapes in shaders | the `UiMesh` batch kinds; renderer UI path additions |
| Multi-window tools (tear-off docking) | several roots with their own viewports; the engine owns windows |

## 21. Performance rules (DECISIONS #32)

- **Zero heap allocations per steady-state frame** (no structural changes), checked by a
  counting-allocator test, as in `pragma_core`'s `tests/alloc.rs`.
- **Work on change**: an idle frame does no style, layout, shaping or tessellation; one property
  change costs its node (and, for layout properties, its boundary).
- **Parallel where it pays**: roots are independent (separate trees of work sharing only
  read-mostly caches), style of many dirty nodes, layout of independent boundaries,
  shaping of new text, rasterization of new glyphs and tessellation of dirty nodes, in fixed
  chunks on the engine's pool.
- **Data-oriented**: SoA node tables, matched-rule sharing, `u32` indices, per-node caches; no
  per-node boxes on the hot path.
- **Budgets** (targets verified by benchmarks in M2–M5 and gated in M8; 8 logical cores):
  idle frame of a 10 000-node UI ≤ 20 µs; one bound text change in it ≤ 0.2 ms; full layout of
  10 000 nodes ≤ 2 ms on 1 worker; scrolling a 1 000 000-row virtualized table ≤ 0.3 ms per frame;
  tessellation of 10 000 primitives ≤ 1 ms on 1 worker; a typical HUD (≈ 300 nodes, a few
  bound values changing per frame) ≤ 0.1 ms.

## 22. Verification

- **Headless by construction**: the UI needs no window and no GPU; the whole frame runs in CI.
- **Mesh hashes**: every frame's `UiMesh` (vertices, indices, batches) is hashed; examples and
  replays compare hashes on 1 and N workers and across commits that do not change visuals.
- **Golden images** (M6, through the bridge): screens rendered on lavapipe compared to
  per-adapter hashes, as pragma_rhi and the renderer do.
- **Oracles** (proptest and cargo-fuzz): layout against **Taffy** as a reference implementation
  of flexbox and grid (a dev-dependency only, on the subset both implement); the PSS parser
  (never panics, round-trips); the cascade against a naive matcher; text breaking and bidi
  against the Unicode conformance tests; the atlas packer (no overlap); the reactive runtime
  against a naive recompute-everything model; reconciliation of keyed lists (the result equals a
  rebuild).
- **Input scripts** through `pragma_ui_test`: tests drive `UiInput` sequences (click, drag, gamepad navigation, IME) and
  assert focus, events and output requests.
- **Example `ui_sim`**: a vertical slice (a HUD with bound values, a menu navigated by gamepad
  actions, a text field, a virtualized list) on synthetic input with a per-frame mesh hash.
- **Examples with a window** (DECISIONS #36): a separate `examples/` workspace with `winit` and the
  renderer bridge, for real input, IME, DPI changes and resize.

## 23. Scalability map

The base is sized for a HUD and a few menus, and is designed so that each axis below grows by
adding to it, not by changing it (DECISIONS #55: registries, default methods,
`#[non_exhaustive]`, versioned formats).

| Axis | What grows | Mechanism already in the base |
|---|---|---|
| Number of nodes | 300 → 10⁴ → 10⁵ (editors, large inventories) | dirty-only stages, layout boundaries, matched-rule sharing, per-node caches, parallel chunks, progressive mounting (§18a) |
| Size of data shown | 10³ → 10⁶ rows, megabyte texts | `Virtualizer` (§14), `f64` scroll coordinates (§8), rope buffers and virtualized lines (§9) |
| Session length | minutes → days | bounded caches with eviction, stable memory (§18a); no unbounded logs (warnings in a ring) |
| Hostile content | player names, chat, mods | text limits and sanitizer (§9), versioned and fuzzed parsers (§7), quarantine and transactions (§18) |
| Cores | 1 → 16+ workers | roots, boundaries, shaping, rasterization and tessellation in fixed chunks; identical results on any count (§3.1) |
| Players | 1 → local multiplayer | `UserId` on every event; per-user focus, hover, modality (§11) |
| Screens and flows | a menu → a game's whole front end | `ScreenStack` with focus restoration (§12.1), lazy screens, keys and key paths (§4) |
| Visual ambition | boxes and text → shader effects | `Material` batches (§10), renderer additions (§17), GPU tessellation as a growth path (§20) |
| Third-party code | built-in widgets → a widget ecosystem | behaviors, registered properties and materials, `CustomLayout` / `CustomPaint`, public-API-only widgets, the test harness |
| Platforms and renderers | one renderer → any | renderer-neutral `UiMesh` (§10), platform-free input and output as data (§11) |
| Teams and content | programmers → artists, modders, QA | PSS with origins and hot reload (§7), stable warning codes, recordings and replays, `pragma_ui_test` (§19) |
