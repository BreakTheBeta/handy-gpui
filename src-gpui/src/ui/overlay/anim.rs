//! Tiny frame-driven tweens standing in for the CSS transitions and keyframes
//! of `RecordingOverlay.css`. The view samples them in `render` and asks for
//! another frame while any of them is still moving.

use std::time::{Duration, Instant};

/// CSS `cubic-bezier(x1, y1, x2, y2)`.
#[derive(Clone, Copy, Debug)]
pub struct Ease(f32, f32, f32, f32);

/// `cubic-bezier(0.22, 1, 0.36, 1)`: the card's width/radius morph and pop.
pub const MORPH: Ease = Ease(0.22, 1.0, 0.36, 1.0);
/// CSS `ease`.
pub const EASE: Ease = Ease(0.25, 0.1, 0.25, 1.0);
/// CSS `ease-out`.
pub const EASE_OUT: Ease = Ease(0.0, 0.0, 0.58, 1.0);
/// CSS `ease-in-out`.
pub const EASE_IN_OUT: Ease = Ease(0.42, 0.0, 0.58, 1.0);

impl Ease {
    /// Progress (0..=1) at time fraction `t` (0..=1).
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        let Ease(x1, y1, x2, y2) = self;
        let bez = |a: f32, b: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
        };
        let dbez = |a: f32, b: f32, s: f32| {
            let u = 1.0 - s;
            3.0 * u * u * a + 6.0 * u * s * (b - a) + 3.0 * s * s * (1.0 - b)
        };
        // Solve x(s) = t: Newton, falling back to bisection.
        let mut s = t;
        for _ in 0..8 {
            let err = bez(x1, x2, s) - t;
            if err.abs() < 1e-5 {
                return bez(y1, y2, s);
            }
            let d = dbez(x1, x2, s);
            if d.abs() < 1e-6 {
                break;
            }
            s = (s - err / d).clamp(0.0, 1.0);
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        s = t;
        for _ in 0..30 {
            let x = bez(x1, x2, s);
            if (x - t).abs() < 1e-5 {
                break;
            }
            if x < t {
                lo = s;
            } else {
                hi = s;
            }
            s = (lo + hi) / 2.0;
        }
        bez(y1, y2, s)
    }
}

/// A value that eases from where it is to a new target, like a CSS transition.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    delay: Duration,
    ease: Ease,
}

impl Tween {
    pub fn new(value: f32, duration: Duration, ease: Ease) -> Self {
        Self {
            from: value,
            to: value,
            start: Instant::now(),
            duration,
            delay: Duration::ZERO,
            ease,
        }
    }

    pub fn value(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed <= self.delay {
            return self.from;
        }
        let t = if self.duration.is_zero() {
            1.0
        } else {
            (elapsed - self.delay).as_secs_f32() / self.duration.as_secs_f32()
        };
        self.from + (self.to - self.from) * self.ease.at(t)
    }

    #[cfg(test)]
    pub fn is_animating(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) < self.delay + self.duration
            && self.from != self.to
    }

    /// Retarget from the current value. A no-op if already heading there.
    pub fn set(&mut self, to: f32, now: Instant) {
        if self.to == to {
            return;
        }
        self.from = self.value(now);
        self.to = to;
        self.start = now;
    }

    /// Retarget with a different duration (e.g. leaving vs entering).
    pub fn set_with(&mut self, to: f32, duration: Duration, ease: Ease, now: Instant) {
        if self.to == to {
            return;
        }
        self.from = self.value(now);
        self.to = to;
        self.start = now;
        self.duration = duration;
        self.ease = ease;
    }

    /// Jump straight to `value` with no transition.
    pub fn snap(&mut self, value: f32) {
        self.from = value;
        self.to = value;
    }

    /// Restart from `from` towards `to` (a CSS keyframe animation on mount).
    pub fn play(&mut self, from: f32, to: f32, now: Instant) {
        self.from = from;
        self.to = to;
        self.start = now;
    }
}

/// Phase (0..1) of an infinite CSS animation of `period`, `delay` after `epoch`.
pub fn loop_phase(epoch: Instant, now: Instant, period: Duration, delay: Duration) -> f32 {
    let t = now.saturating_duration_since(epoch);
    if t < delay {
        return 0.0;
    }
    let p = period.as_secs_f32();
    ((t - delay).as_secs_f32() % p) / p
}

/// Linear interpolation of keyframes given as (offset, value) pairs, each
/// segment shaped by `ease` (CSS applies the timing function per segment).
pub fn keyframes(phase: f32, frames: &[(f32, f32)], ease: Ease) -> f32 {
    let Some(first) = frames.first() else {
        return 0.0;
    };
    if phase <= first.0 {
        return first.1;
    }
    for pair in frames.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if phase <= b.0 {
            let t = (phase - a.0) / (b.0 - a.0).max(f32::EPSILON);
            return a.1 + (b.1 - a.1) * ease.at(t);
        }
    }
    frames.last().map_or(0.0, |f| f.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_endpoints_and_monotonic() {
        for e in [MORPH, EASE, EASE_OUT, EASE_IN_OUT] {
            assert_eq!(e.at(0.0), 0.0);
            assert_eq!(e.at(1.0), 1.0);
            let mut prev = 0.0;
            for i in 1..100 {
                let v = e.at(i as f32 / 100.0);
                assert!(v >= prev - 1e-4, "{e:?} not monotonic at {i}");
                prev = v;
            }
        }
        // Symmetric curve passes through the middle.
        assert!((EASE_IN_OUT.at(0.5) - 0.5).abs() < 1e-3);
        // The morph curve is front-loaded.
        assert!(MORPH.at(0.3) > 0.7);
    }

    #[test]
    fn tween_retargets_from_current_value() {
        let now = Instant::now();
        let mut t = Tween::new(0.0, Duration::from_millis(100), EASE);
        t.set(10.0, now);
        assert_eq!(t.value(now), 0.0);
        assert_eq!(t.value(now + Duration::from_millis(200)), 10.0);
        assert!(t.is_animating(now + Duration::from_millis(50)));
        assert!(!t.is_animating(now + Duration::from_millis(150)));
        let mid = now + Duration::from_millis(50);
        let v = t.value(mid);
        t.set(0.0, mid);
        assert_eq!(t.value(mid), v);
    }

    #[test]
    fn keyframes_interpolate() {
        let f = [(0.0, 1.0), (0.5, 3.0), (1.0, 1.0)];
        assert_eq!(keyframes(0.0, &f, EASE_IN_OUT), 1.0);
        assert!((keyframes(0.5, &f, EASE_IN_OUT) - 3.0).abs() < 1e-4);
        assert!((keyframes(0.25, &f, EASE_IN_OUT) - 2.0).abs() < 1e-3);
        assert_eq!(keyframes(1.0, &f, EASE_IN_OUT), 1.0);
    }

    #[test]
    fn loop_phase_honours_delay() {
        let epoch = Instant::now();
        let p = Duration::from_millis(900);
        let d = Duration::from_millis(300);
        assert_eq!(
            loop_phase(epoch, epoch + Duration::from_millis(100), p, d),
            0.0
        );
        let v = loop_phase(epoch, epoch + Duration::from_millis(750), p, d);
        assert!((v - 0.5).abs() < 1e-3);
    }
}
