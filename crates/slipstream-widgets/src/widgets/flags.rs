//! W11 Flags: the highest-priority flag as an LED-style panel, with its name
//! (colour is never the only signal). Priority lives in `slipstream-model`.
//! A safety signal: never smoothed.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, Styled, Window, div,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::flags::Flag;

use crate::palette::HudPalette;
use crate::parts::panel;
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

/// Flag panel settings (W11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct FlagSettings {
    /// Show the green flag, not only warnings.
    pub show_green: bool,
    /// List secondary flags under the main one.
    pub show_secondary: bool,
}

impl Default for FlagSettings {
    fn default() -> Self {
        Self {
            show_green: true,
            show_secondary: true,
        }
    }
}

impl WidgetSettings for FlagSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("show_green", "Green flag", FieldKind::Toggle),
            SettingField::new("show_secondary", "Other active flags", FieldKind::Toggle),
        ];
        FIELDS
    }
}

/// What the flag panel shows.
#[derive(Debug, Clone, PartialEq)]
pub struct FlagView {
    pub primary: Flag,
    pub secondary: Vec<Flag>,
}

/// W11.
pub struct Flags;

impl Widget for Flags {
    type Settings = FlagSettings;
    type View = FlagView;

    const KIND: WidgetKind = WidgetKind::Flags;
    const DEFAULT_HZ: u32 = hz::REALTIME;

    fn present(snapshot: &RaceSnapshot, settings: &FlagSettings, _: &PresentEnv) -> FlagView {
        let flags = &snapshot.flags;
        let primary = if flags.primary == Flag::Green && !settings.show_green {
            Flag::None
        } else {
            flags.primary
        };
        let mut secondary: Vec<Flag> = flags
            .active
            .iter()
            .copied()
            .filter(|f| *f != flags.primary && *f != Flag::None && *f != Flag::Green)
            .collect();
        secondary.sort_unstable_by(|a, b| b.cmp(a));
        secondary.dedup();
        FlagView { primary, secondary }
    }

    fn render(
        view: &FlagView,
        settings: &FlagSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        if view.primary == Flag::None {
            // Nothing to show: an empty, transparent area.
            return div().size_full().into_any_element();
        }
        let (background, text) = flag_colours(view.primary, palette);
        panel(palette)
            .flex()
            .flex_col()
            .p_1()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(palette.radius)
                    .bg(background)
                    .text_color(text)
                    .when(view.primary == Flag::Checkered, |this| {
                        this.border_2().border_color(palette.flag.black)
                    })
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .child(view.primary.label()),
                    ),
            )
            .when(
                settings.show_secondary && !view.secondary.is_empty(),
                |this| {
                    this.child(
                        div()
                            .flex()
                            .gap_1()
                            .children(view.secondary.iter().map(|flag| {
                                let (background, text) = flag_colours(*flag, palette);
                                div()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(background)
                                    .text_color(text)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(flag.label())
                            })),
                    )
                },
            )
            .into_any_element()
    }
}

/// Panel and text colour for a flag.
pub fn flag_colours(flag: Flag, palette: &HudPalette) -> (Hsla, Hsla) {
    let f = &palette.flag;
    match flag {
        Flag::Green => (f.green, f.light_text),
        Flag::White => (f.white, f.dark_text),
        Flag::Blue => (f.blue, f.light_text),
        Flag::Debris => (f.yellow, f.red),
        Flag::LocalYellow | Flag::Caution => (f.yellow, f.dark_text),
        Flag::Checkered => (f.checkered, f.dark_text),
        Flag::Red => (f.red, f.light_text),
        Flag::Meatball => (f.black, f.meatball),
        Flag::Black | Flag::Disqualified => (f.black, f.light_text),
        _ => (palette.surface, palette.foreground),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::flags::{active_flags, bits, primary_flag};

    #[test]
    fn shows_the_model_priority_and_lists_the_rest() {
        let raw = bits::BLUE | bits::YELLOW | bits::GREEN;
        let mut snapshot = RaceSnapshot::default();
        snapshot.flags.raw = raw;
        snapshot.flags.primary = primary_flag(raw);
        snapshot.flags.active = active_flags(raw);
        let view = Flags::present(&snapshot, &FlagSettings::default(), &PresentEnv::default());
        assert_eq!(view.primary, primary_flag(raw));
        assert!(!view.secondary.contains(&view.primary));
        assert!(!view.secondary.contains(&Flag::Green));
    }

    #[test]
    fn green_can_be_hidden() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.flags.primary = Flag::Green;
        let settings = FlagSettings {
            show_green: false,
            ..FlagSettings::default()
        };
        assert_eq!(
            Flags::present(&snapshot, &settings, &PresentEnv::default()).primary,
            Flag::None
        );
    }
}
