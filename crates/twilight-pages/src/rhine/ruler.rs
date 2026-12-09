//! Bounded album ruler, ported from Rhine 0.2.9 music-ruler.ts (08f3719).
//! Runtime-neutral state: rendering only consumes the visible slots below.
const CAPACITY: i32 = 12;
const OVERSCAN: i32 = 2;
const POOL_SIZE: usize = (CAPACITY + OVERSCAN * 2) as usize;
const ANCHOR: i32 = 5;
const RIPPLE_SECONDS: f32 = 0.56;

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    value: f32,
    velocity: f32,
}
impl Spring {
    fn at(value: f32) -> Self {
        Self {
            value,
            velocity: 0.,
        }
    }
    fn approach(&mut self, target: f32, dt: f32, instant: bool) {
        if instant || ((self.value - target).abs() < 0.001 && self.velocity.abs() < 0.01) {
            self.value = target;
            self.velocity = 0.;
            return;
        }
        let frequency = 10. / 0.46;
        let delta = self.value - target;
        let decay = (-frequency * dt).exp();
        let advance = (self.velocity + frequency * delta) * dt;
        self.value = target + (delta + advance) * decay;
        self.velocity = (self.velocity - frequency * advance) * decay;
    }
}

#[derive(Clone, Debug)]
struct Slot {
    ordinal: i32,
    x: f32,
    offset: Spring,
    presence: Spring,
    height: Spring,
    opacity: Spring,
    reveal_at: f32,
    ripple_at: f32,
    hovered: bool,
    focused: bool,
}
impl Slot {
    fn new(ordinal: i32) -> Self {
        Self {
            ordinal,
            x: ordinal as f32 * 11.,
            offset: Spring::default(),
            presence: Spring::default(),
            height: Spring::at(10.),
            opacity: Spring::at(0.28),
            reveal_at: 0.,
            ripple_at: f32::NEG_INFINITY,
            hovered: false,
            focused: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Mark {
    pub pool_slot: usize,
    pub album_row: usize,
    pub step: i32,
    pub x: f32,
    pub height: f32,
    pub opacity: f32,
    pub presence: f32,
    pub active: bool,
    pub highlighted: bool,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Frame {
    pub width: f32,
    pub full_height: f32,
    pub tick_width: f32,
    pub gap: f32,
    pub overflowing: bool,
    pub marks: Vec<Mark>,
}
#[derive(Clone, Debug)]
pub(super) struct Ruler {
    group: String,
    count: i32,
    selected: i32,
    physical_row: i32,
    initialized: bool,
    looping: bool,
    small: bool,
    clock: f32,
    scroll: Spring,
    width: Spring,
    slots: [Slot; POOL_SIZE],
}
impl Default for Ruler {
    fn default() -> Self {
        Self {
            group: String::new(),
            count: 0,
            selected: 0,
            physical_row: 0,
            initialized: false,
            looping: true,
            small: false,
            clock: 0.,
            scroll: Spring::default(),
            width: Spring::default(),
            slots: std::array::from_fn(|i| Slot::new(i as i32)),
        }
    }
}
impl Ruler {
    pub(super) fn hover(&mut self, slot: usize, hovered: bool) {
        if let Some(slot) = self.slots.get_mut(slot) {
            slot.hovered = hovered;
        }
    }
    pub(super) fn focus(&mut self, slot: usize, focused: bool) {
        if let Some(slot) = self.slots.get_mut(slot) {
            slot.focused = focused;
        }
    }
    pub(super) fn frame(
        &mut self,
        group: &str,
        count: usize,
        physical_row: i32,
        looping: bool,
        small: bool,
        dt: f32,
        instant: bool,
    ) -> Frame {
        let (tick, gap, full, rest, hover) = if small {
            (2., 6., 21., 8., 16.)
        } else {
            (3., 8., 30., 10., 22.)
        };
        let step = tick + gap;
        let previous_step = if self.small { 8. } else { 11. };
        if self.small != small {
            let ratio = step / previous_step;
            self.width.value *= ratio;
            self.width.velocity *= ratio;
            for slot in &mut self.slots {
                slot.x *= ratio;
                slot.offset.value *= ratio;
                slot.offset.velocity *= ratio;
            }
        }
        self.small = small;
        self.clock += dt.max(0.);
        let count = count as i32;
        let changed_group = self.group != group || self.count != count || self.looping != looping;
        let first = !self.initialized;
        let overflowing = count > CAPACITY;
        let valid = |ordinal: i32| {
            count > 0 && ((looping && overflowing) || (ordinal >= 0 && ordinal < count))
        };
        let row = if count > 0 {
            physical_row.rem_euclid(count)
        } else {
            0
        };
        if changed_group || first {
            self.selected = row;
        } else if physical_row != self.physical_row {
            self.selected = if looping && overflowing {
                self.selected + physical_row - self.physical_row
            } else {
                row
            };
        }
        self.group = group.into();
        self.count = count;
        self.looping = looping;
        self.physical_row = physical_row;
        let target_scroll = if !overflowing {
            0
        } else if looping {
            self.selected - ANCHOR
        } else {
            (self.selected - ANCHOR).clamp(0, count - CAPACITY)
        } as f32;
        let target_width = (count.min(CAPACITY) as f32 * step - gap).max(0.);
        if changed_group || first {
            self.scroll = Spring::at(target_scroll);
            let start = if overflowing {
                target_scroll.floor() as i32 - OVERSCAN
            } else {
                0
            };
            let mut ordinals = (start..start + POOL_SIZE as i32).collect::<Vec<_>>();
            ordinals.sort_by_key(|ordinal| {
                let visible = valid(*ordinal)
                    && *ordinal as f32 >= target_scroll
                    && (*ordinal as f32) < target_scroll + CAPACITY as f32;
                (!visible, *ordinal)
            });
            let mut used = [false; POOL_SIZE];
            for ordinal in ordinals {
                let x = (ordinal as f32 - target_scroll) * step;
                let index = (0..POOL_SIZE)
                    .filter(|i| !used[*i])
                    .min_by(|a, b| {
                        (self.slots[*a].x - x)
                            .abs()
                            .total_cmp(&(self.slots[*b].x - x).abs())
                    })
                    .unwrap();
                used[index] = true;
                let slot = &mut self.slots[index];
                let was_visible = slot.presence.value > 0.025
                    && slot.x + tick > 0.5
                    && slot.x < self.width.value - 0.5;
                slot.ordinal = ordinal;
                slot.offset.value = if first || instant || !was_visible {
                    0.
                } else {
                    slot.x - x
                };
                if first || instant || !was_visible {
                    slot.offset.velocity = 0.;
                }
                if !was_visible {
                    slot.presence = Spring::default();
                    slot.height = Spring::at(rest);
                    slot.opacity = Spring::at(0.28);
                }
                let order = (ordinal as f32 - target_scroll).clamp(0., CAPACITY as f32 - 1.);
                let delay = if first || instant { 0. } else { order * 0.024 };
                let changes_presence = if valid(ordinal) {
                    slot.presence.value < 0.025
                } else {
                    slot.presence.value > 0.025
                };
                slot.reveal_at = self.clock + if changes_presence { delay } else { 0. };
                slot.ripple_at = if first || instant {
                    f32::NEG_INFINITY
                } else {
                    self.clock + delay
                };
                slot.hovered = false;
            }
        }
        let instant = instant || first;
        self.scroll.approach(target_scroll, dt, instant);
        self.width.approach(target_width, dt, instant);
        if overflowing {
            let start = self.scroll.value.floor() as i32 - OVERSCAN;
            let end = start + POOL_SIZE as i32;
            for ordinal in start..end {
                if self.slots.iter().any(|slot| slot.ordinal == ordinal) {
                    continue;
                }
                let free = self.slots.iter().position(|slot| {
                    let x = (slot.ordinal as f32 - self.scroll.value) * step + slot.offset.value;
                    (slot.ordinal < start || slot.ordinal >= end)
                        && (slot.presence.value <= 0.025
                            || x + tick <= 0.5
                            || x >= self.width.value - 0.5)
                });
                let Some(index) = free else {
                    break;
                };
                let slot = &mut self.slots[index];
                slot.ordinal = ordinal;
                slot.offset = Spring::default();
                slot.presence = Spring::at(1.);
                slot.height = Spring::at(if ordinal == self.selected { full } else { rest });
                slot.opacity = Spring::at(if ordinal == self.selected { 1. } else { 0.28 });
                slot.reveal_at = 0.;
                slot.ripple_at = f32::NEG_INFINITY;
                slot.hovered = false;
                slot.focused = false;
            }
        }
        let mut frame = Frame {
            width: self.width.value.max(0.),
            full_height: full,
            tick_width: tick,
            gap,
            overflowing,
            marks: Vec::new(),
        };
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if instant {
                slot.reveal_at = self.clock;
                slot.ripple_at = f32::NEG_INFINITY;
            }
            let is_valid = valid(slot.ordinal);
            let active = is_valid && slot.ordinal == self.selected;
            let revealed = self.clock >= slot.reveal_at;
            let presence = if is_valid { revealed } else { !revealed };
            slot.presence
                .approach(u8::from(presence) as f32, dt, instant);
            slot.offset.approach(0., dt, instant);
            slot.x = (slot.ordinal as f32 - self.scroll.value) * step + slot.offset.value;
            let visible = is_valid
                && (instant || revealed)
                && slot.presence.value > 0.025
                && slot.x + tick > 0.5
                && slot.x < self.width.value - 0.5;
            let highlighted = visible && (slot.hovered || slot.focused);
            let progress = (self.clock - slot.ripple_at) / RIPPLE_SECONDS;
            let contraction = if !instant && is_valid && (0. ..1.).contains(&progress) {
                0.4 * (std::f32::consts::PI * progress).sin()
            } else {
                0.
            };
            slot.height.approach(
                if active {
                    full
                } else if highlighted {
                    hover
                } else {
                    rest * (1. - contraction)
                },
                dt,
                instant,
            );
            slot.opacity.approach(
                if active || highlighted {
                    1.
                } else {
                    0.28 - contraction * 0.2
                },
                dt,
                instant,
            );
            if visible {
                frame.marks.push(Mark {
                    pool_slot: index,
                    album_row: slot.ordinal.rem_euclid(count) as usize,
                    step: slot.ordinal - self.selected,
                    x: slot.x,
                    height: slot.height.value.max(0.),
                    opacity: slot.opacity.value.clamp(0., 1.),
                    presence: slot.presence.value.clamp(0., 1.),
                    active,
                    highlighted,
                });
            }
        }
        self.initialized |= count > 0;
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_columns_have_one_clickable_mark_per_album() {
        let mut ruler = Ruler::default();
        let frame = ruler.frame("ambient", 3, 0, true, false, 0., false);
        assert_eq!(frame.width, 25.);
        assert_eq!(frame.marks.len(), 3);
        assert_eq!(frame.marks.iter().filter(|m| m.active).count(), 1);
        assert_eq!(
            frame.marks.iter().find(|m| m.album_row == 2).unwrap().step,
            2
        );
    }
    #[test]
    fn looping_window_selects_the_visible_previous_occurrence() {
        let mut ruler = Ruler::default();
        let frame = ruler.frame("large", 1000, 0, true, false, 0., true);
        let previous = frame.marks.iter().find(|m| m.album_row == 999).unwrap();
        assert_eq!(previous.step, -1);
        assert_eq!(frame.marks.len(), 12);
        let frame = ruler.frame("large", 1000, -1, true, false, 0.016, true);
        assert_eq!(
            frame.marks.iter().find(|m| m.active).unwrap().album_row,
            999
        );
        assert_eq!(
            frame.marks.iter().find(|m| m.album_row == 0).unwrap().step,
            1
        );
    }
    #[test]
    fn realistic_edges_do_not_wrap_and_phone_uses_source_geometry() {
        let mut ruler = Ruler::default();
        let frame = ruler.frame("large", 1000, 0, false, true, 0., true);
        assert_eq!(frame.width, 90.);
        assert_eq!(frame.full_height, 21.);
        assert!(frame.marks.iter().all(|m| m.album_row < 12));
        let frame = ruler.frame("large", 1000, 999, false, true, 0.016, true);
        assert!(frame.marks.iter().all(|m| m.album_row >= 988));
        assert_eq!(frame.marks.iter().find(|m| m.active).unwrap().step, 0);
    }
    #[test]
    fn repeated_input_and_reversal_keep_all_visible_slots_bounded() {
        let mut ruler = Ruler::default();
        ruler.frame("large", 1000, 0, true, false, 0., true);
        for row in (0..140).chain((0..140).rev()) {
            let frame = ruler.frame("large", 1000, row, true, false, 0.016, false);
            assert!(frame.marks.len() <= POOL_SIZE);
            assert!(
                frame
                    .marks
                    .iter()
                    .all(|m| m.x.is_finite() && m.height >= 0. && m.presence > 0.025)
            );
        }
        for _ in 0..90 {
            ruler.frame("large", 1000, 0, true, false, 0.016, false);
        }
        let frame = ruler.frame("large", 1000, 0, true, false, 0.016, false);
        assert_eq!(frame.marks.iter().filter(|m| m.active).count(), 1);
        assert_eq!(frame.marks.iter().find(|m| m.active).unwrap().album_row, 0);
    }
}
