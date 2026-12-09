//! Tile bindings: raw SDK variables, derived metrics and expressions.

use serde::{Deserialize, Serialize};

use crate::expr::{Expr, ParseError, ParseErrorKind, ValueSource, is_identifier};

/// What a tile reads (PRD "DDU composer", Bindings).
///
/// Serialised as a one-key table, e.g. `{ raw = "FuelLevel" }`,
/// `{ derived = "fuel_per_lap" }` or `{ expression = "Speed * 3.6" }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Binding {
    /// A raw SDK variable name such as `FuelLevel` or `dcBrakeBias`.
    Raw(String),
    /// A derived metric from the data model such as `fuel_per_lap`.
    Derived(String),
    /// An expression over raw and derived names, such as `FuelLevel / fuel_per_lap`.
    Expression(String),
}

impl Binding {
    /// A raw SDK variable binding.
    #[must_use]
    pub fn raw(name: impl Into<String>) -> Self {
        Self::Raw(name.into())
    }

    /// A derived metric binding.
    #[must_use]
    pub fn derived(name: impl Into<String>) -> Self {
        Self::Derived(name.into())
    }

    /// An expression binding.
    #[must_use]
    pub fn expression(source: impl Into<String>) -> Self {
        Self::Expression(source.into())
    }

    /// Parses and validates the binding once, for repeated resolution.
    #[must_use]
    pub fn compile(&self) -> CompiledBinding {
        let inner = match self {
            Self::Raw(name) | Self::Derived(name) => {
                if is_identifier(name) {
                    Compiled::Name(name.clone())
                } else {
                    Compiled::Invalid(ParseError::new(
                        0,
                        ParseErrorKind::InvalidName(name.clone()),
                    ))
                }
            }
            Self::Expression(source) => match Expr::parse(source) {
                Ok(expr) => Compiled::Expr(expr),
                Err(error) => Compiled::Invalid(error),
            },
        };
        CompiledBinding { inner }
    }

    /// Resolves the binding against `source`. This parses expressions on every call; on hot
    /// paths use [`Binding::compile`] once and [`CompiledBinding::resolve`].
    pub fn resolve<S: ValueSource + ?Sized>(&self, source: &S) -> TileValue {
        self.compile().resolve(source)
    }

    /// Checks that the binding is well formed.
    ///
    /// # Errors
    ///
    /// Returns the parse error of an invalid expression or name.
    pub fn validate(&self) -> Result<(), ParseError> {
        match self.compile().inner {
            Compiled::Invalid(error) => Err(error),
            Compiled::Name(_) | Compiled::Expr(_) => Ok(()),
        }
    }

    /// Names this binding reads; empty if it is invalid.
    #[must_use]
    pub fn identifiers(&self) -> Vec<String> {
        self.compile().identifiers().to_vec()
    }
}

/// A binding parsed once for repeated resolution at the tile's update rate.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledBinding {
    inner: Compiled,
}

#[derive(Debug, Clone, PartialEq)]
enum Compiled {
    Name(String),
    Expr(Expr),
    Invalid(ParseError),
}

impl CompiledBinding {
    /// Resolves the value. Never panics.
    pub fn resolve<S: ValueSource + ?Sized>(&self, source: &S) -> TileValue {
        let value = match &self.inner {
            Compiled::Name(name) => source.value(name),
            Compiled::Expr(expr) => expr.evaluate(source),
            Compiled::Invalid(error) => return TileValue::Invalid(error.to_string()),
        };
        match value {
            Some(v) if v.is_finite() => TileValue::Value(v),
            _ => TileValue::Missing,
        }
    }

    /// The parse error, if the binding is invalid.
    #[must_use]
    pub fn error(&self) -> Option<&ParseError> {
        match &self.inner {
            Compiled::Invalid(error) => Some(error),
            Compiled::Name(_) | Compiled::Expr(_) => None,
        }
    }

    /// Names this binding reads; empty if it is invalid.
    #[must_use]
    pub fn identifiers(&self) -> &[String] {
        match &self.inner {
            Compiled::Name(name) => std::slice::from_ref(name),
            Compiled::Expr(expr) => expr.identifiers(),
            Compiled::Invalid(_) => &[],
        }
    }
}

/// The resolved value of a binding.
#[derive(Debug, Clone, PartialEq)]
pub enum TileValue {
    /// A finite value.
    Value(f64),
    /// The car does not publish an input, or the result is not finite (e.g. division by
    /// zero). Render `--` with a dimmed border.
    Missing,
    /// The binding is malformed. The editor flags it; rendering shows `--`.
    Invalid(String),
}

impl TileValue {
    /// The value, if there is one.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Value(v) => Some(*v),
            Self::Missing | Self::Invalid(_) => None,
        }
    }

    /// True when the tile should render `--` with a dimmed border.
    #[must_use]
    pub fn is_unavailable(&self) -> bool {
        !matches!(self, Self::Value(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn source() -> HashMap<String, f64> {
        HashMap::from([
            ("FuelLevel".to_owned(), 30.0),
            ("fuel_per_lap".to_owned(), 2.0),
            ("Speed".to_owned(), 50.0),
        ])
    }

    #[test]
    fn raw_binding_resolves_from_source() {
        assert_eq!(
            Binding::raw("FuelLevel").resolve(&source()),
            TileValue::Value(30.0)
        );
    }

    #[test]
    fn derived_binding_resolves_from_source() {
        assert_eq!(
            Binding::derived("fuel_per_lap").resolve(&source()),
            TileValue::Value(2.0)
        );
    }

    #[test]
    fn expression_binding_evaluates() {
        assert_eq!(
            Binding::expression("FuelLevel / fuel_per_lap").resolve(&source()),
            TileValue::Value(15.0)
        );
    }

    #[test]
    fn unpublished_variable_is_missing() {
        assert_eq!(
            Binding::raw("dcTractionControl2").resolve(&source()),
            TileValue::Missing
        );
    }

    #[test]
    fn invalid_expression_is_invalid_not_a_panic() {
        assert!(matches!(
            Binding::expression("FuelLevel /").resolve(&source()),
            TileValue::Invalid(_)
        ));
    }

    #[test]
    fn invalid_raw_name_is_flagged() {
        assert!(Binding::raw("Fuel Level").validate().is_err());
        assert!(Binding::raw("").validate().is_err());
    }

    #[test]
    fn identifiers_cover_all_binding_kinds() {
        assert_eq!(Binding::raw("RPM").identifiers(), ["RPM"]);
        assert_eq!(
            Binding::expression("Speed * 3.6 + x").identifiers(),
            ["Speed", "x"]
        );
        assert!(Binding::expression("(").identifiers().is_empty());
    }

    #[test]
    fn binding_serialises_as_single_key_table() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct Wrapper {
            binding: Binding,
        }
        let wrapper = Wrapper {
            binding: Binding::derived("fuel_per_lap"),
        };
        let text = toml::to_string(&wrapper).unwrap();
        assert!(text.contains("derived = \"fuel_per_lap\""), "{text}");
        assert_eq!(toml::from_str::<Wrapper>(&text).unwrap(), wrapper);
    }
}
