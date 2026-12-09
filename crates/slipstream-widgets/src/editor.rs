//! Layout editor geometry (EDIT-01, EDIT-02, EDIT-07). Pure functions over
//! [`LogicalRect`]s in a monitor's logical pixels, so the edit-mode canvas
//! only routes pointer and keyboard input here and draws the result.

use slipstream_config::LogicalRect;

/// Grid size for snapping (EDIT-02).
pub const GRID: f64 = 8.0;
/// Distance within which an edge snaps to a target.
pub const SNAP_DISTANCE: f64 = 6.0;
/// Smallest widget size while resizing.
pub const MIN_SIZE: f64 = 24.0;
/// Arrow-key nudge, and with Shift (EDIT-01).
pub const NUDGE: f64 = 1.0;
pub const NUDGE_LARGE: f64 = 10.0;

/// Orientation of a snap guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAxis {
    /// A vertical line at `x = position`.
    Vertical,
    /// A horizontal line at `y = position`.
    Horizontal,
}

/// What a guide snapped to, for its drawing style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideKind {
    ScreenEdge,
    ScreenCentre,
    Widget,
}

/// A visible snap guide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub axis: GuideAxis,
    pub position: f64,
    pub kind: GuideKind,
}

/// The result of snapping a move.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapped {
    pub rect: LogicalRect,
    pub guides: Vec<Guide>,
}

fn targets(
    others: &[LogicalRect],
    extent: f64,
    edges: impl Fn(&LogicalRect) -> [f64; 3],
) -> Vec<(f64, GuideKind)> {
    let mut targets = vec![
        (0.0, GuideKind::ScreenEdge),
        (extent, GuideKind::ScreenEdge),
        (extent / 2.0, GuideKind::ScreenCentre),
    ];
    for other in others {
        for edge in edges(other) {
            targets.push((edge, GuideKind::Widget));
        }
    }
    targets
}

/// Best offset that brings one of `edges` onto a target within
/// [`SNAP_DISTANCE`].
fn best_offset(edges: [f64; 3], targets: &[(f64, GuideKind)]) -> Option<(f64, f64, GuideKind)> {
    let mut best: Option<(f64, f64, GuideKind)> = None;
    for edge in edges {
        for (target, kind) in targets {
            let offset = target - edge;
            if offset.abs() <= SNAP_DISTANCE && best.is_none_or(|(b, _, _)| offset.abs() < b.abs())
            {
                best = Some((offset, *target, *kind));
            }
        }
    }
    best
}

fn snap_to_grid(value: f64) -> f64 {
    (value / GRID).round() * GRID
}

/// Snaps a dragged rectangle (EDIT-02): its left/centre/right and
/// top/centre/bottom edges snap to the screen edges and centre lines and to
/// other widgets' edges, with guides; otherwise its origin snaps to the 8 px
/// grid. With `enabled` false (Alt held) the rectangle moves freely.
#[must_use]
pub fn snap_move(
    rect: LogicalRect,
    others: &[LogicalRect],
    screen: (f64, f64),
    enabled: bool,
) -> Snapped {
    if !enabled {
        return Snapped {
            rect,
            guides: Vec::new(),
        };
    }
    let x_edges = |r: &LogicalRect| [r.x, r.x + r.width / 2.0, r.x + r.width];
    let y_edges = |r: &LogicalRect| [r.y, r.y + r.height / 2.0, r.y + r.height];
    let mut out = rect;
    let mut guides = Vec::new();

    match best_offset(x_edges(&rect), &targets(others, screen.0, x_edges)) {
        Some((offset, position, kind)) => {
            out.x += offset;
            guides.push(Guide {
                axis: GuideAxis::Vertical,
                position,
                kind,
            });
        }
        None => out.x = snap_to_grid(rect.x),
    }
    match best_offset(y_edges(&rect), &targets(others, screen.1, y_edges)) {
        Some((offset, position, kind)) => {
            out.y += offset;
            guides.push(Guide {
                axis: GuideAxis::Horizontal,
                position,
                kind,
            });
        }
        None => out.y = snap_to_grid(rect.y),
    }
    Snapped { rect: out, guides }
}

/// A resize handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Handle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    fn moves(self) -> (bool, bool, bool, bool) {
        // (left, right, top, bottom)
        match self {
            Self::Left => (true, false, false, false),
            Self::Right => (false, true, false, false),
            Self::Top => (false, false, true, false),
            Self::Bottom => (false, false, false, true),
            Self::TopLeft => (true, false, true, false),
            Self::TopRight => (false, true, true, false),
            Self::BottomLeft => (true, false, false, true),
            Self::BottomRight => (false, true, false, true),
        }
    }
}

/// Resizes `rect` by dragging `handle` by `(dx, dy)`, keeping at least
/// [`MIN_SIZE`] and snapping the moved edges to the grid when `snap` is on.
#[must_use]
pub fn resize(rect: LogicalRect, handle: Handle, dx: f64, dy: f64, snap: bool) -> LogicalRect {
    let (left, right, top, bottom) = handle.moves();
    let grid = |v: f64| if snap { snap_to_grid(v) } else { v };
    let (mut x0, mut x1) = (rect.x, rect.x + rect.width);
    let (mut y0, mut y1) = (rect.y, rect.y + rect.height);
    if left {
        x0 = grid(x0 + dx).min(x1 - MIN_SIZE);
    }
    if right {
        x1 = grid(x1 + dx).max(x0 + MIN_SIZE);
    }
    if top {
        y0 = grid(y0 + dy).min(y1 - MIN_SIZE);
    }
    if bottom {
        y1 = grid(y1 + dy).max(y0 + MIN_SIZE);
    }
    LogicalRect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Moves a rectangle by an arrow-key nudge (EDIT-01).
#[must_use]
pub fn nudge(rect: LogicalRect, dx: f64, dy: f64) -> LogicalRect {
    LogicalRect::new(rect.x + dx, rect.y + dy, rect.width, rect.height)
}

/// Alignment of a multi-selection (EDIT-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
    Top,
    Bottom,
    CentreHorizontal,
    CentreVertical,
}

/// Aligns every rectangle to the selection's bounding box.
#[must_use]
pub fn align(rects: &[LogicalRect], how: Align) -> Vec<LogicalRect> {
    let Some(bounds) = bounding_box(rects) else {
        return Vec::new();
    };
    rects
        .iter()
        .map(|r| {
            let mut r = *r;
            match how {
                Align::Left => r.x = bounds.x,
                Align::Right => r.x = bounds.x + bounds.width - r.width,
                Align::Top => r.y = bounds.y,
                Align::Bottom => r.y = bounds.y + bounds.height - r.height,
                Align::CentreHorizontal => r.x = bounds.x + (bounds.width - r.width) / 2.0,
                Align::CentreVertical => r.y = bounds.y + (bounds.height - r.height) / 2.0,
            }
            r
        })
        .collect()
}

/// Distribution axis (EDIT-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Spaces rectangles evenly between the first and last along `axis`,
/// keeping their order. Fewer than three are returned unchanged.
#[must_use]
pub fn distribute(rects: &[LogicalRect], axis: Axis) -> Vec<LogicalRect> {
    if rects.len() < 3 {
        return rects.to_vec();
    }
    let start = |r: &LogicalRect| match axis {
        Axis::Horizontal => r.x,
        Axis::Vertical => r.y,
    };
    let length = |r: &LogicalRect| match axis {
        Axis::Horizontal => r.width,
        Axis::Vertical => r.height,
    };
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by(|a, b| start(&rects[*a]).total_cmp(&start(&rects[*b])));
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else {
        return rects.to_vec();
    };
    let begin = start(&rects[first]);
    let end = start(&rects[last]) + length(&rects[last]);
    let total: f64 = rects.iter().map(length).sum();
    let gap = (end - begin - total) / (rects.len() - 1) as f64;
    let mut out = rects.to_vec();
    let mut cursor = begin;
    for ix in order {
        match axis {
            Axis::Horizontal => out[ix].x = cursor,
            Axis::Vertical => out[ix].y = cursor,
        }
        cursor += length(&rects[ix]) + gap;
    }
    out
}

/// Smallest rectangle containing all of `rects`.
#[must_use]
pub fn bounding_box(rects: &[LogicalRect]) -> Option<LogicalRect> {
    let first = rects.first()?;
    let (mut x0, mut y0) = (first.x, first.y);
    let (mut x1, mut y1) = (first.x + first.width, first.y + first.height);
    for r in rects {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.width);
        y1 = y1.max(r.y + r.height);
    }
    Some(LogicalRect::new(x0, y0, x1 - x0, y1 - y0))
}

/// True when the point is inside the rectangle.
#[must_use]
pub fn contains(rect: &LogicalRect, x: f64, y: f64) -> bool {
    x >= rect.x && x <= rect.x + rect.width && y >= rect.y && y <= rect.y + rect.height
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f64, f64) = (1920.0, 1080.0);

    #[test]
    fn snaps_to_screen_centre_with_a_guide() {
        let rect = LogicalRect::new(905.0, 301.0, 100.0, 50.0);
        let snapped = snap_move(rect, &[], SCREEN, true);
        // Centre 955 is 5 px from 960.
        assert!((snapped.rect.x - 910.0).abs() < 1e-9);
        assert!(
            snapped
                .guides
                .iter()
                .any(|g| g.kind == GuideKind::ScreenCentre)
        );
        // No y target nearby: grid.
        assert!((snapped.rect.y - 304.0).abs() < 1e-9);
    }

    #[test]
    fn snaps_to_other_widgets_and_alt_disables() {
        let other = LogicalRect::new(400.0, 400.0, 200.0, 100.0);
        let rect = LogicalRect::new(603.0, 397.0, 100.0, 50.0);
        let snapped = snap_move(rect, &[other], SCREEN, true);
        assert!((snapped.rect.x - 600.0).abs() < 1e-9);
        assert!((snapped.rect.y - 400.0).abs() < 1e-9);
        assert_eq!(snap_move(rect, &[other], SCREEN, false).rect, rect);
    }

    #[test]
    fn resize_respects_minimum_size() {
        let rect = LogicalRect::new(100.0, 100.0, 100.0, 100.0);
        let shrunk = resize(rect, Handle::BottomRight, -500.0, -500.0, false);
        assert!((shrunk.width - MIN_SIZE).abs() < 1e-9);
        assert!((shrunk.height - MIN_SIZE).abs() < 1e-9);
        let grown = resize(rect, Handle::TopLeft, -13.0, -3.0, true);
        assert!((grown.x - 88.0).abs() < 1e-9);
        assert!((grown.x + grown.width - 200.0).abs() < 1e-9);
    }

    #[test]
    fn align_and_distribute() {
        let rects = [
            LogicalRect::new(10.0, 0.0, 10.0, 10.0),
            LogicalRect::new(50.0, 20.0, 20.0, 10.0),
            LogicalRect::new(200.0, 40.0, 10.0, 10.0),
        ];
        let left = align(&rects, Align::Left);
        assert!(left.iter().all(|r| (r.x - 10.0).abs() < 1e-9));
        let spread = distribute(&rects, Axis::Horizontal);
        let gap1 = spread[1].x - (spread[0].x + spread[0].width);
        let gap2 = spread[2].x - (spread[1].x + spread[1].width);
        assert!((gap1 - gap2).abs() < 1e-9);
        assert!((spread[2].x - 200.0).abs() < 1e-9);
    }

    proptest::proptest! {
        #[test]
        fn snapping_moves_at_most_half_a_grid_or_the_snap_distance(
            x in 0.0f64..1800.0, y in 0.0f64..1000.0,
        ) {
            let rect = LogicalRect::new(x, y, 120.0, 60.0);
            let snapped = snap_move(rect, &[], SCREEN, true).rect;
            let limit = (GRID / 2.0).max(SNAP_DISTANCE) + 1e-9;
            proptest::prop_assert!((snapped.x - x).abs() <= limit);
            proptest::prop_assert!((snapped.y - y).abs() <= limit);
        }
    }
}
