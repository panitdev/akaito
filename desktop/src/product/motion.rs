use super::*;
use std::{sync::LazyLock, time::Instant};

static CURVE: LazyLock<Vec<f32>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../reference/motion.json")).expect("web travel curve")
});
pub(super) struct Travel {
    start: Instant,
    from: f32,
    target: f32,
    shown: f32,
}
impl Travel {
    fn new(target: f32, now: Instant) -> Self {
        Self {
            start: now,
            from: target,
            target,
            shown: target,
        }
    }
    fn sample(&mut self, target: f32, now: Instant, reduced: bool) -> f32 {
        if reduced {
            *self = Self::new(target, now);
        }
        if target != self.target {
            self.from = self.shown;
            self.start = now;
            self.target = target;
        }
        let ms = now.saturating_duration_since(self.start).as_millis() as usize;
        self.shown = if ms >= CURVE.len() - 1 || self.from == target {
            target
        } else {
            self.from + (target - self.from) * CURVE[ms]
        };
        self.shown
    }
}
impl Desktop {
    pub(super) fn travel(&mut self, key: &str, target: f32, w: &mut Window, cx: &Cx) -> f32 {
        let now = Instant::now();
        let tracks = &mut self.view.product.travel;
        if tracks.len() >= 512 && !tracks.contains_key(key) {
            tracks.retain(|_, t| t.shown != t.target);
        }
        let track = tracks
            .entry(key.into())
            .or_insert_with(|| Travel::new(target, now));
        let value = track.sample(target, now, cx.reduce_motion());
        if value != target {
            w.request_animation_frame();
        }
        value
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn web_spring_intermediate_frames_and_interruption() {
    use std::time::Duration;
    let start = Instant::now();
    let at = |t| start + Duration::from_millis(t);
    let mut track = Travel::new(0., start);
    assert_eq!(track.sample(1., start, false), 0.);
    for t in [16, 32, 80, 120] {
        assert_eq!(track.sample(1., at(t), false), CURVE[t as usize]);
    }
    let shown = track.shown;
    assert!(shown > 0. && shown < 1.);
    assert_eq!(track.sample(0., at(121), false), shown);
    assert!((track.sample(0., at(153), false) - shown * (1. - CURVE[32])).abs() < 1e-6);
    assert_eq!(track.sample(0., at(401), false), 0.);
    assert_eq!(track.sample(1., at(402), true), 1.);
}

pub(super) fn selection(
    key: &'static str,
    radius: f32,
    color: Rgba,
    w: &mut Window,
    cx: &mut Cx,
) -> AnyElement {
    let state = w.use_keyed_state(key, cx, |_, _| None::<[Travel; 4]>);
    canvas(
        move |b, w, cx| {
            let now = Instant::now();
            let reduced = cx.reduce_motion();
            let to = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from);
            let values = state.update(cx, |s, _| {
                let tracks = s.get_or_insert_with(|| to.map(|x| Travel::new(x, now)));
                std::array::from_fn::<_, 4, _>(|i| tracks[i].sample(to[i], now, reduced))
            });
            if values != to {
                w.request_animation_frame();
            }
            let [x, y, width, height] = values.map(px);
            let mut bg = div()
                .size_full()
                .bg(color)
                .rounded(px(radius))
                .probe("v-selected");
            bg.prepaint_as_root(
                point(x, y),
                size(width, height).map(AvailableSpace::Definite),
                w,
                cx,
            );
            bg
        },
        |_, mut bg, w, cx| bg.paint(w, cx),
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
