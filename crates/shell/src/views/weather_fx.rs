//! A few small independent composition layers over the weather card. The glass is
//! painted once, not captured or sampled in a loop. Everything dies with the card.
use crate::ui::{Drawn, Sprite, Ui};
use lunet_compose::Painter;
use lunet_core::color::{rgb, Color};
use lunet_core::feeds::Sky;
use lunet_core::{rect, Rect};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Drop,
    Flake,
    Mist,
    Light,
    Star,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Particle {
    pub kind: Kind,
    pub color: Color,
    pub phase: f32,
    pub ms: u64,
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
}
impl Particle {
    // Position and opacity agree at both ends of the loop. A new drop can
    // start anywhere along its path, not always just above the title.
    pub fn at(&self, time: f32) -> (f32, f32, f32) {
        let f = (time + self.phase).rem_euclid(1.);
        let sw = (f * TAU).sin();
        let (x, y, a) = match self.kind {
            Kind::Drop => {
                let t = ((f - 0.17) / 0.76).clamp(0., 1.);
                let v = t * t * (2. - t);
                (sw * 0.35 + (t * 10.).sin() * t, v, ((f / 0.12).min((1. - f) / 0.15)).clamp(0., 1.))
            }
            Kind::Flake => (sw + 0.19 * (f * TAU * 3.).sin(), f, ((f / 0.1).min((1. - f) / 0.12)).clamp(0., 1.)),
            Kind::Mist => (sw, (f * TAU).cos(), 0.69 + 0.29 * sw),
            Kind::Light => (sw, (f * TAU).cos(), 0.73 + 0.25 * sw),
            Kind::Star => (sw, (f * TAU).cos(), 0.45 + 0.5 * (sw * 0.5 + 0.5).powi(3)),
        };
        (x * self.x, y * self.y, a * self.alpha)
    }
    pub fn frames(self, k: f32) -> Vec<(f32, f32, f32, f32)> {
        let mut steps = (0..=30).map(|i| i as f32 / 30.).collect::<Vec<_>>();
        if matches!(self.kind, Kind::Drop | Kind::Flake) {
            // Jump back to the top at zero opacity, never visibly fly upwards.
            let cut = 1. - self.phase;
            steps.retain(|&t| t == 0. || t == 1. || (t - cut).abs() > 0.001);
            for t in [cut - 0.0001, cut + 0.0001] {
                if t > 0.00001 && t < 0.99999 {
                    steps.push(t)
                }
            }
            steps.sort_by(f32::total_cmp);
        }
        steps
            .into_iter()
            .map(|t| {
                let (x, y, a) = self.at(if t == 1. { 0. } else { t });
                (t, x * k, y * k, if a < 0.001 { 0. } else { a })
            })
            .collect()
    }
}
fn seed(i: usize) -> f32 {
    let mut n = (i as u32 + 47).wrapping_mul(0x9E3779B9);
    n = (n ^ (n >> 16)).wrapping_mul(0x85EBCA6B);
    (n ^ (n >> 13)) as f32 / u32::MAX as f32
}
fn bead(p: &Painter, x: f32, y: f32, r: f32, c: Color, alpha: f32) {
    let glow = rgb(0xf3fbff);
    p.circle(x, y + r * 0.19, r * 1.05, rgb(0x0a2036).alpha(0.34 * alpha));
    p.circle(x, y, r, c.alpha(0.14 * alpha));
    if r > 1.25 {
        p.arc((x, y), r * 0.83, (r * 0.25).max(0.55), 0.1 * PI, 0.88 * PI, c.alpha(0.62 * alpha));
        p.arc((x, y), r * 0.87, 0.6, 1.12 * PI, 1.78 * PI, glow.alpha(0.7 * alpha));
    }
    p.circle(x - r * 0.30, y - r * 0.34, (r * 0.21).max(0.4), glow.alpha(0.93 * alpha));
}
pub fn draw_preview(p: &Painter, r: Rect, m: Particle, a: f32) {
    render(p, r, m, a)
}
pub fn draw(p: &Painter, r: Rect, m: Particle) {
    render(p, r, m, 1.)
}
fn render(p: &Painter, r: Rect, m: Particle, opacity: f32) {
    let c = m.color.alpha(opacity);
    let (x, y) = (r.cx(), r.cy());
    match m.kind {
        Kind::Drop => {
            let rad = r.w * 0.415;
            let base = r.bottom() - rad * 1.35;
            p.fill_gradient(rect(x - rad * 0.45, r.y, rad * 0.9, base - r.y), rad * 0.45, &[(0., c.alpha(0.)), (0.58, c.alpha(0.08 * opacity)), (1., c.alpha(0.3 * opacity))], false);
            p.fill_gradient(rect(x - rad * 0.35, r.y, 0.65, base - r.y), 0.3, &[(0., c.alpha(0.)), (1., c.alpha(0.36 * opacity))], false);
            bead(p, x, base, rad, c, opacity);
        }
        Kind::Flake => {
            let rad = r.w * 0.45;
            if rad < 1.8 {
                p.circle(x, y, rad, c);
                return;
            }
            for i in 0..6 {
                let q = i as f32 * TAU / 6. + m.phase * PI;
                let u = (q.cos(), q.sin());
                let b = [x + rad * 0.56 * u.0, y + rad * 0.56 * u.1];
                p.line([x, y], [x + rad * u.0, y + rad * u.1], 0.86, c);
                if rad >= 3.6 {
                    for d in [-1., 1.] {
                        let angle = q + d * 1.03;
                        p.line(b, [b[0] + rad * 0.31 * angle.cos(), b[1] + rad * 0.31 * angle.sin()], 0.7, c);
                    }
                }
            }
            p.circle(x, y, 0.85, c);
        }
        Kind::Star => {
            p.circle(x, y, 0.95, c);
            if r.w > 5. {
                p.line([x, r.y], [x, r.bottom()], 0.66, c.alpha(0.73));
                p.line([r.x, y], [r.right(), y], 0.65, c.alpha(0.73));
            }
        }
        Kind::Light | Kind::Mist => {
            // A feathered ellipse without a hard line at the texture edge.
            for i in 1..=22 {
                let k = i as f32 / 22.;
                let d = r.h * k;
                p.fill(r.center(r.w * k, d), d / 2., c.alpha((1. - k) * if matches!(m.kind,Kind::Mist){0.011}else{0.078} * opacity));
            }
        }
    }
}
pub fn add(ui: &mut Ui, sky: Sky, day: bool) {
    use Kind::*;
    use Sky::*;
    let st = ui.st;
    if !st.on(lunet_core::tools::Feature::Weather) || st.reduced() || !st.look.animations {
        return;
    }
    let area = ui.p.area();
    let (w, h) = (area.w, area.h);
    if w < 200. || h < 180. {
        return;
    }
    let strength = st.cfg.tools.weather_level.clamp(1, 3);
    let gain = [0.64, 1., 1.16][strength as usize - 1];
    let pale = if ui.c.dark { rgb(0xd8f2ff) } else { rgb(0x3785bf) };
    let mut index = 0;
    let mut add = |kind: Kind, r: Rect, color: Color, x: f32, y: f32, alpha: f32, sec: f32| {
        let phase = (seed(index * 7 + 125) * 0.98 + 0.01).fract();
        let mote = Particle { kind, color, phase, x, y, alpha: (alpha * gain * if matches!(kind, Drop | Flake) { 0.84 } else { 1. }).min(1.), ms: (sec * 1000.) as u64 };
        ui.out.sprites.push(Sprite { key: format!("weather:{index}"), draw: Drawn::Weather(mote), r, magnify: false });
        index += 1;
    };
    let n = |base: usize| ((base as f32 * gain) as usize).max(1);
    if matches!(sky, Clear | Partly) {
        if day {
            add(Light, rect(4., 2., 171., 144.), rgb(0xffcc66), 12., 6., 0.42, 13.);
            add(Light, rect(84., 8., 215., 72.), rgb(0x7ccfff), 26., 7., 0.20, 16.);
        } else {
            add(Light, rect(9., 3., 164., 126.), rgb(0x83a8ff), 9., 6., 0.28, 18.);
            for i in 0..n(10) {
                let d = 2. + seed(i + 81) * 5.;
                add(Star, rect(13. + (w - 32.) * seed(i + 137), 9. + seed(i + 69) * 86., d, d), pale, 0.6, 0.9, 0.64, 3. + seed(i + 79) * 5.);
            }
        }
    }
    if matches!(sky, Cloudy | Partly | Fog | Storm) {
        let is_fog = sky == Fog;
        for i in 0..if is_fog { 6 } else { 3 } {
            let y = if is_fog { 28. + i as f32 * (h - 106.) / 5. } else { (i * 23) as f32 + 3. };
            let width = w * (0.44 + 0.12 * seed(i + 4));
            let x = if i % 2 == 0 { w * 0.06 } else { w * 0.49 };
            add(Mist, rect(x, y, width, if is_fog { 60. } else { 78. }), pale, w * 0.107, 6., if is_fog { 0.19 } else { 0.055 }, 12. + seed(i + 188) * 10.);
        }
    }
    if matches!(sky, Rain | Storm) {
        let storm = sky == Storm;
        if storm {
            add(Light, rect(35., 0., 238., 142.), rgb(0xa6adff), 7., 5., 0.35, 5.7);
        }
        for i in 0..n(if storm { 85 } else { 58 }) {
            let x = 8. + seed(i * 11) * (w - 16.);
            let y = 7. + seed(i * 11 + 1) * (h - 14.);
            if (x < 22. || x > w - 22.) && (y < 19. || y > h - 19.) {
                continue;
            }
            let r = 0.7 + seed(i * 11 + 2).powi(2) * 1.85;
            bead(ui.p, x, y, r, pale, if y < 104. || x < 24. || x > w - 24. { 0.47 * gain } else { 0.27 * gain });
        }
        let count = n(if storm { 17 } else { 12 });
        for i in 0..count {
            let d = 3.5 + seed(i + 799) * 4.;
            let length = 10. + seed(i + 501) * 22.;
            let x = 10. + (i as f32 + 0.69 * seed(i + 762)) * (w - 27.) / count as f32;
            let y = 7. + seed(i + 523) * (h - 110.);
            let fall = (h - y - length - 6.).min(53. + seed(i + 154) * 158.);
            add(Drop, rect(x, y, d, length), pale, 1.8, fall, 0.38 + 0.32 * seed(i + 622), if storm { 3.8 } else { 6.5 } + seed(i + 521) * 6.);
        }
    }
    if sky == Snow {
        let count = n(8);
        for i in 0..count {
            let d = if i % 2 == 0 { 8. + seed(i + 123) * 4. } else { 2.4 + seed(i + 232) * 1.2 };
            let x = 30. + (i as f32 + seed(i + 111)) * (w - 69.) / count as f32;
            add(Flake, rect(x, 4., d, d), pale, 9. + seed(i + 184) * 11., h - d - 8., 0.5 + 0.35 * seed(i + 91), 9. + seed(i + 53) * 11.);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loops_are_ordered_bounded_and_wrap_invisibly() {
        for kind in [Kind::Drop, Kind::Flake, Kind::Mist, Kind::Star, Kind::Light] {
            for i in 0..32 {
                let m = Particle { kind, color: rgb(0x654321), phase: 0.01 + 0.98 * seed(i), ms: 7000, x: 10., y: 300., alpha: 0.8 };
                let f = m.frames(1.5);
                assert_eq!(f[0].0, 0.);
                assert_eq!(f.last().unwrap().0, 1.);
                assert_eq!(f[0].2, f.last().unwrap().2);
                for pair in f.windows(2) {
                    let (a, _, y, k) = pair[0];
                    let (b, _, z, l) = pair[1];
                    assert!(a < b && (0.0..=1.).contains(&k));
                    if matches!(kind, Kind::Drop | Kind::Flake) && y - z > 100. {
                        assert_eq!((k, l), (0., 0.))
                    }
                }
            }
        }
    }
}
