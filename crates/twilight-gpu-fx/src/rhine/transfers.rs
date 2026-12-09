use super::scene::{ArchiveCell, Spring};

#[derive(Debug, Clone)]
struct Disc {
    cell: ArchiveCell,
    album: String,
    lift: Spring,
    yaw: Spring,
    aligning: bool,
}
#[derive(Default, Debug, Clone)]
pub(super) struct Transfers {
    active: Option<Disc>,
    returning: Vec<Disc>,
    moving: bool,
}
impl Transfers {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn changing_cell(&self, cell: ArchiveCell) -> bool {
        self.active.as_ref().is_some_and(|old| old.cell != cell)
    }
    pub(super) fn moving(&self) -> bool {
        self.moving || !self.returning.is_empty()
    }
    pub(super) fn highest_return(&self) -> f32 {
        self.returning
            .iter()
            .map(|d| d.lift.value)
            .fold(0., f32::max)
    }
    pub(super) fn returning_count(&self) -> usize {
        self.returning.len()
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn step(
        &mut self,
        cell: ArchiveCell,
        album: &str,
        desired: f32,
        yaw: f32,
        dt: f32,
        reduced: bool,
        detail: bool,
    ) {
        let changed = self
            .active
            .as_ref()
            .is_some_and(|d| d.cell != cell || d.album != album);
        if reduced {
            self.reset();
        }
        if changed && !reduced {
            if let Some(mut old) = self.active.take() {
                // A replacement at the same physical slot is a content update,
                // not a second case. Different loop occurrences are distinct.
                if old.cell != cell && old.lift.value > 0.0001 {
                    old.aligning = old.yaw.value.abs() > 0.0001;
                    self.returning.push(old);
                }
            }
            let reused = self
                .returning
                .iter()
                .position(|d| d.cell == cell && d.album == album)
                .map(|i| self.returning.swap_remove(i));
            self.active = Some(reused.unwrap_or_else(|| Disc {
                cell,
                album: album.into(),
                lift: Spring::default(),
                yaw: Spring::default(),
                aligning: false,
            }));
            self.moving = true;
        }
        for old in &mut self.returning {
            old.yaw.step(0., 9., dt, false);
            if old.aligning && old.yaw.value.abs() > 0.001 {
                continue;
            }
            old.aligning = false;
            old.lift.step(0., if detail { 9. } else { 4.5 }, dt, false);
        }
        self.returning
            .retain(|o| o.lift.value > 0.0001 || o.yaw.value.abs() > 0.0001);
        let a = self.active.get_or_insert_with(|| Disc {
            cell,
            album: album.into(),
            lift: Spring::default(),
            yaw: Spring::default(),
            aligning: false,
        });
        if self.moving {
            let near_aligner = self.returning.iter().any(|o| {
                o.aligning && o.cell.lane == cell.lane && (o.cell.row - cell.row).abs() < 5
            });
            a.lift.step(
                if near_aligner { 0. } else { desired },
                if detail { 9. } else { 4.2 },
                dt,
                false,
            );
            a.yaw.step(yaw, 9., dt, false);
            if !near_aligner
                && (a.lift.value - desired).abs() < 0.0001
                && (a.yaw.value - yaw).abs() < 0.0001
            {
                self.moving = false;
            }
        } else {
            a.lift = Spring {
                value: desired,
                velocity: 0.,
            };
            a.yaw = Spring {
                value: yaw,
                velocity: 0.,
            };
        }
    }
    pub(super) fn pose(&self, cell: ArchiveCell, album: &str) -> Option<(f32, f32)> {
        self.active
            .iter()
            .chain(&self.returning)
            .find(|d| d.cell == cell && d.album == album)
            .map(|d| (d.lift.value, d.yaw.value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cell(n: i32) -> ArchiveCell {
        ArchiveCell {
            lane: 0,
            row: 12 + n,
        }
    }
    #[test]
    fn returning_case_is_reclaimed_at_its_current_height() {
        let mut t = Transfers::default();
        t.step(cell(0), "A", 3.47, 0., 0., false, true);
        t.step(cell(1), "B", 3.47, 0., 0.1, false, true);
        let old = t.pose(cell(0), "A").unwrap().0;
        assert!(old > 0. && old < 3.47);
        let new = t.pose(cell(1), "B").unwrap().0;
        assert!(new > 0. && new < 3.47);
        t.step(cell(0), "A", 3.47, 0., 0., false, true);
        assert_eq!(t.pose(cell(0), "A").unwrap().0, old);
        assert_eq!(t.returning_count(), 1);
        for _ in 0..180 {
            t.step(cell(0), "A", 3.47, 0., 1. / 60., false, true);
        }
        assert!(!t.moving());
        assert!(t.pose(cell(1), "B").is_none());
    }
    #[test]
    fn rotated_case_aligns_before_lowering_and_reduced_motion_settles() {
        let mut t = Transfers::default();
        t.step(cell(0), "A", 3.47, 0.4, 0., false, true);
        t.step(cell(1), "B", 3.47, 0., 0.04, false, true);
        let old = t.pose(cell(0), "A").unwrap();
        assert_eq!(old.0, 3.47);
        assert!(old.1 > 0. && old.1 < 0.4);
        assert_eq!(t.pose(cell(1), "B").unwrap().0, 0.);
        t.step(cell(2), "C", 3.47, 0., 0., true, true);
        assert!(!t.moving());
        assert_eq!(t.pose(cell(2), "C"), Some((3.47, 0.)));
    }
}
