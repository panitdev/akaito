use super::{Div, HashMap, Instant, Progress, Styled, Uuid, px};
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
    arrival: HashMap<Uuid, (Instant, Rc<Cell<f32>>)>,
    pub reduced: bool,
    pub repaint: Cell<bool>,
    logo: super::logo::Pen,
}
impl Motion {
    pub fn approvals(&mut self, old: &HashMap<Uuid, Progress>, new: &HashMap<Uuid, Progress>) {
        self.arrival
            .retain(|_, (t, _)| t.elapsed().as_millis() < 160);
        for (id, progress) in new {
            for approval in &progress.approvals {
                if old
                    .get(id)
                    .is_some_and(|p| !p.approvals.iter().any(|a| a.id == approval.id))
                {
                    self.arrival
                        .insert(approval.id, (Instant::now(), Default::default()));
                }
            }
        }
    }
    /// The frame of the logo to paint, or None once it is finished.
    pub fn logo(&mut self) -> Option<f32> {
        let frame = self.logo.advance(Instant::now(), self.reduced);
        if frame.is_some() {
            self.repaint.set(true)
        }
        frame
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
    fn only_new_approvals_in_loaded_runs_arrive() {
        let mut motion = Motion::default();
        let run = Uuid::new_v4();
        let id = Uuid::new_v4();
        let old = HashMap::from([(run, Progress::default())]);
        let mut new = old.clone();
        new.get_mut(&run).unwrap().approvals.push(
            serde_json::from_value(serde_json::json!({
                "id":id, "run_id":run, "actor_id":Uuid::new_v4(), "department_id":Uuid::new_v4(),
                "summary":"Write export.csv", "kind":"File", "expires_at":1000
            }))
            .unwrap(),
        );
        motion.approvals(&HashMap::new(), &new);
        motion.approvals(&new, &new);
        assert!(motion.arrival.is_empty());
        motion.approvals(&old, &new);
        assert!(motion.arrival.contains_key(&id));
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
