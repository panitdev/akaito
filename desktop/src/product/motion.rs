use super::*;
use std::{sync::LazyLock, time::Instant};

static CURVE: LazyLock<Vec<f32>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../reference/motion.json")).expect("web travel curve")
});
pub(super) fn spring(elapsed: std::time::Duration) -> f32 {
    CURVE
        .get(elapsed.as_millis() as usize)
        .copied()
        .unwrap_or(1.)
}

pub(super) struct Travel {
    start: Instant,
    from: f32,
    target: f32,
    shown: f32,
}
impl Travel {
    pub(super) fn new(target: f32, now: Instant) -> Self {
        Self {
            start: now,
            from: target,
            target,
            shown: target,
        }
    }
    pub(super) fn sample(&mut self, target: f32, now: Instant, reduced: bool) -> f32 {
        self.sample_with(target, now, reduced, |ms| {
            if ms >= CURVE.len() - 1 { 1. } else { CURVE[ms] }
        })
    }
    // SelectTrigger uses Tailwind's transition-transform duration-200.
    pub(super) fn chevron(&mut self, target: f32, now: Instant, reduced: bool) -> f32 {
        self.sample_with(target, now, reduced, |ms| {
            charlotte_gpui::motion::cubic_bezier(ms as f32 / 200., [0.4, 0., 0.2, 1.])
        })
    }
    fn sample_with(
        &mut self,
        target: f32,
        now: Instant,
        reduced: bool,
        curve: impl FnOnce(usize) -> f32,
    ) -> f32 {
        if reduced {
            *self = Self::new(target, now);
        }
        if target != self.target {
            self.from = self.shown;
            self.start = now;
            self.target = target;
        }
        let ms = now.saturating_duration_since(self.start).as_millis() as usize;
        let progress = if self.from == target { 1. } else { curve(ms) };
        self.shown = if progress == 1. {
            target
        } else {
            self.from + (target - self.from) * progress
        };
        self.shown
    }
}
impl Desktop {
    pub(crate) fn travel(&mut self, key: &str, target: f32, w: &mut Window, cx: &Cx) -> f32 {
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

#[cfg(test)]
#[core::prelude::v1::test]
fn choice_arrow_turns_in_two_hundred_ms_and_reverses() {
    let start = Instant::now();
    let at = |t| start + std::time::Duration::from_millis(t);
    let mut track = Travel::new(0., start);
    assert_eq!(track.chevron(1., start, false), 0.);
    let half = track.chevron(1., at(100), false);
    assert!((half - 0.77556).abs() < 0.001);
    assert_eq!(track.chevron(0., at(100), false), half);
    assert_eq!(track.chevron(0., at(300), false), 0.);
    assert_eq!(track.chevron(1., at(300), true), 1.);
}

pub(super) fn selection(
    key: &'static str,
    radius: f32,
    color: Rgba,
    w: &mut Window,
    cx: &mut Cx,
) -> (AnyElement, Option<AnyElement>) {
    // Measure at the selected item but paint below *all* labels. Otherwise
    // the sliding fill occludes the previous label when moving down or right.
    let state = w.use_keyed_state(key, cx, |_, _| None::<[Travel; 4]>);
    let layer = std::rc::Rc::new(std::cell::Cell::new(None::<AnyElement>));
    let draw = layer.clone();
    let background = canvas(
        |_, _, _| (),
        move |_, _, w, cx| {
            if let Some(mut fill) = draw.take() {
                fill.paint(w, cx);
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element();
    let target = canvas(
        move |b, w, cx| {
            let now = Instant::now();
            let reduced = cx.reduce_motion();
            let scroll = w.element_offset();
            let origin = b.origin - scroll;
            let to = [origin.x, origin.y, b.size.width, b.size.height].map(f32::from);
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
                point(x, y) + scroll,
                size(width, height).map(AvailableSpace::Definite),
                w,
                cx,
            );
            layer.set(Some(bg));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element();
    (background, Some(target))
}

/// Swap in product/motion.tsx. Hold the previous props long enough to
/// paint their exit, even as polls replace the next page every frame.
#[derive(Default)]
pub(super) struct Swap<T> {
    current: Option<T>,
    since: Option<Instant>,
}
pub(super) struct Phase {
    pub leaving: bool,
    pub opacity: f32,
    pub rise: f32,
}
pub(super) fn ease_out(t: f32) -> f32 {
    charlotte_gpui::motion::cubic_bezier(t, [0., 0., 0.58, 1.])
}
impl<T> Swap<T> {
    pub(super) fn present(
        &mut self,
        next: T,
        changed: bool,
        w: &mut Window,
        cx: &Cx,
    ) -> (&T, Phase) {
        if changed && self.current.is_some() {
            self.since = Some(Instant::now());
        }
        let elapsed = self
            .since
            .map_or(310., |s| s.elapsed().as_secs_f32() * 1000.);
        let phase = Self::sample(elapsed, cx.reduce_motion());
        if phase.leaving || phase.opacity < 1. {
            w.request_animation_frame();
        } else {
            self.since = None;
        }
        if !phase.leaving {
            self.current = Some(next);
        }
        (self.current.as_ref().unwrap(), phase)
    }

    fn sample(ms: f32, reduced: bool) -> Phase {
        let leaving = !reduced && ms < 90.;
        let opacity = if reduced {
            1.
        } else if leaving {
            ease_out(1. - ms / 90.)
        } else {
            ease_out((ms - 90.) / 220.)
        };
        Phase {
            leaving,
            opacity,
            rise: if leaving { 0. } else { 8. * (1. - opacity) },
        }
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn old_text_leaves_before_the_new_text_rises() {
    let at = |ms| Swap::<()>::sample(ms, false);
    assert!(at(45.).leaving);
    assert!(at(45.).opacity > 0. && at(45.).opacity < 1.);
    assert_eq!(at(45.).rise, 0.);
    assert!(!at(90.).leaving);
    assert_eq!(at(90.).opacity, 0.);
    assert_eq!(at(90.).rise, 8.);
    assert!(at(185.).rise < 8. && at(185.).rise > 0.);
    assert_eq!(at(310.).opacity, 1.);
    assert_eq!(at(310.).rise, 0.);
    let reduced = Swap::<()>::sample(0., true);
    assert!(!reduced.leaving && reduced.opacity == 1. && reduced.rise == 0.);
}

// Framer's layout="position" tracks the row in the scroll content, so
// scrolling and the main page's entrance move it without retargeting it.
pub(super) struct Position {
    pub key: SharedString,
    pub child: AnyElement,
}

impl Element for Position {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        Some(self.key.clone().into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        b: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let target = f32::from(b.top() - w.element_offset().y - w.content_mask().bounds.top());
        let now = Instant::now();
        let offset = w.with_element_state(id.unwrap(), |state: Option<Travel>, _| {
            let mut track = state.unwrap_or_else(|| Travel::new(target, now));
            (
                track.sample(target, now, cx.reduce_motion()) - target,
                track,
            )
        });
        if offset != 0. {
            w.request_animation_frame();
        }
        w.with_element_offset(point(px(0.), px(offset)), |w| {
            self.child.prepaint(w, cx);
        });
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(w, cx);
    }
}
