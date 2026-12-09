//! Small presentational parts shared by the widgets: the widget panel, label
//! and value pairs, tabular figures and the `--` treatment.

use std::sync::{Arc, LazyLock};

use gpui_kit::{
    App, Bounds, Canvas, Div, FontFeatures, FontWeight, Hsla, IntoElement, ParentElement, Pixels,
    SharedString, Styled, Window, div,
};

use crate::palette::HudPalette;
use crate::widget::catch_widget_panic;

/// GPUI's `canvas`, with the paint closure behind the widget boundary: a
/// panic while painting is logged and leaves the canvas blank for that frame
/// instead of ending the app (NFR-11). Paint runs inside the window procedure,
/// where an unwinding panic would abort the process.
pub fn canvas<T: 'static>(
    prepaint: impl 'static + FnOnce(Bounds<Pixels>, &mut Window, &mut App) -> T,
    paint: impl 'static + FnOnce(Bounds<Pixels>, T, &mut Window, &mut App),
) -> Canvas<T> {
    gpui_kit::canvas(prepaint, move |bounds, state, window, cx| {
        if let Err(message) = catch_widget_panic(|| paint(bounds, state, window, cx)) {
            tracing::error!(%message, "widget failed while painting");
        }
    })
}

static TABULAR: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".into(), 1)])));

/// Tabular figures, so digits that change every frame do not shift the text
/// around them.
pub fn tabular() -> FontFeatures {
    TABULAR.clone()
}

/// The widget's own surface: background, radius, text colour, clipped content.
pub fn panel(palette: &HudPalette) -> Div {
    div()
        .size_full()
        .overflow_hidden()
        .bg(palette.surface)
        .rounded(palette.radius)
        .text_color(palette.foreground)
        .text_sm()
}

/// A muted caption above or beside a value.
pub fn caption(text: impl Into<SharedString>, palette: &HudPalette) -> Div {
    div()
        .text_xs()
        .text_color(palette.muted_foreground)
        .whitespace_nowrap()
        .child(text.into())
}

/// A number that changes often: tabular figures, no wrapping.
pub fn figure(text: impl Into<SharedString>) -> Div {
    div()
        .font_features(tabular())
        .whitespace_nowrap()
        .child(text.into())
}

/// A caption over a value, the basic HUD cell.
pub fn stat(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    colour: Option<Hsla>,
    palette: &HudPalette,
) -> Div {
    let value: SharedString = value.into();
    let missing = value.as_ref() == slipstream_model::format::MISSING;
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(caption(label, palette))
        .child(
            figure(value)
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if missing {
                    palette.muted_foreground
                } else {
                    colour.unwrap_or(palette.foreground)
                }),
        )
}

/// A short text badge such as a lap-down marker or a manufacturer code.
pub fn badge(text: impl Into<SharedString>, background: Hsla, foreground: Hsla) -> Div {
    div()
        .px_1()
        .rounded_sm()
        .bg(background)
        .text_color(foreground)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(text.into())
}

/// The error state shown when a widget fails (NFR-11): the app keeps running.
pub fn failed(widget: &str, palette: &HudPalette) -> impl IntoElement {
    panel(palette)
        .flex()
        .flex_col()
        .justify_center()
        .items_center()
        .gap_1()
        .border_1()
        .border_color(palette.slower)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{widget} stopped")),
        )
        .child(caption("Details are in the log.", palette))
}

/// Picks the text colour for a signed delta: negative (faster) or positive (slower).
pub fn delta_colour(delta: Option<f32>, palette: &HudPalette) -> Hsla {
    match delta {
        Some(d) if d < -0.0005 => palette.faster,
        Some(d) if d > 0.0005 => palette.slower,
        _ => palette.foreground,
    }
}
