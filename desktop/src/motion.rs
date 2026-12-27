use super::{Div, HashMap, HashSet, Instant, Progress, Styled, Thread, Uuid, px};
use gpui::ParentElement;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn ease(x: f32) -> f32 {
    charlotte_gpui::motion::cubic_bezier(x, [0.2, 0., 0., 1.])
}
type StatusChange = (String, String, Option<Instant>);
struct Transition {
    start: Instant,
    from: f32,
    to: f32,
}
impl Transition {
    fn sample(&self, ms: f32) -> f32 {
        self.from + (self.to - self.from) * ease(self.start.elapsed().as_secs_f32() * 1000. / ms)
    }
}
#[derive(Default)]
pub struct Motion {
    transitions: RefCell<HashMap<String, Transition>>,
    pub hover: Option<String>,
    pub pressed: Option<String>,
    pub card_y: f32,
    pub card_x: f32,
    pub card: Option<Uuid>,
    pub position: f32,
    pub moving: bool,
    flight: Option<Transition>,
    statuses: RefCell<HashMap<(Uuid, bool), StatusChange>>,
    latest: HashMap<Uuid, i64>,
    seen: HashMap<Uuid, HashSet<Uuid>>,
    arrival: HashMap<Uuid, (Instant, Rc<Cell<f32>>)>,
    pub reduced: bool,
    pub repaint: Cell<bool>,
}
impl Motion {
    pub fn arrivals(&mut self, id: Uuid, thread: &Thread, progress: &HashMap<Uuid, Progress>) {
        let seen = self.seen.entry(id).or_default();
        let previous = self.latest.get(&id).copied();
        let mut latest = previous.unwrap_or_default();
        self.arrival
            .retain(|_, (t, _)| t.elapsed().as_millis() < 160);
        for (key, time) in thread
            .messages
            .items
            .iter()
            .map(|m| (m.id, m.created_at))
            .chain(thread.attempts.items.iter().map(|r| (r.id, r.created_at)))
            .chain(thread.activity.items.iter().map(|a| (a.id, a.created_at)))
        {
            if seen.insert(key) && previous.is_some_and(|p| time >= p) {
                self.arrival
                    .insert(key, (Instant::now(), Default::default()));
            }
            latest = latest.max(time);
        }
        self.latest.insert(id, latest);
        for (_, p) in progress
            .iter()
            .filter(|(run, _)| thread.attempts.items.iter().any(|r| r.id == **run))
        {
            for a in &p.approvals {
                if seen.insert(a.id) && previous.is_some() {
                    self.arrival
                        .insert(a.id, (Instant::now(), Default::default()));
                }
            }
        }
    }
    fn elapsed(&self, start: Instant, ms: f32) -> f32 {
        if self.reduced {
            return 1.;
        }
        let t = ease(start.elapsed().as_secs_f32() * 1000. / ms);
        if t < 1. {
            self.repaint.set(true)
        }
        t
    }
    pub fn arrival(&self, id: Uuid, view: Div) -> Div {
        let Some((start, height)) = self.arrival.get(&id) else {
            return view;
        };
        let t = self.elapsed(*start, 160.);
        if t >= 1. {
            return view;
        }
        let measured = height.clone();
        gpui::div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .h(px(height.get() * t))
            .on_children_prepainted(move |bounds, _, _| measured.set(bounds[0].size.height.into()))
            .child(
                view.flex_shrink_0()
                    .opacity(t)
                    .relative()
                    .top(px((1. - t) * 6.)),
            )
    }
    pub fn navigate(&mut self, old: Option<Uuid>, new: Option<Uuid>) {
        if old == new {
            return;
        }
        if self.card != new.or(old) {
            self.card = None;
        }
        self.flight = Some(Transition {
            start: Instant::now(),
            from: self.position,
            to: f32::from(new.is_some()),
        });
    }
    pub fn advance(&mut self, now: Instant) {
        if let Some(f) = &self.flight {
            let t = if self.reduced {
                1.
            } else {
                ease(now.saturating_duration_since(f.start).as_secs_f32() / 0.24)
            };
            self.position = f.from + (f.to - f.from) * t;
            self.moving = t < 1.;
            if self.moving {
                self.repaint.set(true)
            } else {
                self.flight = None;
            }
        }
    }
    pub fn flying(&self, id: Uuid) -> bool {
        self.moving && self.card == Some(id)
    }
    pub fn status(&self, id: Uuid, status: &str, card: bool) -> (String, f32) {
        let mut statuses = self.statuses.borrow_mut();
        let state = statuses
            .entry((id, card))
            .or_insert_with(|| (status.into(), status.into(), None));
        if state.1 != status {
            state.0 = std::mem::replace(&mut state.1, status.into());
            state.2 = Some(Instant::now());
        }
        (
            state.0.clone(),
            state.2.map_or(1., |s| self.elapsed(s, 160.)),
        )
    }
    pub fn toggle(&self, key: &str, active: bool, ms: f32, initial: bool) -> f32 {
        if self.reduced {
            self.transitions.borrow_mut().remove(key);
            return f32::from(active);
        }
        let mut positions = self.transitions.borrow_mut();
        let value = positions
            .entry(key.to_string())
            .or_insert_with(|| Transition {
                start: Instant::now(),
                from: f32::from(initial),
                to: f32::from(initial),
            });
        let to = f32::from(active);
        if value.to != to {
            *value = Transition {
                start: Instant::now(),
                from: value.sample(ms),
                to,
            };
        }
        let position = value.sample(ms);
        if position != to {
            self.repaint.set(true);
        }
        position
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduced_motion_settles_immediately() {
        let motion = Motion {
            reduced: true,
            ..Default::default()
        };
        assert_eq!(motion.toggle("drawer", true, 240., false), 1.);
        assert_eq!(motion.toggle("drawer", false, 240., true), 0.);
        assert!(!motion.repaint.get());
        for i in 0..100 {
            assert!(ease(i as f32 / 100.) <= ease((i + 1) as f32 / 100.));
        }
    }

    #[test]
    fn history_and_overlap_are_not_arrivals() {
        use serde_json::json;
        let mut motion = Motion::default();
        let mut thread:Thread=serde_json::from_value(json!({
            "attempts":{"items":[]},"messages":{"items":[]},
            "activity":{"items":[{"id":Uuid::new_v4(),"action":"run_queued","created_at":50,"actor":{"id":Uuid::new_v4(),"kind":"human","name":"Mina"}}]}
        })).unwrap();
        let id = Uuid::new_v4();
        let progress = HashMap::new();
        motion.arrivals(id, &thread, &progress);
        assert!(motion.arrival.is_empty());
        let mut old = thread.activity.items[0].clone();
        old.id = Uuid::new_v4();
        old.created_at = 30;
        let mut new = old.clone();
        new.id = Uuid::new_v4();
        new.created_at = 55;
        thread.activity.items.extend([old, new.clone()]);
        motion.arrivals(id, &thread, &progress);
        assert_eq!(motion.arrival.len(), 1);
        assert!(motion.arrival.contains_key(&new.id));
        motion.arrival.clear();
        motion.arrivals(id, &thread, &progress);
        assert!(motion.arrival.is_empty());
    }
    #[test]
    fn status_and_card_retarget_without_restarting() {
        let mut motion = Motion::default();
        let id = Uuid::new_v4();
        assert_eq!(motion.status(id, "queued", false).1, 1.);
        assert_eq!(motion.status(id, "running", false).0, "queued");
        let started = motion.statuses.borrow()[&(id, false)].2;
        motion.status(id, "running", false);
        assert_eq!(motion.statuses.borrow()[&(id, false)].2, started);
        motion.card = Some(id);
        motion.navigate(None, Some(id));
        let start = motion.flight.as_ref().unwrap().start;
        for ms in [0, 16, 32, 48, 64, 80] {
            motion.advance(start + std::time::Duration::from_millis(ms));
        }
        let shown = motion.position;

        motion.navigate(Some(id), None);
        let reverse = motion.flight.as_ref().unwrap();
        assert_eq!(shown, reverse.from);
        assert!(reverse.from > 0. && reverse.from < 1.);
        assert_eq!(reverse.to, 0.);
    }
}
