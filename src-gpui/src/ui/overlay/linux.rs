//! X11 monitor and cursor lookup for placing the overlay. GPUI exposes one
//! display per X screen (spanning every monitor), so per-monitor bounds come
//! from RandR on a private connection (never GPUI's or GDK's).

use x11rb::connection::Connection as _;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;

use super::placement::{Monitor, Rect};

/// Monitors and the cursor in physical root-window pixels.
pub struct X11Layout {
    pub monitors: Vec<Monitor>,
    pub cursor: Option<(f64, f64)>,
    /// The X screen's size, to derive GPUI's scale factor.
    pub screen: (f64, f64),
}

pub fn layout() -> Option<X11Layout> {
    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let screen = conn.setup().roots.get(screen_num)?;
    let root = screen.root;
    let screen_size = (
        screen.width_in_pixels as f64,
        screen.height_in_pixels as f64,
    );
    let monitors = conn
        .randr_get_monitors(root, true)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|reply| {
            reply
                .monitors
                .iter()
                .map(|m| {
                    let r = Rect::new(m.x as f64, m.y as f64, m.width as f64, m.height as f64);
                    Monitor {
                        frame: r,
                        work_area: r,
                        primary: m.primary,
                    }
                })
                .collect::<Vec<_>>()
        })
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| {
            let r = Rect::new(0.0, 0.0, screen_size.0, screen_size.1);
            vec![Monitor {
                frame: r,
                work_area: r,
                primary: true,
            }]
        });
    let cursor = conn
        .query_pointer(root)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|p| (p.root_x as f64, p.root_y as f64));
    Some(X11Layout {
        monitors,
        cursor,
        screen: screen_size,
    })
}
