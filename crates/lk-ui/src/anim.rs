use egui::{Color32, Context, Id};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Linear,
    OutQuad,
    OutCubic,
    InOutQuad,
    OutBack,
}

impl Ease {
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        let u = 1.0 - t;
        match self {
            Ease::Linear => t,
            Ease::OutQuad => 1.0 - u * u,
            Ease::OutCubic => 1.0 - u * u * u,
            Ease::InOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - 2.0 * u * u
                }
            }
            Ease::OutBack => 1.0 - u * u * ((1.70158 + 1.0) * u - 1.70158),
        }
    }
}

struct Track {
    from: [f32; 4],
    to: [f32; 4],
    start: f64,
    pass: u64,
    seen: u64,
}
thread_local! {
    static FRAMES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static TRACKS: RefCell<HashMap<Id, Track>> = RefCell::default();
}

fn run(ctx: &Context, id: Id, to: [f32; 4], ms: u32, ease: Ease) -> [f32; 4] {
    let (now, pass, seen) = (ctx.time(), ctx.cumulative_pass_nr(), FRAMES.get());
    TRACKS.with_borrow_mut(|all| {
        let t = all.entry(id).or_insert(Track { from: to, to, start: f64::MIN, pass, seen });
        let at = |t: &Track| {
            let k = ((now - t.start) * 1000.0 / ms.max(1) as f64).min(1.0) as f32;
            if k >= 1.0 {
                return (t.to, false);
            }
            let e = ease.at(k);
            (std::array::from_fn(|i| t.from[i] + (t.to[i] - t.from[i]) * e), true)
        };
        if pass > t.pass + 2 && t.to != to {
            *t = Track { from: to, to, start: f64::MIN, pass, seen };
        }
        (t.pass, t.seen) = (pass, seen);
        if t.to != to {
            let (cur, _) = at(t);
            *t = Track { from: cur, to, start: now, pass, seen };
        }
        let (v, moving) = at(t);
        if moving {
            ctx.request_repaint();
        }
        v
    })
}

pub fn keep(ctx: &Context) {
    ctx.request_repaint_after(std::time::Duration::from_millis(15));
}

pub fn value(ctx: &Context, id: Id, to: f32, ms: u32, ease: Ease) -> f32 {
    run(ctx, id, [to; 4], ms, ease)[0]
}

pub fn toggle(ctx: &Context, id: Id, on: bool, ms: u32, ease: Ease) -> f32 {
    value(ctx, id, on as u8 as f32, ms, ease)
}

pub fn color(ctx: &Context, id: Id, to: Color32, ms: u32) -> Color32 {
    let v = run(ctx, id, to.to_array().map(f32::from), ms, Ease::Linear);
    let [r, g, b, a] = v.map(|x| x.round() as u8);
    Color32::from_rgba_premultiplied(r, g, b, a)
}

pub fn restart(ctx: &Context, id: Id, from: f32) {
    let (pass, seen) = (ctx.cumulative_pass_nr(), FRAMES.get());
    TRACKS.with_borrow_mut(|all| {
        all.insert(id, Track { from: [from; 4], to: [from + 1e-6; 4], start: f64::MIN, pass, seen });
    });
    ctx.request_repaint();
}

pub fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let (a, b) = (a.to_array(), b.to_array());
    let m = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k).round() as u8;
    Color32::from_rgba_premultiplied(m(0), m(1), m(2), m(3))
}

pub(crate) fn frame() {
    let n = FRAMES.get() + 1;
    FRAMES.set(n);
    if n % 512 == 0 {
        TRACKS.with_borrow_mut(|all| {
            all.retain(|_, t| n - t.seen < 256);
            all.shrink_to_fit();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    #[test]
    fn se_puede_interrumpir_y_termina_quieta() {
        let ctx = Context::default();
        let id = Id::unique("x");
        let mut now = 10.0;
        let mut frame = |to: f32, dt: f64| {
            now += dt;
            let mut v = 0.0;
            let out = ctx.run_ui(RawInput { time: Some(now), ..Default::default() }, |ui| {
                v = value(ui.ctx(), id, to, 100, Ease::Linear);
            });
            out.drop_without_applying_deltas();
            v
        };
        assert_eq!(frame(0.0, 0.0), 0.0);
        assert_eq!(frame(1.0, 0.016), 0.0);
        assert!((frame(1.0, 0.05) - 0.5).abs() < 0.01);
        assert!((frame(0.0, 0.0) - 0.5).abs() < 0.01);
        assert!((frame(0.0, 0.05) - 0.25).abs() < 0.01);
        assert_eq!(frame(0.0, 0.2), 0.0);
    }

    #[test]
    fn curvas() {
        for e in [Ease::Linear, Ease::OutQuad, Ease::OutCubic, Ease::InOutQuad, Ease::OutBack] {
            assert!(e.at(0.0).abs() < 1e-5 && (e.at(1.0) - 1.0).abs() < 1e-5, "{e:?}");
        }
        assert!(Ease::OutBack.at(0.7) > 1.0);
    }
}
