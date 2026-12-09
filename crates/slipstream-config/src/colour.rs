//! `#RRGGBB` colours, validated on load.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// An opaque sRGB colour, serialised as `"#RRGGBB"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HexColour {
    r: u8,
    g: u8,
    b: u8,
}

impl HexColour {
    /// Creates a colour.
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Red.
    #[must_use]
    pub const fn r(self) -> u8 {
        self.r
    }

    /// Green.
    #[must_use]
    pub const fn g(self) -> u8 {
        self.g
    }

    /// Blue.
    #[must_use]
    pub const fn b(self) -> u8 {
        self.b
    }

    /// The colour as `0xRRGGBB`.
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }
}

/// Error parsing a [`HexColour`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid colour '{0}': expected #RRGGBB")]
pub struct HexColourError(pub String);

impl FromStr for HexColour {
    type Err = HexColourError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || HexColourError(s.to_owned());
        let hex = s.trim().strip_prefix('#').ok_or_else(error)?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(error());
        }
        let byte = |i: usize| {
            hex.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(error)
        };
        Ok(Self::new(byte(0)?, byte(2)?, byte(4)?))
    }
}

impl TryFrom<String> for HexColour {
    type Error = HexColourError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<HexColour> for String {
    fn from(colour: HexColour) -> Self {
        colour.to_string()
    }
}

impl fmt::Display for HexColour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_displays_uppercase() {
        let colour: HexColour = "#ff8000".parse().unwrap();
        assert_eq!(colour, HexColour::new(255, 128, 0));
        assert_eq!(colour.to_string(), "#FF8000");
        assert_eq!(colour.to_u32(), 0x00FF_8000);
    }

    #[test]
    fn rejects_invalid_strings() {
        for text in ["", "FF8000", "#FF80", "#FF800080", "#GG8000", "#ÿÿÿ"] {
            assert!(text.parse::<HexColour>().is_err(), "{text}");
        }
    }
}
