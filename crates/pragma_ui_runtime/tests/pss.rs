//! End-to-end PSS application through the runtime style stage.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::cell::Cell;
use std::sync::Arc;

use pragma_ui_runtime::core::color::Color;
use pragma_ui_runtime::core::geometry::Size;
use pragma_ui_runtime::core::report::{WarningCode, WarningKind};
use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
use pragma_ui_runtime::style::StateFlags;
use pragma_ui_runtime::style::{
    PropertyInterpolation, RegisteredProperty, RegisteredPropertySyntax, RegisteredPropertyValue,
    Style, StylePatch, StyleRules,
};
use pragma_ui_runtime::{Ui, UiInput, UiSettings};

#[test]
fn stylesheet_updates_widget_style_for_class_state_theme_and_viewport() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1;\n\
         @theme dark { --accent: #ff0000; }\n\
         .panel { --accent: #00ff00; }\n\
         button { background: #0000ff; }\n\
         .panel button:hover { background: var(--accent); }\n\
         @when width < 1000px { button { font-size: 28px; } }",
    )
    .unwrap();
    ui.set_style_theme(Some("dark"));

    let button = Cell::new(None);
    let render = |ui: &mut Ui, width: f32, hovered: bool| {
        let input = UiInput::new(0.0, Size::new(width, 600.0));
        let _output = ui
            .frame_with(&pool, &input, |im| {
                let panel = im.node();
                im.style_type(panel, Some("panel"));
                im.style_class(panel, "panel");
                im.children(panel, |im| {
                    let node = im.node();
                    im.style_type(node, Some("button"));
                    im.state(node, StateFlags::HOVERED, hovered);
                    button.set(Some(node));
                });
            })
            .unwrap();
    };

    render(&mut ui, 640.0, true);
    let node = button.get().unwrap();
    let style = ui.style(node).unwrap();
    assert_eq!(style.base.visual.background, Color::rgb(0, 255, 0));
    assert_eq!(style.base.visual.text.size, 28.0);

    render(&mut ui, 640.0, false);
    assert_eq!(
        ui.style(node).unwrap().base.visual.background,
        Color::rgb(0, 0, 255)
    );

    render(&mut ui, 1280.0, false);
    assert_eq!(ui.style(node).unwrap().base.visual.text.size, 14.0);

    // A parse error must keep the last valid stylesheet installed.
    assert!(ui.reload_style_sheet("@pss 2;").is_err());
    render(&mut ui, 640.0, true);
    assert_eq!(
        ui.style(node).unwrap().base.visual.background,
        Color::rgb(0, 255, 0)
    );

    // A valid replacement takes effect on the next frame.
    ui.reload_style_sheet("@pss 1; button { background: #ffff00; }")
        .unwrap();
    render(&mut ui, 640.0, false);
    assert_eq!(
        ui.style(node).unwrap().base.visual.background,
        Color::rgb(255, 255, 0)
    );
}

#[test]
fn unchanged_frame_does_not_restyle_clean_nodes() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet("@pss 1; button { color: #ff0000; }")
        .unwrap();
    let input = UiInput::new(0.0, Size::new(640.0, 480.0));

    let render = |ui: &mut Ui| {
        let output = ui
            .frame_with(&pool, &input, |im| {
                let button = im.node();
                im.style_type(button, Some("button"));
            })
            .unwrap();
        output.report.counters().styled
    };

    let first_styled = render(&mut ui);
    assert!(first_styled > 0);
    let second_styled = render(&mut ui);
    assert_eq!(second_styled, 0);
}

#[test]
fn user_style_override_wins_over_pss_interaction_rules_and_can_be_cleared() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1; button { background: #ff0000; } button:hover { background: #00ff00; }",
    )
    .unwrap();
    let node = Cell::new(None);
    let input = UiInput::new(0.0, Size::new(640.0, 480.0));
    let render = |ui: &mut Ui| {
        ui.frame_with(&pool, &input, |im| {
            let button = im.id("user-origin-button").node();
            im.style_type(button, Some("button"));
            im.state(button, StateFlags::HOVERED, true);
            node.set(Some(button));
        })
        .unwrap();
    };

    render(&mut ui);
    let button = node.get().unwrap();
    ui.set_user_style_override(button, StylePatch::new().background(Color::WHITE))
        .unwrap();
    render(&mut ui);
    assert_eq!(
        ui.style(button)
            .unwrap()
            .resolve(StateFlags::HOVERED)
            .background,
        Color::WHITE
    );

    ui.clear_user_style_override(button).unwrap();
    render(&mut ui);
    assert_eq!(
        ui.style(button)
            .unwrap()
            .resolve(StateFlags::HOVERED)
            .background,
        Color::rgb(0, 255, 0)
    );
}

#[test]
fn changing_theme_restyles_existing_nodes() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1; @theme light { --surface: #ffffff; } @theme dark { --surface: #101010; } button { background: var(--surface); }",
    )
    .unwrap();
    let node = Cell::new(None);
    let input = UiInput::new(0.0, Size::new(640.0, 480.0));
    let render = |ui: &mut Ui| {
        ui.frame_with(&pool, &input, |im| {
            let button = im.node();
            im.style_type(button, Some("button"));
            node.set(Some(button));
        })
        .unwrap();
    };

    ui.set_style_theme(Some("light"));
    render(&mut ui);
    let node = node.get().unwrap();
    assert_eq!(
        ui.style(node).unwrap().base.visual.background,
        Color::rgb(255, 255, 255)
    );

    ui.set_style_theme(Some("dark"));
    render(&mut ui);
    assert_eq!(
        ui.style(node).unwrap().base.visual.background,
        Color::rgb(16, 16, 16)
    );
}

#[test]
fn registered_properties_are_available_from_runtime_with_inheritance_and_diagnostics() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1; .parent { --spacing: 12px; --tone: #ff0000; } .broken { --spacing: invalid; } .transition-broken { transition: --missing 1s linear; }",
    )
    .unwrap();
    ui.register_style_property(RegisteredProperty {
        name: "--spacing".to_owned(),
        syntax: RegisteredPropertySyntax::Length,
        initial_value: RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(4.0),
        ),
        inherits: true,
        interpolation: PropertyInterpolation::Linear,
    })
    .unwrap();
    ui.register_style_property(RegisteredProperty {
        name: "--tone".to_owned(),
        syntax: RegisteredPropertySyntax::Color,
        initial_value: RegisteredPropertyValue::Color(Color::BLACK),
        inherits: false,
        interpolation: PropertyInterpolation::Linear,
    })
    .unwrap();

    let parent = Cell::new(None);
    let child = Cell::new(None);
    let broken = Cell::new(None);
    let input = UiInput::new(0.0, Size::new(640.0, 480.0));
    let warning_properties = {
        let output = ui
            .frame_with(&pool, &input, |im| {
                let parent_node = im.id("registered-parent").node();
                im.style_class(parent_node, "parent");
                parent.set(Some(parent_node));
                im.children(parent_node, |im| {
                    let child_node = im.id("registered-child").node();
                    child.set(Some(child_node));

                    let broken_node = im.id("registered-broken").node();
                    im.style_class(broken_node, "broken");
                    broken.set(Some(broken_node));

                    let transition_node = im.id("registered-transition-broken").node();
                    im.style_class(transition_node, "transition-broken");
                });
            })
            .unwrap();
        output
            .report
            .warnings()
            .iter()
            .filter_map(|warning| match &warning.kind {
                WarningKind::StyleDeclarationInvalid { property, .. }
                    if warning.code() == WarningCode::STYLE_DECLARATION_INVALID =>
                {
                    Some(property.clone())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    let parent = parent.get().unwrap();
    let child = child.get().unwrap();
    let broken = broken.get().unwrap();
    assert_eq!(
        ui.registered_style_property(parent, "--spacing"),
        Some(RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(12.0)
        ))
    );
    assert_eq!(
        ui.registered_style_property(child, "--spacing"),
        Some(RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(12.0)
        ))
    );
    assert_eq!(
        ui.registered_style_property(child, "--tone"),
        Some(RegisteredPropertyValue::Color(Color::BLACK))
    );
    assert_eq!(
        ui.registered_style_property(broken, "--spacing"),
        Some(RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(12.0)
        ))
    );
    assert!(
        warning_properties
            .iter()
            .any(|property| property == "--spacing")
    );
    assert!(
        warning_properties
            .iter()
            .any(|property| property == "transition")
    );

    ui.set_registered_style_property(
        parent,
        "--spacing",
        RegisteredPropertyValue::Length(pragma_ui_runtime::core::length::Length::Px(20.0)),
    )
    .unwrap();
    ui.frame_with(&pool, &input, |im| {
        let parent_node = im.id("registered-parent").node();
        im.style_class(parent_node, "parent");
        im.children(parent_node, |im| {
            let child_node = im.id("registered-child").node();
            im.style_class(child_node, "child");
            let broken_node = im.id("registered-broken").node();
            im.style_class(broken_node, "broken");

            let transition_node = im.id("registered-transition-broken").node();
            im.style_class(transition_node, "transition-broken");
        });
    })
    .unwrap();
    assert_eq!(
        ui.registered_style_property(parent, "--spacing"),
        Some(RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(20.0)
        ))
    );
    assert_eq!(
        ui.registered_style_property(child, "--spacing"),
        Some(RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(20.0)
        ))
    );

    ui.clear_registered_style_property(parent, "--spacing")
        .unwrap();
    ui.frame_with(&pool, &input, |im| {
        let parent_node = im.id("registered-parent").node();
        im.style_class(parent_node, "parent");
        im.children(parent_node, |im| {
            let child_node = im.id("registered-child").node();
            im.style_class(child_node, "child");
            let broken_node = im.id("registered-broken").node();
            im.style_class(broken_node, "broken");

            let transition_node = im.id("registered-transition-broken").node();
            im.style_class(transition_node, "transition-broken");
        });
    })
    .unwrap();
    assert_eq!(
        ui.registered_style_property(child, "--spacing"),
        Some(RegisteredPropertyValue::Length(
            pragma_ui_runtime::core::length::Length::Px(12.0)
        ))
    );
}

#[test]
fn pss_registered_transition_samples_frame_time_and_reduced_motion() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1; .fade { --color: #ffffff; transition: --color 1s linear; } .child { background: var(--color); }",
    )
    .unwrap();
    ui.register_style_property(RegisteredProperty {
        name: "--color".to_owned(),
        syntax: RegisteredPropertySyntax::Color,
        initial_value: RegisteredPropertyValue::Color(Color::BLACK),
        inherits: true,
        interpolation: PropertyInterpolation::Linear,
    })
    .unwrap();
    let node = Cell::new(None);
    let child = Cell::new(None);
    let render = |ui: &mut Ui, time: f64| {
        let input = UiInput::new(time, Size::new(640.0, 480.0)).with_dt(0.5);
        let output = ui
            .frame_with(&pool, &input, |im| {
                let fade = im.id("fade").node();
                im.style_class(fade, "fade");
                node.set(Some(fade));
                im.children(fade, |im| {
                    let child_node = im.id("fade-child").node();
                    im.style_class(child_node, "child");
                    child.set(Some(child_node));
                });
            })
            .unwrap();
        (
            output.report.counters().animated,
            output.report.counters().laid_out,
        )
    };

    assert!(render(&mut ui, 0.0).0 > 0);
    let node = node.get().unwrap();
    let child = child.get().unwrap();
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::BLACK))
    );
    assert_eq!(
        ui.style(child).unwrap().base.visual.background,
        Color::BLACK
    );
    let (animated, laid_out) = render(&mut ui, 0.5);
    assert!(animated > 0);
    assert_eq!(laid_out, 0);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::rgb(188, 188, 188)))
    );
    assert_eq!(
        ui.registered_style_property(child, "--color"),
        Some(RegisteredPropertyValue::Color(Color::rgb(188, 188, 188)))
    );
    assert_eq!(
        ui.style(child).unwrap().base.visual.background,
        Color::rgb(188, 188, 188)
    );

    assert!(render(&mut ui, 1.0).0 > 0);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::WHITE))
    );
    assert_eq!(
        ui.style(child).unwrap().base.visual.background,
        Color::WHITE
    );

    ui.set_registered_style_property(
        node,
        "--color",
        RegisteredPropertyValue::Color(Color::BLACK),
    )
    .unwrap();
    render(&mut ui, 1.1);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::WHITE))
    );
    ui.set_style_setting("reduced-motion", true).unwrap();
    render(&mut ui, 1.2);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::BLACK))
    );
    assert_eq!(
        ui.style(child).unwrap().base.visual.background,
        Color::BLACK
    );
}

#[test]
fn pss_keyframes_animate_registered_values_through_var() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1; @keyframes pulse { from { --color: #000000; } to { --color: var(--end); } } .animated { --end: #ffffff; animation: pulse 1s linear 250ms; background: var(--color); }",
    )
    .unwrap();
    ui.register_style_property(RegisteredProperty {
        name: "--color".to_owned(),
        syntax: RegisteredPropertySyntax::Color,
        initial_value: RegisteredPropertyValue::Color(Color::rgb(20, 40, 60)),
        inherits: false,
        interpolation: PropertyInterpolation::Linear,
    })
    .unwrap();
    let node = Cell::new(None);
    let render = |ui: &mut Ui, time: f64| {
        let input = UiInput::new(time, Size::new(640.0, 480.0)).with_dt(0.5);
        let output = ui
            .frame_with(&pool, &input, |im| {
                let animated = im.id("keyframe-node").node();
                im.style_class(animated, "animated");
                node.set(Some(animated));
            })
            .unwrap();
        output.report.counters().animated
    };

    render(&mut ui, 0.0);
    let node = node.get().unwrap();
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::BLACK))
    );
    assert_eq!(ui.style(node).unwrap().base.visual.background, Color::BLACK);

    render(&mut ui, 0.25);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::BLACK))
    );

    assert!(render(&mut ui, 0.75) > 0);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::rgb(188, 188, 188)))
    );
    assert_eq!(
        ui.style(node).unwrap().base.visual.background,
        Color::rgb(188, 188, 188)
    );

    render(&mut ui, 1.25);
    assert_eq!(
        ui.registered_style_property(node, "--color"),
        Some(RegisteredPropertyValue::Color(Color::WHITE))
    );
    assert_eq!(ui.style(node).unwrap().base.visual.background, Color::WHITE);
}

#[test]
fn invalid_declaration_is_skipped_and_reported_with_source_location() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet("@pss 1;\nbutton { background: #00ff00; color: not-a-color; }")
        .unwrap();

    let node = Cell::new(None);
    let input = UiInput::new(0.0, Size::new(640.0, 480.0));
    let warning = {
        let output = ui
            .frame_with(&pool, &input, |im| {
                let button = im.node();
                im.style_type(button, Some("button"));
                node.set(Some(button));
            })
            .unwrap();
        output.report.warnings().first().cloned().unwrap()
    };

    assert_eq!(
        ui.style(node.get().unwrap())
            .unwrap()
            .base
            .visual
            .background,
        Color::rgb(0, 255, 0)
    );
    assert_eq!(warning.code(), WarningCode::STYLE_DECLARATION_INVALID);
    assert!(matches!(
        warning.kind,
        WarningKind::StyleDeclarationInvalid {
            property,
            line: 2,
            column: 31,
            ..
        } if property == "color"
    ));
}

#[test]
fn custom_property_declarations_are_not_reported_as_invalid_typed_properties() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1;\n.theme { --accent: #ff0000; }\n.theme button { background: var(--accent); }",
    )
    .unwrap();

    let input = UiInput::new(0.0, Size::new(640.0, 480.0));
    let output = ui
        .frame_with(&pool, &input, |im| {
            let parent = im.node();
            im.style_class(parent, "theme");
            im.children(parent, |im| {
                let button = im.node();
                im.style_type(button, Some("button"));
            });
        })
        .unwrap();

    assert!(!output.report.has_warnings());
}

#[test]
fn typed_color_and_font_size_inherit_but_child_rules_override_them() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    ui.reload_style_sheet(
        "@pss 1;\n.parent { color: #ff0000; font-size: 24px; }\n.parent .child { font-size: 18px; }\n.parent .override { color: #0000ff; }",
    )
    .unwrap();
    let parent = Cell::new(None);
    let child = Cell::new(None);
    let override_child = Cell::new(None);

    let input = UiInput::new(0.0, Size::new(640.0, 480.0));
    let _output = ui
        .frame_with(&pool, &input, |im| {
            let parent_node = im.node();
            im.style_class(parent_node, "parent");
            parent.set(Some(parent_node));
            im.children(parent_node, |im| {
                let child_node = im.node();
                im.style_class(child_node, "child");
                child.set(Some(child_node));

                let override_node = im.node();
                im.style_class(override_node, "override");
                override_child.set(Some(override_node));
            });
        })
        .unwrap();

    let parent_style = ui.style(parent.get().unwrap()).unwrap();
    let child_style = ui.style(child.get().unwrap()).unwrap();
    assert_eq!(parent_style.base.visual.text.color, Color::rgb(255, 0, 0));
    assert_eq!(parent_style.base.visual.text.size, 24.0);
    assert_eq!(child_style.base.visual.text.color, Color::rgb(255, 0, 0));
    assert_eq!(child_style.base.visual.text.size, 18.0);
    let override_style = ui.style(override_child.get().unwrap()).unwrap();
    assert_eq!(override_style.base.visual.text.color, Color::rgb(0, 0, 255));
    assert_eq!(override_style.base.visual.text.size, 24.0);
}

#[test]
fn inherited_rust_style_updates_restyle_descendants_in_the_same_frame() {
    let pool = ThreadPool::new(PoolConfig::default().with_workers(1)).unwrap();
    let mut ui = Ui::new(UiSettings::default()).unwrap();
    let parent = Cell::new(None);
    let child = Cell::new(None);
    let input = UiInput::new(0.0, Size::new(640.0, 480.0));

    let render = |ui: &mut Ui, color: Color, size: f32| {
        let parent_style = Arc::new(StyleRules::new(Style::new().color(color).font_size(size)));
        let _output = ui
            .frame_with(&pool, &input, |im| {
                let parent_node = im.node();
                im.style(parent_node, &parent_style);
                parent.set(Some(parent_node));
                im.children(parent_node, |im| {
                    let child_node = im.node();
                    child.set(Some(child_node));
                });
            })
            .unwrap();
    };

    render(&mut ui, Color::rgb(255, 0, 0), 24.0);
    let child_style = ui.style(child.get().unwrap()).unwrap();
    assert_eq!(child_style.base.visual.text.color, Color::rgb(255, 0, 0));
    assert_eq!(child_style.base.visual.text.size, 24.0);

    render(&mut ui, Color::rgb(0, 0, 255), 30.0);
    let child_style = ui.style(child.get().unwrap()).unwrap();
    assert_eq!(child_style.base.visual.text.color, Color::rgb(0, 0, 255));
    assert_eq!(child_style.base.visual.text.size, 30.0);
}
