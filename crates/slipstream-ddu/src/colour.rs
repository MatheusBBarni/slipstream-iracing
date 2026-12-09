//! Colours and ordered colour rules (PRD "DDU composer", Colour rules).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::expr::{Expr, ParseError, ValueSource};

/// A semantic colour role, resolved by the theme (and its colour-blind palette, NFR-31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColourRole {
    /// Theme accent.
    Accent,
    /// Good / gaining (green in the standard palette).
    Positive,
    /// Bad / losing / active aid (red in the standard palette).
    Negative,
    /// Attention (amber in the standard palette).
    Warning,
    /// Informational (blue in the standard palette).
    Info,
    /// De-emphasised.
    Muted,
    /// Default foreground or surface.
    Neutral,
}

impl ColourRole {
    /// All roles.
    pub const ALL: [Self; 7] = [
        Self::Accent,
        Self::Positive,
        Self::Negative,
        Self::Warning,
        Self::Info,
        Self::Muted,
        Self::Neutral,
    ];

    /// The lowercase name used in TOML.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Accent => "accent",
            Self::Positive => "positive",
            Self::Negative => "negative",
            Self::Warning => "warning",
            Self::Info => "info",
            Self::Muted => "muted",
            Self::Neutral => "neutral",
        }
    }
}

/// A colour: a semantic role or an explicit sRGB value.
///
/// Serialised as a string: a role name (`"negative"`) or hex `"#RRGGBB"` / `"#RRGGBBAA"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Colour {
    /// A theme role.
    Role(ColourRole),
    /// An explicit colour.
    Rgba {
        /// Red.
        r: u8,
        /// Green.
        g: u8,
        /// Blue.
        b: u8,
        /// Alpha (255 = opaque).
        a: u8,
    },
}

impl Colour {
    /// An opaque explicit colour.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::Rgba { r, g, b, a: 255 }
    }
}

impl From<ColourRole> for Colour {
    fn from(role: ColourRole) -> Self {
        Self::Role(role)
    }
}

/// Error parsing a [`Colour`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid colour '{0}': expected a role name or #RRGGBB / #RRGGBBAA")]
pub struct ColourParseError(pub String);

impl FromStr for Colour {
    type Err = ColourParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || ColourParseError(s.to_owned());
        let text = s.trim();
        if let Some(hex) = text.strip_prefix('#') {
            if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(error());
            }
            let byte = |i: usize| {
                hex.get(i..i + 2)
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                    .ok_or_else(error)
            };
            let a = if hex.len() == 8 { byte(6)? } else { 255 };
            return Ok(Self::Rgba {
                r: byte(0)?,
                g: byte(2)?,
                b: byte(4)?,
                a,
            });
        }
        ColourRole::ALL
            .into_iter()
            .find(|role| role.name().eq_ignore_ascii_case(text))
            .map(Self::Role)
            .ok_or_else(error)
    }
}

impl TryFrom<String> for Colour {
    type Error = ColourParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl fmt::Display for Colour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Role(role) => f.write_str(role.name()),
            Self::Rgba { r, g, b, a: 255 } => write!(f, "#{r:02X}{g:02X}{b:02X}"),
            Self::Rgba { r, g, b, a } => write!(f, "#{r:02X}{g:02X}{b:02X}{a:02X}"),
        }
    }
}

impl From<Colour> for String {
    fn from(colour: Colour) -> Self {
        colour.to_string()
    }
}

/// One colour rule: when `condition` is true, apply the given colours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ColourRule {
    /// Condition expression, e.g. `dcTractionControl > 0`.
    pub condition: String,
    /// Tile background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Colour>,
    /// Tile border.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<Colour>,
    /// Value text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Colour>,
    /// Blink the tile while the rule matches.
    #[serde(default)]
    pub flash: bool,
}

impl ColourRule {
    /// A rule with no colours yet; add them with the `with_*` methods.
    #[must_use]
    pub fn new(condition: impl Into<String>) -> Self {
        Self {
            condition: condition.into(),
            background: None,
            border: None,
            text: None,
            flash: false,
        }
    }

    /// Sets the background colour.
    #[must_use]
    pub fn with_background(mut self, colour: impl Into<Colour>) -> Self {
        self.background = Some(colour.into());
        self
    }

    /// Sets the border colour.
    #[must_use]
    pub fn with_border(mut self, colour: impl Into<Colour>) -> Self {
        self.border = Some(colour.into());
        self
    }

    /// Sets the text colour.
    #[must_use]
    pub fn with_text(mut self, colour: impl Into<Colour>) -> Self {
        self.text = Some(colour.into());
        self
    }

    /// Makes the rule flash.
    #[must_use]
    pub fn flashing(mut self) -> Self {
        self.flash = true;
        self
    }
}

/// The style a tile renders with after colour rules are applied. `None` colours mean "theme
/// default".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TileStyle {
    /// Background override.
    pub background: Option<Colour>,
    /// Border override.
    pub border: Option<Colour>,
    /// Text override.
    pub text: Option<Colour>,
    /// Blink.
    pub flash: bool,
    /// Index of the rule that matched, if any.
    pub matched_rule: Option<usize>,
}

/// A colour rule whose condition does not parse. It is skipped during evaluation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("colour rule {index}: {error}")]
#[non_exhaustive]
pub struct RuleError {
    /// Index of the rule in its list.
    pub index: usize,
    /// The parse error.
    pub error: ParseError,
}

/// Colour rules parsed once for evaluation at the tile's update rate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompiledRules {
    rules: Vec<(usize, Expr, ColourRule)>,
    errors: Vec<RuleError>,
}

impl CompiledRules {
    /// Parses every condition. Invalid rules are kept out of evaluation and reported by
    /// [`CompiledRules::errors`].
    #[must_use]
    pub fn compile(rules: &[ColourRule]) -> Self {
        let mut compiled = Self::default();
        for (index, rule) in rules.iter().enumerate() {
            match Expr::parse(&rule.condition) {
                Ok(expr) => compiled.rules.push((index, expr, rule.clone())),
                Err(error) => compiled.errors.push(RuleError { index, error }),
            }
        }
        compiled
    }

    /// Rules that failed to parse.
    #[must_use]
    pub fn errors(&self) -> &[RuleError] {
        &self.errors
    }

    /// Applies the first rule whose condition is true. A condition whose inputs are missing
    /// does not match.
    pub fn evaluate<S: ValueSource + ?Sized>(&self, source: &S) -> TileStyle {
        self.rules
            .iter()
            .find(|(_, expr, _)| expr.evaluate_bool(source) == Some(true))
            .map(|(index, _, rule)| TileStyle {
                background: rule.background,
                border: rule.border,
                text: rule.text,
                flash: rule.flash,
                matched_rule: Some(*index),
            })
            .unwrap_or_default()
    }
}

/// Convenience: compiles and evaluates `rules` once. Returns the style and the rules that were
/// skipped because their condition is invalid.
pub fn evaluate_rules<S: ValueSource + ?Sized>(
    rules: &[ColourRule],
    source: &S,
) -> (TileStyle, Vec<RuleError>) {
    let compiled = CompiledRules::compile(rules);
    (compiled.evaluate(source), compiled.errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn source(tc: f64) -> HashMap<String, f64> {
        HashMap::from([
            ("dcTractionControl".to_owned(), tc),
            ("laps_of_fuel".to_owned(), 1.5),
        ])
    }

    #[test]
    fn colour_parses_roles_and_hex() {
        assert_eq!(
            "negative".parse::<Colour>().unwrap(),
            Colour::Role(ColourRole::Negative)
        );
        assert_eq!(
            "Warning".parse::<Colour>().unwrap(),
            Colour::Role(ColourRole::Warning)
        );
        assert_eq!(
            "#ff8000".parse::<Colour>().unwrap(),
            Colour::rgb(255, 128, 0)
        );
        assert_eq!(
            "#FF800080".parse::<Colour>().unwrap(),
            Colour::Rgba {
                r: 255,
                g: 128,
                b: 0,
                a: 128
            }
        );
    }

    #[test]
    fn colour_rejects_garbage() {
        for text in ["", "#12345", "#GG0000", "red", "#1234567", "#ÿÿÿÿÿÿ"] {
            assert!(text.parse::<Colour>().is_err(), "{text}");
        }
    }

    #[test]
    fn colour_display_round_trips() {
        for text in ["accent", "#FF8000", "#FF800080"] {
            assert_eq!(text.parse::<Colour>().unwrap().to_string(), text);
        }
    }

    #[test]
    fn first_matching_rule_wins() {
        let rules = [
            ColourRule::new("dcTractionControl > 5").with_background(ColourRole::Info),
            ColourRule::new("dcTractionControl > 0").with_background(ColourRole::Negative),
            ColourRule::new("dcTractionControl > 1").with_background(ColourRole::Warning),
        ];
        let (style, errors) = evaluate_rules(&rules, &source(3.0));
        assert!(errors.is_empty());
        assert_eq!(style.background, Some(Colour::Role(ColourRole::Negative)));
        assert_eq!(style.matched_rule, Some(1));
    }

    #[test]
    fn no_match_gives_default_style() {
        let rules =
            [ColourRule::new("dcTractionControl > 0").with_background(ColourRole::Negative)];
        let (style, _) = evaluate_rules(&rules, &source(0.0));
        assert_eq!(style, TileStyle::default());
    }

    #[test]
    fn invalid_rule_is_skipped_and_reported() {
        let rules = [
            ColourRule::new("dcTractionControl >").with_background(ColourRole::Info),
            ColourRule::new("laps_of_fuel < 2")
                .with_background(ColourRole::Warning)
                .flashing(),
        ];
        let (style, errors) = evaluate_rules(&rules, &source(1.0));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].index, 0);
        assert!(style.flash);
        assert_eq!(style.matched_rule, Some(1));
    }

    #[test]
    fn rule_with_missing_input_does_not_match() {
        let rules = [ColourRule::new("not_published > 0").with_text(ColourRole::Negative)];
        let (style, _) = evaluate_rules(&rules, &source(1.0));
        assert_eq!(style.matched_rule, None);
    }
}
