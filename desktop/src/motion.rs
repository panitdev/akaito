use super::{Div, HashMap, HashSet, Instant, Progress, Styled, Thread, Uuid, px};
use std::cell::{Cell, RefCell};

// Invert the horizontal coordinate of cubic-bezier(.2,0,0,1).
fn ease(x: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let (mut low, mut high) = (0., 1.);
    for _ in 0..13 {
        let t = (low + high) / 2.;
        if 0.6 * t * (1. - t) * (1. - t) + t * t * t < x {
            low = t
        } else {
            high = t
        }
    }
    low * low * (3. - 2. * low)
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
    pub focus: Option<&'static str>,
    pub pressed: Option<String>,
    pub card_y: f32,
    pub card_x: f32,
    pub card: Option<(Uuid, String)>,
    opening: bool,
    flight: Option<Transition>,
    statuses: RefCell<HashMap<(Uuid, bool), StatusChange>>,
    changed: Option<Instant>,
    latest: HashMap<Uuid, i64>,
    seen: HashMap<Uuid, HashSet<Uuid>>,
    arrival: HashMap<Uuid, Instant>,
    streams: HashMap<Uuid, (u64, u64, Instant)>,
    pub reduced: bool,
    pub repaint: Cell<bool>,
}
impl Motion {
    pub fn arrivals(&mut self, id: Uuid, thread: &Thread, progress: &HashMap<Uuid, Progress>) {
        let seen = self.seen.entry(id).or_default();
        let previous = self.latest.get(&id).copied();
        let mut latest = previous.unwrap_or_default();
        self.arrival.retain(|_, t| t.elapsed().as_millis() < 160);
        for (key, time) in thread
            .messages
            .items
            .iter()
            .map(|m| (m.id, m.created_at))
            .chain(thread.attempts.items.iter().map(|r| (r.id, r.created_at)))
            .chain(thread.activity.items.iter().map(|a| (a.id, a.created_at)))
        {
            if seen.insert(key) && previous.is_some_and(|p| time >= p) {
                self.arrival.insert(key, Instant::now());
            }
            latest = latest.max(time);
        }
        self.latest.insert(id, latest);
        for (run, p) in progress
            .iter()
            .filter(|(run, _)| thread.attempts.items.iter().any(|r| r.id == **run))
        {
            let last = p.events.last().map_or(0, |e| e.seq);
            let state = self
                .streams
                .entry(*run)
                .or_insert((last, last, Instant::now()));
            if last > state.1 {
                *state = (state.1, last, Instant::now());
            }
            for a in &p.approvals {
                if seen.insert(a.id) && previous.is_some() {
                    self.arrival.insert(a.id, Instant::now());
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
        let t = self
            .arrival
            .get(&id)
            .map_or(1., |start| self.elapsed(*start, 160.));
        view.opacity(t).relative().top(px((1. - t) * 6.))
    }
    pub fn stream(&self, id: Uuid, seq: u64) -> f32 {
        self.streams
            .get(&id)
            .filter(|s| seq > s.0)
            .map_or(1., |s| self.elapsed(s.2, 90.))
    }
    pub fn navigate(&mut self, old: Option<Uuid>, new: Option<Uuid>) {
        self.opening = new.is_some();
        if let Some((id, _)) = &self.card
            && (new == Some(*id) || old == Some(*id))
        {
            let from = self
                .flight
                .as_ref()
                .map_or(f32::from(old.is_some()), |f| f.sample(240.));
            self.flight = Some(Transition {
                start: Instant::now(),
                from,
                to: f32::from(new == Some(*id)),
            });
        } else {
            self.flight = None;
        }
        self.changed = Some(Instant::now());
    }
    pub fn card_progress(&self) -> Option<f32> {
        let flight = self.flight.as_ref()?;
        if self.elapsed(flight.start, 240.) >= 1. {
            None
        } else {
            Some(flight.sample(240.))
        }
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
    pub fn page(&self, view: Div) -> Div {
        let t = self.changed.map_or(1., |start| self.elapsed(start, 240.));
        view.opacity(0.4 + 0.6 * t)
            .relative()
            .left(px(if self.opening { 16. } else { -16. } * (1. - t)))
    }
    pub fn toggle(&self, key: &str, active: bool, ms: f32, initial: bool) -> f32 {
        if self.reduced {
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
        motion.card = Some((id, "Issue".into()));
        motion.navigate(None, Some(id));
        motion.flight.as_mut().unwrap().start -= std::time::Duration::from_millis(80);
        motion.navigate(Some(id), None);
        let reverse = motion.flight.unwrap();
        assert!(reverse.from > 0. && reverse.from < 1.);
        assert_eq!(reverse.to, 0.);
    }
}
