//! Typed custom-property registration (DECISIONS.md #47).

use core::fmt;

use pragma_ui_core::color::Color;
use pragma_ui_core::length::Length;

use crate::pss::{
    SelectorNode, SourceLocation, StyleCondition, StyleSheet, StyleTheme, parse_color, parse_length,
};

/// A registered custom property's accepted value grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisteredPropertySyntax {
    /// A finite floating-point number.
    Number,
    /// A signed integer.
    Integer,
    /// A nonnegative supported PSS length.
    Length,
    /// A PSS color value.
    Color,
    /// `true` or `false`.
    Boolean,
}

/// A parsed value of a registered custom property.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RegisteredPropertyValue {
    /// A finite floating-point number.
    Number(f32),
    /// A signed integer.
    Integer(i64),
    /// A supported PSS length.
    Length(Length),
    /// An sRGB color.
    Color(Color),
    /// A boolean value.
    Boolean(bool),
}

impl RegisteredPropertyValue {
    /// Converts the typed value to a PSS value string for `var()` substitution.
    #[must_use]
    pub fn to_source_value(self) -> String {
        match self {
            Self::Number(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
            Self::Color(color) => format!("#{:08x}", color.to_hex()),
            Self::Boolean(value) => value.to_string(),
            Self::Length(length) => {
                let (value, unit) = match length {
                    Length::Px(value) => (value, "px"),
                    Length::Percent(value) => (value, "%"),
                    Length::Em(value) => (value, "em"),
                    Length::Rem(value) => (value, "rem"),
                    Length::Vw(value) => (value, "vw"),
                    Length::Vh(value) => (value, "vh"),
                    Length::Vmin(value) => (value, "vmin"),
                    #[allow(unreachable_patterns)]
                    _ => (0.0, "px"),
                };
                format!("{value}{unit}")
            }
        }
    }
}

/// Whether a registered property's values can be interpolated during animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyInterpolation {
    /// Values switch at the transition boundary.
    Discrete,
    /// Numeric, length, or color values may be interpolated.
    Linear,
}

/// Timing curve for a registered-property transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionTiming {
    /// Constant speed.
    Linear,
    /// Starts slowly and accelerates.
    EaseIn,
    /// Starts quickly and slows down.
    EaseOut,
    /// Smoothly accelerates and decelerates.
    EaseInOut,
}

impl TransitionTiming {
    /// Applies this timing curve to normalized progress in `0..=1`.
    #[must_use]
    pub fn sample(self, progress: f32) -> f32 {
        apply_timing(self, progress.clamp(0.0, 1.0))
    }
}

/// Error constructing or sampling a deterministic registered-property transition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransitionError {
    /// The start time, duration, or sample time was invalid.
    InvalidTiming,
    /// The registered property rejected one of the values.
    Property(RegisteredPropertyError),
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTiming => f.write_str("transition timing must be finite and nonnegative"),
            Self::Property(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for TransitionError {}

/// A deterministic transition between two values of a registered custom property.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredPropertyTransition {
    property: String,
    from: RegisteredPropertyValue,
    to: RegisteredPropertyValue,
    start_time: f64,
    duration: f64,
    timing: TransitionTiming,
}

/// A PSS transition declaration for one registered custom property.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleTransition {
    /// Registered custom-property name.
    pub property: String,
    /// Duration in seconds.
    pub duration: f32,
    /// Easing curve.
    pub timing: TransitionTiming,
    /// Declaration location in the stylesheet.
    pub location: SourceLocation,
}

/// A transition declaration that could not be parsed or names an unregistered property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleTransitionError {
    /// Original `transition` declaration value.
    pub value: String,
    /// Location of the declaration in the stylesheet.
    pub location: SourceLocation,
}

/// A PSS keyframe animation declaration for registered custom properties.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleAnimationSpec {
    /// Name of the `@keyframes` sequence.
    pub name: String,
    /// One-pass duration in seconds.
    pub duration: f32,
    /// Delay in seconds; negative values begin at an offset into the animation.
    pub delay: f32,
    /// Easing curve applied across the whole animation.
    pub timing: TransitionTiming,
    /// Declaration location in the stylesheet.
    pub location: SourceLocation,
}

/// A keyframe animation declaration that could not be parsed or validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleAnimationError {
    /// Original `animation` declaration value.
    pub value: String,
    /// Source location of the declaration.
    pub location: SourceLocation,
}

/// Failure while sampling a PSS `@keyframes` sequence for a registered property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyframesSampleError {
    /// No sequence with the requested name exists.
    UnknownAnimation(String),
    /// The progress value was not finite.
    InvalidProgress,
    /// A stop's value did not match the registered property's syntax.
    InvalidValue {
        /// Name of the registered property.
        property: String,
        /// Authored stop value.
        value: String,
        /// Source location of the stop declaration.
        location: SourceLocation,
    },
    /// Interpolation rejected the stop pair.
    Interpolation(RegisteredPropertyError),
}

impl fmt::Display for KeyframesSampleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAnimation(name) => write!(f, "unknown keyframes {name}"),
            Self::InvalidProgress => f.write_str("keyframe progress must be finite"),
            Self::InvalidValue {
                property, value, ..
            } => {
                write!(f, "invalid keyframe value {value:?} for {property}")
            }
            Self::Interpolation(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for KeyframesSampleError {}

impl RegisteredPropertyTransition {
    /// Name of the registered property being transitioned.
    #[must_use]
    pub fn property(&self) -> &str {
        &self.property
    }

    /// Whether this transition has reached its target at `time`.
    #[must_use]
    pub fn is_finished(&self, time: f64, reduced_motion: bool) -> bool {
        reduced_motion || self.duration == 0.0 || time >= self.start_time + self.duration
    }

    /// Creates a transition in seconds using the supplied frame-clock time.
    pub fn new(
        registry: &RegisteredPropertyRegistry,
        property: &str,
        from: RegisteredPropertyValue,
        to: RegisteredPropertyValue,
        start_time: f64,
        duration: f64,
        timing: TransitionTiming,
    ) -> Result<Self, TransitionError> {
        if !start_time.is_finite() || !duration.is_finite() || duration < 0.0 {
            return Err(TransitionError::InvalidTiming);
        }
        registry
            .interpolate(property, from, to, 0.0)
            .map_err(TransitionError::Property)?;
        Ok(Self {
            property: property.to_owned(),
            from,
            to,
            start_time,
            duration,
            timing,
        })
    }

    /// Samples at an absolute frame time. Reduced motion immediately returns the target value.
    pub fn sample(
        &self,
        registry: &RegisteredPropertyRegistry,
        time: f64,
        reduced_motion: bool,
    ) -> Result<RegisteredPropertyValue, TransitionError> {
        if !time.is_finite() {
            return Err(TransitionError::InvalidTiming);
        }
        if self.is_finished(time, reduced_motion) {
            return Ok(self.to);
        }
        if time <= self.start_time {
            return Ok(self.from);
        }
        let progress = ((time - self.start_time) / self.duration) as f32;
        let eased = apply_timing(self.timing, progress);
        registry
            .interpolate(&self.property, self.from, self.to, eased)
            .map_err(TransitionError::Property)
    }

    /// Interrupts this transition and starts toward `to` from the value visible at `time`.
    pub fn retarget(
        &mut self,
        registry: &RegisteredPropertyRegistry,
        to: RegisteredPropertyValue,
        time: f64,
        duration: f64,
        timing: TransitionTiming,
    ) -> Result<(), TransitionError> {
        let current = self.sample(registry, time, false)?;
        registry
            .interpolate(&self.property, current, to, 0.0)
            .map_err(TransitionError::Property)?;
        if !duration.is_finite() || duration < 0.0 {
            return Err(TransitionError::InvalidTiming);
        }
        self.from = current;
        self.to = to;
        self.start_time = time;
        self.duration = duration;
        self.timing = timing;
        Ok(())
    }
}

#[allow(clippy::arithmetic_side_effects)]
fn apply_timing(timing: TransitionTiming, progress: f32) -> f32 {
    match timing {
        TransitionTiming::Linear => progress,
        TransitionTiming::EaseIn => progress * progress,
        TransitionTiming::EaseOut => 1.0 - (1.0 - progress) * (1.0 - progress),
        TransitionTiming::EaseInOut => progress * progress * (3.0 - 2.0 * progress),
    }
}

/// A registered custom property and its computed-value behavior.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredProperty {
    /// Property name, including the leading `--`.
    pub name: String,
    /// Accepted value syntax.
    pub syntax: RegisteredPropertySyntax,
    /// Value used when no declaration applies.
    pub initial_value: RegisteredPropertyValue,
    /// Whether a child uses its parent's computed value when it has no declaration.
    pub inherits: bool,
    /// Interpolation behavior for transitions and animations.
    pub interpolation: PropertyInterpolation,
}

/// Registration or value-validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisteredPropertyError {
    /// The name is not a valid custom-property name.
    InvalidName,
    /// A property with this name is already registered.
    Duplicate(String),
    /// The initial or assigned typed value does not match the syntax.
    TypeMismatch(String),
    /// The source value could not be parsed using the registered syntax.
    InvalidValue {
        /// Name of the registered custom property.
        property: String,
        /// Source value that failed to parse.
        value: String,
    },
    /// No property with this name is registered.
    Unknown(String),
}

impl fmt::Display for RegisteredPropertyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("invalid custom-property name"),
            Self::Duplicate(name) => write!(f, "custom property {name} is already registered"),
            Self::TypeMismatch(name) => write!(f, "value type does not match {name}'s syntax"),
            Self::InvalidValue { property, value } => {
                write!(
                    f,
                    "invalid value {value:?} for registered property {property}"
                )
            }
            Self::Unknown(name) => write!(f, "custom property {name} is not registered"),
        }
    }
}

impl std::error::Error for RegisteredPropertyError {}

/// A collection of registered custom properties.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegisteredPropertyRegistry {
    properties: Vec<RegisteredProperty>,
}

/// A custom property's typed computed value after applying its syntax registration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RegisteredPropertyValues {
    values: Vec<(String, RegisteredPropertyValue)>,
}

impl RegisteredPropertyValues {
    /// Builds a value set containing every registered property's initial value.
    #[must_use]
    pub fn initial(registry: &RegisteredPropertyRegistry) -> Self {
        Self {
            values: registry
                .properties()
                .iter()
                .map(|property| (property.name.clone(), property.initial_value))
                .collect(),
        }
    }

    /// Gets the computed value for a registered property's full name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<RegisteredPropertyValue> {
        self.values
            .iter()
            .find(|(property, _)| property == name)
            .map(|(_, value)| *value)
    }

    /// Validates and stores a value for a registered property.
    pub fn set(
        &mut self,
        registry: &RegisteredPropertyRegistry,
        name: &str,
        value: RegisteredPropertyValue,
    ) -> Result<(), RegisteredPropertyError> {
        let value = registry.validate_typed(name, value)?;
        if let Some((_, current)) = self
            .values
            .iter_mut()
            .find(|(property, _)| property == name)
        {
            *current = value;
        } else {
            self.values.push((name.to_owned(), value));
        }
        Ok(())
    }

    /// Removes a property's value, if present.
    pub fn remove(&mut self, name: &str) -> bool {
        let previous_len = self.values.len();
        self.values.retain(|(property, _)| property != name);
        previous_len != self.values.len()
    }
}

/// A registered custom-property value that failed to parse during cascade computation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredPropertyDiagnostic {
    /// Name of the registered custom property.
    pub property: String,
    /// Authored value that failed validation.
    pub value: String,
    /// Location of the declaration in the stylesheet or theme.
    pub location: SourceLocation,
}

impl RegisteredPropertyRegistry {
    /// Registers a property after validating its name and typed initial value.
    pub fn register(
        &mut self,
        property: RegisteredProperty,
    ) -> Result<(), RegisteredPropertyError> {
        if !valid_name(&property.name) {
            return Err(RegisteredPropertyError::InvalidName);
        }
        if self.get(&property.name).is_some() {
            return Err(RegisteredPropertyError::Duplicate(property.name));
        }
        if !value_matches(property.syntax, property.initial_value) {
            return Err(RegisteredPropertyError::TypeMismatch(property.name));
        }
        if property.interpolation == PropertyInterpolation::Linear
            && matches!(
                property.syntax,
                RegisteredPropertySyntax::Integer | RegisteredPropertySyntax::Boolean
            )
        {
            return Err(RegisteredPropertyError::TypeMismatch(property.name));
        }
        self.properties.push(property);
        Ok(())
    }

    /// Finds a registered property by its full name, including `--`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&RegisteredProperty> {
        self.properties
            .iter()
            .find(|property| property.name == name)
    }

    /// Returns all registered properties in registration order.
    #[must_use]
    pub fn properties(&self) -> &[RegisteredProperty] {
        &self.properties
    }

    /// Parses a PSS value using the registered syntax for `name`.
    pub fn parse_value(
        &self,
        name: &str,
        source: &str,
    ) -> Result<RegisteredPropertyValue, RegisteredPropertyError> {
        let property = self
            .get(name)
            .ok_or_else(|| RegisteredPropertyError::Unknown(name.to_owned()))?;
        parse_value(property.syntax, source).ok_or_else(|| RegisteredPropertyError::InvalidValue {
            property: name.to_owned(),
            value: source.to_owned(),
        })
    }

    /// Checks and returns an already parsed value for the registered property.
    pub fn validate_typed(
        &self,
        name: &str,
        value: RegisteredPropertyValue,
    ) -> Result<RegisteredPropertyValue, RegisteredPropertyError> {
        let property = self
            .get(name)
            .ok_or_else(|| RegisteredPropertyError::Unknown(name.to_owned()))?;
        if value_matches(property.syntax, value) {
            Ok(value)
        } else {
            Err(RegisteredPropertyError::TypeMismatch(name.to_owned()))
        }
    }

    /// Interpolates two registered values at normalized progress `t`.
    ///
    /// Progress is clamped to `0..=1`; non-finite progress uses zero. Discrete properties retain
    /// `from` until progress reaches one. Linear lengths must use the same unit.
    pub fn interpolate(
        &self,
        name: &str,
        from: RegisteredPropertyValue,
        to: RegisteredPropertyValue,
        t: f32,
    ) -> Result<RegisteredPropertyValue, RegisteredPropertyError> {
        let property = self
            .get(name)
            .ok_or_else(|| RegisteredPropertyError::Unknown(name.to_owned()))?;
        let from = self.validate_typed(name, from)?;
        let to = self.validate_typed(name, to)?;
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };

        if property.interpolation == PropertyInterpolation::Discrete {
            return Ok(if t >= 1.0 { to } else { from });
        }

        match (from, to) {
            (RegisteredPropertyValue::Number(from), RegisteredPropertyValue::Number(to)) => {
                Ok(RegisteredPropertyValue::Number(lerp(from, to, t)))
            }
            (RegisteredPropertyValue::Color(from), RegisteredPropertyValue::Color(to)) => Ok(
                RegisteredPropertyValue::Color(from.to_linear().lerp(to.to_linear(), t).to_srgb()),
            ),
            (RegisteredPropertyValue::Length(from), RegisteredPropertyValue::Length(to)) => {
                interpolate_length(from, to, t)
                    .map(RegisteredPropertyValue::Length)
                    .ok_or_else(|| RegisteredPropertyError::TypeMismatch(name.to_owned()))
            }
            _ => Err(RegisteredPropertyError::TypeMismatch(name.to_owned())),
        }
    }
}

impl StyleSheet {
    /// Resolves one `animation` declaration and validates every referenced keyframe value.
    ///
    /// PSS v1 supports one animation per declaration in the form
    /// `name 1s ease-in 200ms` (timing and delay are optional). It runs once and holds the last
    /// keyframe value while the declaration remains matched.
    pub fn animation_for(
        &self,
        path: &[SelectorNode<'_>],
        registry: &RegisteredPropertyRegistry,
        condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (Option<StyleAnimationSpec>, Vec<StyleAnimationError>) {
        self.animation_for_with_variables(
            path,
            registry,
            &crate::pss::StyleVariables::default(),
            condition_matches,
        )
    }

    /// Like [`StyleSheet::animation_for`], resolving keyframe values against the node variables.
    pub fn animation_for_with_variables(
        &self,
        path: &[SelectorNode<'_>],
        registry: &RegisteredPropertyRegistry,
        variables: &crate::pss::StyleVariables,
        mut condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (Option<StyleAnimationSpec>, Vec<StyleAnimationError>) {
        let declaration = self
            .declarations_for_when(path, &mut condition_matches)
            .into_iter()
            .find(|declaration| declaration.property == "animation");
        let Some(declaration) = declaration else {
            return (None, Vec::new());
        };
        if declaration.value == "none" {
            return (None, Vec::new());
        }
        let parsed = parse_animation(
            &declaration.value,
            declaration.location,
            self,
            registry,
            variables,
        );
        match parsed {
            Some(animation) => (Some(animation), Vec::new()),
            None => (
                None,
                vec![StyleAnimationError {
                    value: declaration.value,
                    location: declaration.location,
                }],
            ),
        }
    }

    /// Samples one registered property from a parsed keyframe sequence.
    ///
    /// Missing property stops are skipped and the nearest authored values are interpolated;
    /// values before the first or after the last authored stop are held. `var()` references in
    /// keyframe values are not resolved by this API.
    pub fn sample_keyframes(
        &self,
        name: &str,
        property: &str,
        progress: f32,
        registry: &RegisteredPropertyRegistry,
    ) -> Result<Option<RegisteredPropertyValue>, KeyframesSampleError> {
        self.sample_keyframes_with_variables(
            name,
            property,
            progress,
            registry,
            &crate::pss::StyleVariables::default(),
        )
    }

    /// Samples a keyframe property after resolving values against the node's custom properties.
    pub fn sample_keyframes_with_variables(
        &self,
        name: &str,
        property: &str,
        progress: f32,
        registry: &RegisteredPropertyRegistry,
        variables: &crate::pss::StyleVariables,
    ) -> Result<Option<RegisteredPropertyValue>, KeyframesSampleError> {
        if !progress.is_finite() {
            return Err(KeyframesSampleError::InvalidProgress);
        }
        let keyframes = self
            .keyframes
            .iter()
            .find(|keyframes| keyframes.name == name)
            .ok_or_else(|| KeyframesSampleError::UnknownAnimation(name.to_owned()))?;
        let progress = progress.clamp(0.0, 1.0);
        let mut previous: Option<(f32, RegisteredPropertyValue)> = None;
        for stop in &keyframes.stops {
            let declaration = stop
                .declarations
                .iter()
                .rev()
                .find(|declaration| declaration.property == property);
            let Some(declaration) = declaration else {
                continue;
            };
            let resolved = variables
                .resolve_value(&declaration.value)
                .unwrap_or_else(|_| declaration.value.clone());
            let value = registry.parse_value(property, &resolved).map_err(|_| {
                KeyframesSampleError::InvalidValue {
                    property: property.to_owned(),
                    value: declaration.value.clone(),
                    location: declaration.location,
                }
            })?;
            if progress <= stop.offset {
                let Some((previous_offset, previous_value)) = previous else {
                    return Ok(Some(value));
                };
                let interval = stop.offset - previous_offset;
                if interval <= 0.0 {
                    return Ok(Some(value));
                }
                let local_progress = (progress - previous_offset) / interval;
                return registry
                    .interpolate(property, previous_value, value, local_progress)
                    .map(Some)
                    .map_err(KeyframesSampleError::Interpolation);
            }
            previous = Some((stop.offset, value));
        }
        Ok(previous.map(|(_, value)| value))
    }

    /// Resolves `transition` declarations for a selector path.
    ///
    /// PSS v1 supports registered custom properties in the form
    /// `--property 200ms ease-in`, with comma-separated entries and the timing keywords `linear`,
    /// `ease-in`, `ease-out`, and `ease-in-out`. Duration units are `ms` and `s`.
    pub fn transitions_for(
        &self,
        path: &[SelectorNode<'_>],
        registry: &RegisteredPropertyRegistry,
        mut condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (Vec<StyleTransition>, Vec<StyleTransitionError>) {
        let declaration = self
            .declarations_for_when(path, &mut condition_matches)
            .into_iter()
            .find(|declaration| declaration.property == "transition");
        let Some(declaration) = declaration else {
            return (Vec::new(), Vec::new());
        };
        if declaration.value == "none" {
            return (Vec::new(), Vec::new());
        }

        let mut transitions = Vec::new();
        let mut errors = Vec::new();
        for item in declaration.value.split(',') {
            match parse_transition(item, declaration.location, registry) {
                Some(transition) => {
                    if transitions.try_reserve(1).is_ok() {
                        transitions.push(transition);
                    }
                }
                None => {
                    if errors.try_reserve(1).is_ok() {
                        errors.push(StyleTransitionError {
                            value: declaration.value.clone(),
                            location: declaration.location,
                        });
                    }
                    break;
                }
            }
        }
        (transitions, errors)
    }

    /// Computes registered custom properties for a root-to-node selector path.
    ///
    /// Each property begins at its registered initial value. A selected theme value can override
    /// that initial value at the root. Matching declarations then cascade along the path;
    /// registered properties marked `inherits` carry their computed parent value to a child,
    /// while other properties reset to their initial value at each child. Invalid declarations
    /// are reported and fall back to the inherited or initial value.
    pub fn registered_values_for(
        &self,
        path: &[SelectorNode<'_>],
        theme: Option<&StyleTheme>,
        registry: &RegisteredPropertyRegistry,
        condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (RegisteredPropertyValues, Vec<RegisteredPropertyDiagnostic>) {
        self.registered_values_for_with_overrides(path, theme, registry, &[], condition_matches)
    }

    /// Like [`StyleSheet::registered_values_for`], with typed per-node Rust overrides aligned to
    /// the root-to-node selector path. Overrides are applied after that node's PSS declarations.
    pub fn registered_values_for_with_overrides(
        &self,
        path: &[SelectorNode<'_>],
        theme: Option<&StyleTheme>,
        registry: &RegisteredPropertyRegistry,
        overrides: &[RegisteredPropertyValues],
        mut condition_matches: impl FnMut(&StyleCondition) -> bool,
    ) -> (RegisteredPropertyValues, Vec<RegisteredPropertyDiagnostic>) {
        let mut computed = RegisteredPropertyValues::initial(registry).values;
        let mut diagnostics = Vec::new();

        for (index, _) in path.iter().enumerate() {
            let prefix = path.get(..=index).unwrap_or(&[]);
            let variables = self.variables_for(prefix, theme, &mut condition_matches);
            let declarations = self.declarations_for_when(prefix, &mut condition_matches);

            for property in registry.properties() {
                let Some((_, current)) =
                    computed.iter_mut().find(|(name, _)| name == &property.name)
                else {
                    continue;
                };
                if index > 0 && !property.inherits {
                    *current = property.initial_value;
                }

                let declaration = declarations
                    .iter()
                    .rev()
                    .find(|declaration| declaration.property == property.name);
                let theme_declaration = if index == 0 && declaration.is_none() {
                    theme.and_then(|selected| {
                        selected
                            .variables
                            .iter()
                            .rev()
                            .find(|entry| entry.property == property.name)
                    })
                } else {
                    None
                };
                let source = declaration.or(theme_declaration);
                if let Some(source) = source {
                    match variables
                        .resolve_value(&source.value)
                        .ok()
                        .and_then(|resolved| registry.parse_value(&property.name, &resolved).ok())
                    {
                        Some(value) => *current = value,
                        None => {
                            if diagnostics.try_reserve(1).is_ok() {
                                diagnostics.push(RegisteredPropertyDiagnostic {
                                    property: property.name.clone(),
                                    value: source.value.clone(),
                                    location: source.location,
                                });
                            }
                            if !property.inherits || index == 0 {
                                *current = property.initial_value;
                            }
                        }
                    }
                }
                if let Some(value) = overrides
                    .get(index)
                    .and_then(|values| values.get(&property.name))
                {
                    *current = value;
                }
            }
        }

        (RegisteredPropertyValues { values: computed }, diagnostics)
    }
}

fn parse_transition(
    source: &str,
    location: SourceLocation,
    registry: &RegisteredPropertyRegistry,
) -> Option<StyleTransition> {
    let mut parts = source.split_whitespace();
    let property = parts.next()?;
    if !valid_name(property) || registry.get(property).is_none() {
        return None;
    }
    let duration = parts.next()?;
    let seconds = if let Some(milliseconds) = duration.strip_suffix("ms") {
        milliseconds.parse::<f32>().ok()? / 1000.0
    } else {
        duration.strip_suffix('s')?.parse::<f32>().ok()?
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let timing = match parts.next().unwrap_or("linear") {
        "linear" => TransitionTiming::Linear,
        "ease-in" => TransitionTiming::EaseIn,
        "ease-out" => TransitionTiming::EaseOut,
        "ease-in-out" => TransitionTiming::EaseInOut,
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(StyleTransition {
        property: property.to_owned(),
        duration: seconds,
        timing,
        location,
    })
}

fn parse_animation(
    source: &str,
    location: SourceLocation,
    sheet: &StyleSheet,
    registry: &RegisteredPropertyRegistry,
    variables: &crate::pss::StyleVariables,
) -> Option<StyleAnimationSpec> {
    let mut parts = source.split_whitespace();
    let name = parts.next()?;
    if !valid_keyframes_name(name)
        || !sheet
            .keyframes
            .iter()
            .any(|keyframes| keyframes.name == name)
    {
        return None;
    }
    let duration = parse_duration(parts.next()?)?;
    let mut timing = TransitionTiming::Linear;
    let mut delay = 0.0;
    if let Some(part) = parts.next() {
        if let Some(parsed_timing) = parse_timing(part) {
            timing = parsed_timing;
            if let Some(part) = parts.next() {
                delay = parse_signed_duration(part)?;
            }
        } else {
            delay = parse_signed_duration(part)?;
        }
        if parts.next().is_some() {
            return None;
        }
    }
    let keyframes = sheet
        .keyframes
        .iter()
        .find(|keyframes| keyframes.name == name)?;
    for stop in &keyframes.stops {
        for declaration in &stop.declarations {
            if registry.get(&declaration.property).is_none()
                || variables
                    .resolve_value(&declaration.value)
                    .ok()
                    .and_then(|value| registry.parse_value(&declaration.property, &value).ok())
                    .is_none()
            {
                return None;
            }
        }
    }
    Some(StyleAnimationSpec {
        name: name.to_owned(),
        duration,
        delay,
        timing,
        location,
    })
}

fn parse_duration(source: &str) -> Option<f32> {
    let duration = if let Some(milliseconds) = source.strip_suffix("ms") {
        milliseconds.parse::<f32>().ok()? / 1000.0
    } else {
        source.strip_suffix('s')?.parse::<f32>().ok()?
    };
    (duration.is_finite() && duration >= 0.0).then_some(duration)
}

fn parse_signed_duration(source: &str) -> Option<f32> {
    let (negative, unsigned) = source
        .strip_prefix('-')
        .map_or((false, source), |value| (true, value));
    let value = parse_duration(unsigned)?;
    Some(if negative { -value } else { value })
}

fn parse_timing(source: &str) -> Option<TransitionTiming> {
    match source {
        "linear" => Some(TransitionTiming::Linear),
        "ease-in" => Some(TransitionTiming::EaseIn),
        "ease-out" => Some(TransitionTiming::EaseOut),
        "ease-in-out" => Some(TransitionTiming::EaseInOut),
        _ => None,
    }
}

fn valid_keyframes_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
}

fn valid_name(name: &str) -> bool {
    let Some(suffix) = name.strip_prefix("--") else {
        return false;
    };
    !suffix.is_empty()
        && suffix.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
}

fn value_matches(syntax: RegisteredPropertySyntax, value: RegisteredPropertyValue) -> bool {
    match (syntax, value) {
        (RegisteredPropertySyntax::Number, RegisteredPropertyValue::Number(number)) => {
            number.is_finite()
        }
        (RegisteredPropertySyntax::Integer, RegisteredPropertyValue::Integer(_))
        | (RegisteredPropertySyntax::Color, RegisteredPropertyValue::Color(_))
        | (RegisteredPropertySyntax::Boolean, RegisteredPropertyValue::Boolean(_)) => true,
        (RegisteredPropertySyntax::Length, RegisteredPropertyValue::Length(length)) => {
            length_value(length).is_some_and(|number| number.is_finite() && number >= 0.0)
        }
        _ => false,
    }
}

fn parse_value(syntax: RegisteredPropertySyntax, source: &str) -> Option<RegisteredPropertyValue> {
    let source = source.trim();
    match syntax {
        RegisteredPropertySyntax::Number => {
            let number = source.parse::<f32>().ok()?;
            number
                .is_finite()
                .then_some(RegisteredPropertyValue::Number(number))
        }
        RegisteredPropertySyntax::Integer => source
            .parse::<i64>()
            .ok()
            .map(RegisteredPropertyValue::Integer),
        RegisteredPropertySyntax::Length => {
            parse_length(source).map(RegisteredPropertyValue::Length)
        }
        RegisteredPropertySyntax::Color => parse_color(source).map(RegisteredPropertyValue::Color),
        RegisteredPropertySyntax::Boolean => match source {
            "true" => Some(RegisteredPropertyValue::Boolean(true)),
            "false" => Some(RegisteredPropertyValue::Boolean(false)),
            _ => None,
        },
    }
}

fn length_value(length: Length) -> Option<f32> {
    match length {
        Length::Px(value)
        | Length::Percent(value)
        | Length::Em(value)
        | Length::Rem(value)
        | Length::Vw(value)
        | Length::Vh(value)
        | Length::Vmin(value) => Some(value),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

#[allow(clippy::arithmetic_side_effects)]
fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

fn interpolate_length(from: Length, to: Length, t: f32) -> Option<Length> {
    Some(match (from, to) {
        (Length::Px(from), Length::Px(to)) => Length::Px(lerp(from, to, t)),
        (Length::Percent(from), Length::Percent(to)) => Length::Percent(lerp(from, to, t)),
        (Length::Em(from), Length::Em(to)) => Length::Em(lerp(from, to, t)),
        (Length::Rem(from), Length::Rem(to)) => Length::Rem(lerp(from, to, t)),
        (Length::Vw(from), Length::Vw(to)) => Length::Vw(lerp(from, to, t)),
        (Length::Vh(from), Length::Vh(to)) => Length::Vh(lerp(from, to, t)),
        (Length::Vmin(from), Length::Vmin(to)) => Length::Vmin(lerp(from, to, t)),
        #[allow(unreachable_patterns)]
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node<'a>(kind: &'a str, classes: &'a [&'a str], child_index: u32) -> SelectorNode<'a> {
        SelectorNode {
            kind,
            classes,
            child_index,
            is_last_child: true,
            ..SelectorNode::default()
        }
    }

    fn property(
        name: &str,
        syntax: RegisteredPropertySyntax,
        initial_value: RegisteredPropertyValue,
        inherits: bool,
        interpolation: PropertyInterpolation,
    ) -> RegisteredProperty {
        RegisteredProperty {
            name: name.to_owned(),
            syntax,
            initial_value,
            inherits,
            interpolation,
        }
    }

    #[test]
    fn registration_validates_names_initial_values_and_interpolation() {
        let mut registry = RegisteredPropertyRegistry::default();
        let color = property(
            "--accent",
            RegisteredPropertySyntax::Color,
            RegisteredPropertyValue::Color(Color::rgb(20, 40, 60)),
            true,
            PropertyInterpolation::Linear,
        );
        registry.register(color.clone()).unwrap();
        assert_eq!(registry.get("--accent"), Some(&color));

        assert_eq!(
            registry.register(color),
            Err(RegisteredPropertyError::Duplicate("--accent".to_owned()))
        );
        assert_eq!(
            registry.register(property(
                "accent",
                RegisteredPropertySyntax::Color,
                RegisteredPropertyValue::Color(Color::BLACK),
                false,
                PropertyInterpolation::Discrete,
            )),
            Err(RegisteredPropertyError::InvalidName)
        );
        assert!(
            registry
                .register(property(
                    "--count",
                    RegisteredPropertySyntax::Number,
                    RegisteredPropertyValue::Boolean(false),
                    false,
                    PropertyInterpolation::Discrete,
                ))
                .is_err()
        );
        assert!(
            registry
                .register(property(
                    "--enabled",
                    RegisteredPropertySyntax::Boolean,
                    RegisteredPropertyValue::Boolean(false),
                    false,
                    PropertyInterpolation::Linear,
                ))
                .is_err()
        );
    }

    #[test]
    fn registered_syntax_parses_and_validates_pss_and_rust_values() {
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--spacing",
                RegisteredPropertySyntax::Length,
                RegisteredPropertyValue::Length(Length::Px(4.0)),
                true,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        assert_eq!(
            registry.parse_value("--spacing", "2rem"),
            Ok(RegisteredPropertyValue::Length(Length::Rem(2.0)))
        );
        assert!(registry.parse_value("--spacing", "-2px").is_err());
        assert!(
            registry
                .validate_typed("--spacing", RegisteredPropertyValue::Number(2.0))
                .is_err()
        );
        assert!(
            registry
                .validate_typed("--missing", RegisteredPropertyValue::Number(1.0))
                .is_err()
        );
    }

    #[test]
    fn registered_values_apply_theme_declarations_and_inheritance_rules() {
        let sheet = StyleSheet::parse(
            "@pss 1; @theme night { --scale: 2; --tone: #ffffff; } .parent { --scale: 3; --tone: #ff0000; } .parent .child { --tone: #0000ff; }",
        )
        .unwrap();
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--scale",
                RegisteredPropertySyntax::Number,
                RegisteredPropertyValue::Number(1.0),
                true,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        registry
            .register(property(
                "--tone",
                RegisteredPropertySyntax::Color,
                RegisteredPropertyValue::Color(Color::BLACK),
                false,
                PropertyInterpolation::Linear,
            ))
            .unwrap();

        let path = [node("panel", &["parent"], 1), node("button", &["child"], 1)];
        let (values, errors) =
            sheet.registered_values_for(&path, sheet.theme("night"), &registry, |_| true);
        assert!(errors.is_empty());
        assert_eq!(
            values.get("--scale"),
            Some(RegisteredPropertyValue::Number(3.0))
        );
        assert_eq!(
            values.get("--tone"),
            Some(RegisteredPropertyValue::Color(Color::rgb(0, 0, 255)))
        );

        let child_without_tone = [node("panel", &["parent"], 1), node("button", &[], 1)];
        let (values, errors) = sheet.registered_values_for(
            &child_without_tone,
            sheet.theme("night"),
            &registry,
            |_| true,
        );
        assert!(errors.is_empty());
        assert_eq!(
            values.get("--scale"),
            Some(RegisteredPropertyValue::Number(3.0))
        );
        assert_eq!(
            values.get("--tone"),
            Some(RegisteredPropertyValue::Color(Color::BLACK))
        );
    }

    #[test]
    fn invalid_registered_values_report_location_and_fall_back() {
        let sheet = StyleSheet::parse("@pss 1; .parent { --spacing: -4px; }").unwrap();
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--spacing",
                RegisteredPropertySyntax::Length,
                RegisteredPropertyValue::Length(Length::Px(8.0)),
                false,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        let path = [node("panel", &["parent"], 1)];
        let (values, errors) = sheet.registered_values_for(&path, None, &registry, |_| true);
        assert_eq!(
            values.get("--spacing"),
            Some(RegisteredPropertyValue::Length(Length::Px(8.0)))
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].property, "--spacing");
        assert_eq!(errors[0].location.line, 1);
    }

    #[test]
    fn registered_values_interpolate_linearly_or_discretely_as_declared() {
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--color",
                RegisteredPropertySyntax::Color,
                RegisteredPropertyValue::Color(Color::BLACK),
                true,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        registry
            .register(property(
                "--length",
                RegisteredPropertySyntax::Length,
                RegisteredPropertyValue::Length(Length::Px(0.0)),
                true,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        registry
            .register(property(
                "--enabled",
                RegisteredPropertySyntax::Boolean,
                RegisteredPropertyValue::Boolean(false),
                false,
                PropertyInterpolation::Discrete,
            ))
            .unwrap();

        assert_eq!(
            registry
                .interpolate(
                    "--color",
                    RegisteredPropertyValue::Color(Color::rgb(255, 0, 0)),
                    RegisteredPropertyValue::Color(Color::rgb(0, 0, 255)),
                    0.5,
                )
                .unwrap(),
            RegisteredPropertyValue::Color(Color::rgb(188, 0, 188))
        );
        assert_eq!(
            registry
                .interpolate(
                    "--length",
                    RegisteredPropertyValue::Length(Length::Px(0.0)),
                    RegisteredPropertyValue::Length(Length::Px(10.0)),
                    2.0,
                )
                .unwrap(),
            RegisteredPropertyValue::Length(Length::Px(10.0))
        );
        assert!(
            registry
                .interpolate(
                    "--length",
                    RegisteredPropertyValue::Length(Length::Px(0.0)),
                    RegisteredPropertyValue::Length(Length::Em(10.0)),
                    0.5,
                )
                .is_err()
        );
        assert_eq!(
            registry
                .interpolate(
                    "--enabled",
                    RegisteredPropertyValue::Boolean(false),
                    RegisteredPropertyValue::Boolean(true),
                    0.99,
                )
                .unwrap(),
            RegisteredPropertyValue::Boolean(false)
        );
        assert_eq!(
            registry
                .interpolate(
                    "--enabled",
                    RegisteredPropertyValue::Boolean(false),
                    RegisteredPropertyValue::Boolean(true),
                    1.0,
                )
                .unwrap(),
            RegisteredPropertyValue::Boolean(true)
        );
    }

    #[test]
    fn registered_transition_samples_interrupts_and_honors_reduced_motion() {
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--amount",
                RegisteredPropertySyntax::Number,
                RegisteredPropertyValue::Number(0.0),
                true,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        let mut transition = RegisteredPropertyTransition::new(
            &registry,
            "--amount",
            RegisteredPropertyValue::Number(0.0),
            RegisteredPropertyValue::Number(10.0),
            4.0,
            2.0,
            TransitionTiming::EaseIn,
        )
        .unwrap();
        assert_eq!(
            transition.sample(&registry, 3.0, false).unwrap(),
            RegisteredPropertyValue::Number(0.0)
        );
        assert_eq!(
            transition.sample(&registry, 5.0, false).unwrap(),
            RegisteredPropertyValue::Number(2.5)
        );

        transition
            .retarget(
                &registry,
                RegisteredPropertyValue::Number(0.0),
                5.0,
                2.0,
                TransitionTiming::Linear,
            )
            .unwrap();
        assert_eq!(
            transition.sample(&registry, 5.0, false).unwrap(),
            RegisteredPropertyValue::Number(2.5)
        );
        assert_eq!(
            transition.sample(&registry, 6.0, false).unwrap(),
            RegisteredPropertyValue::Number(1.25)
        );
        assert_eq!(
            transition.sample(&registry, 5.5, true).unwrap(),
            RegisteredPropertyValue::Number(0.0)
        );
        assert_eq!(
            transition.sample(&registry, 7.0, false).unwrap(),
            RegisteredPropertyValue::Number(0.0)
        );
        assert!(
            RegisteredPropertyTransition::new(
                &registry,
                "--amount",
                RegisteredPropertyValue::Number(0.0),
                RegisteredPropertyValue::Number(1.0),
                f64::NAN,
                1.0,
                TransitionTiming::Linear,
            )
            .is_err()
        );
    }

    #[test]
    fn pss_parses_registered_transition_lists_and_rejects_unknown_properties() {
        let sheet = StyleSheet::parse(
            "@pss 1; .button { transition: --opacity 200ms ease-in, --width 0.5s ease-out; } .broken { transition: --missing 1s linear; } .bad-timing { transition: --opacity 2ms spring; }",
        )
        .unwrap();
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--opacity",
                RegisteredPropertySyntax::Number,
                RegisteredPropertyValue::Number(1.0),
                false,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        registry
            .register(property(
                "--width",
                RegisteredPropertySyntax::Length,
                RegisteredPropertyValue::Length(Length::Px(0.0)),
                false,
                PropertyInterpolation::Linear,
            ))
            .unwrap();

        let path = [node("button", &["button"], 1)];
        let (transitions, errors) = sheet.transitions_for(&path, &registry, |_| true);
        assert!(errors.is_empty());
        assert_eq!(transitions.len(), 2);
        assert_eq!(transitions[0].property, "--opacity");
        assert_eq!(transitions[0].duration, 0.2);
        assert_eq!(transitions[0].timing, TransitionTiming::EaseIn);
        assert_eq!(transitions[1].property, "--width");
        assert_eq!(transitions[1].duration, 0.5);
        assert_eq!(transitions[1].timing, TransitionTiming::EaseOut);
        let (_, style_errors) = sheet.style_for(&path, crate::Style::new(), None, |_| true);
        assert!(style_errors.is_empty());

        let broken_path = [node("button", &["broken"], 1)];
        let (transitions, errors) = sheet.transitions_for(&broken_path, &registry, |_| true);
        assert!(transitions.is_empty());
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].location.line, 1);

        let bad_timing_path = [node("button", &["bad-timing"], 1)];
        let (transitions, errors) = sheet.transitions_for(&bad_timing_path, &registry, |_| true);
        assert!(transitions.is_empty());
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn keyframes_sample_registered_values_across_authored_stops() {
        let sheet = StyleSheet::parse(
            "@pss 1; @keyframes pulse { from { --amount: 0; } 50% { --amount: 5; } to { --amount: 10; } }",
        )
        .unwrap();
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--amount",
                RegisteredPropertySyntax::Number,
                RegisteredPropertyValue::Number(0.0),
                false,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        assert_eq!(
            sheet
                .sample_keyframes("pulse", "--amount", 0.25, &registry)
                .unwrap(),
            Some(RegisteredPropertyValue::Number(2.5))
        );
        assert_eq!(
            sheet
                .sample_keyframes("pulse", "--amount", 0.75, &registry)
                .unwrap(),
            Some(RegisteredPropertyValue::Number(7.5))
        );
        assert_eq!(
            sheet
                .sample_keyframes("pulse", "--amount", 2.0, &registry)
                .unwrap(),
            Some(RegisteredPropertyValue::Number(10.0))
        );
        assert_eq!(
            sheet
                .sample_keyframes("pulse", "--missing", 0.5, &registry)
                .unwrap(),
            None
        );
        assert!(
            sheet
                .sample_keyframes("pulse", "--amount", f32::NAN, &registry)
                .is_err()
        );
    }

    #[test]
    fn pss_animation_declarations_validate_keyframes_and_registered_values() {
        let sheet = StyleSheet::parse(
            "@pss 1; @keyframes pulse { from { --amount: 0; } to { --amount: 1; } } .animated { animation: pulse 250ms ease-in 200ms; } .negative { animation: pulse 1s -250ms; } .missing { animation: absent 1s linear; }",
        )
        .unwrap();
        let mut registry = RegisteredPropertyRegistry::default();
        registry
            .register(property(
                "--amount",
                RegisteredPropertySyntax::Number,
                RegisteredPropertyValue::Number(0.0),
                false,
                PropertyInterpolation::Linear,
            ))
            .unwrap();
        let path = [node("element", &["animated"], 1)];
        let (animation, errors) = sheet.animation_for(&path, &registry, |_| true);
        assert!(errors.is_empty());
        let animation = animation.unwrap();
        assert_eq!(animation.name, "pulse");
        assert_eq!(animation.duration, 0.25);
        assert_eq!(animation.delay, 0.2);
        assert_eq!(animation.timing, TransitionTiming::EaseIn);
        assert!(
            sheet
                .style_for(&path, crate::Style::new(), None, |_| true)
                .1
                .is_empty()
        );

        let path = [node("element", &["negative"], 2)];
        let (animation, errors) = sheet.animation_for(&path, &registry, |_| true);
        assert!(errors.is_empty());
        assert_eq!(animation.unwrap().delay, -0.25);

        let path = [node("element", &["missing"], 1)];
        let (animation, errors) = sheet.animation_for(&path, &registry, |_| true);
        assert!(animation.is_none());
        assert_eq!(errors.len(), 1);
    }
}
