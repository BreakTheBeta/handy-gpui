//! Where the overlay window goes. Pure geometry, shared by every platform that
//! places the window itself (macOS, X11); Wayland's layer shell only needs the
//! offsets. Mirrors `calculate_overlay_position` in `src-tauri/src/overlay.rs`.
//!
//! All rectangles are logical pixels in a y-down space (origin top-left), the
//! same space Tauri used. macOS converts to and from AppKit's y-up space at the
//! edges (see `macos.rs`).

use crate::settings::OverlayPosition;

/// Gap between the screen's top edge and the overlay.
#[cfg(target_os = "macos")]
pub const OVERLAY_TOP_OFFSET: f64 = 46.0;
#[cfg(not(target_os = "macos"))]
pub const OVERLAY_TOP_OFFSET: f64 = 4.0;

/// Gap between the screen's bottom edge (the Dock on macOS) and the overlay.
#[cfg(target_os = "macos")]
pub const OVERLAY_BOTTOM_OFFSET: f64 = 15.0;
#[cfg(not(target_os = "macos"))]
pub const OVERLAY_BOTTOM_OFFSET: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn contains(&self, (px, py): (f64, f64)) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }
}

/// One monitor: its full bounds and its work area (minus Dock/menu bar/panels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub frame: Rect,
    pub work_area: Rect,
    pub primary: bool,
}

/// The monitor holding the cursor, else the primary one, else the first.
pub fn monitor_with_cursor(monitors: &[Monitor], cursor: Option<(f64, f64)>) -> Option<Monitor> {
    cursor
        .and_then(|c| monitors.iter().find(|m| m.frame.contains(c)))
        .or_else(|| monitors.iter().find(|m| m.primary))
        .or_else(|| monitors.first())
        .copied()
}

/// Top-left corner of a `width`×`height` overlay on `monitor`.
///
/// Horizontally centred on the full monitor. Top sits `OVERLAY_TOP_OFFSET`
/// below the monitor's top edge. Bottom sits `OVERLAY_BOTTOM_OFFSET` above
/// the bottom edge: the work area's on macOS, so the overlay clears the Dock
/// (and drops to the screen edge when the Dock hides), and the full monitor's
/// elsewhere (work areas are unreliable on Linux; the offset clears panels).
pub fn overlay_origin(
    monitor: &Monitor,
    width: f64,
    height: f64,
    position: OverlayPosition,
) -> (f64, f64) {
    let frame = monitor.frame;
    let x = frame.x + (frame.width - width) / 2.0;
    let y = match position {
        OverlayPosition::Top => frame.y + OVERLAY_TOP_OFFSET,
        OverlayPosition::Bottom => {
            let bottom = if cfg!(target_os = "macos") {
                monitor.work_area.y + monitor.work_area.height
            } else {
                frame.y + frame.height
            };
            bottom - height - OVERLAY_BOTTOM_OFFSET
        }
    };
    (x, y)
}

/// Layer-shell margins (top, right, bottom, left) for an overlay anchored to
/// one edge. The compositor centres it horizontally.
pub fn layer_shell_margins(position: OverlayPosition) -> (f64, f64, f64, f64) {
    match position {
        OverlayPosition::Top => (OVERLAY_TOP_OFFSET, 0.0, 0.0, 0.0),
        OverlayPosition::Bottom => (0.0, 0.0, OVERLAY_BOTTOM_OFFSET, 0.0),
    }
}

/// Converts a y-down rect to AppKit's y-up space, given the primary screen's
/// height (AppKit's origin is the primary screen's bottom-left corner).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn flip_y(rect: Rect, primary_height: f64) -> Rect {
    Rect::new(
        rect.x,
        primary_height - rect.y - rect.height,
        rect.width,
        rect.height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(frame: Rect, work_area: Rect, primary: bool) -> Monitor {
        Monitor {
            frame,
            work_area,
            primary,
        }
    }

    const LEFT: Rect = Rect::new(0.0, 0.0, 1440.0, 900.0);
    const RIGHT: Rect = Rect::new(1440.0, -200.0, 2560.0, 1440.0);

    fn screens() -> Vec<Monitor> {
        vec![
            // Menu bar 25 on top, Dock 70 at the bottom.
            monitor(LEFT, Rect::new(0.0, 25.0, 1440.0, 805.0), true),
            monitor(RIGHT, RIGHT, false),
        ]
    }

    #[test]
    fn picks_the_monitor_under_the_cursor() {
        let m = monitor_with_cursor(&screens(), Some((2000.0, 100.0))).unwrap();
        assert_eq!(m.frame, RIGHT);
        let m = monitor_with_cursor(&screens(), Some((10.0, 10.0))).unwrap();
        assert_eq!(m.frame, LEFT);
    }

    #[test]
    fn falls_back_to_primary_then_first() {
        let m = monitor_with_cursor(&screens(), Some((-500.0, -500.0))).unwrap();
        assert!(m.primary);
        let m = monitor_with_cursor(&screens(), None).unwrap();
        assert!(m.primary);
        let no_primary = vec![monitor(RIGHT, RIGHT, false), monitor(LEFT, LEFT, false)];
        assert_eq!(monitor_with_cursor(&no_primary, None).unwrap().frame, RIGHT);
        assert!(monitor_with_cursor(&[], Some((0.0, 0.0))).is_none());
    }

    #[test]
    fn right_edge_is_exclusive() {
        let m = monitor_with_cursor(&screens(), Some((1440.0, 10.0))).unwrap();
        assert_eq!(m.frame, RIGHT);
    }

    #[test]
    fn centres_horizontally_on_the_monitor() {
        let m = screens()[1];
        let (x, _) = overlay_origin(&m, 266.0, 50.0, OverlayPosition::Top);
        assert_eq!(x, 1440.0 + (2560.0 - 266.0) / 2.0);
    }

    #[test]
    fn top_uses_the_monitor_edge_and_top_offset() {
        let m = screens()[1];
        let (_, y) = overlay_origin(&m, 400.0, 120.0, OverlayPosition::Top);
        assert_eq!(y, -200.0 + OVERLAY_TOP_OFFSET);
    }

    #[test]
    fn bottom_offset_from_the_right_edge() {
        let m = screens()[0];
        let (_, y) = overlay_origin(&m, 266.0, 50.0, OverlayPosition::Bottom);
        #[cfg(target_os = "macos")]
        assert_eq!(y, 25.0 + 805.0 - 50.0 - 15.0); // above the Dock
        #[cfg(not(target_os = "macos"))]
        assert_eq!(y, 900.0 - 50.0 - 40.0); // full monitor
    }

    #[test]
    fn layer_shell_margins_use_the_same_offsets() {
        assert_eq!(
            layer_shell_margins(OverlayPosition::Top),
            (OVERLAY_TOP_OFFSET, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            layer_shell_margins(OverlayPosition::Bottom),
            (0.0, 0.0, OVERLAY_BOTTOM_OFFSET, 0.0)
        );
    }

    #[test]
    fn flip_y_round_trips() {
        let r = Rect::new(10.0, 20.0, 266.0, 50.0);
        let flipped = flip_y(r, 900.0);
        assert_eq!(flipped.y, 900.0 - 20.0 - 50.0);
        assert_eq!(flip_y(flipped, 900.0), r);
    }
}
