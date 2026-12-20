//! Styles for the pragma UI (`docs/architecture.md` §7, DECISIONS.md #10, #18, #61).
//!
//! **Status: editor slice U4 (part of roadmap M4): styles through the Rust API.** What is here:
//!
//! - [`Style`]: the typed properties of a node — its [`LayoutStyle`] and its [`Visual`]
//!   (background, border color, corner radii, a background image or 9-slice, text, outline,
//!   cursor, scroll bar) — with builder methods that take lengths as `f32` logical pixels or
//!   [`Length`]s.
//! - [`StyleRules`]: a base style plus paint-only patches for the interaction states of
//!   [`StateFlags`] (`:hover`, `:active`, `:focus-visible`, `:checked`, `:disabled`), resolved in
//!   that order. A state change repaints, it never relayouts.
//!
//! Themes are values of constants that code turns into rules (the default dark theme is in
//! `pragma_ui_widgets`). PSS v1 parsing, selector matching and per-property specificity/source
//! order resolution are available through [`StyleSheet`]. PSS custom themes, `var()` resolution,
//! `@when` predicates and a first typed property set can be applied in the retained runtime;
//! full CSS property coverage, transition data and asynchronous hot reload remain in roadmap M4.
//! The current supported grammar and property values are documented in
//! [`PSS v1`](../../../docs/pss-v1.md).
//!
//! ```
//! use pragma_ui_style::{StateFlags, Style, StylePatch, StyleRules};
//! use pragma_ui_style::pragma_ui_core::color::Color;
//!
//! let button = StyleRules::new(
//!     Style::new().padding_xy(10.0, 4.0).radius(4.0).background(Color::rgb(60, 60, 70)),
//! )
//! .hover(StylePatch::new().background(Color::rgb(75, 75, 90)))
//! .active(StylePatch::new().background(Color::rgb(40, 40, 50)));
//!
//! assert_eq!(button.resolve(StateFlags::NONE).background, Color::rgb(60, 60, 70));
//! let pressed = button.resolve(StateFlags::HOVERED | StateFlags::ACTIVE);
//! assert_eq!(pressed.background, Color::rgb(40, 40, 50)); // :active wins over :hover
//! ```
#![forbid(unsafe_code)]

use core::ops::{BitAnd, BitOr, BitOrAssign, Not};

use pragma_ui_core::color::Color;
use pragma_ui_core::geometry::{Corners, Edges};
use pragma_ui_core::id::ImageId;
use pragma_ui_core::length::Length;
use pragma_ui_core::output::CursorIcon;
pub use pragma_ui_core::props::{AbsoluteCollision, GlyphMode, WritingDirection};
use pragma_ui_core::props::{
    Align, Dimension, Display, FlexDirection, FlexWrap, Justify, LayoutMode, LayoutStyle, Overflow,
    Position, TextAlign, TextOverflow, TextStyle, TextWrap,
};

/// The crate this one is built on.
pub use pragma_ui_core;

mod pss;
mod registered;

pub use pss::{
    Combinator, Comparison, CompoundSelector, ConditionEnvironment, ConditionPredicate,
    Declaration, DeclarationError, InputModality, KeyframeStop, NthChild, PseudoClass, Selector,
    SelectorNode, SelectorPart, SimpleSelector, SourceLocation, StyleCondition, StyleKeyframes,
    StyleRule, StyleSheet, StyleSheetError, StyleTheme, StyleVariables, VariableError,
};
pub use registered::{
    KeyframesSampleError, PropertyInterpolation, RegisteredProperty, RegisteredPropertyDiagnostic,
    RegisteredPropertyError, RegisteredPropertyRegistry, RegisteredPropertySyntax,
    RegisteredPropertyTransition, RegisteredPropertyValue, RegisteredPropertyValues,
    StyleAnimationError, StyleAnimationSpec, StyleTransition, StyleTransitionError,
    TransitionError, TransitionTiming,
};

/// Interaction states of a node, as bits (the pseudo-classes of `docs/architecture.md` §7).
///
/// ```
/// use pragma_ui_style::StateFlags;
///
/// let s = StateFlags::HOVERED | StateFlags::FOCUSED;
/// assert!(s.contains(StateFlags::HOVERED) && !s.contains(StateFlags::ACTIVE));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StateFlags(u8);

impl StateFlags {
    /// No state.
    pub const NONE: Self = Self(0);
    /// A pointer is over the node (`:hover`).
    pub const HOVERED: Self = Self(1);
    /// The node is pressed (`:active`).
    pub const ACTIVE: Self = Self(1 << 1);
    /// The node has keyboard focus (`:focus`).
    pub const FOCUSED: Self = Self(1 << 2);
    /// Focus came from the keyboard or a gamepad (`:focus-visible`).
    pub const FOCUS_VISIBLE: Self = Self(1 << 3);
    /// The node is checked or open (`:checked`).
    pub const CHECKED: Self = Self(1 << 4);
    /// The node is disabled (`:disabled`).
    pub const DISABLED: Self = Self(1 << 5);
    /// The node is selected (`:selected`).
    pub const SELECTED: Self = Self(1 << 6);

    /// The raw bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether every bit of `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no bit is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The flags with `other` set or cleared.
    #[must_use]
    pub const fn with(self, other: Self, on: bool) -> Self {
        if on {
            Self(self.0 | other.0)
        } else {
            Self(self.0 & !other.0)
        }
    }
}

impl BitOr for StateFlags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for StateFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for StateFlags {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl Not for StateFlags {
    type Output = Self;
    fn not(self) -> Self {
        Self(!self.0)
    }
}

/// An outline drawn outside the border box, over the children (focus rings).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Outline {
    /// The stroke width in logical pixels.
    pub width: f32,
    /// The color.
    pub color: Color,
    /// The gap between the border box and the outline.
    pub offset: f32,
}

impl Outline {
    /// An outline.
    #[must_use]
    pub const fn new(width: f32, color: Color, offset: f32) -> Self {
        Self {
            width,
            color,
            offset,
        }
    }
}

/// A background image, optionally cut as a 9-slice.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct BackgroundImage {
    /// The image.
    pub image: ImageId,
    /// 9-slice insets in image pixels; `None` stretches the whole image.
    pub slice: Option<Edges<f32>>,
    /// Multiplied with the image.
    pub tint: Color,
}

impl BackgroundImage {
    /// A stretched image.
    #[must_use]
    pub const fn new(image: ImageId) -> Self {
        Self {
            image,
            slice: None,
            tint: Color::WHITE,
        }
    }

    /// A 9-slice image.
    #[must_use]
    pub const fn nine_slice(image: ImageId, insets: Edges<f32>) -> Self {
        Self {
            image,
            slice: Some(insets),
            tint: Color::WHITE,
        }
    }
}

/// A built-in vector icon drawn in a node's content box in its text color (check boxes,
/// collapsing headers). Icon fonts and SVG are growth paths (`docs/architecture.md` §20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Icon {
    /// A check mark.
    Check,
    /// A filled triangle pointing right.
    TriangleRight,
    /// A filled triangle pointing down.
    TriangleDown,
    /// A chevron pointing right.
    ChevronRight,
    /// A chevron pointing down.
    ChevronDown,
    /// A filled circle.
    Dot,
}

/// Whether a node takes pointer input.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PointerEvents {
    /// Hit when it has a behavior or scrolls.
    #[default]
    Auto,
    /// Never hit: the pointer passes through to what is below.
    None,
}

/// The paint properties of a node.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Visual {
    /// The background color.
    pub background: Color,
    /// A background image drawn over the color.
    pub background_image: Option<BackgroundImage>,
    /// The border color (widths are layout: `LayoutStyle::border`).
    pub border_color: Color,
    /// Corner radii in logical pixels.
    pub radius: Corners<f32>,
    /// Text properties, for text nodes.
    pub text: TextStyle,
    /// The outline.
    pub outline: Option<Outline>,
    /// The cursor over the node.
    pub cursor: CursorIcon,
    /// The scroll bar thumb color of a scroll container (transparent: none).
    pub scrollbar: Color,
    /// The color of selected text in an editable text node.
    pub selection: Color,
    /// The caret color in an editable text node.
    pub caret: Color,
    /// Whether the node takes pointer input.
    pub pointer_events: PointerEvents,
    /// A built-in icon drawn in the content box.
    pub icon: Option<Icon>,
}

impl Default for Visual {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Visual {
    /// Nothing drawn: transparent, square, default text.
    pub const DEFAULT: Self = Self {
        background: Color::TRANSPARENT,
        background_image: None,
        border_color: Color::TRANSPARENT,
        radius: Corners::all(0.0),
        text: TextStyle::DEFAULT,
        outline: None,
        cursor: CursorIcon::Default,
        scrollbar: Color::TRANSPARENT,
        selection: Color::rgba(80, 140, 255, 110),
        caret: Color::WHITE,
        pointer_events: PointerEvents::Auto,
        icon: None,
    };
}

/// The typed style of a node: layout and paint properties, with builder methods.
///
/// ```
/// use pragma_ui_style::Style;
/// use pragma_ui_style::pragma_ui_core::length::pct;
///
/// let s = Style::new().column().gap(6.0).padding(8.0).width(pct(100.0)).grow(1.0);
/// assert!(!s.layout.direction.is_row());
/// assert_eq!(s.layout.grow, 1.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct Style {
    /// Layout properties.
    pub layout: LayoutStyle,
    /// Paint properties.
    pub visual: Visual,
}

macro_rules! dim {
    ($(#[$m:meta])* $name:ident, $field:ident) => {
        $(#[$m])*
        #[must_use]
        pub fn $name(mut self, v: impl Into<Dimension>) -> Self {
            self.layout.$field = v.into();
            self
        }
    };
}

impl Style {
    /// The initial style: an invisible flex row.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            layout: LayoutStyle::DEFAULT,
            visual: Visual::DEFAULT,
        }
    }

    // --- layout --------------------------------------------------------------------------

    /// A flex row.
    #[must_use]
    pub const fn row(mut self) -> Self {
        self.layout.mode = LayoutMode::Flex;
        self.layout.direction = FlexDirection::Row;
        self
    }

    /// A flex column.
    #[must_use]
    pub const fn column(mut self) -> Self {
        self.layout.mode = LayoutMode::Flex;
        self.layout.direction = FlexDirection::Column;
        self
    }

    /// A stack: children on top of each other.
    #[must_use]
    pub const fn stack(mut self) -> Self {
        self.layout.mode = LayoutMode::Stack;
        self
    }

    /// Wrapping flex lines.
    #[must_use]
    pub const fn wrap(mut self) -> Self {
        self.layout.wrap = FlexWrap::Wrap;
        self
    }

    /// Not laid out or painted.
    #[must_use]
    pub const fn hidden(mut self, hidden: bool) -> Self {
        self.layout.display = if hidden {
            Display::None
        } else {
            Display::Visible
        };
        self
    }

    /// Positioned absolutely against the parent's padding box at these insets (`None`: auto).
    #[must_use]
    pub fn absolute(
        mut self,
        top: Option<f32>,
        right: Option<f32>,
        bottom: Option<f32>,
        left: Option<f32>,
    ) -> Self {
        let d = |v: Option<f32>| v.map_or(Dimension::Auto, Dimension::from);
        self.layout.position = Position::Absolute;
        self.layout.inset = Edges::new(d(top), d(right), d(bottom), d(left));
        self
    }

    dim!(
        /// The width.
        width,
        width
    );
    dim!(
        /// The height.
        height,
        height
    );
    dim!(
        /// The minimum width.
        min_width,
        min_width
    );
    dim!(
        /// The minimum height.
        min_height,
        min_height
    );
    dim!(
        /// The maximum width.
        max_width,
        max_width
    );
    dim!(
        /// The maximum height.
        max_height,
        max_height
    );
    dim!(
        /// The flex basis.
        basis,
        basis
    );

    /// Both sizes.
    #[must_use]
    pub fn size(self, width: impl Into<Dimension>, height: impl Into<Dimension>) -> Self {
        self.width(width).height(height)
    }

    /// Padding on every side.
    #[must_use]
    pub fn padding(mut self, v: impl Into<Length>) -> Self {
        self.layout.padding = Edges::all(v.into());
        self
    }

    /// Horizontal and vertical padding.
    #[must_use]
    pub fn padding_xy(mut self, x: impl Into<Length>, y: impl Into<Length>) -> Self {
        self.layout.padding = Edges::symmetric(x.into(), y.into());
        self
    }

    /// Padding per side.
    #[must_use]
    pub fn padding_edges(mut self, v: Edges<Length>) -> Self {
        self.layout.padding = v;
        self
    }

    /// Margin on every side.
    #[must_use]
    pub fn margin(mut self, v: impl Into<Length>) -> Self {
        self.layout.margin = Edges::all(v.into());
        self
    }

    /// Margin per side.
    #[must_use]
    pub fn margin_edges(mut self, v: Edges<Length>) -> Self {
        self.layout.margin = v;
        self
    }

    /// The gap between items (and between wrapped lines).
    #[must_use]
    pub fn gap(mut self, v: impl Into<Length>) -> Self {
        let v = v.into();
        self.layout.gap = v;
        self.layout.row_gap = v;
        self
    }

    /// Main-axis distribution.
    #[must_use]
    pub const fn justify(mut self, v: Justify) -> Self {
        self.layout.justify = v;
        self
    }

    /// Cross-axis alignment of the children.
    #[must_use]
    pub const fn align_items(mut self, v: Align) -> Self {
        self.layout.align_items = v;
        self
    }

    /// This node's cross-axis alignment.
    #[must_use]
    pub const fn align_self(mut self, v: Align) -> Self {
        self.layout.align_self = Some(v);
        self
    }

    /// Flex grow.
    #[must_use]
    pub const fn grow(mut self, v: f32) -> Self {
        self.layout.grow = v;
        self
    }

    /// Flex shrink.
    #[must_use]
    pub const fn shrink(mut self, v: f32) -> Self {
        self.layout.shrink = v;
        self
    }

    /// Overflow on both axes.
    #[must_use]
    pub const fn overflow(mut self, v: Overflow) -> Self {
        self.layout.overflow_x = v;
        self.layout.overflow_y = v;
        self
    }

    /// Overflow per axis.
    #[must_use]
    pub const fn overflow_xy(mut self, x: Overflow, y: Overflow) -> Self {
        self.layout.overflow_x = x;
        self.layout.overflow_y = y;
        self
    }

    /// A border of `width` on every side, in `color`.
    #[must_use]
    pub const fn border(mut self, width: f32, color: Color) -> Self {
        self.layout.border = Edges::all(width);
        self.visual.border_color = color;
        self
    }

    /// Border widths per side, in `color`.
    #[must_use]
    pub const fn border_edges(mut self, widths: Edges<f32>, color: Color) -> Self {
        self.layout.border = widths;
        self.visual.border_color = color;
        self
    }

    // --- paint ---------------------------------------------------------------------------

    /// The background color.
    #[must_use]
    pub const fn background(mut self, c: Color) -> Self {
        self.visual.background = c;
        self
    }

    /// A background image.
    #[must_use]
    pub const fn background_image(mut self, image: BackgroundImage) -> Self {
        self.visual.background_image = Some(image);
        self
    }

    /// The same radius on every corner.
    #[must_use]
    pub const fn radius(mut self, r: f32) -> Self {
        self.visual.radius = Corners::all(r);
        self
    }

    /// Radii per corner.
    #[must_use]
    pub const fn radii(mut self, r: Corners<f32>) -> Self {
        self.visual.radius = r;
        self
    }

    /// The text color.
    #[must_use]
    pub const fn color(mut self, c: Color) -> Self {
        self.visual.text.color = c;
        self
    }

    /// The text size.
    #[must_use]
    pub const fn font_size(mut self, size: f32) -> Self {
        self.visual.text.size = size;
        self
    }

    /// The text properties.
    #[must_use]
    pub const fn text(mut self, t: TextStyle) -> Self {
        self.visual.text = t;
        self
    }

    /// Text alignment.
    #[must_use]
    pub const fn text_align(mut self, a: TextAlign) -> Self {
        self.visual.text.align = a;
        self
    }

    /// One line, truncated with an ellipsis.
    #[must_use]
    pub const fn single_line(mut self) -> Self {
        self.visual.text.wrap = TextWrap::NoWrap;
        self.visual.text.overflow = TextOverflow::Ellipsis;
        self
    }

    /// One line, not truncated (an editable field scrolls instead).
    #[must_use]
    pub const fn no_wrap(mut self) -> Self {
        self.visual.text.wrap = TextWrap::NoWrap;
        self.visual.text.overflow = TextOverflow::Clip;
        self
    }

    /// The outline.
    #[must_use]
    pub const fn outline(mut self, o: Outline) -> Self {
        self.visual.outline = Some(o);
        self
    }

    /// The cursor.
    #[must_use]
    pub const fn cursor(mut self, c: CursorIcon) -> Self {
        self.visual.cursor = c;
        self
    }

    /// The scroll bar color.
    #[must_use]
    pub const fn scrollbar(mut self, c: Color) -> Self {
        self.visual.scrollbar = c;
        self
    }

    /// Selection and caret colors of editable text.
    #[must_use]
    pub const fn selection(mut self, selection: Color, caret: Color) -> Self {
        self.visual.selection = selection;
        self.visual.caret = caret;
        self
    }

    /// Pointer input.
    #[must_use]
    pub const fn pointer_events(mut self, p: PointerEvents) -> Self {
        self.visual.pointer_events = p;
        self
    }

    /// A built-in icon.
    #[must_use]
    pub const fn icon(mut self, icon: Icon) -> Self {
        self.visual.icon = Some(icon);
        self
    }
}

/// Paint-only changes for a state: every `Some` field replaces the base value.
///
/// ```
/// use pragma_ui_style::{StylePatch, Visual};
/// use pragma_ui_style::pragma_ui_core::color::Color;
///
/// let mut v = Visual::default();
/// StylePatch::new().color(Color::BLACK).apply(&mut v);
/// assert_eq!(v.text.color, Color::BLACK);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct StylePatch {
    /// The background color.
    pub background: Option<Color>,
    /// The border color.
    pub border_color: Option<Color>,
    /// The text color.
    pub text_color: Option<Color>,
    /// The outline (`Some(None)` removes it).
    pub outline: Option<Option<Outline>>,
    /// The background image tint.
    pub tint: Option<Color>,
    /// The cursor.
    pub cursor: Option<CursorIcon>,
    /// The icon (`Some(None)` removes it).
    pub icon: Option<Option<Icon>>,
}

impl StylePatch {
    /// No changes.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            background: None,
            border_color: None,
            text_color: None,
            outline: None,
            tint: None,
            cursor: None,
            icon: None,
        }
    }

    /// Sets the icon.
    #[must_use]
    pub const fn icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Sets the background.
    #[must_use]
    pub const fn background(mut self, c: Color) -> Self {
        self.background = Some(c);
        self
    }

    /// Sets the border color.
    #[must_use]
    pub const fn border_color(mut self, c: Color) -> Self {
        self.border_color = Some(c);
        self
    }

    /// Sets the text color.
    #[must_use]
    pub const fn color(mut self, c: Color) -> Self {
        self.text_color = Some(c);
        self
    }

    /// Sets the outline.
    #[must_use]
    pub const fn outline(mut self, o: Outline) -> Self {
        self.outline = Some(Some(o));
        self
    }

    /// Sets the image tint.
    #[must_use]
    pub const fn tint(mut self, c: Color) -> Self {
        self.tint = Some(c);
        self
    }

    /// Sets the cursor.
    #[must_use]
    pub const fn cursor(mut self, c: CursorIcon) -> Self {
        self.cursor = Some(c);
        self
    }

    /// Whether it changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::new()
    }

    /// Applies the patch.
    pub fn apply(&self, v: &mut Visual) {
        if let Some(c) = self.background {
            v.background = c;
        }
        if let Some(c) = self.border_color {
            v.border_color = c;
        }
        if let Some(c) = self.text_color {
            v.text.color = c;
        }
        if let Some(o) = self.outline {
            v.outline = o;
        }
        if let Some(t) = self.tint
            && let Some(img) = &mut v.background_image
        {
            img.tint = t;
        }
        if let Some(c) = self.cursor {
            v.cursor = c;
        }
        if let Some(i) = self.icon {
            v.icon = i;
        }
    }
}

/// A base style and paint patches per state, applied in the order checked, hover, active,
/// focus-visible, disabled (later wins), as CSS rules of rising specificity would.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct StyleRules {
    /// The style without states.
    pub base: Style,
    /// `:checked` (also an open collapsing header).
    pub checked: StylePatch,
    /// `:hover`.
    pub hover: StylePatch,
    /// `:active`.
    pub active: StylePatch,
    /// `:focus-visible`.
    pub focus_visible: StylePatch,
    /// `:disabled`.
    pub disabled: StylePatch,
    /// Highest-priority user-origin paint override, applied after every state patch.
    pub user_override: StylePatch,
}

impl From<Style> for StyleRules {
    fn from(base: Style) -> Self {
        Self::new(base)
    }
}

impl StyleRules {
    /// Rules with no state patches.
    #[must_use]
    pub const fn new(base: Style) -> Self {
        Self {
            base,
            checked: StylePatch::new(),
            hover: StylePatch::new(),
            active: StylePatch::new(),
            focus_visible: StylePatch::new(),
            disabled: StylePatch::new(),
            user_override: StylePatch::new(),
        }
    }

    /// Sets the `:checked` patch.
    #[must_use]
    pub const fn checked(mut self, p: StylePatch) -> Self {
        self.checked = p;
        self
    }

    /// Sets the `:hover` patch.
    #[must_use]
    pub const fn hover(mut self, p: StylePatch) -> Self {
        self.hover = p;
        self
    }

    /// Sets the `:active` patch.
    #[must_use]
    pub const fn active(mut self, p: StylePatch) -> Self {
        self.active = p;
        self
    }

    /// Sets the `:focus-visible` patch.
    #[must_use]
    pub const fn focus_visible(mut self, p: StylePatch) -> Self {
        self.focus_visible = p;
        self
    }

    /// Sets the `:disabled` patch.
    #[must_use]
    pub const fn disabled(mut self, p: StylePatch) -> Self {
        self.disabled = p;
        self
    }

    /// Sets the user-origin override, applied after game and interaction styles.
    #[must_use]
    pub const fn user_override(mut self, p: StylePatch) -> Self {
        self.user_override = p;
        self
    }

    /// The paint properties in a state.
    #[must_use]
    pub fn resolve(&self, state: StateFlags) -> Visual {
        let mut v = self.base.visual;
        let disabled = state.contains(StateFlags::DISABLED);
        if state.contains(StateFlags::CHECKED) {
            self.checked.apply(&mut v);
        }
        if !disabled {
            if state.contains(StateFlags::HOVERED) {
                self.hover.apply(&mut v);
            }
            if state.contains(StateFlags::ACTIVE) {
                self.active.apply(&mut v);
            }
        }
        if state.contains(StateFlags::FOCUS_VISIBLE) {
            self.focus_visible.apply(&mut v);
        }
        if disabled {
            self.disabled.apply(&mut v);
        }
        self.user_override.apply(&mut v);
        v
    }

    /// Whether any state changes paint (so a state change needs a repaint).
    #[must_use]
    pub fn has_state_patches(&self) -> bool {
        !(self.checked.is_empty()
            && self.hover.is_empty()
            && self.active.is_empty()
            && self.focus_visible.is_empty()
            && self.disabled.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_suppresses_hover_and_active() {
        let r = StyleRules::new(Style::new().background(Color::BLACK))
            .hover(StylePatch::new().background(Color::WHITE))
            .disabled(StylePatch::new().color(Color::rgb(1, 1, 1)));
        let v = r.resolve(StateFlags::HOVERED | StateFlags::DISABLED);
        assert_eq!(v.background, Color::BLACK);
        assert_eq!(v.text.color, Color::rgb(1, 1, 1));
        assert!(r.has_state_patches());
        assert!(!StyleRules::new(Style::new()).has_state_patches());
    }

    #[test]
    fn user_origin_override_wins_after_every_interaction_patch() {
        let rules = StyleRules::new(Style::new().background(Color::rgb(200, 0, 0)))
            .hover(StylePatch::new().background(Color::rgb(0, 200, 0)))
            .disabled(StylePatch::new().background(Color::rgb(0, 0, 200)))
            .user_override(StylePatch::new().background(Color::WHITE));
        for state in [
            StateFlags::NONE,
            StateFlags::HOVERED,
            StateFlags::DISABLED,
            StateFlags::HOVERED | StateFlags::DISABLED,
        ] {
            assert_eq!(rules.resolve(state).background, Color::WHITE);
        }
    }

    #[test]
    fn builders_set_layout() {
        let s = Style::new()
            .stack()
            .absolute(Some(1.0), None, None, Some(2.0))
            .size(10.0, 20.0)
            .border(1.0, Color::WHITE)
            .single_line();
        assert_eq!(s.layout.mode, LayoutMode::Stack);
        assert_eq!(s.layout.position, Position::Absolute);
        assert_eq!(s.layout.border.left, 1.0);
        assert_eq!(s.visual.text.overflow, TextOverflow::Ellipsis);
    }
}
