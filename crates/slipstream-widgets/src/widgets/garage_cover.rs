//! W14 Garage Cover: hides the garage screen while the player is in it, so
//! streamers do not leak setups. Shows a user-chosen local image, or a plain
//! panel when none is set. Images are read from a local disk only; a URL or a
//! network share is refused (no network access, NFR-21).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ObjectFit, ParentElement, Styled, StyledImage,
    Window, div, img,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;

use crate::palette::HudPalette;
use crate::parts::{caption, panel};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

/// Garage cover settings (W14).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct GarageCoverSettings {
    /// Local image file (PNG, JPEG...). Empty shows a plain panel.
    pub image: String,
    /// Text on the plain panel.
    pub text: String,
    /// Cover only while in the garage (on), or always (off, for testing).
    pub only_in_garage: bool,
}

impl Default for GarageCoverSettings {
    fn default() -> Self {
        Self {
            image: String::new(),
            text: String::new(),
            only_in_garage: true,
        }
    }
}

impl WidgetSettings for GarageCoverSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("image", "Image", FieldKind::ImagePath),
            SettingField::new("text", "Text without an image", FieldKind::Text),
            SettingField::new("only_in_garage", "Only in the garage", FieldKind::Toggle),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        if !is_local_image(&self.image) {
            self.image.clear();
        }
    }
}

/// Whether `image` names a file on this machine. The setting can come from a
/// layout someone else shared, so a path that reaches the network is dropped:
/// GPUI fetches a URL, and Windows opens `\\host\share` over SMB and signs in
/// to that host with the user's account (NFR-21). Two leading separators also
/// cover device paths (`\\.\`, `\\?\`), which are never an image file. Windows
/// reads `/` as `\`, so both count, on every OS: a layout is portable.
fn is_local_image(image: &str) -> bool {
    let is_separator = |c: char| matches!(c, '\\' | '/');
    let mut chars = image.trim().chars();
    let network_path =
        chars.next().is_some_and(is_separator) && chars.next().is_some_and(is_separator);
    !network_path && !image.contains("://")
}

/// What the cover shows.
#[derive(Debug, Clone, PartialEq)]
pub struct GarageCoverView {
    pub covered: bool,
    pub image: Option<Arc<Path>>,
    pub text: String,
}

/// W14.
pub struct GarageCover;

impl Widget for GarageCover {
    type Settings = GarageCoverSettings;
    type View = GarageCoverView;

    const KIND: WidgetKind = WidgetKind::GarageCover;
    // Covering must be prompt when the garage opens.
    const DEFAULT_HZ: u32 = hz::VALUE;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &GarageCoverSettings,
        _: &PresentEnv,
    ) -> GarageCoverView {
        GarageCoverView {
            covered: snapshot.sim.is_in_garage || !settings.only_in_garage,
            image: (!settings.image.trim().is_empty())
                .then(|| Arc::from(PathBuf::from(settings.image.trim()).as_path())),
            text: settings.text.clone(),
        }
    }

    fn render(
        view: &GarageCoverView,
        _: &GarageCoverSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        if !view.covered {
            return div().size_full().into_any_element();
        }
        // The cover is opaque whatever the theme opacity: it must hide.
        let mut solid = *palette;
        solid.surface.a = 1.0;
        match &view.image {
            Some(path) => panel(&solid)
                .child(img(path.clone()).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
            None => panel(&solid)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .child(div().text_2xl().font_weight(FontWeight::BOLD).child(
                    if view.text.is_empty() {
                        "Garage".to_owned()
                    } else {
                        view.text.clone()
                    },
                ))
                .child(caption("Setup hidden", palette))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_only_in_the_garage() {
        let mut snapshot = RaceSnapshot::default();
        let settings = GarageCoverSettings {
            only_in_garage: true,
            ..GarageCoverSettings::default()
        };
        assert!(!GarageCover::present(&snapshot, &settings, &PresentEnv::default()).covered);
        snapshot.sim.is_in_garage = true;
        assert!(GarageCover::present(&snapshot, &settings, &PresentEnv::default()).covered);
    }

    #[test]
    fn urls_are_refused() {
        let mut settings = GarageCoverSettings {
            image: "https://example.com/a.png".into(),
            ..GarageCoverSettings::default()
        };
        settings.normalise();
        assert!(settings.image.is_empty());
    }

    fn normalised_image(image: &str) -> String {
        let mut settings = GarageCoverSettings {
            image: image.into(),
            ..GarageCoverSettings::default()
        };
        settings.normalise();
        settings.image
    }

    #[test]
    fn network_and_device_paths_are_refused() {
        for image in [
            r"\\attacker\share\a.png",
            "//attacker/share/a.png",
            r"\/attacker/share/a.png",
            r"/\attacker\share\a.png",
            r"  \\attacker\share\a.png",
            r"\\attacker@80\share\a.png",
            r"\\?\UNC\attacker\share\a.png",
            r"\\.\pipe\a",
        ] {
            assert_eq!(normalised_image(image), "", "{image}");
        }
    }

    #[test]
    fn local_paths_are_kept() {
        for image in [
            r"C:\Users\me\Pictures\cover.png",
            "C:/Users/me/Pictures/cover.png",
            r"covers\garage.png",
            "/home/me/cover.png",
        ] {
            assert_eq!(normalised_image(image), image, "{image}");
        }
    }
}
