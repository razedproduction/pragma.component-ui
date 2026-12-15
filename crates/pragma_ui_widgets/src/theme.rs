//! The default theme: constants, and the style rules built from them (DECISIONS.md #61).

use std::sync::Arc;

use pragma_ui_runtime::core::color::Color;
use pragma_ui_runtime::core::geometry::Edges;
use pragma_ui_runtime::core::length::{Length, pct};
use pragma_ui_runtime::core::output::CursorIcon;
use pragma_ui_runtime::core::props::{Align, Justify, Overflow};
use pragma_ui_runtime::style::{Icon, Outline, PointerEvents, Style, StylePatch, StyleRules};

/// The constants of a theme: colors and metrics. Widgets read only these (no color or size is
/// hard-coded in a widget, CONTRIBUTING.md).
///
/// ```
/// use pragma_ui_widgets::Theme;
///
/// let t = Theme::dark();
/// assert!(t.text.r > t.background.r); // light text on a dark background
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Theme {
    /// The window background behind panels.
    pub background: Color,
    /// Panels and windows.
    pub panel: Color,
    /// Panel borders.
    pub panel_border: Color,
    /// Interactive widgets at rest.
    pub widget: Color,
    /// Interactive widgets under the pointer.
    pub widget_hover: Color,
    /// Interactive widgets while pressed.
    pub widget_active: Color,
    /// Widget borders.
    pub widget_border: Color,
    /// Text field and track backgrounds.
    pub field: Color,
    /// The accent: checked boxes, slider fills, focused fields.
    pub accent: Color,
    /// The accent under the pointer.
    pub accent_hover: Color,
    /// Text.
    pub text: Color,
    /// Secondary text.
    pub text_muted: Color,
    /// Text on the accent color.
    pub text_on_accent: Color,
    /// Disabled text.
    pub text_disabled: Color,
    /// Focus rings.
    pub focus: Color,
    /// Selected text.
    pub selection: Color,
    /// Scroll bar thumbs.
    pub scrollbar: Color,
    /// Corner radius of widgets.
    pub radius: f32,
    /// Corner radius of panels.
    pub panel_radius: f32,
    /// Space between widgets.
    pub spacing: f32,
    /// Padding inside panels.
    pub padding: f32,
    /// Horizontal padding inside buttons and fields.
    pub widget_padding_x: f32,
    /// Vertical padding inside buttons and fields.
    pub widget_padding_y: f32,
    /// Body text size.
    pub font_size: f32,
    /// Heading text size.
    pub heading_size: f32,
    /// Small text size.
    pub small_size: f32,
    /// Side of check boxes and icons.
    pub icon_size: f32,
    /// Width of sliders' tracks.
    pub slider_width: f32,
    /// Width of text fields and drag values.
    pub field_width: f32,
    /// Focus ring width.
    pub focus_width: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    /// The default dark theme: neutral grays, a blue accent that stays distinguishable for
    /// common color-vision deficiencies, focus rings with at least 3:1 contrast.
    #[must_use]
    pub const fn dark() -> Self {
        Self {
            background: Color::rgb(0x16, 0x18, 0x1d),
            panel: Color::rgb(0x21, 0x24, 0x2b),
            panel_border: Color::rgb(0x33, 0x37, 0x42),
            widget: Color::rgb(0x2e, 0x32, 0x3c),
            widget_hover: Color::rgb(0x3a, 0x3f, 0x4c),
            widget_active: Color::rgb(0x25, 0x28, 0x30),
            widget_border: Color::rgb(0x43, 0x49, 0x57),
            field: Color::rgb(0x15, 0x17, 0x1c),
            accent: Color::rgb(0x3d, 0x85, 0xf5),
            accent_hover: Color::rgb(0x5c, 0x9b, 0xff),
            text: Color::rgb(0xe4, 0xe7, 0xee),
            text_muted: Color::rgb(0x98, 0x9f, 0xb0),
            text_on_accent: Color::rgb(0xff, 0xff, 0xff),
            text_disabled: Color::rgb(0x66, 0x6c, 0x7a),
            focus: Color::rgb(0x8a, 0xb8, 0xff),
            selection: Color::rgba(0x3d, 0x85, 0xf5, 0x70),
            scrollbar: Color::rgba(0xb0, 0xb8, 0xc8, 0x70),
            radius: 4.0,
            panel_radius: 6.0,
            spacing: 6.0,
            padding: 10.0,
            widget_padding_x: 10.0,
            widget_padding_y: 4.0,
            font_size: 14.0,
            heading_size: 17.0,
            small_size: 12.0,
            icon_size: 16.0,
            slider_width: 160.0,
            field_width: 200.0,
            focus_width: 2.0,
        }
    }

    /// The style rules of every widget part, built from the constants.
    #[must_use]
    pub fn styles(&self) -> ThemeStyles {
        ThemeStyles::new(self)
    }
}

/// The style rules of the widgets, built once per theme and shared by every widget (an
/// immediate frame that sets them again changes nothing).
#[derive(Debug, Clone)]
#[non_exhaustive]
#[allow(missing_docs)]
pub struct ThemeStyles {
    pub theme: Theme,
    pub root: Arc<StyleRules>,
    pub panel: Arc<StyleRules>,
    pub heading: Arc<StyleRules>,
    pub label: Arc<StyleRules>,
    pub label_muted: Arc<StyleRules>,
    pub row: Arc<StyleRules>,
    pub column: Arc<StyleRules>,
    pub button: Arc<StyleRules>,
    pub button_text: Arc<StyleRules>,
    pub checkbox: Arc<StyleRules>,
    pub checkbox_box: Arc<StyleRules>,
    pub slider: Arc<StyleRules>,
    pub slider_track: Arc<StyleRules>,
    pub slider_fill: Arc<StyleRules>,
    pub slider_knob: Arc<StyleRules>,
    pub value_text: Arc<StyleRules>,
    pub drag_value: Arc<StyleRules>,
    pub text_field: Arc<StyleRules>,
    pub text_field_text: Arc<StyleRules>,
    pub header: Arc<StyleRules>,
    pub header_icon: Arc<StyleRules>,
    pub collapsing_body: Arc<StyleRules>,
    pub scroll_area: Arc<StyleRules>,
    pub separator: Arc<StyleRules>,
}

fn rules(s: Style) -> StyleRules {
    StyleRules::new(s)
}

impl ThemeStyles {
    /// The rules for a theme.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn new(t: &Theme) -> Self {
        let text = |size: f32, color: Color| {
            Style::new()
                .font_size(size)
                .color(color)
                .pointer_events(PointerEvents::None)
        };
        let focus_ring = StylePatch::new().outline(Outline::new(t.focus_width, t.focus, 1.0));
        let px = Length::Px;
        let interactive = |s: Style| {
            StyleRules::new(
                s.background(t.widget)
                    .border(1.0, t.widget_border)
                    .radius(t.radius),
            )
            .hover(StylePatch::new().background(t.widget_hover))
            .active(StylePatch::new().background(t.widget_active))
            .focus_visible(focus_ring)
            .disabled(
                StylePatch::new()
                    .color(t.text_disabled)
                    .background(t.widget_active),
            )
        };
        let a = |r: StyleRules| Arc::new(r);
        Self {
            theme: *t,
            root: a(rules(
                Style::new()
                    .column()
                    .background(t.background)
                    .padding(t.padding)
                    .gap(t.spacing * 2.0)
                    .align_items(Align::Stretch),
            )),
            panel: a(rules(
                Style::new()
                    .column()
                    .background(t.panel)
                    .border(1.0, t.panel_border)
                    .radius(t.panel_radius)
                    .padding(t.padding)
                    .gap(t.spacing)
                    .align_items(Align::Stretch)
                    .align_self(Align::Start),
            )),
            heading: a(rules(text(t.heading_size, t.text).single_line())),
            label: a(rules(text(t.font_size, t.text))),
            label_muted: a(rules(text(t.small_size, t.text_muted))),
            row: a(rules(
                Style::new()
                    .row()
                    .gap(t.spacing)
                    .align_items(Align::Center)
                    .align_self(Align::Stretch),
            )),
            column: a(rules(Style::new().column().gap(t.spacing))),
            button: a(interactive(
                Style::new()
                    .row()
                    .justify(Justify::Center)
                    .align_items(Align::Center)
                    .align_self(Align::Start)
                    .padding_xy(t.widget_padding_x, t.widget_padding_y)
                    .cursor(CursorIcon::Pointer),
            )),
            button_text: a(rules(text(t.font_size, t.text).no_wrap())),
            checkbox: a(StyleRules::new(
                Style::new()
                    .row()
                    .gap(t.spacing + 2.0)
                    .align_items(Align::Center)
                    .align_self(Align::Start)
                    .radius(t.radius)
                    .cursor(CursorIcon::Pointer),
            )
            .focus_visible(focus_ring)),
            checkbox_box: a(StyleRules::new(
                Style::new()
                    .size(t.icon_size, t.icon_size)
                    .shrink(0.0)
                    .padding(2.0)
                    .background(t.field)
                    .border(1.0, t.widget_border)
                    .radius(t.radius - 1.0)
                    .color(t.text_on_accent)
                    .pointer_events(PointerEvents::None),
            )
            .checked(
                StylePatch::new()
                    .background(t.accent)
                    .border_color(t.accent)
                    .icon(Some(Icon::Check)),
            )
            .hover(StylePatch::new().border_color(t.accent_hover))),
            slider: a(StyleRules::new(
                Style::new()
                    .row()
                    .gap(t.spacing + 2.0)
                    .align_items(Align::Center)
                    .align_self(Align::Start)
                    .radius(t.radius)
                    .cursor(CursorIcon::Pointer),
            )
            .focus_visible(focus_ring)),
            slider_track: a(rules(
                Style::new()
                    .stack()
                    .align_items(Align::Start)
                    .size(t.slider_width, 6.0)
                    .shrink(0.0)
                    .margin_edges(Edges::symmetric(px(0.0), px(6.0)))
                    .background(t.field)
                    .border(1.0, t.widget_border)
                    .radius(3.0)
                    .pointer_events(PointerEvents::None),
            )),
            slider_fill: a(rules(
                Style::new()
                    .height(pct(100.0))
                    .background(t.accent)
                    .radius(3.0)
                    .pointer_events(PointerEvents::None),
            )),
            slider_knob: a(StyleRules::new(
                Style::new()
                    .size(14.0, 14.0)
                    .background(t.text)
                    .border(2.0, t.accent)
                    .radius(7.0)
                    .pointer_events(PointerEvents::None),
            )),
            value_text: a(rules(text(t.font_size, t.text_muted).no_wrap())),
            drag_value: a(interactive(
                Style::new()
                    .row()
                    .justify(Justify::Center)
                    .align_items(Align::Center)
                    .align_self(Align::Start)
                    .min_width(t.field_width / 2.0)
                    .padding_xy(t.widget_padding_x, t.widget_padding_y)
                    .cursor(CursorIcon::ResizeHorizontal),
            )),
            text_field: a(StyleRules::new(
                Style::new()
                    .row()
                    .align_items(Align::Center)
                    .align_self(Align::Start)
                    .width(t.field_width)
                    .padding_xy(t.widget_padding_x - 2.0, t.widget_padding_y + 1.0)
                    .overflow_xy(Overflow::Scroll, Overflow::Hidden)
                    .background(t.field)
                    .border(1.0, t.widget_border)
                    .radius(t.radius)
                    .cursor(CursorIcon::Text),
            )
            .hover(StylePatch::new().border_color(t.text_muted))
            .focus_visible(focus_ring)
            .checked(StylePatch::new().border_color(t.accent))),
            text_field_text: a(rules(
                text(t.font_size, t.text)
                    .no_wrap()
                    .shrink(0.0)
                    .selection(t.selection, t.text),
            )),
            header: a(StyleRules::new(
                Style::new()
                    .row()
                    .gap(t.spacing)
                    .align_items(Align::Center)
                    .padding_xy(4.0, 3.0)
                    .radius(t.radius)
                    .cursor(CursorIcon::Pointer),
            )
            .hover(StylePatch::new().background(t.widget))
            .focus_visible(focus_ring)),
            header_icon: a(StyleRules::new(
                Style::new()
                    .size(12.0, 12.0)
                    .shrink(0.0)
                    .color(t.text_muted)
                    .icon(Icon::TriangleRight)
                    .pointer_events(PointerEvents::None),
            )
            .checked(StylePatch::new().icon(Some(Icon::TriangleDown)))),
            collapsing_body: a(rules(
                Style::new()
                    .column()
                    .gap(t.spacing)
                    .padding_edges(Edges::new(px(2.0), px(0.0), px(4.0), px(18.0))),
            )),
            scroll_area: a(rules(
                Style::new()
                    .column()
                    .gap(t.spacing)
                    .padding_edges(Edges::new(px(4.0), px(12.0), px(4.0), px(4.0)))
                    .overflow_xy(Overflow::Hidden, Overflow::Scroll)
                    .background(t.field)
                    .border(1.0, t.panel_border)
                    .radius(t.radius)
                    .scrollbar(t.scrollbar),
            )),
            separator: a(rules(
                Style::new()
                    .height(1.0)
                    .margin_edges(Edges::symmetric(px(0.0), px(2.0)))
                    .background(t.panel_border)
                    .pointer_events(PointerEvents::None),
            )),
        }
    }
}
