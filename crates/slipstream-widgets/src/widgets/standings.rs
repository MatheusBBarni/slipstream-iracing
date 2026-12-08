//! W3 Standings: one row per competitor with position, driver, gap or
//! lap-down badge, brand, licence, iRating, number, status, interval and lap
//! times. Rows are virtualised; a row budget keeps the leaders and the cars
//! around the player.

use std::sync::Arc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, Window,
    div, uniform_list,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;
use slipstream_model::snapshot::StandingRow;

use crate::palette::{HudPalette, data_colour};
use crate::parts::{badge, caption, figure, panel};
use crate::rate::hz;
use crate::settings::{ChoiceOption, FieldKind, SettingField, WidgetSettings, clamp_u32};
use crate::widget::{PresentEnv, Widget};

/// Columns, in their default order.
pub const COLUMNS: &[ChoiceOption] = &[
    ChoiceOption::new("position", "Position"),
    ChoiceOption::new("number", "Car number"),
    ChoiceOption::new("driver", "Driver"),
    ChoiceOption::new("brand", "Car brand"),
    ChoiceOption::new("licence", "Licence"),
    ChoiceOption::new("irating", "iRating"),
    ChoiceOption::new("status", "Pit status"),
    ChoiceOption::new("gap", "Gap"),
    ChoiceOption::new("interval", "Interval"),
    ChoiceOption::new("last_lap", "Last lap"),
    ChoiceOption::new("best_lap", "Best lap"),
    ChoiceOption::new("class", "Class"),
];

const DEFAULT_COLUMNS: &[&str] = &[
    "position", "number", "driver", "brand", "licence", "irating", "status", "gap", "interval",
];

const CLASS_FILTERS: &[ChoiceOption] = &[
    ChoiceOption::new("all", "All classes"),
    ChoiceOption::new("own", "Own class only"),
];

const ORDERS: &[ChoiceOption] = &[
    ChoiceOption::new("official", "Start/finish positions"),
    ChoiceOption::new("live", "Live positions"),
];

/// Standings settings (W3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct StandingsSettings {
    /// Column keys, in order.
    pub columns: Vec<String>,
    /// Most rows shown (the row budget).
    pub max_rows: u32,
    /// Rows kept above the player when the budget is exceeded.
    pub rows_ahead: u32,
    /// Rows kept below the player.
    pub rows_behind: u32,
    /// `all` or `own`.
    pub class_filter: String,
    /// `official` or `live`.
    pub order: String,
    pub show_header: bool,
    /// Show this PC's local time in the header.
    pub show_clock: bool,
}

impl Default for StandingsSettings {
    fn default() -> Self {
        Self {
            columns: DEFAULT_COLUMNS.iter().map(|c| (*c).to_owned()).collect(),
            max_rows: 16,
            rows_ahead: 3,
            rows_behind: 3,
            class_filter: "all".into(),
            order: "official".into(),
            show_header: true,
            show_clock: true,
        }
    }
}

impl WidgetSettings for StandingsSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("columns", "Columns", FieldKind::Columns(COLUMNS)),
            SettingField::new(
                "max_rows",
                "Row budget",
                FieldKind::Integer {
                    min: 3,
                    max: 64,
                    step: 1,
                },
            )
            .with_help("Rows not used around you show the leaders."),
            SettingField::new(
                "rows_ahead",
                "Rows ahead of you",
                FieldKind::Integer {
                    min: 0,
                    max: 10,
                    step: 1,
                },
            ),
            SettingField::new(
                "rows_behind",
                "Rows behind you",
                FieldKind::Integer {
                    min: 0,
                    max: 10,
                    step: 1,
                },
            ),
            SettingField::new("class_filter", "Classes", FieldKind::Choice(CLASS_FILTERS)),
            SettingField::new("order", "Order", FieldKind::Choice(ORDERS)),
            SettingField::new("show_header", "Header", FieldKind::Toggle),
            SettingField::new("show_clock", "Local time in the header", FieldKind::Toggle),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_u32(&mut self.max_rows, 3, 64);
        clamp_u32(&mut self.rows_ahead, 0, 10);
        clamp_u32(&mut self.rows_behind, 0, 10);
        self.columns
            .retain(|key| COLUMNS.iter().any(|c| c.value == key));
        self.columns.dedup();
    }
}

/// One standings row, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct StandingRowView {
    pub car_ix: usize,
    pub position: SharedString,
    pub class_colour: u32,
    pub number: SharedString,
    pub driver: SharedString,
    pub brand: SharedString,
    pub licence: SharedString,
    pub licence_colour: u32,
    pub irating: SharedString,
    /// `PIT`, `OUT` or empty.
    pub status: SharedString,
    /// `L1`, `L2`... when laps down, else empty.
    pub laps_down: SharedString,
    pub gap: SharedString,
    pub interval: SharedString,
    pub last_lap: SharedString,
    pub best_lap: SharedString,
    pub class_name: SharedString,
    pub is_player: bool,
    pub is_friend: bool,
    pub disconnected: bool,
    /// The row after a skipped block (budget), drawn with a separator.
    pub after_gap: bool,
}

/// What the standings show.
#[derive(Debug, Clone, PartialEq)]
pub struct StandingsView {
    pub session: SharedString,
    pub elapsed: SharedString,
    /// Local time `HH:MM`, empty when hidden or unknown.
    pub clock: SharedString,
    pub incidents: SharedString,
    pub class_name: SharedString,
    pub temps: SharedString,
    pub rows: Arc<Vec<StandingRowView>>,
    pub columns: Arc<Vec<Column>>,
}

/// A visible column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Position,
    Number,
    Driver,
    Brand,
    Licence,
    IRating,
    Status,
    Gap,
    Interval,
    LastLap,
    BestLap,
    Class,
}

impl Column {
    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "position" => Self::Position,
            "number" => Self::Number,
            "driver" => Self::Driver,
            "brand" => Self::Brand,
            "licence" => Self::Licence,
            "irating" => Self::IRating,
            "status" => Self::Status,
            "gap" => Self::Gap,
            "interval" => Self::Interval,
            "last_lap" => Self::LastLap,
            "best_lap" => Self::BestLap,
            "class" => Self::Class,
            _ => return None,
        })
    }
}

/// Picks the rows to show within `budget`: the player's neighbourhood
/// (`ahead` and `behind`), then leaders from the top. Returns indices into
/// `order`, ascending.
#[must_use]
pub fn select_rows(
    count: usize,
    player: Option<usize>,
    budget: usize,
    ahead: usize,
    behind: usize,
) -> Vec<usize> {
    if count <= budget {
        return (0..count).collect();
    }
    let mut keep = vec![false; count];
    let mut used = 0;
    if let Some(p) = player.filter(|p| *p < count) {
        let from = p.saturating_sub(ahead);
        let to = (p + behind).min(count - 1);
        for slot in keep.iter_mut().take(to + 1).skip(from) {
            *slot = true;
            used += 1;
        }
    }
    for slot in keep.iter_mut() {
        if used >= budget {
            break;
        }
        if !*slot {
            *slot = true;
            used += 1;
        }
    }
    keep.iter()
        .enumerate()
        .filter_map(|(ix, k)| k.then_some(ix))
        .collect()
}

/// W3.
pub struct StandingsWidget;

impl Widget for StandingsWidget {
    type Settings = StandingsSettings;
    type View = StandingsView;

    const KIND: WidgetKind = WidgetKind::Standings;
    const DEFAULT_HZ: u32 = hz::STANDINGS;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &StandingsSettings,
        env: &PresentEnv,
    ) -> StandingsView {
        let standings = &snapshot.standings;
        let live = settings.order == "live";
        let own_class = settings.class_filter == "own";
        let player_class = standings
            .rows
            .iter()
            .find(|r| r.is_player)
            .map(|r| r.driver.class_id);

        let ordered: Vec<&StandingRow> = if live {
            standings
                .live_order
                .iter()
                .filter_map(|ix| standings.rows.get(*ix))
                .collect()
        } else {
            standings.rows.iter().collect()
        };
        let ordered: Vec<&StandingRow> = ordered
            .into_iter()
            .filter(|r| !own_class || Some(r.driver.class_id) == player_class)
            .collect();

        let player = ordered.iter().position(|r| r.is_player);
        let picked = select_rows(
            ordered.len(),
            player,
            settings.max_rows as usize,
            settings.rows_ahead as usize,
            settings.rows_behind as usize,
        );

        let mut rows = Vec::with_capacity(picked.len());
        let mut previous: Option<usize> = None;
        for ix in picked {
            let Some(row) = ordered.get(ix) else { continue };
            let position = match (live, own_class) {
                (true, true) => row.live_class_position,
                (true, false) => row.live_position,
                (false, true) => row.class_position,
                (false, false) => row.position,
            };
            let driver = &row.driver;
            rows.push(StandingRowView {
                car_ix: row.car_ix,
                position: if position > 0 {
                    position.to_string().into()
                } else {
                    format::MISSING.into()
                },
                class_colour: driver.class_colour,
                number: format!("#{}", driver.car_number).into(),
                driver: driver.short_name.clone().into(),
                brand: driver.brand.clone().into(),
                licence: format!("{} {}", driver.licence_class, driver.safety_rating).into(),
                licence_colour: driver.licence_colour,
                irating: format::irating(driver.irating).into(),
                status: if row.in_pit_stall || row.on_pit_road {
                    "PIT".into()
                } else if row.out_lap {
                    "OUT".into()
                } else {
                    SharedString::default()
                },
                laps_down: if row.laps_down > 0 {
                    format!("L{}", row.laps_down).into()
                } else {
                    SharedString::default()
                },
                // The model gives the class leader no gap (the gap is to it),
                // so the leader is named by class position, not by a zero gap.
                gap: if row.class_position == 1 {
                    "Leader".into()
                } else {
                    format::gap(row.gap).into()
                },
                interval: format::gap(row.interval).into(),
                last_lap: format::lap_time(row.last_lap, 3).into(),
                best_lap: format::lap_time(row.best_lap, 3).into(),
                class_name: driver.class_name.clone().into(),
                is_player: row.is_player,
                is_friend: env.friends.contains(&driver.user_id),
                disconnected: row.disconnected,
                after_gap: previous.is_some_and(|p| p + 1 != ix),
            });
            previous = Some(ix);
        }

        let session = &snapshot.session;
        let units = env.units;
        let temp = |t: Option<f32>| {
            t.map_or_else(
                || format::MISSING.to_owned(),
                |t| format!("{:.0}{}", units.temp(t), units.temp_label()),
            )
        };
        StandingsView {
            session: session.session_type.label().into(),
            elapsed: format::clock(Some(session.elapsed)).into(),
            clock: snapshot
                .local_clock
                .filter(|_| settings.show_clock)
                .map(|s| format!("{:02}:{:02}", (s / 3600) % 24, (s / 60) % 60))
                .unwrap_or_default()
                .into(),
            incidents: session
                .incidents
                .map_or_else(|| format::MISSING.to_owned(), |n| format!("{n}x"))
                .into(),
            class_name: session.player_class.clone().into(),
            temps: format!("{} / {}", temp(session.air_temp), temp(session.track_temp)).into(),
            rows: Arc::new(rows),
            columns: Arc::new(
                settings
                    .columns
                    .iter()
                    .filter_map(|key| Column::from_key(key))
                    .collect(),
            ),
        }
    }

    fn render(
        view: &StandingsView,
        settings: &StandingsSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1()
            .bg(palette.surface_raised)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(view.session.clone()),
            )
            .child(figure(view.elapsed.clone()))
            .when(!view.clock.is_empty(), |this| {
                this.child(caption("Time", palette))
                    .child(figure(view.clock.clone()))
            })
            .child(caption(view.class_name.clone(), palette))
            .child(div().flex_1())
            .child(caption("Inc", palette))
            .child(figure(view.incidents.clone()))
            .child(figure(view.temps.clone()).text_color(palette.muted_foreground));

        let rows = view.rows.clone();
        let columns = view.columns.clone();
        let palette_copy = *palette;
        let list = uniform_list("standings-rows", rows.len(), move |range, _, _| {
            range
                .filter_map(|ix| rows.get(ix))
                .map(|row| render_row(row, &columns, &palette_copy))
                .collect::<Vec<_>>()
        })
        .flex_1()
        .min_h_0();

        panel(palette)
            .flex()
            .flex_col()
            .when(settings.show_header, |this| this.child(header))
            .child(list)
            .into_any_element()
    }
}

fn render_row(row: &StandingRowView, columns: &[Column], palette: &HudPalette) -> AnyElement {
    let text = if row.is_player {
        palette.player_foreground
    } else if row.disconnected {
        palette.muted_foreground
    } else {
        palette.foreground
    };
    let background: Hsla = if row.is_player {
        palette.player
    } else if row.is_friend {
        palette.friend.opacity(0.25)
    } else {
        palette.surface.opacity(0.0)
    };
    let class_colour = data_colour(row.class_colour, palette.muted_foreground);

    let mut line = div()
        .id(("standing", row.car_ix))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h_6()
        .bg(background)
        .text_color(text)
        .when(row.disconnected, |this| this.opacity(0.55))
        .when(row.after_gap, |this| {
            this.border_t_1().border_color(palette.border)
        });

    for column in columns {
        line = line.child(match column {
            Column::Position => div()
                .w_6()
                .flex()
                .justify_end()
                .child(
                    figure(row.position.clone())
                        .font_weight(FontWeight::BOLD)
                        .text_color(if row.is_player { text } else { class_colour }),
                )
                .into_any_element(),
            Column::Number => figure(row.number.clone())
                .w_8()
                .text_color(if row.is_player {
                    text
                } else {
                    palette.muted_foreground
                })
                .into_any_element(),
            Column::Driver => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(row.is_player, |this| this.font_weight(FontWeight::SEMIBOLD))
                .child(row.driver.clone())
                .into_any_element(),
            Column::Brand => div()
                .w_10()
                .child(badge(
                    row.brand.clone(),
                    palette.surface_raised,
                    palette.foreground,
                ))
                .into_any_element(),
            Column::Licence => div()
                .w_12()
                .child(badge(
                    row.licence.clone(),
                    data_colour(row.licence_colour, palette.surface_raised),
                    palette.flag.light_text,
                ))
                .into_any_element(),
            Column::IRating => figure(row.irating.clone())
                .w_10()
                .flex()
                .justify_end()
                .into_any_element(),
            Column::Status => div()
                .w_8()
                .when(!row.status.is_empty(), |this| {
                    this.child(badge(
                        row.status.clone(),
                        palette.info,
                        palette.flag.light_text,
                    ))
                })
                .into_any_element(),
            Column::Gap => div()
                .w_12()
                .flex()
                .justify_end()
                .child(if row.laps_down.is_empty() {
                    figure(row.gap.clone()).into_any_element()
                } else {
                    badge(
                        row.laps_down.clone(),
                        palette.lapped,
                        palette.flag.dark_text,
                    )
                    .into_any_element()
                })
                .into_any_element(),
            Column::Interval => figure(row.interval.clone())
                .w_12()
                .flex()
                .justify_end()
                .into_any_element(),
            Column::LastLap => figure(row.last_lap.clone()).w_16().into_any_element(),
            Column::BestLap => figure(row.best_lap.clone()).w_16().into_any_element(),
            Column::Class => div()
                .w_12()
                .truncate()
                .text_color(class_colour)
                .child(row.class_name.clone())
                .into_any_element(),
        });
    }
    line.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_clock_is_local_time_and_can_be_hidden() {
        let mut snapshot = RaceSnapshot {
            local_clock: Some(13 * 3600 + 5 * 60 + 9),
            ..RaceSnapshot::default()
        };
        let env = PresentEnv::default();
        let view = StandingsWidget::present(&snapshot, &StandingsSettings::default(), &env);
        assert_eq!(view.clock.as_ref(), "13:05");
        let hidden = StandingsSettings {
            show_clock: false,
            ..StandingsSettings::default()
        };
        assert!(
            StandingsWidget::present(&snapshot, &hidden, &env)
                .clock
                .is_empty()
        );
        snapshot.local_clock = None;
        assert!(
            StandingsWidget::present(&snapshot, &StandingsSettings::default(), &env)
                .clock
                .is_empty()
        );
    }

    #[test]
    fn budget_keeps_leaders_and_the_player_neighbourhood() {
        let rows = select_rows(30, Some(20), 10, 2, 2);
        assert_eq!(rows.len(), 10);
        assert_eq!(&rows[..5], &[0, 1, 2, 3, 4]);
        assert_eq!(&rows[5..], &[18, 19, 20, 21, 22]);
    }

    #[test]
    fn small_fields_show_every_row() {
        assert_eq!(select_rows(5, Some(2), 10, 3, 3), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn player_at_the_end_is_clamped() {
        let rows = select_rows(20, Some(19), 6, 2, 3);
        assert_eq!(rows, vec![0, 1, 2, 17, 18, 19]);
    }

    proptest::proptest! {
        #[test]
        fn selection_respects_the_budget_and_keeps_the_player(
            count in 0usize..80,
            player in 0usize..80,
            budget in 3usize..64,
            ahead in 0usize..10,
            behind in 0usize..10,
        ) {
            let player = (player < count).then_some(player);
            let rows = select_rows(count, player, budget, ahead, behind);
            proptest::prop_assert!(rows.windows(2).all(|w| w[0] < w[1]));
            if count <= budget {
                proptest::prop_assert_eq!(rows.len(), count);
            }
            if let Some(p) = player {
                proptest::prop_assert!(rows.contains(&p));
            }
        }
    }
}
