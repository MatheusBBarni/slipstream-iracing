//! When a widget is shown (PLAT-02, PLAT-03).

use slipstream_config::{SessionKind, Visibility, VisibilityMode, WidgetInstance};
use slipstream_model::RaceSnapshot;
use slipstream_model::session::SessionType;
use slipstream_model::snapshot::Connection;

/// The session kind used by per-session toggles. Warmup counts as practice;
/// an unknown session type is never filtered out.
#[must_use]
pub fn session_kind(session: SessionType) -> Option<SessionKind> {
    Some(match session {
        SessionType::Race => SessionKind::Race,
        SessionType::LoneQualify => SessionKind::LoneQualify,
        SessionType::OpenQualify => SessionKind::OpenQualify,
        SessionType::Practice | SessionType::Warmup => SessionKind::Practice,
        SessionType::OfflineTesting => SessionKind::OfflineTesting,
        _ => return None,
    })
}

/// Whether a visibility rule shows a widget for this snapshot. Overlays are
/// hidden while no sim or replay is connected, in menus and loading screens.
/// With `hide_in_garage` off (General settings), "on track" widgets also
/// show in the garage.
#[must_use]
pub fn rule_allows(visibility: &Visibility, snapshot: &RaceSnapshot, hide_in_garage: bool) -> bool {
    if snapshot.connection == Connection::Waiting {
        return false;
    }
    let sim = snapshot.sim;
    let mode_ok = match visibility.mode {
        VisibilityMode::Always => true,
        VisibilityMode::OnTrack if sim.is_in_garage => !hide_in_garage,
        VisibilityMode::OnTrack => sim.is_on_track || sim.is_spectating,
        VisibilityMode::InGarage => sim.is_in_garage,
        VisibilityMode::Never => false,
    };
    let session_ok = session_kind(snapshot.session.session_type)
        .is_none_or(|kind| visibility.allows_session(kind));
    mode_ok && session_ok
}

/// Whether a placed widget shows: always in edit mode (when enabled), else by
/// its rule.
#[must_use]
pub fn is_visible(
    instance: &WidgetInstance,
    snapshot: &RaceSnapshot,
    editing: bool,
    hide_in_garage: bool,
) -> bool {
    instance.enabled && (editing || rule_allows(&instance.visibility, snapshot, hide_in_garage))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_config::{LogicalRect, MonitorKey, WidgetKind};

    fn instance(kind: WidgetKind) -> WidgetInstance {
        WidgetInstance::new(
            "w-1",
            kind,
            MonitorKey::new("m", 1920, 1080),
            LogicalRect::new(0.0, 0.0, 100.0, 100.0),
        )
    }

    fn on_track() -> RaceSnapshot {
        let mut snapshot = RaceSnapshot {
            connection: Connection::Live,
            ..RaceSnapshot::default()
        };
        snapshot.sim.is_on_track = true;
        snapshot.session.session_type = SessionType::Race;
        snapshot
    }

    #[test]
    fn hidden_without_a_sim_and_in_the_garage_by_default() {
        let relative = instance(WidgetKind::Relative);
        assert!(!is_visible(
            &relative,
            &RaceSnapshot::default(),
            false,
            true
        ));
        assert!(is_visible(&relative, &on_track(), false, true));
        let mut garage = on_track();
        garage.sim.is_in_garage = true;
        assert!(!is_visible(&relative, &garage, false, true));
        assert!(is_visible(&relative, &garage, false, false));
        assert!(is_visible(
            &instance(WidgetKind::GarageCover),
            &garage,
            false,
            true
        ));
    }

    #[test]
    fn per_session_toggles_and_edit_mode() {
        let mut relative = instance(WidgetKind::Relative);
        relative.visibility.race = false;
        assert!(!is_visible(&relative, &on_track(), false, true));
        assert!(is_visible(&relative, &on_track(), true, true));
        relative.enabled = false;
        assert!(!is_visible(&relative, &on_track(), true, true));
    }
}
