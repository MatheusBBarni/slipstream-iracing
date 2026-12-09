//! The HUD's product token layer (PLAT-24, NFR-30, NFR-31).
//!
//! Overlay widgets need colour roles the GPUI Component theme does not have:
//! session-best purple, faster/slower, lapping/lapped, pedal series, shift
//! zones and flag colours. The design guides ask for such roles to be defined
//! in the product's theme layer rather than at call sites, so this module is
//! the one place in the widget crate that constructs colours from raw values.
//! Views read every colour from [`HudPalette`] by role.
//!
//! The palette is derived from the user's [`slipstream_config::Theme`]: accent
//! and highlight colours, text tone, background opacity, corner radius, font
//! scale and a colour-vision palette that swaps red/green (or blue/yellow)
//! for distinguishable hues. Colour is never the only signal: every role that
//! carries meaning is paired with text or shape in the views.

use gpui_kit::{Global, Hsla, Pixels, hsla, px, rgb};
use slipstream_config::{HexColour, Palette, TextTone, Theme};
use slipstream_ddu::{Colour, ColourRole};

/// Colour roles and geometry for every HUD widget, installed as a GPUI global.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct HudPalette {
    /// Widget background, with the theme's background opacity applied.
    pub surface: Hsla,
    /// Header and highlighted-row background inside a widget.
    pub surface_raised: Hsla,
    /// Primary text.
    pub foreground: Hsla,
    /// Labels and secondary values.
    pub muted_foreground: Hsla,
    /// Hairline between regions and around tiles.
    pub border: Hsla,
    /// Border of a tile whose value the car does not publish (`--`).
    pub border_unavailable: Hsla,
    /// Accent for selection and the edit-mode frame.
    pub accent: Hsla,
    /// The player's row, dot and badge.
    pub player: Hsla,
    /// Text on top of [`Self::player`].
    pub player_foreground: Hsla,
    /// Friend highlight.
    pub friend: Hsla,
    /// Session best lap (purple in the sim's convention).
    pub session_best: Hsla,
    /// Faster / gaining (green in the standard palette).
    pub faster: Hsla,
    /// Slower / losing (red in the standard palette).
    pub slower: Hsla,
    /// Warnings such as low fuel or the pit limiter being off.
    pub warning: Hsla,
    /// Informational emphasis.
    pub info: Hsla,
    /// A car lapping the player in the relative.
    pub lapping: Hsla,
    /// A car the player is lapping.
    pub lapped: Hsla,
    /// Throttle trace and bar.
    pub throttle: Hsla,
    /// Brake trace and bar.
    pub brake: Hsla,
    /// Clutch trace and bar.
    pub clutch: Hsla,
    /// Steering trace.
    pub steering: Hsla,
    /// ABS-active marker on the brake trace.
    pub abs: Hsla,
    /// Shift lights before the shift point.
    pub shift_early: Hsla,
    /// Shift lights approaching the shift point.
    pub shift_near: Hsla,
    /// Shift now.
    pub shift_now: Hsla,
    /// Over-rev blink.
    pub shift_blink: Hsla,
    /// Radar bar fill.
    pub radar: Hsla,
    /// Flag panel colours.
    pub flag: FlagColours,
    /// Widget corner radius.
    pub radius: Pixels,
    /// Background opacity in `0.0..=1.0`.
    pub background_opacity: f32,
    /// Font scale multiplier (NFR-32).
    pub font_scale: f32,
}

/// Flag panel colours. Each flag also shows its name (NFR-30).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct FlagColours {
    pub green: Hsla,
    pub yellow: Hsla,
    pub blue: Hsla,
    pub white: Hsla,
    pub black: Hsla,
    pub red: Hsla,
    pub meatball: Hsla,
    pub checkered: Hsla,
    /// Text drawn on light flag colours.
    pub dark_text: Hsla,
    /// Text drawn on dark flag colours.
    pub light_text: Hsla,
}

impl Global for HudPalette {}

impl Default for HudPalette {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// `0xRRGGBB` to [`Hsla`]. Only theme definitions and data colours from the
/// session YAML go through this.
fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

fn from_config(colour: HexColour) -> Hsla {
    hex(colour.to_u32())
}

/// A per-widget colour setting (`#RRGGBB`): the colour, or `fallback` (the
/// theme colour) when it is empty or not a valid hex colour.
pub fn custom_colour(value: &str, fallback: Hsla) -> Hsla {
    value
        .trim()
        .parse::<HexColour>()
        .map_or(fallback, from_config)
}

/// A colour that is itself data, such as a car class colour from the
/// session YAML. Zero (unset in the YAML) falls back to `fallback`.
pub fn data_colour(value: u32, fallback: Hsla) -> Hsla {
    if value == 0 {
        fallback
    } else {
        hex(value & 0x00FF_FFFF)
    }
}

impl HudPalette {
    /// Builds the palette for a theme (PLAT-24) and its colour-vision palette (NFR-31).
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let theme = theme.normalised();
        let opacity = theme.background_opacity as f32;
        let (surface, raised, foreground, muted, border) = match theme.text {
            TextTone::Light => (
                hsla(220. / 360., 0.18, 0.08, opacity),
                hsla(220. / 360., 0.16, 0.16, opacity.max(0.5)),
                hsla(0., 0., 0.96, 1.),
                hsla(220. / 360., 0.08, 0.68, 1.),
                hsla(220. / 360., 0.12, 0.30, 0.9),
            ),
            TextTone::Dark => (
                hsla(0., 0., 0.97, opacity),
                hsla(220. / 360., 0.14, 0.90, opacity.max(0.5)),
                hsla(220. / 360., 0.25, 0.10, 1.),
                hsla(220. / 360., 0.10, 0.36, 1.),
                hsla(220. / 360., 0.12, 0.72, 0.9),
            ),
        };

        // Standard semantic hues, then the colour-vision substitutions.
        let mut faster = hex(0x27C46A);
        let mut slower = hex(0xEB4D4B);
        let mut warning = hex(0xF2B530);
        let mut info = hex(0x3C8CF0);
        let mut lapped = hex(0x4FA3FF);
        let mut flag_green = hex(0x1FA34A);
        let mut flag_yellow = hex(0xF5D020);
        let mut flag_blue = hex(0x2F6FE0);
        match theme.palette {
            Palette::Standard => {}
            Palette::Deuteranopia | Palette::Protanopia => {
                // Blue/orange are distinguishable for red-green deficiencies.
                faster = hex(0x3C8CF0);
                slower = hex(0xF28C28);
                flag_green = hex(0x2F80D0);
                lapped = hex(0x9AD0FF);
            }
            Palette::Tritanopia => {
                // Red/teal for blue-yellow deficiency.
                warning = hex(0xF06C6C);
                info = hex(0x2BB3A6);
                lapped = hex(0x2BB3A6);
                flag_yellow = hex(0xF07A7A);
                flag_blue = hex(0x1C9C90);
            }
        }

        Self {
            surface,
            surface_raised: raised,
            foreground,
            muted_foreground: muted,
            border,
            border_unavailable: muted.opacity(0.35),
            accent: from_config(theme.accent),
            player: from_config(theme.player_highlight),
            player_foreground: hsla(0., 0., 0.06, 1.),
            friend: from_config(theme.friend_highlight),
            session_best: hex(0xB15CFF),
            faster,
            slower,
            warning,
            info,
            lapping: slower,
            lapped,
            throttle: faster,
            brake: slower,
            clutch: hex(0x4FA3FF),
            steering: hsla(0., 0., 0.85, 1.),
            abs: warning,
            shift_early: faster,
            shift_near: warning,
            shift_now: slower,
            shift_blink: info,
            radar: warning,
            flag: FlagColours {
                green: flag_green,
                yellow: flag_yellow,
                blue: flag_blue,
                white: hsla(0., 0., 0.96, 1.),
                black: hsla(0., 0., 0.04, 1.),
                red: hex(0xD7262B),
                meatball: hex(0xF28C28),
                checkered: hsla(0., 0., 0.96, 1.),
                dark_text: hsla(0., 0., 0.06, 1.),
                light_text: hsla(0., 0., 0.98, 1.),
            },
            radius: px(theme.corner_radius as f32),
            background_opacity: opacity,
            font_scale: theme.font_scale as f32,
        }
    }

    /// Resolves a DDU colour: a role through this palette, an explicit
    /// colour as given (it is user data from the DDU definition).
    #[must_use]
    pub fn ddu_colour(&self, colour: Colour) -> Hsla {
        match colour {
            Colour::Role(role) => self.role(role),
            Colour::Rgba { r, g, b, a } => {
                let value = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
                hex(value).opacity(f32::from(a) / 255.0)
            }
        }
    }

    /// The colour for a DDU [`ColourRole`].
    #[must_use]
    pub fn role(&self, role: ColourRole) -> Hsla {
        match role {
            ColourRole::Accent => self.accent,
            ColourRole::Positive => self.faster,
            ColourRole::Negative => self.slower,
            ColourRole::Warning => self.warning,
            ColourRole::Info => self.info,
            ColourRole::Muted => self.muted_foreground,
            ColourRole::Neutral => self.foreground,
        }
    }

    /// The palette with a per-widget background opacity override.
    #[must_use]
    pub fn with_opacity(mut self, opacity: Option<f64>) -> Self {
        if let Some(opacity) = opacity.filter(|o| o.is_finite()) {
            let opacity = opacity.clamp(0.0, 1.0) as f32;
            self.surface.a = opacity;
            self.background_opacity = opacity;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_vision_palettes_change_semantic_hues() {
        let standard = HudPalette::from_theme(&Theme::default());
        let mut theme = Theme::default();
        theme.palette = Palette::Deuteranopia;
        let deut = HudPalette::from_theme(&theme);
        assert_ne!(standard.faster, deut.faster);
        assert_ne!(standard.slower, deut.slower);
    }

    #[test]
    fn opacity_override_only_touches_the_surface() {
        let palette = HudPalette::default().with_opacity(Some(0.25));
        assert!((palette.surface.a - 0.25).abs() < 1e-6);
        assert!((palette.foreground.a - 1.0).abs() < 1e-6);
    }

    #[test]
    fn zero_data_colour_falls_back() {
        let fallback = HudPalette::default().muted_foreground;
        assert_eq!(data_colour(0, fallback), fallback);
        assert_ne!(data_colour(0xFFDA59, fallback), fallback);
    }

    #[test]
    fn custom_colour_uses_valid_hex_else_the_theme() {
        let fallback = HudPalette::default().radar;
        assert_eq!(custom_colour("", fallback), fallback);
        assert_eq!(custom_colour("#12", fallback), fallback);
        assert_eq!(custom_colour("#FF0000", fallback), hex(0xFF0000));
    }
}
