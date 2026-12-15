//! `Inspect`: the property protocol of the property grid (DECISIONS.md #67).
//!
//! The UI does not know the engine's reflection (engine DECISIONS #7: one reflection mechanism,
//! the runtime's type registry). It defines what a property grid needs — a tree of
//! [`Property`]s, each a name, a [`PropertyPath`], a [`PropertyKind`] (bool, integer and float
//! with range and step, text, enum, vector, color, group) and its current [`PropertyValue`] —
//! and the editor adapts its registry to it by implementing [`Inspect`].
//!
//! The grid **never writes**: a change is reported as a [`PropertyEdit`] (path, old and new
//! value, [`EditPhase`]) for the editor to apply as an undoable command. While a value is
//! dragged the edits are [`EditPhase::Preview`]; the drag's end gives one
//! [`EditPhase::Commit`] from the value before the drag to the last one, so one drag is one undo
//! step. A discrete change (a check box, a choice, a key step, typing) is a `Commit` at once.
//!
//! ```
//! use pragma_ui_widgets::inspect::{Inspect, Property, PropertyPath, PropertyTree};
//!
//! struct Light { intensity: f32, cast_shadows: bool }
//!
//! impl Inspect for Light {
//!     fn inspect(&self, at: &PropertyPath, out: &mut PropertyTree) {
//!         out.push(Property::float("Intensity", at.field("intensity"), f64::from(self.intensity))
//!             .with_range(0.0, 10.0, 0.1));
//!         out.push(Property::boolean("Cast shadows", at.field("cast_shadows"), self.cast_shadows));
//!     }
//! }
//!
//! let mut tree = PropertyTree::new();
//! Light { intensity: 2.0, cast_shadows: true }.inspect(&PropertyPath::root(), &mut tree);
//! assert_eq!(tree.properties[0].path.to_string(), "intensity");
//! ```

use core::fmt;
use core::panic::Location;
use std::sync::Arc;

use pragma_ui_runtime::Im;
use pragma_ui_runtime::core::hash::stable_hash;
use pragma_ui_runtime::core::tree::NodeKind;
use pragma_ui_runtime::style::{StateFlags, StyleRules};

use crate::behaviors::{DragInput, SliderInput};
use crate::{ImWidgets, Response, styles, text_child};

/// One step of a [`PropertyPath`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum PathSegment {
    /// A named field.
    Field(String),
    /// An element of a sequence.
    Index(u32),
}

/// Where a property is in the inspected value: `transform.position`, `materials[2].color`.
/// The editor's adapter makes them and reads them back to apply an edit.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropertyPath(pub Vec<PathSegment>);

impl PropertyPath {
    /// The empty path: the inspected value itself.
    #[must_use]
    pub const fn root() -> Self {
        Self(Vec::new())
    }

    /// This path and a field.
    #[must_use]
    pub fn field(&self, name: impl Into<String>) -> Self {
        let mut p = self.clone();
        p.0.push(PathSegment::Field(name.into()));
        p
    }

    /// This path and an index.
    #[must_use]
    pub fn index(&self, i: u32) -> Self {
        let mut p = self.clone();
        p.0.push(PathSegment::Index(i));
        p
    }
}

impl fmt::Display for PropertyPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, s) in self.0.iter().enumerate() {
            match s {
                PathSegment::Field(name) if i == 0 => f.write_str(name)?,
                PathSegment::Field(name) => write!(f, ".{name}")?,
                PathSegment::Index(n) => write!(f, "[{n}]")?,
            }
        }
        Ok(())
    }
}

/// What a property holds and how it is edited.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PropertyKind {
    /// A check box.
    Bool,
    /// An integer dragged in `min..=max` by `step` per key press.
    Int {
        /// The smallest value.
        min: i64,
        /// The largest value.
        max: i64,
        /// The key step (at least 1).
        step: i64,
    },
    /// An unsigned integer dragged in `min..=max` by `step` per key press.
    Uint {
        /// The smallest value.
        min: u64,
        /// The largest value.
        max: u64,
        /// The key step (at least 1).
        step: u64,
    },
    /// A number: a slider when both bounds are finite, a drag value otherwise.
    Float {
        /// The smallest value (may be `-inf`).
        min: f64,
        /// The largest value (may be `inf`).
        max: f64,
        /// The change per dragged pixel and per key press.
        step: f64,
    },
    /// Single-line text.
    Text,
    /// One of named variants; the selected variant's fields are the property's children.
    Enum {
        /// The variants' names.
        variants: Vec<String>,
    },
    /// Two to four numbers (X, Y, Z, W).
    Vector {
        /// The change per dragged pixel.
        step: f64,
    },
    /// A linear RGBA color with components in `0..=1`.
    Color {
        /// Whether alpha is edited.
        alpha: bool,
    },
    /// A group of child properties (a struct field, a component).
    Group,
    /// A sequence: its elements are the children (paths ending in an index).
    List,
    /// A value that may be absent: a check box for presence; the value, when present, is the
    /// children.
    Optional,
    /// A reference to an entity: shown, picked by the editor (not edited in the grid).
    Entity,
}

/// A property's value.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum PropertyValue {
    /// A group's (no value).
    None,
    /// A bool.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// An unsigned integer.
    Uint(u64),
    /// A number.
    Float(f64),
    /// Text.
    Text(String),
    /// The index of an enum variant.
    Enum(usize),
    /// Two to four numbers.
    Vector(Vec<f64>),
    /// Linear RGBA.
    Color([f32; 4]),
    /// A list's length.
    List(usize),
    /// Whether an optional value is present.
    Optional(bool),
    /// An entity: its id bits and the name shown.
    Entity {
        /// The entity's id.
        id: u64,
        /// What is shown.
        label: String,
    },
}

/// One property in a [`PropertyTree`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Property {
    /// The name shown.
    pub name: String,
    /// Where it is.
    pub path: PropertyPath,
    /// How it is edited.
    pub kind: PropertyKind,
    /// Its current value.
    pub value: PropertyValue,
    /// Shown but not editable.
    pub read_only: bool,
    /// Not shown.
    pub hidden: bool,
    /// The unit shown after the value ("m", "kg", "°").
    pub unit: Option<String>,
    /// A description for a tooltip (shown by the inspector overlay, roadmap M7).
    pub tooltip: Option<String>,
    /// Why the last change of this property was refused (`ReadOnly`, `OutOfRange`, …): the
    /// editor sets it from the registry's answer; the grid shows it under the property.
    pub error: Option<String>,
    /// The children: a group's or a list's elements, an enum variant's fields, an optional's
    /// value.
    pub children: Vec<Property>,
}

impl Property {
    fn new(name: &str, path: PropertyPath, kind: PropertyKind, value: PropertyValue) -> Self {
        Self {
            name: name.to_owned(),
            path,
            kind,
            value,
            read_only: false,
            hidden: false,
            unit: None,
            tooltip: None,
            error: None,
            children: Vec::new(),
        }
    }

    /// A bool.
    #[must_use]
    pub fn boolean(name: &str, path: PropertyPath, value: bool) -> Self {
        Self::new(name, path, PropertyKind::Bool, PropertyValue::Bool(value))
    }

    /// An integer without bounds, stepped by 1.
    #[must_use]
    pub fn int(name: &str, path: PropertyPath, value: i64) -> Self {
        let kind = PropertyKind::Int {
            min: i64::MIN,
            max: i64::MAX,
            step: 1,
        };
        Self::new(name, path, kind, PropertyValue::Int(value))
    }

    /// An unsigned integer without bounds, stepped by 1.
    #[must_use]
    pub fn uint(name: &str, path: PropertyPath, value: u64) -> Self {
        let kind = PropertyKind::Uint {
            min: 0,
            max: u64::MAX,
            step: 1,
        };
        Self::new(name, path, kind, PropertyValue::Uint(value))
    }

    /// A list of `elements` (their paths end in their index).
    #[must_use]
    pub fn list(name: &str, path: PropertyPath, elements: Vec<Property>) -> Self {
        let n = elements.len();
        let mut p = Self::new(name, path, PropertyKind::List, PropertyValue::List(n));
        p.children = elements;
        p
    }

    /// An optional value: `value` when present.
    #[must_use]
    pub fn optional(name: &str, path: PropertyPath, value: Option<Property>) -> Self {
        let present = value.is_some();
        let mut p = Self::new(
            name,
            path,
            PropertyKind::Optional,
            PropertyValue::Optional(present),
        );
        p.children = value.into_iter().collect();
        p
    }

    /// A reference to entity `id`, shown as `label`.
    #[must_use]
    pub fn entity(name: &str, path: PropertyPath, id: u64, label: &str) -> Self {
        Self::new(
            name,
            path,
            PropertyKind::Entity,
            PropertyValue::Entity {
                id,
                label: label.to_owned(),
            },
        )
    }

    /// A number without bounds, changed by 0.01 per pixel.
    #[must_use]
    pub fn float(name: &str, path: PropertyPath, value: f64) -> Self {
        let kind = PropertyKind::Float {
            min: f64::NEG_INFINITY,
            max: f64::INFINITY,
            step: 0.01,
        };
        Self::new(name, path, kind, PropertyValue::Float(value))
    }

    /// Text.
    #[must_use]
    pub fn text(name: &str, path: PropertyPath, value: &str) -> Self {
        Self::new(
            name,
            path,
            PropertyKind::Text,
            PropertyValue::Text(value.to_owned()),
        )
    }

    /// One of `variants`, `index` selected.
    #[must_use]
    pub fn enumeration(name: &str, path: PropertyPath, index: usize, variants: &[&str]) -> Self {
        let kind = PropertyKind::Enum {
            variants: variants.iter().map(|v| (*v).to_owned()).collect(),
        };
        Self::new(name, path, kind, PropertyValue::Enum(index))
    }

    /// Two to four numbers (more are cut off).
    #[must_use]
    pub fn vector(name: &str, path: PropertyPath, value: &[f64]) -> Self {
        let value = value.get(..value.len().min(4)).unwrap_or_default().to_vec();
        Self::new(
            name,
            path,
            PropertyKind::Vector { step: 0.01 },
            PropertyValue::Vector(value),
        )
    }

    /// A linear RGBA color.
    #[must_use]
    pub fn color(name: &str, path: PropertyPath, rgba: [f32; 4], alpha: bool) -> Self {
        Self::new(
            name,
            path,
            PropertyKind::Color { alpha },
            PropertyValue::Color(rgba),
        )
    }

    /// A group of `children`.
    #[must_use]
    pub fn group(name: &str, path: PropertyPath, children: Vec<Property>) -> Self {
        let mut p = Self::new(name, path, PropertyKind::Group, PropertyValue::None);
        p.children = children;
        p
    }

    /// Bounds and step of an integer or a number; the step of a vector.
    #[must_use]
    pub fn with_range(mut self, min: f64, max: f64, step: f64) -> Self {
        let step = if step.is_finite() && step > 0.0 {
            step
        } else {
            0.01
        };
        self.kind = match self.kind {
            #[allow(clippy::cast_possible_truncation)]
            PropertyKind::Int { .. } => PropertyKind::Int {
                min: min as i64,
                max: max as i64,
                step: (step as i64).max(1),
            },
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            PropertyKind::Uint { .. } => PropertyKind::Uint {
                min: min.max(0.0) as u64,
                max: max.max(0.0) as u64,
                step: (step as u64).max(1),
            },
            PropertyKind::Float { .. } => PropertyKind::Float { min, max, step },
            PropertyKind::Vector { .. } => PropertyKind::Vector { step },
            k => k,
        };
        self
    }

    /// The children: an enum variant's fields, more elements.
    #[must_use]
    pub fn with_children(mut self, children: Vec<Property>) -> Self {
        self.children = children;
        self
    }

    /// Not shown (a field marked hidden).
    #[must_use]
    pub const fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// The unit shown after the value.
    #[must_use]
    pub fn with_unit(mut self, unit: &str) -> Self {
        self.unit = Some(unit.to_owned());
        self
    }

    /// The tooltip text.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &str) -> Self {
        self.tooltip = Some(tooltip.to_owned());
        self
    }

    /// Why the last change was refused, shown under the property.
    #[must_use]
    pub fn with_error(mut self, error: &str) -> Self {
        self.error = Some(error.to_owned());
        self
    }

    /// Shown but not editable.
    #[must_use]
    pub const fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }
}

/// The properties a grid shows.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct PropertyTree {
    /// The top-level properties, in order.
    pub properties: Vec<Property>,
}

impl PropertyTree {
    /// No properties.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            properties: Vec::new(),
        }
    }

    /// Adds a property.
    pub fn push(&mut self, property: Property) {
        self.properties.push(property);
    }
}

/// A value that can show itself in a property grid. The editor implements it over the runtime's
/// type registry; tools and tests implement it by hand.
pub trait Inspect {
    /// Adds this value's properties, their paths under `at`, to `out`.
    fn inspect(&self, at: &PropertyPath, out: &mut PropertyTree);
}

/// Whether an edit is a preview during a drag or the final change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EditPhase {
    /// During a drag: the editor may show it without recording an undo step.
    Preview,
    /// The change to record (one undo step): `old` is the value before the whole drag.
    Commit,
}

/// A change the user asked for in a property grid.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PropertyEdit {
    /// The property.
    pub path: PropertyPath,
    /// Its value before (for a commit after a drag: before the drag).
    pub old: PropertyValue,
    /// The value asked for.
    pub new: PropertyValue,
    /// Preview or commit.
    pub phase: EditPhase,
}

/// What a property grid reports.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct GridResponse {
    /// The changes asked for this frame, in order.
    pub edits: Vec<PropertyEdit>,
    /// Each shown property's row node (a group's header), for context menus and tests.
    pub rows: Vec<(PropertyPath, pragma_ui_runtime::core::id::NodeId)>,
}

// -------------------------------------------------------------------------------------------
// The grid.

/// Drags in progress: (property key, value before the drag, last value).
#[derive(Debug, Default)]
struct GridDrags(Vec<(u64, PropertyValue, PropertyValue)>);

/// Records a change or the end of a drag of the property `key` as edits.
fn track(
    im: &mut Im<'_>,
    p: &Property,
    key: u64,
    dragging: bool,
    new: Option<PropertyValue>,
    out: &mut Vec<PropertyEdit>,
) {
    let Some(drags) = im.resource_or_insert_with(GridDrags::default) else {
        return;
    };
    let pos = drags.0.iter().position(|d| d.0 == key);
    let edit = |old: PropertyValue, new: PropertyValue, phase| PropertyEdit {
        path: p.path.clone(),
        old,
        new,
        phase,
    };
    match (new, dragging, pos) {
        (Some(new), true, None) => {
            drags.0.push((key, p.value.clone(), new.clone()));
            out.push(edit(p.value.clone(), new, EditPhase::Preview));
        }
        (Some(new), true, Some(i)) => {
            if let Some(d) = drags.0.get_mut(i) {
                d.2 = new.clone();
            }
            out.push(edit(p.value.clone(), new, EditPhase::Preview));
        }
        (Some(new), false, None) => out.push(edit(p.value.clone(), new, EditPhase::Commit)),
        (Some(new), false, Some(i)) => {
            let (_, start, _) = drags.0.swap_remove(i);
            out.push(edit(start, new, EditPhase::Commit));
        }
        (None, false, Some(i)) => {
            let (_, start, last) = drags.0.swap_remove(i);
            if start != last {
                out.push(edit(start, last, EditPhase::Commit));
            }
        }
        (None, _, _) => {}
    }
}

/// A number dragged horizontally; `label` before it. Returns the response (changed) and
/// whether a drag is in progress.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn drag_number(
    im: &mut Im<'_>,
    rules: &Arc<StyleRules>,
    label: Option<&str>,
    value: &mut f64,
    speed: f64,
    (min, max): (f64, f64),
    integer: bool,
) -> (Response, bool) {
    let s = styles(im);
    let node = im.node_kind(NodeKind::Element);
    im.style(node, rules);
    im.focusable(node);
    im.attach_once(node, DragInput::default);
    let frame = im.frame();
    let (delta, steps, dragging) = im.behavior::<DragInput>(node).map_or((0.0, 0, false), |b| {
        (
            if b.delta.0 == frame { b.delta.1 } else { 0.0 },
            if b.steps.0 == frame { b.steps.1 } else { 0 },
            b.dragging,
        )
    });
    let mut v = *value + f64::from(delta) * speed + f64::from(steps) * speed * 10.0;
    if integer {
        v = v.round();
    }
    v = v.clamp(min, max);
    let changed = v.is_finite() && v != *value;
    if changed {
        *value = v;
    }
    let text = if integer {
        format!("{}", *value as i64)
    } else {
        crate::format_value(*value as f32)
    };
    let text = match label {
        Some(l) => format!("{l} {text}"),
        None => text,
    };
    text_child(im, node, &s.button_text, &text);
    let mut r = Response::new(im.ui(), node);
    r.changed = changed;
    (r, dragging)
}

fn format_property(p: &Property) -> String {
    match &p.value {
        PropertyValue::None => String::new(),
        PropertyValue::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
        PropertyValue::Int(i) => i.to_string(),
        PropertyValue::Uint(i) => i.to_string(),
        PropertyValue::List(n) => format!("{n} elements"),
        PropertyValue::Optional(b) => if *b { "some" } else { "none" }.to_owned(),
        PropertyValue::Entity { id, label } => format!("{label} (#{id:x})"),
        PropertyValue::Float(f) => format!("{f:.3}"),
        PropertyValue::Text(t) => t.clone(),
        PropertyValue::Enum(i) => match &p.kind {
            PropertyKind::Enum { variants } => variants.get(*i).cloned().unwrap_or_default(),
            _ => i.to_string(),
        },
        PropertyValue::Vector(v) => v
            .iter()
            .map(|c| format!("{c:.2}"))
            .collect::<Vec<_>>()
            .join(", "),
        PropertyValue::Color(c) => format!("{:.2}, {:.2}, {:.2}, {:.2}", c[0], c[1], c[2], c[3]),
    }
}

const AXES: [&str; 4] = ["X", "Y", "Z", "W"];
const CHANNELS: [&str; 4] = ["R", "G", "B", "A"];

#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]
fn property(
    im: &mut Im<'_>,
    p: &Property,
    out: &mut Vec<PropertyEdit>,
    rows: &mut Vec<(PropertyPath, pragma_ui_runtime::core::id::NodeId)>,
) {
    let s = styles(im);
    let key = stable_hash(&p.path);
    if p.hidden {
        return;
    }
    if matches!(p.kind, PropertyKind::Group | PropertyKind::List) {
        let title = match p.value {
            PropertyValue::List(n) => format!("{} [{n}]", p.name),
            _ => p.name.clone(),
        };
        let section = im.id(key).collapsing(&title, |im| {
            for c in &p.children {
                property(im, c, out, rows);
            }
        });
        // Groups start open the first time they are seen.
        let header = section.header.node;
        rows.push((p.path.clone(), header));
        let fresh = im
            .behavior::<crate::Collapsible>(header)
            .is_some_and(|c| c.toggled == 0 && !c.open);
        if fresh && let Some(c) = im.behavior_mut::<crate::Collapsible>(header) {
            c.open = true;
            c.toggled = u64::MAX;
        }
        return;
    }
    let row = im.id(key).node();
    im.style(row, &s.property_row);
    rows.push((p.path.clone(), row));
    im.children(row, |im| {
        let name = im.text_node();
        im.style(name, &s.property_name);
        im.text(name, &p.name);
        let value = im.node();
        im.style(value, &s.property_value);
        im.children(value, |im| {
            if p.read_only {
                let t = im.text_node();
                im.style(t, &s.label_muted);
                im.text(t, &format_property(p));
                return;
            }
            let compact = Arc::new({
                let mut r = *s.drag_value;
                r.base = r
                    .base
                    .min_width(0.0)
                    .grow(1.0)
                    .basis(0.0)
                    .padding_xy(4.0, s.theme.widget_padding_y);
                r
            });
            match (&p.kind, &p.value) {
                (PropertyKind::Optional, PropertyValue::Optional(v)) => {
                    let mut b = *v;
                    if im.checkbox("", &mut b).changed {
                        track(im, p, key, false, Some(PropertyValue::Optional(b)), out);
                    }
                }
                (PropertyKind::Uint { min, max, step }, PropertyValue::Uint(v)) => {
                    let mut f = *v as f64;
                    let speed = (*step as f64 / 4.0).max(0.25);
                    let (r, dragging) = drag_number(
                        im,
                        &compact,
                        None,
                        &mut f,
                        speed,
                        (*min as f64, *max as f64),
                        true,
                    );
                    #[allow(clippy::cast_sign_loss)]
                    let new = r.changed.then_some(PropertyValue::Uint(f.max(0.0) as u64));
                    track(im, p, key, dragging, new, out);
                }
                (PropertyKind::Bool, PropertyValue::Bool(v)) => {
                    let mut b = *v;
                    if im.checkbox("", &mut b).changed {
                        track(im, p, key, false, Some(PropertyValue::Bool(b)), out);
                    }
                }
                (PropertyKind::Int { min, max, step }, PropertyValue::Int(v)) => {
                    let mut f = *v as f64;
                    let speed = (*step as f64 / 4.0).max(0.25);
                    let (r, dragging) = drag_number(
                        im,
                        &compact,
                        None,
                        &mut f,
                        speed,
                        (*min as f64, *max as f64),
                        true,
                    );
                    let new = r.changed.then_some(PropertyValue::Int(f as i64));
                    track(im, p, key, dragging, new, out);
                }
                (PropertyKind::Float { min, max, step }, PropertyValue::Float(v))
                    if min.is_finite() && max.is_finite() =>
                {
                    let mut f = *v as f32;
                    let r = im.slider("", &mut f, (*min as f32)..=(*max as f32));
                    let dragging = im
                        .behavior::<SliderInput>(r.node)
                        .is_some_and(|b| b.dragging);
                    let mut nv = f64::from(f);
                    if *step > 0.0 {
                        nv = ((nv - min) / step).round() * step + min;
                    }
                    let new = r
                        .changed
                        .then_some(PropertyValue::Float(nv.clamp(*min, *max)));
                    track(im, p, key, dragging, new, out);
                }
                (PropertyKind::Float { min, max, step }, PropertyValue::Float(v)) => {
                    let mut f = *v;
                    let (r, dragging) =
                        drag_number(im, &compact, None, &mut f, *step, (*min, *max), false);
                    let new = r.changed.then_some(PropertyValue::Float(f));
                    track(im, p, key, dragging, new, out);
                }
                (PropertyKind::Text, PropertyValue::Text(v)) => {
                    let mut t = v.clone();
                    if im.text_field(&mut t).changed {
                        track(im, p, key, false, Some(PropertyValue::Text(t)), out);
                    }
                }
                (PropertyKind::Enum { variants }, PropertyValue::Enum(i)) => {
                    let names: Vec<&str> = variants.iter().map(String::as_str).collect();
                    let mut sel = *i;
                    if im.combo(&mut sel, &names).changed {
                        track(im, p, key, false, Some(PropertyValue::Enum(sel)), out);
                    }
                }
                (PropertyKind::Vector { step }, PropertyValue::Vector(v)) => {
                    let mut new = None;
                    let mut any_drag = false;
                    for (i, c) in v.iter().enumerate() {
                        let mut f = *c;
                        let (r, dragging) = drag_number(
                            im,
                            &compact,
                            AXES.get(i).copied(),
                            &mut f,
                            *step,
                            (f64::NEG_INFINITY, f64::INFINITY),
                            false,
                        );
                        any_drag |= dragging;
                        if r.changed {
                            let mut nv = v.clone();
                            if let Some(slot) = nv.get_mut(i) {
                                *slot = f;
                            }
                            new = Some(PropertyValue::Vector(nv));
                        }
                    }
                    track(im, p, key, any_drag, new, out);
                }
                (PropertyKind::Color { alpha }, PropertyValue::Color(c)) => {
                    let swatch = im.node();
                    let color =
                        pragma_ui_runtime::core::color::LinearColor::new(c[0], c[1], c[2], c[3])
                            .to_srgb();
                    let rules = Arc::new({
                        let mut r = *s.color_swatch;
                        r.base = r.base.background(color);
                        r
                    });
                    im.style(swatch, &rules);
                    im.state(swatch, StateFlags::CHECKED, false);
                    let n = if *alpha { 4 } else { 3 };
                    let mut new = None;
                    let mut any_drag = false;
                    for i in 0..n {
                        let mut f = f64::from(c.get(i).copied().unwrap_or(0.0));
                        let (r, dragging) = drag_number(
                            im,
                            &compact,
                            CHANNELS.get(i).copied(),
                            &mut f,
                            0.005,
                            (0.0, 1.0),
                            false,
                        );
                        any_drag |= dragging;
                        if r.changed {
                            let mut nv = *c;
                            if let Some(slot) = nv.get_mut(i) {
                                *slot = f as f32;
                            }
                            new = Some(PropertyValue::Color(nv));
                        }
                    }
                    track(im, p, key, any_drag, new, out);
                }
                _ => {
                    let t = im.text_node();
                    im.style(t, &s.label_muted);
                    im.text(t, &format_property(p));
                }
            }
            if let Some(unit) = &p.unit {
                let u = im.text_node();
                im.style(u, &s.label_muted);
                im.text(u, unit);
            }
        });
    });
    if let Some(error) = &p.error {
        let e = im.id((key, "error")).text_node();
        im.style(e, &s.property_error);
        im.text(e, error);
    }
    // An enum variant's fields, an optional's value: indented under the row.
    if !p.children.is_empty() {
        let body = im.id((key, "children")).node();
        im.style(body, &s.collapsing_body);
        im.children(body, |im| {
            for c in &p.children {
                property(im, c, out, rows);
            }
        });
    }
}

pub(crate) fn property_grid(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    tree: &PropertyTree,
) -> GridResponse {
    let s = styles(im);
    let node = im.node_at(NodeKind::Element, at);
    im.style(node, &s.column);
    let mut out = GridResponse::default();
    im.children(node, |im| {
        for p in &tree.properties {
            property(im, p, &mut out.edits, &mut out.rows);
        }
    });
    out
}
