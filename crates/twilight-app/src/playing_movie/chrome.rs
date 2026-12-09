use std::time::{Duration, Instant};
#[derive(Default)]
pub struct CinemaChrome {
    active: bool,
    shown: bool,
    last: Option<(f32, f32)>,
    hide: Option<Instant>,
}
impl CinemaChrome {
    pub fn tick(
        &mut self,
        active: bool,
        point: Option<(f32, f32)>,
        height: f32,
        hold: bool,
        now: Instant,
    ) -> bool {
        if !active {
            *self = Self::default();
            return true;
        }
        if !self.active {
            self.active = true;
            self.last = point;
            return false;
        }
        let moved = point != self.last;
        let previous = self.last;
        self.last = point;
        if let Some((_, y)) = point {
            let bottom = height - y;
            let trigger = (-8. ..=48.).contains(&bottom);
            if !self.shown
                && moved
                && trigger
                && (bottom <= 8. || previous.is_some_and(|p| y > p.1))
            {
                self.shown = true;
                self.hide = None;
            }
            if self.shown && moved && trigger {
                self.hide = None;
            }
        }
        if self.shown {
            if hold {
                self.hide = None;
            } else if now >= *self.hide.get_or_insert(now + Duration::from_millis(1600)) {
                self.shown = false;
                self.hide = None;
            }
        }
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_downward_entry_reveals_and_a_control_holds_the_chrome() {
        let mut c = CinemaChrome::default();
        let now = Instant::now();
        assert!(!c.tick(true, Some((80., 774.)), 800., false, now));
        assert!(!c.tick(true, Some((80., 763.)), 800., false, now));
        assert!(c.tick(true, Some((80., 770.)), 800., false, now));
        assert!(c.tick(
            true,
            Some((80., 104.)),
            800.,
            true,
            now + Duration::from_secs(2)
        ));
        let left = now + Duration::from_secs(3);
        assert!(c.tick(true, None, 800., false, left));
        assert!(c.tick(true, None, 800., false, left + Duration::from_millis(1599)));
        assert!(!c.tick(true, None, 800., false, left + Duration::from_millis(1600)));
        assert!(c.tick(
            true,
            Some((80., 794.)),
            800.,
            false,
            left + Duration::from_secs(2)
        ));
        assert!(c.tick(false, None, 800., false, left));
    }
}
