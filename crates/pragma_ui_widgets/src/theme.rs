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
    /// Height of list, tree and log rows, menu items and property rows.
    pub row_height: f32,
    /// Indentation per tree level.
    pub indent: f32,
    /// Selected rows (lists, trees) and hovered menu items.
    pub selected: Color,
    /// Thickness of dock splitters.
    pub splitter: f32,
    /// Width of the name column of property grids.
    pub property_name_width: f32,
    /// Error text (a refused property change).
    pub error: Color,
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
            row_height: 20.0,
            indent: 14.0,
            selected: Color::rgb(0x2c, 0x4a, 0x7c),
            splitter: 4.0,
            property_name_width: 84.0,
            error: Color::rgb(0xff, 0x7a, 0x70),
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
    // Editor widgets (U5).
    pub app_root: Arc<StyleRules>,
    pub overlay: Arc<StyleRules>,
    pub backdrop: Arc<StyleRules>,
    pub popup: Arc<StyleRules>,
    pub menu_bar: Arc<StyleRules>,
    pub menu_title: Arc<StyleRules>,
    pub menu_item: Arc<StyleRules>,
    pub menu_item_text: Arc<StyleRules>,
    pub menu_shortcut: Arc<StyleRules>,
    pub menu_check: Arc<StyleRules>,
    pub list: Arc<StyleRules>,
    pub list_row: Arc<StyleRules>,
    pub row_text: Arc<StyleRules>,
    pub tree_toggle: Arc<StyleRules>,
    pub tree_leaf: Arc<StyleRules>,
    pub property_row: Arc<StyleRules>,
    pub property_name: Arc<StyleRules>,
    pub property_value: Arc<StyleRules>,
    pub property_error: Arc<StyleRules>,
    pub color_swatch: Arc<StyleRules>,
    pub combo: Arc<StyleRules>,
    pub dock: Arc<StyleRules>,
    pub dock_split_row: Arc<StyleRules>,
    pub dock_split_column: Arc<StyleRules>,
    pub splitter_vertical: Arc<StyleRules>,
    pub splitter_horizontal: Arc<StyleRules>,
    pub dock_leaf: Arc<StyleRules>,
    pub tab_bar: Arc<StyleRules>,
    pub tab: Arc<StyleRules>,
    pub tab_text: Arc<StyleRules>,
    pub dock_content: Arc<StyleRules>,
    pub drop_hint: Arc<StyleRules>,
    pub drag_ghost: Arc<StyleRules>,
    pub viewport: Arc<StyleRules>,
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
            app_root: a(rules(
                Style::new()
                    .column()
                    .size(pct(100.0), pct(100.0))
                    .background(t.background)
                    .align_items(Align::Stretch),
            )),
            overlay: a(rules(
                Style::new()
                    .absolute(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .pointer_events(PointerEvents::None),
            )),
            backdrop: a(rules(Style::new().absolute(
                Some(0.0),
                Some(0.0),
                Some(0.0),
                Some(0.0),
            ))),
            popup: a(rules(
                Style::new()
                    .column()
                    .min_width(180.0)
                    .padding(4.0)
                    .gap(1.0)
                    .background(t.panel)
                    .border(1.0, t.widget_border)
                    .radius(t.panel_radius)
                    .align_items(Align::Stretch),
            )),
            menu_bar: a(rules(
                Style::new()
                    .row()
                    .shrink(0.0)
                    .gap(2.0)
                    .padding_xy(4.0, 2.0)
                    .align_items(Align::Center)
                    .background(t.panel)
                    .border_edges(Edges::new(0.0, 0.0, 1.0, 0.0), t.panel_border),
            )),
            menu_title: a(StyleRules::new(
                Style::new()
                    .row()
                    .align_items(Align::Center)
                    .padding_xy(t.widget_padding_x - 2.0, 3.0)
                    .radius(t.radius)
                    .cursor(CursorIcon::Pointer),
            )
            .hover(StylePatch::new().background(t.widget_hover))
            .checked(StylePatch::new().background(t.widget))
            .focus_visible(focus_ring)),
            menu_item: a(StyleRules::new(
                Style::new()
                    .row()
                    .gap(t.spacing * 2.0)
                    .height(t.row_height + 4.0)
                    .padding_xy(t.widget_padding_x - 4.0, 0.0)
                    .align_items(Align::Center)
                    .radius(t.radius)
                    .cursor(CursorIcon::Pointer),
            )
            .hover(StylePatch::new().background(t.selected))
            .focus_visible(StylePatch::new().background(t.selected))
            .disabled(StylePatch::new().color(t.text_disabled))),
            menu_item_text: a(rules(text(t.font_size, t.text).no_wrap().grow(1.0))),
            menu_shortcut: a(rules(text(t.small_size, t.text_muted).no_wrap())),
            menu_check: a(StyleRules::new(
                Style::new()
                    .size(12.0, 12.0)
                    .shrink(0.0)
                    .color(t.text)
                    .pointer_events(PointerEvents::None),
            )
            .checked(StylePatch::new().icon(Some(Icon::Check)))),
            list: a(rules(
                Style::new()
                    .column()
                    .grow(1.0)
                    .basis(0.0)
                    .min_height(0.0)
                    .overflow_xy(Overflow::Hidden, Overflow::Scroll)
                    .background(t.field)
                    .scrollbar(t.scrollbar)
                    .align_items(Align::Stretch),
            )),
            list_row: a(StyleRules::new(
                Style::new()
                    .row()
                    .shrink(0.0)
                    .height(t.row_height)
                    .overflow(Overflow::Hidden)
                    .gap(4.0)
                    .padding_edges(Edges::new(px(0.0), px(14.0), px(0.0), px(6.0)))
                    .align_items(Align::Center),
            )
            .hover(StylePatch::new().background(t.widget))
            .checked(StylePatch::new().background(t.selected))
            .focus_visible(StylePatch::new().outline(Outline::new(1.0, t.focus, -1.0)))),
            row_text: a(rules(text(t.font_size - 1.0, t.text).no_wrap())),
            tree_toggle: a(StyleRules::new(
                Style::new()
                    .size(12.0, 12.0)
                    .shrink(0.0)
                    .color(t.text_muted)
                    .icon(Icon::TriangleRight)
                    .pointer_events(PointerEvents::None),
            )
            .checked(StylePatch::new().icon(Some(Icon::TriangleDown)))),
            tree_leaf: a(rules(
                Style::new()
                    .size(12.0, 12.0)
                    .shrink(0.0)
                    .padding(3.0)
                    .color(t.text_disabled)
                    .icon(Icon::Dot)
                    .pointer_events(PointerEvents::None),
            )),
            property_row: a(rules(
                Style::new()
                    .row()
                    .gap(t.spacing)
                    .min_height(t.row_height + 4.0)
                    .align_items(Align::Center)
                    .align_self(Align::Stretch),
            )),
            property_name: a(rules(
                text(t.font_size - 1.0, t.text_muted)
                    .no_wrap()
                    .width(t.property_name_width)
                    .shrink(0.0),
            )),
            property_value: a(rules(
                Style::new()
                    .row()
                    .gap(4.0)
                    .grow(1.0)
                    .align_items(Align::Center),
            )),
            property_error: a(rules(text(t.small_size, t.error).padding_edges(
                Edges::new(
                    px(0.0),
                    px(0.0),
                    px(2.0),
                    px(t.property_name_width + t.spacing),
                ),
            ))),
            color_swatch: a(rules(
                Style::new()
                    .size(t.icon_size * 1.5, t.icon_size)
                    .shrink(0.0)
                    .border(1.0, t.widget_border)
                    .radius(t.radius - 1.0)
                    .pointer_events(PointerEvents::None),
            )),
            combo: a(interactive(
                Style::new()
                    .row()
                    .gap(t.spacing)
                    .justify(Justify::SpaceBetween)
                    .align_items(Align::Center)
                    .align_self(Align::Start)
                    .min_width(t.field_width / 1.5)
                    .padding_xy(t.widget_padding_x - 2.0, t.widget_padding_y)
                    .cursor(CursorIcon::Pointer),
            )),
            dock: a(rules(
                Style::new()
                    .row()
                    .grow(1.0)
                    .basis(0.0)
                    .min_height(0.0)
                    .align_items(Align::Stretch),
            )),
            dock_split_row: a(rules(Style::new().row().align_items(Align::Stretch))),
            dock_split_column: a(rules(Style::new().column().align_items(Align::Stretch))),
            splitter_vertical: a(StyleRules::new(
                Style::new()
                    .width(t.splitter)
                    .shrink(0.0)
                    .background(t.background)
                    .cursor(CursorIcon::ResizeHorizontal),
            )
            .hover(StylePatch::new().background(t.accent))
            .active(StylePatch::new().background(t.accent))),
            splitter_horizontal: a(StyleRules::new(
                Style::new()
                    .height(t.splitter)
                    .shrink(0.0)
                    .background(t.background)
                    .cursor(CursorIcon::ResizeVertical),
            )
            .hover(StylePatch::new().background(t.accent))
            .active(StylePatch::new().background(t.accent))),
            dock_leaf: a(rules(
                Style::new()
                    .column()
                    .min_width(0.0)
                    .min_height(0.0)
                    .background(t.panel)
                    .overflow(Overflow::Hidden)
                    .align_items(Align::Stretch),
            )),
            tab_bar: a(rules(
                Style::new()
                    .row()
                    .shrink(0.0)
                    .height(t.row_height + 6.0)
                    .gap(1.0)
                    .align_items(Align::End)
                    .background(t.background)
                    .overflow(Overflow::Hidden),
            )),
            tab: a(StyleRules::new(
                Style::new()
                    .row()
                    .shrink(0.0)
                    .height(t.row_height + 4.0)
                    .padding_xy(t.widget_padding_x, 0.0)
                    .align_items(Align::Center)
                    .background(t.widget_active)
                    .border_edges(Edges::new(2.0, 0.0, 0.0, 0.0), t.widget_active)
                    .radii(pragma_ui_runtime::core::geometry::Corners::new(
                        t.radius, t.radius, 0.0, 0.0,
                    ))
                    .cursor(CursorIcon::Pointer),
            )
            .hover(
                StylePatch::new()
                    .background(t.widget)
                    .border_color(t.widget),
            )
            .checked(StylePatch::new().background(t.panel).border_color(t.accent))
            .focus_visible(focus_ring)),
            tab_text: a(rules(text(t.font_size - 1.0, t.text).no_wrap())),
            dock_content: a(rules(
                Style::new()
                    .column()
                    .grow(1.0)
                    .basis(0.0)
                    .min_height(0.0)
                    .padding(t.padding / 2.0)
                    .gap(t.spacing)
                    .overflow(Overflow::Hidden)
                    .align_items(Align::Stretch),
            )),
            drop_hint: a(rules(
                Style::new()
                    .background(t.accent.with_alpha(0x50))
                    .border(2.0, t.accent)
                    .radius(t.radius)
                    .pointer_events(PointerEvents::None),
            )),
            drag_ghost: a(rules(
                Style::new()
                    .row()
                    .padding_xy(t.widget_padding_x, 3.0)
                    .background(t.widget_hover)
                    .border(1.0, t.accent)
                    .radius(t.radius)
                    .pointer_events(PointerEvents::None),
            )),
            viewport: a(StyleRules::new(
                Style::new()
                    .grow(1.0)
                    .basis(0.0)
                    .min_height(0.0)
                    .background(Color::rgb(0, 0, 0))
                    .border(1.0, t.panel_border)
                    .cursor(CursorIcon::Crosshair),
            )
            .hover(StylePatch::new().border_color(t.widget_border))
            .checked(StylePatch::new().border_color(t.accent))
            .focus_visible(focus_ring)),
        }
    }
}
