use super::{HashMap, Instant, Uuid};

use std::cell::{Cell, RefCell};

fn ease(x: f32) -> f32 {
    charlotte_gpui::motion::cubic_bezier(x, [0.2, 0., 0., 1.])
}
type StatusChange = (String, String, Option<Instant>);
#[derive(Default)]
pub struct Motion {
    statuses: RefCell<HashMap<(Uuid, bool), StatusChange>>,
    pub reduced: bool,
    pub repaint: Cell<bool>,
    logo: super::logo::Pen,
}
impl Motion {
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
        assert_eq!(motion.elapsed(Instant::now(), 240.), 1.);
        assert!(!motion.repaint.get());
        for i in 0..100 {
            assert!(ease(i as f32 / 100.) <= ease((i + 1) as f32 / 100.));
        }
    }

    #[test]
    fn status_retargets_without_restarting() {
        let motion = Motion::default();
        let id = Uuid::new_v4();
        assert_eq!(motion.status(id, "queued", false).1, 1.);
        assert_eq!(motion.status(id, "running", false).0, "queued");
        let started = motion.statuses.borrow()[&(id, false)].2;
        motion.status(id, "running", false);
        assert_eq!(motion.statuses.borrow()[&(id, false)].2, started);
    }
}
