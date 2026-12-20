//! Parser and selector model for PSS (pragma style sheets).
//!
//! This first implementation deliberately keeps declaration values as source text. The parser
//! validates sheet structure and selectors without tying the language front-end to the typed
//! style model; property parsing can then report an invalid declaration without losing the rest
//! of the sheet.

use core::fmt;

use pragma_ui_core::color::Color;
use pragma_ui_core::geometry::{Corners, Edges};
use pragma_ui_core::length::Length;
use pragma_ui_core::props::{Dimension, Display, FlexDirection};

/// A byte offset and one-based line and column in a PSS source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SourceLocation {
    /// Byte offset from the beginning of the source.
    pub offset: usize,
    /// One-based line number.
    pub line: usize,
    /// One-based column number.
    pub column: usize,
}

/// A syntax error in a PSS sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleSheetError {
    /// Where parsing failed.
    pub location: SourceLocation,
    /// Human-readable reason.
    pub message: &'static str,
}

impl fmt::Display for StyleSheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: {}",
            self.location.line, self.location.column, self.message
        )
    }
}

impl std::error::Error for StyleSheetError {}

/// A custom-property substitution error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariableError {
    /// A `var()` expression has no valid custom-property name or closing parenthesis.
    InvalidExpression,
    /// A variable was not defined and no fallback was supplied.
    Missing(String),
    /// Substitution found a cycle and no fallback applied.
    Cycle(String),
    /// Substitution exceeded the recursion limit.
    TooDeep,
}

impl fmt::Display for VariableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidExpression => f.write_str("invalid var() expression"),
            Self::Missing(name) => write!(f, "undefined custom property {name}"),
            Self::Cycle(name) => write!(f, "cyclic custom property {name}"),
            Self::TooDeep => f.write_str("custom property substitution is too deep"),
        }
    }
}

impl std::error::Error for VariableError {}

/// A parsed style sheet. Version 1 sheets start with `@pss 1;`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyleSheet {
    /// The language version declared by the source.
    pub version: u16,
    /// Rules in source order.
    pub rules: Vec<StyleRule>,
    /// Named sets of custom properties declared by `@theme` blocks.
    pub themes: Vec<StyleTheme>,
    /// Named keyframe sequences declared by `@keyframes`.
    pub keyframes: Vec<StyleKeyframes>,
}

/// A named sequence of custom-property keyframes.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleKeyframes {
    /// Animation name.
    pub name: String,
    /// Stops in strictly increasing progress order (`0.0..=1.0`).
    pub stops: Vec<KeyframeStop>,
    /// Source location of the at-rule.
    pub location: SourceLocation,
}

/// One keyframe stop and its custom-property declarations.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframeStop {
    /// Normalized progress from `0.0` to `1.0`.
    pub offset: f32,
    /// Declarations authored at this stop.
    pub declarations: Vec<Declaration>,
    /// Source location of the stop.
    pub location: SourceLocation,
}

/// One rule and its declarations, preserving source order.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRule {
    /// The selectors sharing this declaration block.
    pub selectors: Vec<Selector>,
    /// Declarations in source order.
    pub declarations: Vec<Declaration>,
    /// Conditions inherited from enclosing `@when` blocks.
    pub conditions: Vec<StyleCondition>,
    /// The rule's source location.
    pub location: SourceLocation,
    /// Source-order index within the sheet.
    pub source_order: u32,
}

/// A named group of custom properties declared with `@theme`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleTheme {
    /// Theme name.
    pub name: String,
    /// Custom property values in source order.
    pub variables: Vec<Declaration>,
    /// Source location of the block.
    pub location: SourceLocation,
}

/// A retained `@when` expression. Its evaluation is supplied by the UI root's environment.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleCondition {
    /// Condition expression without the `@when` keyword.
    pub expression: String,
    /// Parsed predicate.
    pub predicate: ConditionPredicate,
    /// Source location of the condition.
    pub location: SourceLocation,
}

/// Input kinds accepted by `@when input(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputModality {
    /// Pointer input from a mouse.
    Mouse,
    /// Pointer input from touch.
    Touch,
    /// Gamepad input.
    Gamepad,
    /// Keyboard input.
    Keyboard,
}

/// A relational operator in a size condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    /// Strictly less than.
    Less,
    /// Less than or equal to.
    LessEqual,
    /// Equal to.
    Equal,
    /// Greater than or equal to.
    GreaterEqual,
    /// Strictly greater than.
    Greater,
}

/// A validated predicate used by a `@when` rule.
#[derive(Debug, Clone, PartialEq)]
pub enum ConditionPredicate {
    /// Matches the current input modality.
    Input(InputModality),
    /// Compares the root's logical width.
    Width(Comparison, f32),
    /// Compares the root's logical height.
    Height(Comparison, f32),
    /// Compares the root's width divided by its height.
    AspectRatio(Comparison, f32),
    /// Matches a named application setting flag.
    Setting(String),
}

/// Environment values used to evaluate a `@when` condition for a UI root.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConditionEnvironment<'a> {
    /// Active input modality, if known.
    pub input: Option<InputModality>,
    /// Root width in logical pixels.
    pub width: f32,
    /// Root height in logical pixels.
    pub height: f32,
    /// Enabled application setting names.
    pub settings: &'a [&'a str],
}

impl StyleCondition {
    /// Evaluates this condition in the supplied root environment.
    #[must_use]
    pub fn matches(&self, environment: ConditionEnvironment<'_>) -> bool {
        match &self.predicate {
            ConditionPredicate::Input(input) => environment.input == Some(*input),
            ConditionPredicate::Width(op, value) => compare(environment.width, *op, *value),
            ConditionPredicate::Height(op, value) => compare(environment.height, *op, *value),
            ConditionPredicate::AspectRatio(op, value) => {
                environment.height > 0.0
                    && compare(environment.width / environment.height, *op, *value)
            }
            ConditionPredicate::Setting(name) => environment.settings.contains(&name.as_str()),
        }
    }
}

fn compare(actual: f32, op: Comparison, value: f32) -> bool {
    if !actual.is_finite() || !value.is_finite() {
        return false;
    }
    match op {
        Comparison::Less => actual < value,
        Comparison::LessEqual => actual <= value,
        Comparison::Equal => actual == value,
        Comparison::GreaterEqual => actual >= value,
        Comparison::Greater => actual > value,
    }
}

/// A property and its unparsed value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    /// CSS property name (custom properties retain their leading `--`).
    pub property: String,
    /// Value text, trimmed of surrounding whitespace.
    pub value: String,
    /// Declaration source location.
    pub location: SourceLocation,
}

/// A PSS declaration could not be converted to the typed style model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarationError {
    /// Property that failed conversion.
    pub property: String,
    /// The unsupported or malformed value.
    pub value: String,
    /// Where this declaration was written in the stylesheet.
    pub location: SourceLocation,
}

impl fmt::Display for DeclarationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid PSS declaration {}: {} at {}:{}",
            self.property, self.value, self.location.line, self.location.column
        )
    }
}

impl std::error::Error for DeclarationError {}

impl Declaration {
    /// Applies this declaration to a typed style.
    ///
    /// This initial property set covers common editor and tool layouts. Values may reference
    /// custom properties from `theme`; unsupported properties return an error so callers can
    /// skip only the invalid declaration and keep the rest of the rule.
    pub fn apply_to(
        &self,
        style: crate::Style,
        theme: Option<&StyleTheme>,
    ) -> Result<crate::Style, DeclarationError> {
        let variables = StyleVariables::from_theme(theme);
        self.apply_to_with_variables(style, &variables)
    }

    /// Applies this declaration using an inherited custom-property set.
    pub fn apply_to_with_variables(
        &self,
        mut style: crate::Style,
        variables: &StyleVariables,
    ) -> Result<crate::Style, DeclarationError> {
        let value = if self.value.contains("var(") {
            variables
                .resolve_value(&self.value)
                .map_err(|_| self.error())?
        } else {
            self.value.clone()
        };
        let bad = || self.error();
        match self.property.as_str() {
            "background" | "background-color" => {
                style.visual.background = parse_color(&value).ok_or_else(bad)?
            }
            "color" => style.visual.text.color = parse_color(&value).ok_or_else(bad)?,
            "border-color" => style.visual.border_color = parse_color(&value).ok_or_else(bad)?,
            "border-radius" => {
                style.visual.radius = Corners::all(parse_number(&value).ok_or_else(bad)?)
            }
            "border-width" => {
                style.layout.border = Edges::all(parse_number(&value).ok_or_else(bad)?)
            }
            "font-size" => style.visual.text.size = parse_number(&value).ok_or_else(bad)?,
            "gap" | "row-gap" | "column-gap" => {
                let length = parse_length(&value).ok_or_else(bad)?;
                if self.property == "gap" || self.property == "row-gap" {
                    style.layout.row_gap = length;
                }
                if self.property == "gap" || self.property == "column-gap" {
                    style.layout.gap = length;
                }
            }
            "width" => style.layout.width = parse_dimension(&value).ok_or_else(bad)?,
            "height" => style.layout.height = parse_dimension(&value).ok_or_else(bad)?,
            "min-width" => style.layout.min_width = parse_dimension(&value).ok_or_else(bad)?,
            "min-height" => style.layout.min_height = parse_dimension(&value).ok_or_else(bad)?,
            "max-width" => style.layout.max_width = parse_dimension(&value).ok_or_else(bad)?,
            "max-height" => style.layout.max_height = parse_dimension(&value).ok_or_else(bad)?,
            "padding" => style.layout.padding = parse_edges(&value).ok_or_else(bad)?,
            "margin" => style.layout.margin = parse_edges(&value).ok_or_else(bad)?,
            "display" => match value.trim() {
                "none" => style.layout.display = Display::None,
                "flex" | "block" => style.layout.display = Display::Visible,
                _ => return Err(bad()),
            },
            "flex-direction" => {
                style.layout.direction = match value.trim() {
                    "row" => FlexDirection::Row,
                    "column" => FlexDirection::Column,
                    "row-reverse" => FlexDirection::RowReverse,
                    "column-reverse" => FlexDirection::ColumnReverse,
                    _ => return Err(bad()),
                }
            }
            _ => return Err(bad()),
        }
        Ok(style)
    }

    fn error(&self) -> DeclarationError {
        DeclarationError {
            property: self.property.clone(),
            value: self.value.clone(),
            location: self.location,
        }
    }
}

fn parse_number(source: &str) -> Option<f32> {
    let value = source
        .trim()
        .strip_suffix("px")
        .unwrap_or(source.trim())
        .parse::<f32>()
        .ok()?;
    (value.is_finite() && value >= 0.0).then_some(value)
}

pub(crate) fn parse_length(source: &str) -> Option<Length> {
    let s = source.trim();
    if s == "0" {
        return Some(Length::Px(0.0));
    }
    let units = [
        ("rem", 3_u8),
        ("px", 0_u8),
        ("%", 1),
        ("em", 2),
        ("vw", 4),
        ("vh", 5),
        ("vmin", 6),
    ];
    for (unit, kind) in units {
        if let Some(number) = s.strip_suffix(unit) {
            let value = number.trim().parse::<f32>().ok()?;
            if !value.is_finite() || value < 0.0 {
                return None;
            }
            return Some(match kind {
                0 => Length::Px(value),
                1 => Length::Percent(value),
                2 => Length::Em(value),
                3 => Length::Rem(value),
                4 => Length::Vw(value),
                5 => Length::Vh(value),
                _ => Length::Vmin(value),
            });
        }
    }
    None
}

fn parse_dimension(source: &str) -> Option<Dimension> {
    if source.trim() == "auto" {
        Some(Dimension::Auto)
    } else {
        parse_length(source).map(Dimension::Length)
    }
}

fn parse_edges(source: &str) -> Option<Edges<Length>> {
    let values = source
        .split_whitespace()
        .map(parse_length)
        .collect::<Option<Vec<_>>>()?;
    match values.as_slice() {
        [all] => Some(Edges::all(*all)),
        [vertical, horizontal] => Some(Edges::new(*vertical, *horizontal, *vertical, *horizontal)),
        [top, horizontal, bottom] => Some(Edges::new(*top, *horizontal, *bottom, *horizontal)),
        [top, right, bottom, left] => Some(Edges::new(*top, *right, *bottom, *left)),
        _ => None,
    }
}

pub(crate) fn parse_color(source: &str) -> Option<Color> {
    let s = source.trim();
    match s {
        "transparent" => return Some(Color::TRANSPARENT),
        "black" => return Some(Color::BLACK),
        "white" => return Some(Color::WHITE),
        _ => {}
    }
    if let Some(hex) = s.strip_prefix('#') {
        let expand = |c: char| c.to_digit(16).map(|v| v.saturating_mul(17) as u8);
        return match hex.len() {
            3 => {
                let mut chars = hex.chars();
                Some(Color::rgb(
                    expand(chars.next()?)?,
                    expand(chars.next()?)?,
                    expand(chars.next()?)?,
                ))
            }
            6 => u32::from_str_radix(hex, 16)
                .ok()
                .map(|rgb| Color::from_hex((rgb << 8) | 0xff)),
            8 => u32::from_str_radix(hex, 16).ok().map(Color::from_hex),
            _ => None,
        };
    }
    let rgba = s.strip_prefix("rgba(").and_then(|v| v.strip_suffix(')'));
    let rgb = s.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')'));
    if let Some(components) = rgba.or(rgb) {
        let values = components.split(',').map(str::trim).collect::<Vec<_>>();
        if values.len() != if rgba.is_some() { 4 } else { 3 } {
            return None;
        }
        let channel = |value: &str| value.parse::<u8>().ok();
        let r = channel(values.first().copied()?)?;
        let g = channel(values.get(1).copied()?)?;
        let b = channel(values.get(2).copied()?)?;
        let a = if let Some(alpha) = values.get(3) {
            let alpha = alpha.parse::<f32>().ok()?;
            if !alpha.is_finite() || !(0.0..=1.0).contains(&alpha) {
                return None;
            }
            (alpha * 255.0).round() as u8
        } else {
            255
        };
        return Some(Color::rgba(r, g, b, a));
    }
    None
}

/// A selector chain, ordered from the leftmost to rightmost compound.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selector {
    /// Compounds and the combinator connecting each compound to its predecessor.
    pub parts: Vec<SelectorPart>,
    /// CSS specificity as `(id, class/pseudo, type)`.
    pub specificity: (u16, u16, u16),
}

/// The selector-visible properties of one node, from a root to a candidate node.
///
/// Call [`Selector::matches`] with the complete root-to-node path. Keeping this input separate
/// from the retained tree lets widgets, the immediate facade and the inspector use the same
/// matcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectorNode<'a> {
    /// The node kind name, such as `element`, `text`, or `button`.
    pub kind: &'a str,
    /// Optional node name selected by `#name`.
    pub name: Option<&'a str>,
    /// Classes on this node.
    pub classes: &'a [&'a str],
    /// Node interaction flags used by state pseudo-classes.
    pub state: crate::StateFlags,
    /// One-based index among element siblings.
    pub child_index: u32,
    /// Whether this node is the last child of its parent.
    pub is_last_child: bool,
    /// Whether this node or a descendant has focus.
    pub focus_within: bool,
}

/// A compound and its relationship to the previous compound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectorPart {
    /// The compound selector.
    pub compound: CompoundSelector,
    /// Relationship to the preceding compound; `None` for the first.
    pub combinator: Option<Combinator>,
}

/// A set of simple selectors that must all match the same node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CompoundSelector {
    /// Simple selectors in source order.
    pub simples: Vec<SimpleSelector>,
}

/// Supported relationships between selector compounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// Whitespace descendant relationship.
    Descendant,
    /// Direct child relationship (`>`).
    Child,
}

/// A type, class, name, or pseudo-class selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimpleSelector {
    /// Element type, matching `NodeKind::name()`.
    Type(String),
    /// Universal selector (`*`).
    Universal,
    /// Class name (`.name`).
    Class(String),
    /// Node name (`#name`).
    Name(String),
    /// Supported pseudo-class.
    Pseudo(PseudoClass),
}

/// Pseudo-classes in the PSS v1 selector grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PseudoClass {
    /// Pointer is over the node.
    Hover,
    /// Node is pressed.
    Active,
    /// Node has keyboard focus.
    Focus,
    /// Node has focus visible from keyboard/gamepad navigation.
    FocusVisible,
    /// Node or a descendant has focus.
    FocusWithin,
    /// Node is disabled.
    Disabled,
    /// Node is checked or expanded.
    Checked,
    /// Node is selected.
    Selected,
    /// Node is its parent's first child.
    FirstChild,
    /// Node is its parent's last child.
    LastChild,
    /// Node's one-based child position matches this `an+b` expression.
    NthChild(NthChild),
}

/// The `an+b` expression used by `:nth-child()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NthChild {
    /// Multiplier in the `an+b` expression; matching positions are one-based.
    pub a: i32,
    /// Offset from the sequence index.
    pub b: i32,
}

impl NthChild {
    /// Whether this expression matches a one-based child position.
    #[must_use]
    pub fn matches(self, position: u32) -> bool {
        if position == 0 {
            return false;
        }
        let n = i64::from(position);
        let a = i64::from(self.a);
        let b = i64::from(self.b);
        if a == 0 {
            return n == b;
        }
        let Some(delta) = n.checked_sub(b) else {
            return false;
        };
        delta.checked_rem(a) == Some(0)
            && delta.checked_div(a).is_some_and(|quotient| quotient >= 0)
    }
}

impl StyleTheme {
    /// Gets a custom property declared by this theme, including its leading `--`.
    #[must_use]
    pub fn variable(&self, name: &str) -> Option<&str> {
        self.variables
            .iter()
            .rev()
            .find(|declaration| declaration.property == name)
            .map(|declaration| declaration.value.as_str())
    }

    /// Resolves `var(--name)` references against this theme's custom properties.
    ///
    /// A fallback may be supplied as `var(--name, fallback)`. Recursive references are bounded
    /// to 64 levels; a missing variable without a fallback returns an error.
    pub fn resolve_value(&self, value: &str) -> Result<String, VariableError> {
        let variables = self
            .variables
            .iter()
            .map(|d| (d.property.clone(), d.value.clone()))
            .collect::<Vec<_>>();
        resolve_variables(value, &variables, &mut Vec::new(), 0)
    }
}

/// Inherited custom properties after applying a theme and matching selector rules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StyleVariables {
    values: Vec<(String, String)>,
}

impl StyleVariables {
    /// Starts with the custom properties of a theme, if any.
    #[must_use]
    pub fn from_theme(theme: Option<&StyleTheme>) -> Self {
        let mut variables = Self::default();
        if let Some(theme) = theme {
            for declaration in &theme.variables {
                variables.set(&declaration.property, &declaration.value);
            }
        }
        variables
    }

    /// The current value of a custom property.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Resolves `var()` references, including nested fallbacks.
    pub fn resolve_value(&self, value: &str) -> Result<String, VariableError> {
        resolve_variables(value, &self.values, &mut Vec::new(), 0)
    }

    /// Sets or replaces a custom-property string value.
    pub fn set(&mut self, name: &str, value: &str) {
        if let Some((_, current)) = self.values.iter_mut().find(|(key, _)| key == name) {
            current.clear();
            current.push_str(value);
        } else if self.values.try_reserve(1).is_ok() {
            self.values.push((name.to_owned(), value.to_owned()));
        }
    }
}

fn resolve_variables(
    value: &str,
    variables: &[(String, String)],
    stack: &mut Vec<String>,
    depth: u8,
) -> Result<String, VariableError> {
    if depth >= 64 {
        return Err(VariableError::TooDeep);
    }
    let mut output = String::new();
    let mut cursor = 0;
    while let Some((start, end)) = next_var(value, cursor)? {
        output.push_str(
            value
                .get(cursor..start)
                .ok_or(VariableError::InvalidExpression)?,
        );
        let body = value
            .get(start.saturating_add(4)..end.saturating_sub(1))
            .ok_or(VariableError::InvalidExpression)?;
        let (name, fallback) = split_fallback(body)?;
        if !name.starts_with("--") || name.len() <= 2 || name.chars().any(char::is_whitespace) {
            return Err(VariableError::InvalidExpression);
        }
        let resolved = if stack.iter().any(|entry| entry == name) {
            Err(VariableError::Cycle(name.to_owned()))
        } else if let Some(raw) = variables
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
        {
            stack.push(name.to_owned());
            let result = resolve_variables(raw, variables, stack, depth.saturating_add(1));
            stack.pop();
            result
        } else {
            Err(VariableError::Missing(name.to_owned()))
        };
        match resolved {
            Ok(replacement) => output.push_str(&replacement),
            Err(error) => match fallback {
                Some(fallback) => output.push_str(&resolve_variables(
                    fallback,
                    variables,
                    stack,
                    depth.saturating_add(1),
                )?),
                None => return Err(error),
            },
        }
        cursor = end;
    }
    output.push_str(
        value
            .get(cursor..)
            .ok_or(VariableError::InvalidExpression)?,
    );
    Ok(output)
}

fn split_fallback(source: &str) -> Result<(&str, Option<&str>), VariableError> {
    let mut depth = 0_u32;
    let mut quote = None;
    let mut escaped = false;
    let mut offset = 0;
    while let Some(ch) = source.get(offset..).and_then(|tail| tail.chars().next()) {
        if escaped {
            escaped = false;
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if ch == '\\' {
            escaped = true;
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if source
            .get(offset..)
            .is_some_and(|tail| tail.starts_with("/*"))
        {
            offset = skip_comment(source, offset)?;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        match ch {
            '(' => depth = depth.saturating_add(1),
            ')' if depth > 0 => depth = depth.saturating_sub(1),
            ')' => return Err(VariableError::InvalidExpression),
            ',' if depth == 0 => {
                return Ok((
                    source.get(..offset).unwrap_or("").trim(),
                    Some(source.get(offset.saturating_add(1)..).unwrap_or("").trim()),
                ));
            }
            _ => {}
        }
        offset = offset.saturating_add(ch.len_utf8());
    }
    if escaped || quote.is_some() || depth != 0 {
        return Err(VariableError::InvalidExpression);
    }
    Ok((source.trim(), None))
}

fn skip_comment(source: &str, start: usize) -> Result<usize, VariableError> {
    let body_start = start.saturating_add(2);
    let tail = source
        .get(body_start..)
        .ok_or(VariableError::InvalidExpression)?;
    let end = tail.find("*/").ok_or(VariableError::InvalidExpression)?;
    Ok(body_start.saturating_add(end).saturating_add(2))
}

fn find_var_end(source: &str, start: usize) -> Result<usize, VariableError> {
    let mut depth = 1_u32;
    let mut quote = None;
    let mut escaped = false;
    let mut offset = start.saturating_add(4);
    while let Some(ch) = source.get(offset..).and_then(|tail| tail.chars().next()) {
        if escaped {
            escaped = false;
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if ch == '\\' {
            escaped = true;
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if source
            .get(offset..)
            .is_some_and(|tail| tail.starts_with("/*"))
        {
            offset = skip_comment(source, offset)?;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else if ch == '(' {
            depth = depth.saturating_add(1);
        } else if ch == ')' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Ok(offset.saturating_add(1));
            }
        }
        offset = offset.saturating_add(ch.len_utf8());
    }
    Err(VariableError::InvalidExpression)
}

fn next_var(source: &str, from: usize) -> Result<Option<(usize, usize)>, VariableError> {
    let mut offset = from;
    let mut quote = None;
    let mut escaped = false;
    while let Some(ch) = source
        .get(offset..)
        .ok_or(VariableError::InvalidExpression)?
        .chars()
        .next()
    {
        if escaped {
            escaped = false;
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if ch == '\\' {
            escaped = true;
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        if source
            .get(offset..)
            .is_some_and(|tail| tail.starts_with("/*"))
        {
            offset = skip_comment(source, offset)?;
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            offset = offset.saturating_add(ch.len_utf8());
            continue;
        }
        let is_var = source
            .get(offset..)
            .is_some_and(|tail| tail.starts_with("var("));
        let preceded_by_ident = source
            .get(..offset)
            .and_then(|head| head.chars().next_back())
            .is_some_and(|previous| is_ident(previous) || previous == '-');
        if is_var && !preceded_by_ident {
            return Ok(Some((offset, find_var_end(source, offset)?)));
        }
        offset = offset.saturating_add(ch.len_utf8());
    }
    if escaped || quote.is_some() {
        return Err(VariableError::InvalidExpression);
    }
    Ok(None)
}

impl StyleSheet {
    /// Parses a PSS v1 source.
    ///
    /// The parser rejects unknown at-rules and selector forms rather than silently accepting a
    /// stylesheet that would render differently from what its author intended.
    pub fn parse(source: &str) -> Result<Self, StyleSheetError> {
        Parser::new(source).parse()
    }

    /// Finds a named theme.
    #[must_use]
    pub fn theme(&self, name: &str) -> Option<&StyleTheme> {
        self.themes.iter().find(|theme| theme.name == name)
    }

    /// Resolves matching declarations for a root-to-node selector path.
    ///
    /// For each property, the declaration with the greatest specificity wins; source order
    /// breaks ties. Returned declarations are ordered by their winning source positions.
    #[must_use]
    pub fn declarations_for(&self, path: &[SelectorNode<'_>]) -> Vec<Declaration> {
        self.declarations_for_when(path, |_| false)
    }

    /// Resolves matching declarations whose enclosing conditions pass `condition_matches`.
    #[must_use]
    pub fn declarations_for_when(
        &self,
        path: &[SelectorNode<'_>],
        mut condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> Vec<Declaration> {
        let mut winners: Vec<((u16, u16, u16), u32, Declaration)> = Vec::new();
        for rule in &self.rules {
            if !rule.conditions.iter().all(&mut condition_matches) {
                continue;
            }
            for selector in &rule.selectors {
                if !selector.matches(path) {
                    continue;
                }
                for declaration in &rule.declarations {
                    let Some(existing) = winners
                        .iter_mut()
                        .find(|(_, _, d)| d.property == declaration.property)
                    else {
                        if winners.try_reserve(1).is_ok() {
                            winners.push((
                                selector.specificity,
                                rule.source_order,
                                declaration.clone(),
                            ));
                        }
                        continue;
                    };
                    if (selector.specificity, rule.source_order) >= (existing.0, existing.1) {
                        *existing = (selector.specificity, rule.source_order, declaration.clone());
                    }
                }
            }
        }
        winners.sort_by_key(|(specificity, order, _)| (*specificity, *order));
        winners
            .into_iter()
            .map(|(_, _, declaration)| declaration)
            .collect()
    }

    /// Resolves inherited custom properties for a node path, starting with the selected theme.
    #[must_use]
    pub fn variables_for(
        &self,
        path: &[SelectorNode<'_>],
        theme: Option<&StyleTheme>,
        mut condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> StyleVariables {
        let mut variables = StyleVariables::from_theme(theme);
        for end in 0..path.len() {
            let prefix = path.get(..=end).unwrap_or(&[]);
            let mut winners: Vec<((u16, u16, u16), u32, Declaration)> = Vec::new();
            for rule in &self.rules {
                if !rule.conditions.iter().all(&mut condition_matches) {
                    continue;
                }
                for selector in &rule.selectors {
                    if !selector.matches(prefix) {
                        continue;
                    }
                    for declaration in rule
                        .declarations
                        .iter()
                        .filter(|d| d.property.starts_with("--"))
                    {
                        if let Some((specificity, order, existing)) = winners
                            .iter_mut()
                            .find(|(_, _, d)| d.property == declaration.property)
                        {
                            if (selector.specificity, rule.source_order) >= (*specificity, *order) {
                                *specificity = selector.specificity;
                                *order = rule.source_order;
                                *existing = declaration.clone();
                            }
                        } else if winners.try_reserve(1).is_ok() {
                            winners.push((
                                selector.specificity,
                                rule.source_order,
                                declaration.clone(),
                            ));
                        }
                    }
                }
            }
            for (_, _, declaration) in winners {
                variables.set(&declaration.property, &declaration.value);
            }
        }
        variables
    }

    /// Builds a typed style from matching declarations, skipping invalid properties while
    /// returning their errors to the caller for diagnostics.
    pub fn style_for(
        &self,
        path: &[SelectorNode<'_>],
        baseline: crate::Style,
        theme: Option<&StyleTheme>,
        condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (crate::Style, Vec<DeclarationError>) {
        let mut condition_matches = condition_matches;
        let variables = self.variables_for(path, theme, &mut condition_matches);
        self.style_for_with_variables(path, baseline, &variables, &mut condition_matches)
    }

    /// Builds a typed style using the supplied computed custom-property values.
    pub fn style_for_with_variables(
        &self,
        path: &[SelectorNode<'_>],
        baseline: crate::Style,
        variables: &StyleVariables,
        mut condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (crate::Style, Vec<DeclarationError>) {
        let mut style = baseline;
        let mut errors = Vec::new();
        for declaration in self.declarations_for_when(path, &mut condition_matches) {
            if declaration.property.starts_with("--")
                || matches!(declaration.property.as_str(), "transition" | "animation")
            {
                continue;
            }
            match declaration.apply_to_with_variables(style, variables) {
                Ok(updated) => style = updated,
                Err(error) => {
                    if errors.try_reserve(1).is_ok() {
                        errors.push(error);
                    }
                }
            }
        }
        (style, errors)
    }
}

impl Selector {
    /// Whether this selector matches the last node of a root-to-node path.
    #[must_use]
    pub fn matches(&self, path: &[SelectorNode<'_>]) -> bool {
        if self.parts.is_empty() || path.is_empty() {
            return false;
        }
        let mut part_index = self.parts.len().saturating_sub(1);
        let mut node_index = path.len().saturating_sub(1);
        if !self.parts.get(part_index).is_some_and(|p| {
            p.compound
                .matches(path.get(node_index).copied().unwrap_or_default())
        }) {
            return false;
        }
        while part_index > 0 {
            let Some(part) = self.parts.get(part_index) else {
                return false;
            };
            let Some(combinator) = part.combinator else {
                return false;
            };
            part_index = part_index.saturating_sub(1);
            match combinator {
                Combinator::Child => {
                    if node_index == 0 {
                        return false;
                    }
                    node_index = node_index.saturating_sub(1);
                    if !self.parts.get(part_index).is_some_and(|p| {
                        p.compound
                            .matches(path.get(node_index).copied().unwrap_or_default())
                    }) {
                        return false;
                    }
                }
                Combinator::Descendant => {
                    let mut found = None;
                    for candidate in (0..node_index).rev() {
                        if self.parts.get(part_index).is_some_and(|p| {
                            p.compound
                                .matches(path.get(candidate).copied().unwrap_or_default())
                        }) {
                            found = Some(candidate);
                            break;
                        }
                    }
                    let Some(candidate) = found else { return false };
                    node_index = candidate;
                }
            }
        }
        true
    }

    /// Whether this selector includes an interaction pseudo-class rather than only a structural
    /// pseudo-class. A matching PSS state rule can then take precedence over Rust theme patches.
    #[must_use]
    pub fn has_interaction_pseudo(&self) -> bool {
        self.parts.iter().any(|part| {
            part.compound.simples.iter().any(|simple| {
                matches!(
                    simple,
                    SimpleSelector::Pseudo(
                        PseudoClass::Hover
                            | PseudoClass::Active
                            | PseudoClass::Focus
                            | PseudoClass::FocusVisible
                            | PseudoClass::FocusWithin
                            | PseudoClass::Disabled
                            | PseudoClass::Checked
                            | PseudoClass::Selected
                    )
                )
            })
        })
    }
}

impl CompoundSelector {
    fn matches(&self, node: SelectorNode<'_>) -> bool {
        self.simples.iter().all(|simple| match simple {
            SimpleSelector::Type(kind) => node.kind == kind,
            SimpleSelector::Universal => true,
            SimpleSelector::Class(class) => node.classes.contains(&class.as_str()),
            SimpleSelector::Name(name) => node.name == Some(name.as_str()),
            SimpleSelector::Pseudo(pseudo) => match pseudo {
                PseudoClass::Hover => node.state.contains(crate::StateFlags::HOVERED),
                PseudoClass::Active => node.state.contains(crate::StateFlags::ACTIVE),
                PseudoClass::Focus => node.state.contains(crate::StateFlags::FOCUSED),
                PseudoClass::FocusVisible => node.state.contains(crate::StateFlags::FOCUS_VISIBLE),
                PseudoClass::FocusWithin => node.focus_within,
                PseudoClass::Disabled => node.state.contains(crate::StateFlags::DISABLED),
                PseudoClass::Checked => node.state.contains(crate::StateFlags::CHECKED),
                PseudoClass::Selected => node.state.contains(crate::StateFlags::SELECTED),
                PseudoClass::FirstChild => node.child_index == 1,
                PseudoClass::LastChild => node.is_last_child,
                PseudoClass::NthChild(nth) => nth.matches(node.child_index),
            },
        })
    }
}

struct Parser<'a> {
    source: &'a str,
    offset: usize,
    line: usize,
    column: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            offset: 0,
            line: 1,
            column: 1,
        }
    }

    fn parse(mut self) -> Result<StyleSheet, StyleSheetError> {
        self.skip_space_and_comments()?;
        self.expect('@')?;
        self.expect_word("pss")?;
        self.skip_space_and_comments()?;
        let version = self.number_u16()?;
        if version != 1 {
            return self.fail("unsupported PSS version");
        }
        self.skip_space_and_comments()?;
        self.expect(';')?;
        let mut sheet = StyleSheet {
            version,
            rules: Vec::new(),
            themes: Vec::new(),
            keyframes: Vec::new(),
        };
        self.rule_list(&mut sheet, &mut Vec::new(), false)?;
        Ok(sheet)
    }

    fn rule_list(
        &mut self,
        sheet: &mut StyleSheet,
        conditions: &mut Vec<StyleCondition>,
        nested: bool,
    ) -> Result<(), StyleSheetError> {
        loop {
            self.skip_space_and_comments()?;
            if self.eof() {
                return if nested {
                    self.fail("unclosed @when block")
                } else {
                    Ok(())
                };
            }
            if self.peek() == Some('@') {
                self.bump();
                let at_rule = self.ident()?;
                match at_rule.as_str() {
                    "theme" if !nested => {
                        let theme = self.theme()?;
                        if sheet
                            .themes
                            .iter()
                            .any(|existing| existing.name == theme.name)
                        {
                            return Err(StyleSheetError {
                                location: theme.location,
                                message: "duplicate theme name",
                            });
                        }
                        if sheet.themes.try_reserve(1).is_err() {
                            return self.fail("out of memory");
                        }
                        sheet.themes.push(theme);
                    }
                    "keyframes" if !nested => {
                        let keyframes = self.keyframes()?;
                        if sheet
                            .keyframes
                            .iter()
                            .any(|existing| existing.name == keyframes.name)
                        {
                            return Err(StyleSheetError {
                                location: keyframes.location,
                                message: "duplicate keyframes name",
                            });
                        }
                        if sheet.keyframes.try_reserve(1).is_err() {
                            return self.fail("out of memory");
                        }
                        sheet.keyframes.push(keyframes);
                    }
                    "when" => {
                        if conditions.len() >= 64 {
                            return self.fail("@when nesting limit exceeded");
                        }
                        let condition = self.condition()?;
                        if conditions.try_reserve(1).is_err() {
                            return self.fail("out of memory");
                        }
                        conditions.push(condition);
                        let result = self.rule_list(sheet, conditions, true);
                        conditions.pop();
                        result?;
                    }
                    _ => return self.fail("unsupported or misplaced at-rule"),
                }
                continue;
            }
            if self.peek() == Some('}') {
                if nested {
                    self.bump();
                    return Ok(());
                }
                return self.fail("unexpected '}'");
            }
            let location = self.location();
            let selectors = self.selector_list()?;
            self.skip_space_and_comments()?;
            self.expect('{')?;
            let declarations = self.declarations()?;
            let source_order = u32::try_from(sheet.rules.len()).unwrap_or(u32::MAX);
            if sheet.rules.try_reserve(1).is_err() {
                return Err(StyleSheetError {
                    location,
                    message: "out of memory",
                });
            }
            sheet.rules.push(StyleRule {
                selectors,
                declarations,
                conditions: conditions.clone(),
                location,
                source_order,
            });
        }
    }

    fn theme(&mut self) -> Result<StyleTheme, StyleSheetError> {
        self.skip_space_and_comments()?;
        let location = self.location();
        let name = self.ident()?;
        self.skip_space_and_comments()?;
        self.expect('{')?;
        let variables = self.declarations()?;
        if variables.iter().any(|d| !d.property.starts_with("--")) {
            return Err(StyleSheetError {
                location,
                message: "@theme blocks contain only custom properties",
            });
        }
        Ok(StyleTheme {
            name,
            variables,
            location,
        })
    }

    fn keyframes(&mut self) -> Result<StyleKeyframes, StyleSheetError> {
        self.skip_space_and_comments()?;
        let location = self.location();
        let name = self.ident()?;
        self.skip_space_and_comments()?;
        self.expect('{')?;
        let mut stops: Vec<KeyframeStop> = Vec::new();
        loop {
            self.skip_space_and_comments()?;
            if self.eof() {
                return self.fail("unclosed @keyframes block");
            }
            if self.peek() == Some('}') {
                self.bump();
                if stops.is_empty() {
                    return Err(StyleSheetError {
                        location,
                        message: "@keyframes needs at least one stop",
                    });
                }
                return Ok(StyleKeyframes {
                    name,
                    stops,
                    location,
                });
            }
            if stops.len() >= 256 {
                return self.fail("@keyframes stop limit exceeded");
            }
            let stop_location = self.location();
            let start = self.offset;
            while self.peek().is_some_and(|character| {
                !character.is_whitespace() && !matches!(character, '{' | '}')
            }) {
                self.bump();
            }
            let selector = self.source.get(start..self.offset).unwrap_or("").trim();
            let offset = parse_keyframe_offset(selector).ok_or(StyleSheetError {
                location: stop_location,
                message: "invalid keyframe stop",
            })?;
            self.skip_space_and_comments()?;
            self.expect('{')?;
            let declarations = self.declarations()?;
            if declarations.is_empty()
                || declarations
                    .iter()
                    .any(|declaration| !declaration.property.starts_with("--"))
            {
                return Err(StyleSheetError {
                    location: stop_location,
                    message: "keyframes contain only custom-property declarations",
                });
            }
            if stops
                .last()
                .is_some_and(|previous| offset <= previous.offset)
            {
                return Err(StyleSheetError {
                    location: stop_location,
                    message: "keyframe stops must be unique and increasing",
                });
            }
            if stops.try_reserve(1).is_err() {
                return self.fail("out of memory");
            }
            stops.push(KeyframeStop {
                offset,
                declarations,
                location: stop_location,
            });
        }
    }

    fn condition(&mut self) -> Result<StyleCondition, StyleSheetError> {
        let location = self.location();
        self.skip_space_and_comments()?;
        let start = self.offset;
        let mut depth = 0_u32;
        let mut quote = None;
        while let Some(c) = self.peek() {
            if let Some(q) = quote {
                if c == '\\' {
                    self.bump();
                    if !self.eof() {
                        self.bump();
                    }
                    continue;
                }
                if c == q {
                    quote = None;
                }
                self.bump();
                continue;
            }
            if self.starts_with("/*") {
                self.bump();
                self.bump();
                while !self.eof() && !self.starts_with("*/") {
                    self.bump();
                }
                if self.eof() {
                    return self.fail("unclosed comment in @when condition");
                }
                self.bump();
                self.bump();
                continue;
            }
            match c {
                '\'' | '"' => quote = Some(c),
                '(' => depth = depth.saturating_add(1),
                ')' if depth > 0 => depth = depth.saturating_sub(1),
                ')' => return self.fail("unmatched ')' in @when condition"),
                '{' if depth == 0 => break,
                '}' if depth == 0 => return self.fail("expected '{' after @when condition"),
                _ => {}
            }
            self.bump();
        }
        let expression = self.source.get(start..self.offset).unwrap_or("").trim();
        let expression = strip_comments(expression);
        let expression = expression.trim();
        if expression.is_empty() {
            return Err(StyleSheetError {
                location,
                message: "empty @when condition",
            });
        }
        let predicate = parse_condition_predicate(expression).ok_or(StyleSheetError {
            location,
            message: "unsupported @when condition",
        })?;
        self.expect('{')?;
        Ok(StyleCondition {
            expression: expression.to_owned(),
            predicate,
            location,
        })
    }

    fn selector_list(&mut self) -> Result<Vec<Selector>, StyleSheetError> {
        let mut selectors = Vec::new();
        loop {
            self.skip_space_and_comments()?;
            let location = self.location();
            let selector = self.selector()?;
            if selectors.try_reserve(1).is_err() {
                return Err(StyleSheetError {
                    location,
                    message: "out of memory",
                });
            }
            selectors.push(selector);
            self.skip_space_and_comments()?;
            match self.peek() {
                Some(',') => {
                    self.bump();
                }
                Some('{') => return Ok(selectors),
                _ => return self.fail("expected ',' or '{' after selector"),
            }
        }
    }

    fn selector(&mut self) -> Result<Selector, StyleSheetError> {
        let mut selector = Selector::default();
        let mut combinator = None;
        loop {
            let had_space = self.skip_space_and_comments()?;
            if self.peek() == Some('>') {
                if selector.parts.is_empty() || combinator == Some(Combinator::Child) {
                    return self.fail("unexpected child combinator");
                }
                self.bump();
                combinator = Some(Combinator::Child);
                self.skip_space_and_comments()?;
            } else if had_space
                && !selector.parts.is_empty()
                && combinator.is_none()
                && !matches!(self.peek(), None | Some(',') | Some('{'))
            {
                combinator = Some(Combinator::Descendant);
            }
            if matches!(self.peek(), None | Some(',') | Some('{')) {
                if combinator.is_some() {
                    return self.fail("selector ends after combinator");
                }
                break;
            }
            let compound = self.compound(&mut selector.specificity)?;
            if selector.parts.try_reserve(1).is_err() {
                return self.fail("out of memory");
            }
            selector.parts.push(SelectorPart {
                compound,
                combinator,
            });
            combinator = None;
        }
        if selector.parts.is_empty() {
            return self.fail("empty selector");
        }
        Ok(selector)
    }

    fn compound(
        &mut self,
        specificity: &mut (u16, u16, u16),
    ) -> Result<CompoundSelector, StyleSheetError> {
        let mut compound = CompoundSelector::default();
        loop {
            let simple = match self.peek() {
                Some('*') => {
                    self.bump();
                    Some(SimpleSelector::Universal)
                }
                Some('.') => {
                    self.bump();
                    self.bump_specificity(specificity, 1)?;
                    Some(SimpleSelector::Class(self.ident()?))
                }
                Some('#') => {
                    self.bump();
                    self.bump_specificity(specificity, 0)?;
                    Some(SimpleSelector::Name(self.ident()?))
                }
                Some(':') => {
                    self.bump();
                    self.pseudo(specificity)
                        .map(|pseudo| Some(SimpleSelector::Pseudo(pseudo)))?
                }
                Some(c) if is_ident_start(c) => {
                    self.bump_specificity(specificity, 2)?;
                    Some(SimpleSelector::Type(self.ident_from_current()?))
                }
                _ => None,
            };
            let Some(simple) = simple else { break };
            if compound.simples.try_reserve(1).is_err() {
                return self.fail("out of memory");
            }
            compound.simples.push(simple);
        }
        if compound.simples.is_empty() {
            return self.fail("expected selector");
        }
        Ok(compound)
    }

    fn pseudo(
        &mut self,
        specificity: &mut (u16, u16, u16),
    ) -> Result<PseudoClass, StyleSheetError> {
        self.bump_specificity(specificity, 1)?;
        let name = self.ident()?;
        let pseudo = match name.as_str() {
            "hover" => PseudoClass::Hover,
            "active" => PseudoClass::Active,
            "focus" => PseudoClass::Focus,
            "focus-visible" => PseudoClass::FocusVisible,
            "focus-within" => PseudoClass::FocusWithin,
            "disabled" => PseudoClass::Disabled,
            "checked" => PseudoClass::Checked,
            "selected" => PseudoClass::Selected,
            "first-child" => PseudoClass::FirstChild,
            "last-child" => PseudoClass::LastChild,
            "nth-child" => {
                self.skip_space_and_comments()?;
                self.expect('(')?;
                self.skip_space_and_comments()?;
                let start = self.offset;
                while !matches!(self.peek(), None | Some(')')) {
                    self.bump();
                }
                let expression = self.source.get(start..self.offset).unwrap_or("").trim();
                self.expect(')')?;
                PseudoClass::NthChild(parse_nth(expression).ok_or(StyleSheetError {
                    location: self.location(),
                    message: "invalid :nth-child expression",
                })?)
            }
            _ => return self.fail("unknown pseudo-class"),
        };
        Ok(pseudo)
    }

    fn declarations(&mut self) -> Result<Vec<Declaration>, StyleSheetError> {
        let mut declarations = Vec::new();
        loop {
            self.skip_space_and_comments()?;
            if self.peek() == Some('}') {
                self.bump();
                return Ok(declarations);
            }
            if self.eof() {
                return self.fail("unclosed declaration block");
            }
            let location = self.location();
            let property = self.property_name()?;
            self.skip_space_and_comments()?;
            self.expect(':')?;
            self.skip_space_and_comments()?;
            let start = self.offset;
            let mut depth = 0_u32;
            let mut quote = None;
            while let Some(c) = self.peek() {
                if let Some(q) = quote {
                    if c == '\\' {
                        self.bump();
                        if !self.eof() {
                            self.bump();
                        }
                        continue;
                    }
                    if c == q {
                        quote = None;
                    }
                    self.bump();
                    continue;
                }
                if self.starts_with("/*") {
                    self.bump();
                    self.bump();
                    while !self.eof() && !self.starts_with("*/") {
                        self.bump();
                    }
                    if self.eof() {
                        return self.fail("unclosed comment in declaration value");
                    }
                    self.bump();
                    self.bump();
                    continue;
                }
                match c {
                    '\'' | '"' => quote = Some(c),
                    '(' => depth = depth.saturating_add(1),
                    ')' if depth > 0 => depth = depth.saturating_sub(1),
                    ')' => return self.fail("unmatched ')' in declaration value"),
                    ';' if depth == 0 => break,
                    '}' if depth == 0 => break,
                    _ => {}
                }
                self.bump();
            }
            let value = self
                .source
                .get(start..self.offset)
                .unwrap_or("")
                .trim()
                .to_owned();
            if value.is_empty() {
                return Err(StyleSheetError {
                    location,
                    message: "empty declaration value",
                });
            }
            if declarations.try_reserve(1).is_err() {
                return Err(StyleSheetError {
                    location,
                    message: "out of memory",
                });
            }
            declarations.push(Declaration {
                property,
                value,
                location,
            });
            match self.peek() {
                Some(';') => {
                    self.bump();
                }
                Some('}') => {}
                None => return self.fail("unclosed declaration block"),
                _ => return self.fail("expected ';' or '}' after declaration"),
            }
        }
    }

    fn property_name(&mut self) -> Result<String, StyleSheetError> {
        let start = self.offset;
        if self.starts_with("--") {
            self.bump();
            self.bump();
        }
        while let Some(c) = self.peek() {
            if is_ident(c) || c == '-' {
                self.bump();
            } else {
                break;
            }
        }
        if self.offset == start || self.source.get(start..self.offset).unwrap_or("") == "--" {
            return self.fail("expected property name");
        }
        Ok(self.source.get(start..self.offset).unwrap_or("").to_owned())
    }

    fn ident(&mut self) -> Result<String, StyleSheetError> {
        if !self.peek().is_some_and(is_ident_start) {
            return self.fail("expected identifier");
        }
        self.ident_from_current()
    }

    fn ident_from_current(&mut self) -> Result<String, StyleSheetError> {
        let start = self.offset;
        while self.peek().is_some_and(is_ident) {
            self.bump();
        }
        if self.offset == start {
            return self.fail("expected identifier");
        }
        Ok(self.source.get(start..self.offset).unwrap_or("").to_owned())
    }

    fn number_u16(&mut self) -> Result<u16, StyleSheetError> {
        let start = self.offset;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        self.source
            .get(start..self.offset)
            .unwrap_or("")
            .parse()
            .map_err(|_| StyleSheetError {
                location: self.location(),
                message: "expected a supported version number",
            })
    }

    fn expect_word(&mut self, word: &str) -> Result<(), StyleSheetError> {
        for expected in word.chars() {
            if self.peek() != Some(expected) {
                return self.fail("expected @pss version header");
            }
            self.bump();
        }
        if self.peek().is_some_and(is_ident) {
            return self.fail("expected @pss version header");
        }
        Ok(())
    }

    fn skip_space_and_comments(&mut self) -> Result<bool, StyleSheetError> {
        let start = self.offset;
        loop {
            while self.peek().is_some_and(char::is_whitespace) {
                self.bump();
            }
            if self.starts_with("/*") {
                self.bump();
                self.bump();
                while !self.eof() && !self.starts_with("*/") {
                    self.bump();
                }
                if self.eof() {
                    return self.fail("unclosed comment");
                }
                self.bump();
                self.bump();
            } else {
                break;
            }
        }
        Ok(self.offset != start)
    }

    fn bump_specificity(
        &self,
        specificity: &mut (u16, u16, u16),
        slot: usize,
    ) -> Result<(), StyleSheetError> {
        let value = match slot {
            0 => &mut specificity.0,
            1 => &mut specificity.1,
            _ => &mut specificity.2,
        };
        *value = value.saturating_add(1);
        Ok(())
    }

    fn expect(&mut self, c: char) -> Result<(), StyleSheetError> {
        if self.peek() == Some(c) {
            self.bump();
            Ok(())
        } else {
            self.fail("unexpected character")
        }
    }

    fn fail<T>(&self, message: &'static str) -> Result<T, StyleSheetError> {
        Err(StyleSheetError {
            location: self.location(),
            message,
        })
    }

    fn location(&self) -> SourceLocation {
        SourceLocation {
            offset: self.offset,
            line: self.line,
            column: self.column,
        }
    }
    fn eof(&self) -> bool {
        self.offset >= self.source.len()
    }
    fn peek(&self) -> Option<char> {
        self.source.get(self.offset..)?.chars().next()
    }
    fn starts_with(&self, text: &str) -> bool {
        self.source
            .get(self.offset..)
            .is_some_and(|tail| tail.starts_with(text))
    }
    fn bump(&mut self) {
        let Some(c) = self.peek() else { return };
        self.offset = self.offset.saturating_add(c.len_utf8());
        if c == '\n' {
            self.line = self.line.saturating_add(1);
            self.column = 1;
        } else {
            self.column = self.column.saturating_add(1);
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c == '-' || c.is_ascii_alphabetic() || !c.is_ascii()
}
fn is_ident(c: char) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

fn strip_comments(source: &str) -> String {
    let mut output = String::new();
    let mut chars = source.char_indices().peekable();
    let mut quote = None;
    while let Some((_, character)) = chars.next() {
        if let Some(active_quote) = quote {
            output.push(character);
            if character == '\\' {
                if let Some((_, escaped)) = chars.next() {
                    output.push(escaped);
                }
            } else if character == active_quote {
                quote = None;
            }
            continue;
        }
        if character == '\'' || character == '"' {
            quote = Some(character);
            output.push(character);
        } else if character == '/' && chars.peek().is_some_and(|(_, next)| *next == '*') {
            let _ = chars.next();
            while let Some((_, next)) = chars.next() {
                if next == '*' && chars.peek().is_some_and(|(_, end)| *end == '/') {
                    let _ = chars.next();
                    break;
                }
            }
            output.push(' ');
        } else {
            output.push(character);
        }
    }
    output
}

fn parse_keyframe_offset(source: &str) -> Option<f32> {
    match source.trim() {
        "from" => Some(0.0),
        "to" => Some(1.0),
        value => {
            let percent = value.strip_suffix('%')?.parse::<f32>().ok()?;
            if !percent.is_finite() || !(0.0..=100.0).contains(&percent) {
                return None;
            }
            Some(percent / 100.0)
        }
    }
}

fn parse_nth(source: &str) -> Option<NthChild> {
    let s = source.replace(' ', "").to_ascii_lowercase();
    if s == "odd" {
        return Some(NthChild { a: 2, b: 1 });
    }
    if s == "even" {
        return Some(NthChild { a: 2, b: 0 });
    }
    if let Some(i) = s.find('n') {
        let a_text = s.get(..i).unwrap_or("");
        let b_text = s.get(i.saturating_add(1)..).unwrap_or("");
        let a = match a_text {
            "" | "+" => 1,
            "-" => -1,
            _ => a_text.parse().ok()?,
        };
        let b = if b_text.is_empty() {
            0
        } else {
            b_text.parse().ok()?
        };
        Some(NthChild { a, b })
    } else {
        Some(NthChild {
            a: 0,
            b: s.parse().ok()?,
        })
    }
}

fn parse_condition_predicate(source: &str) -> Option<ConditionPredicate> {
    let source = source.trim();
    if let Some(inner) = source
        .strip_prefix("input(")
        .and_then(|s| s.strip_suffix(')'))
    {
        return match inner.trim() {
            "mouse" => Some(ConditionPredicate::Input(InputModality::Mouse)),
            "touch" => Some(ConditionPredicate::Input(InputModality::Touch)),
            "gamepad" => Some(ConditionPredicate::Input(InputModality::Gamepad)),
            "keyboard" => Some(ConditionPredicate::Input(InputModality::Keyboard)),
            _ => None,
        };
    }
    if let Some(inner) = source
        .strip_prefix("setting(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let name = inner.trim();
        if name.is_empty() || !name.chars().all(|c| is_ident(c) || c == '-') {
            return None;
        }
        return Some(ConditionPredicate::Setting(name.to_owned()));
    }

    let (left, op, right) = split_comparison(source)?;
    let right = right.trim().strip_suffix("px").unwrap_or(right.trim());
    let value = right.parse::<f32>().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    match left.trim() {
        "width" => Some(ConditionPredicate::Width(op, value)),
        "height" => Some(ConditionPredicate::Height(op, value)),
        "aspect-ratio" if value > 0.0 => Some(ConditionPredicate::AspectRatio(op, value)),
        _ => None,
    }
}

fn split_comparison(source: &str) -> Option<(&str, Comparison, &str)> {
    for (token, op) in [
        ("<=", Comparison::LessEqual),
        (">=", Comparison::GreaterEqual),
        ("==", Comparison::Equal),
        ("<", Comparison::Less),
        (">", Comparison::Greater),
    ] {
        if let Some(index) = source.find(token) {
            return Some((
                source.get(..index)?,
                op,
                source.get(index.saturating_add(token.len())..)?,
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;

    fn node<'a>(
        kind: &'a str,
        name: Option<&'a str>,
        classes: &'a [&'a str],
        state: crate::StateFlags,
        child_index: u32,
        is_last_child: bool,
    ) -> SelectorNode<'a> {
        SelectorNode {
            kind,
            name,
            classes,
            state,
            child_index,
            is_last_child,
            focus_within: false,
        }
    }

    fn reference_cascade(sheet: &StyleSheet, path: &[SelectorNode<'_>]) -> Vec<(String, String)> {
        let mut candidates = Vec::new();
        for rule in &sheet.rules {
            for selector in &rule.selectors {
                if selector.matches(path) {
                    for declaration in &rule.declarations {
                        candidates.push((
                            selector.specificity,
                            rule.source_order,
                            declaration.property.clone(),
                            declaration.value.clone(),
                        ));
                    }
                }
            }
        }
        candidates.sort_by_key(|(specificity, order, _, _)| (*specificity, *order));

        type Winner = (String, (u16, u16, u16), u32, String);
        let mut winners: Vec<Winner> = Vec::new();
        for (specificity, order, property, value) in candidates {
            if let Some((_, winning_specificity, winning_order, winning_value)) = winners
                .iter_mut()
                .find(|(winning_property, _, _, _)| winning_property == &property)
            {
                if (specificity, order) >= (*winning_specificity, *winning_order) {
                    *winning_specificity = specificity;
                    *winning_order = order;
                    *winning_value = value;
                }
            } else {
                winners.push((property, specificity, order, value));
            }
        }
        winners.sort_by_key(|(_, specificity, order, _)| (*specificity, *order));
        winners
            .into_iter()
            .map(|(property, _, _, value)| (property, value))
            .collect()
    }

    #[test]
    fn parses_header_rules_groups_themes_and_nested_conditions() {
        let sheet = StyleSheet::parse(
            "/* sheet */\n@pss 1;\n@theme dark { --surface: #101820; }\n@when width < 720px {\n  .panel, #inspector > button:hover { color: white; }\n  @when input(gamepad) { button { padding: 4px; } }\n}",
        )
        .unwrap();
        assert_eq!(sheet.version, 1);
        assert_eq!(sheet.themes.len(), 1);
        assert_eq!(
            sheet.theme("dark").and_then(|t| t.variable("--surface")),
            Some("#101820")
        );
        assert_eq!(sheet.rules.len(), 2);
        assert_eq!(sheet.rules[0].selectors.len(), 2);
        assert_eq!(sheet.rules[0].conditions.len(), 1);
        assert_eq!(sheet.rules[1].conditions.len(), 2);
    }

    #[test]
    fn rejects_missing_or_unknown_versions_and_reports_source_location() {
        let missing = StyleSheet::parse(".panel { color: white; }").unwrap_err();
        assert_eq!((missing.location.line, missing.location.column), (1, 1));
        let version = StyleSheet::parse("@pss 2;\nbutton { color: white; }").unwrap_err();
        assert_eq!(version.message, "unsupported PSS version");
        let malformed = StyleSheet::parse("@pss 1;\nbutton { color white; }").unwrap_err();
        assert_eq!(malformed.location.line, 2);
    }

    #[test]
    fn matches_type_class_name_state_and_structural_selectors() {
        let sheet = StyleSheet::parse(
            "@pss 1; .app .panel > button#save:hover:nth-child(2n + 1) { color: white; }",
        )
        .unwrap();
        let classes = ["app"];
        let panel_classes = ["panel"];
        let path = [
            node("element", None, &classes, crate::StateFlags::NONE, 1, true),
            node(
                "element",
                None,
                &panel_classes,
                crate::StateFlags::NONE,
                1,
                true,
            ),
            node(
                "button",
                Some("save"),
                &[],
                crate::StateFlags::HOVERED,
                3,
                false,
            ),
        ];
        assert_eq!(sheet.declarations_for(&path)[0].property, "color");
        let mut no_hover = path;
        no_hover[2].state = crate::StateFlags::NONE;
        assert!(!sheet.rules[0].selectors[0].matches(&no_hover));
        let mut even_child = path;
        even_child[2].child_index = 2;
        assert!(!sheet.rules[0].selectors[0].matches(&even_child));
    }

    #[test]
    fn cascade_uses_specificity_then_later_source_order() {
        let sheet = StyleSheet::parse(
            "@pss 1; button { color: #111; } .panel button { color: #222; } #save { color: #333; } button { color: #444; }",
        )
        .unwrap();
        let classes = ["panel"];
        let path = [
            node("element", None, &classes, crate::StateFlags::NONE, 1, true),
            node(
                "button",
                Some("save"),
                &[],
                crate::StateFlags::NONE,
                1,
                true,
            ),
        ];
        let winners = sheet.declarations_for(&path);
        assert_eq!(winners.len(), 1);
        assert_eq!(winners[0].value, "#333");
    }

    #[test]
    fn production_cascade_matches_a_simple_reference_over_generated_paths() {
        let selectors = [
            "*",
            "button",
            ".hot",
            "#target",
            "button:hover",
            "button:nth-child(odd)",
            ".panel button",
            ".panel > button",
            ".hot, #target",
        ];
        let mut source = String::from("@pss 1;\n");
        for (index, selector) in selectors.iter().enumerate() {
            let red = u32::try_from(index)
                .unwrap_or(0)
                .saturating_mul(0x010101)
                .saturating_add(0x101010);
            source.push_str(&format!(
                "{selector} {{ color: #{red:06x}; background: #{:06x}; }}\n",
                red ^ 0x00ff00
            ));
        }
        let sheet = StyleSheet::parse(&source).unwrap();

        for root_classes in [&[][..], &["panel"][..], &["other"][..]] {
            for target_classes in [&[][..], &["hot"][..]] {
                for name in [None, Some("target"), Some("other")] {
                    for hovered in [false, true] {
                        for child_index in 1..=4 {
                            let state = if hovered {
                                crate::StateFlags::HOVERED
                            } else {
                                crate::StateFlags::NONE
                            };
                            let path = [
                                node(
                                    "element",
                                    None,
                                    root_classes,
                                    crate::StateFlags::NONE,
                                    1,
                                    true,
                                ),
                                node(
                                    "button",
                                    name,
                                    target_classes,
                                    state,
                                    child_index,
                                    child_index == 4,
                                ),
                            ];
                            let actual = sheet
                                .declarations_for(&path)
                                .into_iter()
                                .map(|declaration| (declaration.property, declaration.value))
                                .collect::<Vec<_>>();
                            assert_eq!(actual, reference_cascade(&sheet, &path));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn conditions_evaluate_dimensions_input_and_settings() {
        let sheet = StyleSheet::parse(
            "@pss 1; @when width /* ; { ignored } */ < 720px { .panel { padding: 4px; } @when input(gamepad) { button { color: white; } } } @when setting(high-contrast) { .panel { border-width: 2px; } }",
        )
        .unwrap();
        let path = [node(
            "panel",
            None,
            &["panel"],
            crate::StateFlags::NONE,
            1,
            true,
        )];
        let small = ConditionEnvironment {
            input: Some(InputModality::Gamepad),
            width: 640.0,
            height: 480.0,
            settings: &["high-contrast"],
        };
        let winners = sheet.declarations_for_when(&path, |condition| condition.matches(small));
        assert_eq!(winners.len(), 2);
        assert!(winners.iter().any(|d| d.property == "padding"));
        assert!(winners.iter().any(|d| d.property == "border-width"));
        let wide = ConditionEnvironment {
            width: 1280.0,
            ..small
        };
        let winners = sheet.declarations_for_when(&path, |condition| condition.matches(wide));
        assert_eq!(winners.len(), 1);
        assert_eq!(winners[0].property, "border-width");
    }

    #[test]
    fn variables_cascade_inherit_and_resolve_fallbacks_and_cycles() {
        let sheet = StyleSheet::parse(
            "@pss 1; @theme dark { --accent: #123456; } .panel { --accent: #abcdef; } .panel button { background: var(--accent); color: var(--missing, rgba(1, 2, 3, 0.5)); }",
        )
        .unwrap();
        let theme = sheet.theme("dark");
        let path = [
            node(
                "element",
                None,
                &["panel"],
                crate::StateFlags::NONE,
                1,
                true,
            ),
            node("button", None, &[], crate::StateFlags::NONE, 1, true),
        ];
        let variables = sheet.variables_for(&path, theme, |_| true);
        assert_eq!(variables.get("--accent"), Some("#abcdef"));
        assert_eq!(
            variables.resolve_value("var(--accent)"),
            Ok("#abcdef".to_owned())
        );
        assert_eq!(
            variables.resolve_value("var(--absent, var(--accent))"),
            Ok("#abcdef".to_owned())
        );
        assert_eq!(
            variables.resolve_value("\"literal var(--accent)\""),
            Ok("\"literal var(--accent)\"".to_owned())
        );
        assert_eq!(
            variables.resolve_value("prefixvar(--accent)"),
            Ok("prefixvar(--accent)".to_owned())
        );
        assert_eq!(
            variables.resolve_value("/* var(--missing) */ var(--accent)"),
            Ok("/* var(--missing) */ #abcdef".to_owned())
        );
        assert_eq!(
            variables.resolve_value("var(--missing, \"comma, fallback\")"),
            Ok("\"comma, fallback\"".to_owned())
        );
        assert_eq!(
            variables.resolve_value("/* unterminated var(--accent)"),
            Err(VariableError::InvalidExpression)
        );
        let cyclic = StyleTheme {
            name: "cycle".to_owned(),
            variables: vec![
                Declaration {
                    property: "--a".to_owned(),
                    value: "var(--b)".to_owned(),
                    location: SourceLocation::default(),
                },
                Declaration {
                    property: "--b".to_owned(),
                    value: "var(--a)".to_owned(),
                    location: SourceLocation::default(),
                },
            ],
            location: SourceLocation::default(),
        };
        assert!(matches!(
            cyclic.resolve_value("var(--a)"),
            Err(VariableError::Cycle(_))
        ));
        assert_eq!(cyclic.resolve_value("var(--a, red)"), Ok("red".to_owned()));
    }

    #[test]
    fn converts_common_color_layout_and_dimension_properties() {
        let sheet = StyleSheet::parse(
            "@pss 1; .panel { background: rgba(16, 24, 32, 0.5); color: #fff; padding: 1px 2px 3px 4px; width: 50%; flex-direction: column; }",
        )
        .unwrap();
        let path = [node(
            "panel",
            None,
            &["panel"],
            crate::StateFlags::NONE,
            1,
            true,
        )];
        let (style, errors) = sheet.style_for(&path, crate::Style::new(), None, |_| true);
        assert!(errors.is_empty());
        assert_eq!(style.visual.background, Color::rgba(16, 24, 32, 128));
        assert_eq!(style.visual.text.color, Color::WHITE);
        assert_eq!(
            style.layout.padding,
            Edges::new(
                Length::Px(1.0),
                Length::Px(2.0),
                Length::Px(3.0),
                Length::Px(4.0)
            )
        );
        assert_eq!(style.layout.width, Dimension::Length(Length::Percent(50.0)));
        assert_eq!(style.layout.direction, FlexDirection::Column);
    }

    #[test]
    fn every_documented_property_accepts_and_rejects_representative_values() {
        let accepted = [
            ("background", "#123456"),
            ("background-color", "rgba(1, 2, 3, 0.5)"),
            ("color", "white"),
            ("border-color", "transparent"),
            ("border-radius", "4px"),
            ("border-width", "2"),
            ("font-size", "16px"),
            ("gap", "1em"),
            ("row-gap", "2vh"),
            ("column-gap", "3vmin"),
            ("width", "50%"),
            ("height", "auto"),
            ("min-width", "0"),
            ("min-height", "2rem"),
            ("max-width", "400px"),
            ("max-height", "80vh"),
            ("padding", "1px 2px 3px 4px"),
            ("margin", "4px 8px"),
            ("display", "none"),
            ("flex-direction", "row-reverse"),
        ];
        let path = [node("element", None, &[], crate::StateFlags::NONE, 1, true)];

        for (property, value) in accepted {
            let source = format!("@pss 1; element {{ {property}: {value}; }}");
            let sheet = StyleSheet::parse(&source).unwrap();
            let (_, errors) = sheet.style_for(&path, crate::Style::new(), None, |_| true);
            assert!(errors.is_empty(), "rejected {property}: {value}");

            let source = format!("@pss 1; element {{ {property}: invalid; }}");
            let sheet = StyleSheet::parse(&source).unwrap();
            let baseline = crate::Style::new()
                .padding(3.0)
                .background(Color::rgb(10, 20, 30));
            let (style, errors) = sheet.style_for(&path, baseline, None, |_| true);
            assert_eq!(errors.len(), 1, "accepted invalid {property}");
            assert_eq!(style, baseline, "invalid {property} changed the style");
        }
    }

    #[test]
    fn malformed_sources_return_errors_without_panicking() {
        for source in [
            "",
            "@pss",
            "@pss 1; . { color: white; }",
            "@pss 1; button:hover { color:; }",
            "@pss 1; @when width < nope { button { color: white; } }",
            "@pss 1; button { color: white;",
            "@pss 1; /* unfinished",
            "@pss 1; @unknown x { }",
            "@pss 1; button > { color: white; }",
            "@pss 1; button { color: \"unfinished; }",
            "@pss 1; button { color: red; /* missing end",
            "@pss 1; @when width < 10px { button { color: red; }",
            "@pss 1; button { padding: calc(1px; }",
            "@pss 1; button { unknown: value); }",
            "@pss 1; @when width) < 10px { button { color: red; } }",
            "@pss 1; @\u{1f680} { color: red; }",
        ] {
            let error = StyleSheet::parse(source)
                .expect_err(&format!("accepted malformed source: {source}"));
            assert!(error.location.offset <= source.len());
            assert!(source.is_char_boundary(error.location.offset));
            assert!(error.location.line >= 1);
            assert!(error.location.column >= 1);
        }
    }

    #[test]
    fn declaration_delimiters_inside_comments_do_not_end_values_or_blocks() {
        let sheet = StyleSheet::parse(
            r#"@pss 1; button { color: red /* ; { } */; background: #ffffff; label: "text; \"quoted\" } /* literal"; }"#,
        )
        .unwrap();
        assert_eq!(sheet.rules[0].declarations.len(), 3);
        assert_eq!(sheet.rules[0].declarations[0].value, "red /* ; { } */");
        assert_eq!(sheet.rules[0].declarations[1].property, "background");
        assert_eq!(
            sheet.rules[0].declarations[2].value,
            r#""text; \"quoted\" } /* literal""#
        );
    }

    #[test]
    fn keyframes_parse_registered_property_stops_and_reject_invalid_sequences() {
        let sheet = StyleSheet::parse(
            "@pss 1; @keyframes fade { from { --color: #000000; } 45% { --color: #808080; } to { --color: #ffffff; } }",
        )
        .unwrap();
        assert_eq!(sheet.keyframes.len(), 1);
        assert_eq!(sheet.keyframes[0].name, "fade");
        assert_eq!(sheet.keyframes[0].stops.len(), 3);
        assert_eq!(sheet.keyframes[0].stops[0].offset, 0.0);
        assert_eq!(sheet.keyframes[0].stops[1].offset, 0.45);
        assert_eq!(sheet.keyframes[0].stops[2].offset, 1.0);

        for source in [
            "@pss 1; @keyframes fade { 50% { --x: 1; } 25% { --x: 2; } }",
            "@pss 1; @keyframes fade { 50% { --x: 1; } 50% { --x: 2; } }",
            "@pss 1; @keyframes fade { 101% { --x: 1; } }",
            "@pss 1; @keyframes fade { 50% { color: red; } }",
            "@pss 1; @keyframes fade { }",
            "@pss 1; @keyframes fade { from { --x: 1; } @when width < 100px { .x { color: red; } } }",
            "@pss 1; @keyframes fade { from { --x: 1; } } @keyframes fade { to { --x: 2; } }",
        ] {
            assert!(StyleSheet::parse(source).is_err(), "accepted: {source}");
        }
    }

    #[test]
    fn small_mutations_of_valid_sheets_never_panic_and_errors_point_into_source() {
        let seed = "@pss 1;\n@theme dark { --accent: #123456; }\n@when width < 720px { .panel > button:hover { color: var(--accent, white); } }";
        let mut candidates = Vec::new();
        for (offset, _) in seed.char_indices() {
            let mut deleted = seed.to_owned();
            deleted.remove(offset);
            candidates.push(deleted);

            for replacement in ['x', ';', '{', '}', ':', '\'', '1'] {
                let mut changed = seed.to_owned();
                changed.replace_range(offset..offset + 1, &replacement.to_string());
                candidates.push(changed);
            }

            for insertion in [' ', ';', '{', '}', ')'] {
                let mut changed = seed.to_owned();
                changed.insert(offset, insertion);
                candidates.push(changed);
            }
        }

        for source in candidates {
            if let Err(error) = StyleSheet::parse(&source) {
                assert!(error.location.offset <= source.len());
                assert!(source.is_char_boundary(error.location.offset));
                assert!(error.location.line >= 1);
                assert!(error.location.column >= 1);
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn arbitrary_utf8_input_never_panics_and_error_locations_are_valid(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let source = String::from_utf8_lossy(&bytes);
            if let Err(error) = StyleSheet::parse(&source) {
                prop_assert!(error.location.offset <= source.len());
                prop_assert!(source.is_char_boundary(error.location.offset));
                prop_assert!(error.location.line >= 1);
                prop_assert!(error.location.column >= 1);
            }
        }
    }
}
