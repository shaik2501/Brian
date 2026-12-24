//! The liquid bubble: while the talk key is held, and all the time hands-free listening is on, the star melts
//! into a soft round blob that ripples with the microphone level. The whole shape is one closed outline described as radius by angle, so the morph is a true
//! shape interpolation (no cross-fade) and the outline can never cross itself.
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;
use tiny_skia::{Path, PathBuilder};

/// Samples of the outline (uniform in angle).
pub const N: usize = 144;
/// Star used by the idle logo (see `bubble::render`): tip radius and valley control.
const STAR_R: f32 = 69.6;
const STAR_Q: f32 = 0.16;
/// Radius of the resting blob, in logical px.
pub const BLOB_R: f32 = 47.0;
/// How uneven the outline is in silence (so it never reads as a plain circle), and what speech adds to it.
const QUIET_AMP: f32 = 4.3;
const SPEECH_AMP: f32 = 9.5;
/// The one uneven shape that stands still with Windows animations off.
const STILL_AMP: f32 = 3.6;
/// Hard limits of the outline. The window half size is 95, the shadow reaches 15 px beyond the outline.
pub const MIN_R: f32 = 24.0;
pub const MAX_R: f32 = 78.0;
/// The clock of the waves starts again after this long. Every rate below is a whole number of hundredths of a
/// radian per second, so all the waves come round together and nothing jumps (listening can last for hours).
const CLOCK_WRAP: f32 = 200.0 * PI;
/// Spring settings: key down ~300 ms with a 5 % overshoot, key up ~380 ms with a smaller one.
const ZETA: f32 = 0.68;
const OMEGA_IN: f32 = 18.0;
const OMEGA_OUT: f32 = 15.0;

// ---- the star as radius by angle ----

const TABLE: usize = 720;

fn star_table() -> &'static Vec<f32> {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        let path = crate::bubble::star_path(STAR_R, STAR_Q, 90.0);
        // flatten
        let mut pts: Vec<(f32, f32)> = Vec::new();
        let mut cur = (0.0f32, 0.0f32);
        use tiny_skia::PathSegment as S;
        for seg in path.segments() {
            match seg {
                S::MoveTo(p) => {
                    cur = (p.x, p.y);
                    pts.push(cur);
                }
                S::LineTo(p) => {
                    cur = (p.x, p.y);
                    pts.push(cur);
                }
                S::QuadTo(c, p) => {
                    let a = cur;
                    for i in 1..=24 {
                        let t = i as f32 / 24.0;
                        let m = 1.0 - t;
                        pts.push((m * m * a.0 + 2.0 * m * t * c.x + t * t * p.x, m * m * a.1 + 2.0 * m * t * c.y + t * t * p.y));
                    }
                    cur = (p.x, p.y);
                }
                S::CubicTo(c1, c2, p) => {
                    let a = cur;
                    for i in 1..=24 {
                        let t = i as f32 / 24.0;
                        let m = 1.0 - t;
                        let (b0, b1, b2, b3) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
                        pts.push((b0 * a.0 + b1 * c1.x + b2 * c2.x + b3 * p.x, b0 * a.1 + b1 * c1.y + b2 * c2.y + b3 * p.y));
                    }
                    cur = (p.x, p.y);
                }
                S::Close => {}
            }
        }
        let n = pts.len();
        (0..TABLE)
            .map(|i| {
                let th = i as f32 / TABLE as f32 * TAU - PI;
                let (dx, dy) = (th.cos(), th.sin());
                let mut best = 0.0f32;
                for k in 0..n {
                    let (a, b) = (pts[k], pts[(k + 1) % n]);
                    // ray (0,0)+t(dx,dy) against segment a..b
                    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                    let den = dx * ey - dy * ex;
                    if den.abs() < 1e-9 {
                        continue;
                    }
                    let t = (a.0 * ey - a.1 * ex) / den;
                    let s = (a.0 * dy - a.1 * dx) / den;
                    if t > 0.0 && (0.0..=1.0).contains(&s) && t > best {
                        best = t;
                    }
                }
                best.max(MIN_R)
            })
            .collect()
    })
}

/// Radius of the idle star at `theta` (screen angle, radians), the star turned by `rot` radians.
pub fn star_radius(theta: f32, rot: f32) -> f32 {
    let tb = star_table();
    let x = ((theta - rot + PI).rem_euclid(TAU)) / TAU * TABLE as f32;
    let i = x.floor() as usize % TABLE;
    let f = x - x.floor();
    tb[i] * (1.0 - f) + tb[(i + 1) % TABLE] * f
}

// ---- level smoothing ----

/// One-pole smoother: fast attack (about 60 ms), slow release (about 250 ms).
#[derive(Clone, Copy, Debug, Default)]
pub struct Smoother {
    pub v: f32,
}

pub const ATTACK_S: f32 = 0.06;
pub const RELEASE_S: f32 = 0.25;

impl Smoother {
    pub fn step(&mut self, dt: f32, target: f32) -> f32 {
        let target = if target.is_finite() { target.clamp(0.0, 1.0) } else { 0.0 };
        let tau = if target > self.v { ATTACK_S } else { RELEASE_S };
        self.v += (target - self.v) * (1.0 - (-dt.max(0.0) / tau).exp());
        self.v
    }
}

// ---- the liquid ----

#[derive(Clone, Debug)]
pub struct Liquid {
    /// 0 = star, 1 = blob (overshoots a little either way)
    pub m: f32,
    v: f32,
    /// own clock for the waves, only runs while the shape is active
    pub clock: f32,
    pub lvl: Smoother,
    /// the waves and the highlight turned by this many radians (they turn slowly during a job)
    pub turn: f32,
}

impl Default for Liquid {
    fn default() -> Self {
        Self::new()
    }
}

/// What the renderer needs for one frame.
#[derive(Clone, Debug)]
pub struct Shape {
    pub radii: Vec<f32>,
    pub m: f32,
    pub clock: f32,
    pub turn: f32,
    /// slight movement of the face with the liquid, logical px
    pub face: (f32, f32),
}

impl Liquid {
    pub fn new() -> Self {
        Liquid { m: 0.0, v: 0.0, clock: 0.0, lvl: Smoother::default(), turn: 0.0 }
    }

    /// Anything to draw other than the plain star?
    pub fn active(&self) -> bool {
        self.m.abs() > 0.0004 || self.v.abs() > 0.004
    }

    /// Still on the way from star to blob or back?
    pub fn melting(&self, want: bool) -> bool {
        (self.m - if want { 1.0 } else { 0.0 }).abs() > 0.02 || self.v.abs() > 0.15
    }

    /// Advance by `dt` seconds. `want` is "show the blob" (talk key held, or listening), `level` the mic level (0..1).
    pub fn step(&mut self, dt: f32, want: bool, level: f32, reduce: bool) {
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.lvl.step(dt, if want { level } else { 0.0 });
        let target = if want { 1.0 } else { 0.0 };
        if reduce {
            // a still round shape, no spring and no waves
            self.m = target;
            self.v = 0.0;
            return;
        }
        let w = if want { OMEGA_IN } else { OMEGA_OUT };
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(0.004);
            left -= h;
            let a = w * w * (target - self.m) - 2.0 * ZETA * w * self.v;
            self.v += a * h;
            self.m += self.v * h;
        }
        if !want && self.m.abs() < 0.0004 && self.v.abs() < 0.004 {
            self.m = 0.0;
            self.v = 0.0;
        }
        if self.active() {
            self.clock += dt;
            if self.clock >= CLOCK_WRAP {
                self.clock -= CLOCK_WRAP;
            }
        }
    }

    /// Radius by angle for the sample angles `-PI + i*TAU/N`, with the star turned by `rot` radians.
    pub fn shape(&self, rot: f32, reduce: bool) -> Shape {
        let lvl = self.lvl.v.clamp(0.0, 1.0);
        let t = self.clock;
        // loud speech counts for more than quiet speech
        let loud = 1.0 - (-3.2 * lvl).exp();
        let m = self.m.clamp(-0.3, 1.3);
        let ripple_gate = smooth01(m);
        // four slow waves of different frequency, speed and phase; the envelopes drift at unrelated rates
        const W: [(f32, f32, f32, f32, f32); 4] = [
            // mode, angular speed, phase, weight, envelope rate
            (2.0, 0.71, 0.30, 1.00, 0.23),
            (3.0, -1.07, 1.70, 0.85, 0.31),
            (4.0, 1.63, 4.10, 0.38, 0.17),
            (5.0, -0.93, 2.60, 0.28, 0.41),
        ];
        let amp = if reduce { STILL_AMP } else { QUIET_AMP + SPEECH_AMP * loud };
        // with animations off the waves are those of one fixed moment
        let (t_wave, turn) = if reduce { (2.0, 0.0) } else { (t, self.turn) };
        let breathe = if reduce { 0.0 } else { 1.0 * (1.15 * t).sin() * (1.0 - 0.5 * loud) };
        let base = if reduce { BLOB_R * (1.0 + 0.05 * lvl) } else { BLOB_R + breathe };
        let tip_max = star_table().iter().cloned().fold(0.0, f32::max);
        let mut radii = Vec::with_capacity(N);
        let (mut fx, mut fy) = (0.0f32, 0.0f32);
        // overshoot is a slight size change of the whole blob (key down) or slightly sharper tips (key up),
        // never a residue of the star that would square the blob off
        let grow = if m > 1.0 { 1.0 + 0.5 * (m - 1.0) } else { 1.0 };
        for i in 0..N {
            let th = i as f32 / N as f32 * TAU - PI;
            let mut rip = 0.0;
            for (k, sp, ph, wt, er) in W {
                let env = 0.86 + 0.14 * (er * t_wave + ph * 1.7).sin();
                rip += wt * env * (k * (th - turn) + sp * t_wave + ph).sin();
            }
            // a finer ripple that only shows up in loud speech
            rip += 0.14 * loud * (7.0 * (th - turn) - 2.1 * t_wave + 0.9).sin();
            let blob = ((base + amp * 0.42 * rip * ripple_gate) * grow).clamp(MIN_R, MAX_R);
            let star = star_radius(th, rot);
            // the tips melt a little ahead of the valleys
            let tip = ((star - 30.0) / (tip_max - 30.0)).clamp(0.0, 1.0);
            let e = if m >= 1.0 {
                1.0
            } else if m >= 0.0 {
                1.0 - (1.0 - m).powf(1.0 + 0.55 * tip)
            } else {
                m * 0.6
            };
            radii.push((star + (blob - star) * e).clamp(MIN_R, MAX_R));
        }
        // halfway through the melt the tips and valleys are rounded off, so there are no corners on the way
        let soft = (4.0 * m.clamp(0.0, 1.0) * (1.0 - m.clamp(0.0, 1.0))).clamp(0.0, 1.0);
        if soft > 0.001 {
            let mut sm = radii.clone();
            for _ in 0..7 {
                let prev = sm.clone();
                for i in 0..N {
                    sm[i] = 0.25 * prev[(i + N - 1) % N] + 0.5 * prev[i] + 0.25 * prev[(i + 1) % N];
                }
            }
            for i in 0..N {
                radii[i] += (sm[i] - radii[i]) * soft * 0.95;
            }
        }
        if !reduce {
            let a = 0.05 * amp * ripple_gate;
            fx = a * (0.9 * t + 0.4).cos() * 0.6 + a * (0.53 * t).sin() * 0.4;
            fy = a * (0.7 * t + 2.0).sin() * 0.6 + a * (0.41 * t + 1.0).cos() * 0.4;
        }
        Shape { radii, m: self.m, clock: t, turn: self.turn, face: (fx, fy) }
    }
}

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Closed smooth outline through the radius samples (Catmull-Rom turned into cubic curves).
pub fn path_from_radii(r: &[f32]) -> Option<Path> {
    let n = r.len();
    if n < 3 {
        return None;
    }
    let p = |i: usize| {
        let th = (i % n) as f32 / n as f32 * TAU - PI;
        (r[i % n] * th.cos(), r[i % n] * th.sin())
    };
    let mut pb = PathBuilder::new();
    let p0 = p(0);
    pb.move_to(p0.0, p0.1);
    for i in 0..n {
        let (a, b, c, d) = (p(i + n - 1), p(i), p(i + 1), p(i + 2));
        pb.cubic_to(
            b.0 + (c.0 - a.0) / 6.0,
            b.1 + (c.1 - a.1) / 6.0,
            c.0 - (d.0 - b.0) / 6.0,
            c.1 - (d.1 - b.1) / 6.0,
            c.0,
            c.1,
        );
    }
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    fn check(s: &Shape) {
        assert_eq!(s.radii.len(), N);
        for r in &s.radii {
            assert!(r.is_finite() && *r >= MIN_R - 1e-3 && *r <= MAX_R + 1e-3, "r = {r}");
        }
        assert!(s.face.0.is_finite() && s.face.1.is_finite() && s.face.0.abs() < 4.0 && s.face.1.abs() < 4.0);
        let p = path_from_radii(&s.radii).expect("closed path");
        let b = p.bounds();
        // the outline plus its 2.4 px edge and the 15 px shadow stay inside the 95 px half window
        assert!(b.left() > -MAX_R - 1.0 && b.right() < MAX_R + 1.0 && b.top() > -MAX_R - 1.0 && b.bottom() < MAX_R + 1.0, "{b:?}");
        assert!(b.left().is_finite() && b.right().is_finite());
    }

    #[test]
    fn outline_is_closed_finite_and_inside_the_reserved_area() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        for _ in 0..10_000 {
            let mut l = Liquid::new();
            l.m = (rng.f() - 0.1) * 1.25; // includes overshoot on both sides
            l.clock = rng.f() * 3000.0;
            l.lvl.v = rng.f();
            let rot = (rng.f() * 8.0 - 4.0) * 1.57;
            check(&l.shape(rot, rng.f() < 0.2));
        }
        // the window can only be 190 logical px, the outline with its shadow has to fit
        assert!(MAX_R + 15.0 < 95.0);
    }

    #[test]
    fn star_end_matches_the_drawn_star() {
        let mut l = Liquid::new();
        l.m = 0.0;
        let s = l.shape(0.0, false);
        let tip = s.radii.iter().cloned().fold(0.0, f32::max);
        assert!((tip - 57.6).abs() < 2.5, "tip {tip}");
        // blob end: round, within the ripple of its resting size
        l.m = 1.0;
        l.lvl.v = 0.0;
        let s = l.shape(0.0, false);
        let (lo, hi) = s.radii.iter().fold((f32::MAX, 0.0f32), |a, r| (a.0.min(*r), a.1.max(*r)));
        assert!(lo > BLOB_R - 8.0 && hi < BLOB_R + 8.0, "{lo} {hi}");
    }

    #[test]
    fn no_jump_between_frames_when_the_key_goes_down_and_up_at_random_moments() {
        let mut rng = Rng(0xDEAD_BEEF_CAFE_F00D);
        for _ in 0..300 {
            let mut l = Liquid::new();
            let mut want = false;
            let mut next_flip = rng.f() * 0.4;
            let mut t = 0.0f32;
            let mut prev: Option<Vec<f32>> = None;
            let mut prev_m = 0.0f32;
            let mut level = rng.f();
            for _ in 0..400 {
                let dt = 0.010 + rng.f() * 0.015; // 10..25 ms frames
                t += dt;
                if t >= next_flip {
                    want = !want;
                    next_flip = t + 0.02 + rng.f() * 0.6; // includes very quick taps
                }
                level = (level + (rng.f() - 0.5) * 0.3).clamp(0.0, 1.0);
                l.step(dt, want, level, false);
                let s = l.shape(0.0, false);
                check(&s);
                if let Some(p) = &prev {
                    let worst = p.iter().zip(&s.radii).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                    assert!(worst < 360.0 * dt + 1.5, "jump of {worst} px in one {dt} s frame");
                }
                        assert!((l.m - prev_m).abs() < 0.3, "morph jumped");
                prev_m = l.m;
                prev = Some(s.radii);
            }
        }
    }

    #[test]
    fn morph_timing_and_overshoot() {
        let mut l = Liquid::new();
        let mut t = 0.0;
        let mut peak = 0.0f32;
        let mut settled_at = None;
        while t < 1.0 {
            l.step(0.004, true, 0.0, false);
            t += 0.004;
            peak = peak.max(l.m);
            if settled_at.is_none() && (l.m - 1.0).abs() < 0.03 && peak > 0.9 {
                settled_at = Some(t);
            }
        }
        let s = settled_at.unwrap();
        assert!((0.15..=0.36).contains(&s), "in: {s}");
        assert!(peak > 1.01 && peak < 1.08, "overshoot {peak}");
        let mut t = 0.0;
        let mut low = 0.0f32;
        let mut done = None;
        while t < 1.0 {
            l.step(0.004, false, 0.0, false);
            t += 0.004;
            low = low.min(l.m);
            if done.is_none() && l.m.abs() < 0.03 {
                done = Some(t);
            }
        }
        let d = done.unwrap();
        assert!((0.15..=0.40).contains(&d), "out: {d}");
        assert!(low < -0.003 && low > -0.08, "undershoot {low}");
        assert!(!l.active(), "settles to exactly the star");
    }

    #[test]
    fn level_smoothing_attacks_fast_and_releases_slowly() {
        let mut s = Smoother::default();
        let mut t = 0.0;
        while t < 0.06 {
            s.step(0.002, 1.0);
            t += 0.002;
        }
        assert!((s.v - 0.632).abs() < 0.04, "attack {}", s.v);
        // settle at 1, then drop
        for _ in 0..500 {
            s.step(0.002, 1.0);
        }
        let mut t = 0.0;
        while t < 0.25 {
            s.step(0.002, 0.0);
            t += 0.002;
        }
        assert!((s.v - 0.368).abs() < 0.04, "release {}", s.v);
        // jittery input produces a smooth output
        let mut s = Smoother::default();
        let mut rng = Rng(7);
        let mut prev = 0.0;
        for i in 0..500 {
            let v = s.step(0.016, 0.5 + if i % 2 == 0 { 0.3 } else { -0.3 } * rng.f());
            assert!((v - prev).abs() < 0.2);
            prev = v;
        }
        // garbage in, sane out
        assert!(s.step(0.016, f32::NAN).is_finite() && s.step(0.016, 9.0) <= 1.0);
    }

    fn spread(r: &[f32]) -> (f32, f32) {
        r.iter().fold((f32::MAX, 0.0f32), |a, v| (a.0.min(*v), a.1.max(*v)))
    }

    #[test]
    fn quiet_is_plainly_uneven_and_slowly_changing_and_speech_goes_well_beyond_it() {
        let mut l = Liquid::new();
        l.m = 1.0;
        let (mut quiet_max, mut loud_sum, mut quiet_sum) = (0.0f32, 0.0, 0.0);
        for i in 0..600 {
            l.clock = i as f32 * 0.5;
            l.lvl.v = 0.0;
            let q = l.shape(0.0, false).radii;
            let (lo, hi) = spread(&q);
            assert!(hi - lo > 3.0, "looks like a circle at {} s: {lo} {hi}", l.clock);
            quiet_max = quiet_max.max(hi - lo);
            quiet_sum += hi - lo;
            l.lvl.v = 0.5;
            let (lo, hi) = spread(&l.shape(0.0, false).radii);
            loud_sum += hi - lo;
        }
        assert!(quiet_max < 16.0, "calm: {quiet_max}");
        assert!(loud_sum > 1.8 * quiet_sum, "{loud_sum} {quiet_sum}");
    }

    #[test]
    fn hours_of_listening_keep_the_outline_in_its_limits_without_a_jump() {
        let mut l = Liquid::new();
        let mut rng = Rng(99);
        // two hours of quiet frames with some speech, turning as during jobs
        for i in 0..160_000 {
            l.turn = (l.turn + 0.0005) % TAU;
            l.step(0.047, true, if i % 500 < 100 { rng.f() } else { 0.0 }, false);
            if i % 97 == 0 {
                check(&l.shape(0.0, false));
            }
        }
        assert!(l.clock < CLOCK_WRAP);
        // the clock starting again and a full turn of the waves change nothing
        l.clock = 0.0;
        let a = l.shape(0.0, false);
        l.clock = CLOCK_WRAP;
        l.turn += TAU;
        let b = l.shape(0.0, false);
        for (x, y) in a.radii.iter().zip(&b.radii) {
            assert!((x - y).abs() < 0.05, "{x} {y}");
        }
    }

    #[test]
    fn reduce_motion_is_one_still_uneven_shape_with_a_small_size_change() {
        let mut l = Liquid::new();
        l.step(0.016, true, 0.0, true);
        assert_eq!(l.m, 1.0);
        let quiet = l.shape(0.0, true);
        let (lo, hi) = spread(&quiet.radii);
        assert!(hi - lo > 2.0 && hi - lo < 9.0, "a little uneven: {lo} {hi}");
        for _ in 0..40 {
            l.step(0.016, true, 1.0, true);
        }
        let loud = l.shape(0.0, true);
        let grow = loud.radii[0] - quiet.radii[0];
        assert!(grow > 0.5 && grow < 4.0, "{grow}");
        // time makes no difference
        let mut l2 = l.clone();
        l2.clock += 5.0;
        l2.turn += 1.0;
        assert_eq!(l2.shape(0.0, true).radii, loud.radii);
        assert_eq!(loud.face, (0.0, 0.0));
        l.step(0.016, false, 0.0, true);
        assert_eq!(l.m, 0.0);
    }
}
