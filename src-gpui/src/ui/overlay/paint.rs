//! The overlay's small vector glyphs, drawn with paths so they need no assets:
//! the spinner (`.sspinner`), the cancel cross (`.sx svg`) and the notice badge
//! (`NoticeBadgeIcon.tsx`).

use gpui::{
    canvas, point, px, Bounds, Hsla, IntoElement, LineCap, PathBuilder, PathStyle, Pixels,
    StrokeOptions, Styled as _, Window,
};

fn stroke(width: f32, cap: LineCap) -> PathBuilder {
    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: cap,
        ..Default::default()
    }))
}

fn paint(window: &mut Window, builder: PathBuilder, color: Hsla) {
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// Point on a circle; angle in degrees, 0 = right, clockwise (y-down).
fn on_circle(cx: f32, cy: f32, r: f32, deg: f32) -> gpui::Point<Pixels> {
    let rad = deg.to_radians();
    point(px(cx + r * rad.cos()), px(cy + r * rad.sin()))
}

fn arc(builder: &mut PathBuilder, cx: f32, cy: f32, r: f32, from: f32, sweep: f32) {
    builder.move_to(on_circle(cx, cy, r, from));
    builder.arc_to(
        point(px(r), px(r)),
        px(0.0),
        sweep > 180.0,
        true,
        on_circle(cx, cy, r, from + sweep),
    );
}

/// A `size` ring with a `border` track in `track` and its top quarter in
/// `accent`, turned `angle` degrees: CSS `border-top-color` + `rotate`.
pub fn spinner(size: f32, border: f32, track: Hsla, accent: Hsla, angle: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let c = bounds.center();
            let (cx, cy) = (c.x.as_f32(), c.y.as_f32());
            let r = (size - border) / 2.0;
            let mut ring = stroke(border, LineCap::Butt);
            arc(&mut ring, cx, cy, r, 0.0, 180.0);
            arc(&mut ring, cx, cy, r, 180.0, 180.0);
            paint(window, ring, track);
            // The top border spans the 90° between the diagonal joins.
            let mut top = stroke(border, LineCap::Butt);
            arc(&mut top, cx, cy, r, 225.0 + angle, 90.0);
            paint(window, top, accent);
        },
    )
    .size(px(size))
    .flex_none()
}

/// The cancel button's cross: `M4 4 L12 12 M12 4 L4 12` in a 16 box, drawn at
/// `size` with a round-capped 1.6 stroke.
pub fn cross(size: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let o = bounds.origin;
            let s = size / 16.0;
            let p = |x: f32, y: f32| point(o.x + px(x * s), o.y + px(y * s));
            let mut b = stroke(1.6 * s, LineCap::Round);
            b.move_to(p(4.0, 4.0));
            b.line_to(p(12.0, 12.0));
            b.move_to(p(12.0, 4.0));
            b.line_to(p(4.0, 12.0));
            paint(window, b, color);
        },
    )
    .size(px(size))
    .flex_none()
}

/// `NoticeBadgeIcon`: a filled circle in `color` with an exclamation mark in
/// `ink` (the background colour).
pub fn notice_badge(size: f32, color: Hsla, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let o = bounds.origin;
            let s = size / 16.0;
            let p = |x: f32, y: f32| point(o.x + px(x * s), o.y + px(y * s));
            let mut disc = PathBuilder::fill();
            arc(
                &mut disc,
                (o.x + px(8.0 * s)).as_f32(),
                (o.y + px(8.0 * s)).as_f32(),
                8.0 * s,
                0.0,
                180.0,
            );
            disc.arc_to(
                point(px(8.0 * s), px(8.0 * s)),
                px(0.0),
                false,
                true,
                p(16.0, 8.0),
            );
            disc.close();
            paint(window, disc, color);

            let mut bar = stroke(2.0 * s, LineCap::Round);
            bar.move_to(p(8.0, 4.0));
            bar.line_to(p(8.0, 8.6));
            paint(window, bar, ink);

            let mut dot = stroke(2.2 * s, LineCap::Round);
            dot.move_to(p(8.0, 11.8));
            dot.line_to(p(8.0, 11.81));
            paint(window, dot, ink);
        },
    )
    .size(px(size))
    .flex_none()
}
