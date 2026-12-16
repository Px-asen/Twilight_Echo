use crate::{App, EntityId, OngoingScroll, Pixels, Point, ScrollDelta, Window, px};
use gpui_scheduler::Instant;
use std::{cell::RefCell, rc::Rc};

/// Exponential smoothing time constant for mouse wheel scrolling.
/// Gives immediate initial velocity (no ease-in dead-zone) and merges
/// non-uniform wheel bursts into a continuous velocity curve at display Hz.
const WHEEL_TAU_SECS: f32 = 0.055;
const WHEEL_SNAP_EPSILON_PX: f32 = 0.25;

#[derive(Debug, Default)]
pub(crate) struct ScrollInput {
    pub gesture: OngoingScroll,
    pub max_offset: Point<Pixels>,
    target: Point<Pixels>,
    last: Point<Pixels>,
    last_tick: Option<Instant>,
    active: bool,
    frame_pending: bool,
}

impl ScrollInput {
    pub fn cancel(&mut self) {
        self.active = false;
        self.last_tick = None;
    }

    pub fn is_discrete(delta: ScrollDelta) -> bool {
        matches!(delta, ScrollDelta::Lines(_))
    }

    pub fn push(&mut self, offset: Point<Pixels>, delta: Point<Pixels>, now: Instant) {
        let remaining = self.target - offset;
        if !self.active
            || self.last != offset
            || remaining.x.as_f32() * delta.x.as_f32() < 0.
            || remaining.y.as_f32() * delta.y.as_f32() < 0.
        {
            self.last = offset;
            self.target = offset;
            self.last_tick = Some(now);
        }
        let target = (self.target + delta).clamp(&-self.max_offset, &Point::default());
        if target != self.target {
            self.target = target;
            self.active = true;
            if self.last_tick.is_none() {
                self.last_tick = Some(now);
            }
        }
    }

    fn advance(&mut self, offset: &mut Point<Pixels>, now: Instant) {
        if !self.active || *offset != self.last {
            self.cancel();
            return;
        }
        let dt = self
            .last_tick
            .replace(now)
            .map_or(1. / 120., |prev| now.duration_since(prev).as_secs_f32())
            .clamp(0.0005, 0.05);
        let alpha = 1. - (-dt / WHEEL_TAU_SECS).exp();
        // Layout can shrink the range between the wheel event and the next frame.
        self.target = self.target.clamp(&-self.max_offset, &Point::default());
        let next = (*offset + (self.target - *offset) * alpha)
            .clamp(&-self.max_offset, &Point::default());
        // At large offsets a subpixel step can round back to the same f32.
        let settle = |prev: Pixels, next: Pixels, target: Pixels| {
            if next == prev || (target - next).abs() <= px(WHEEL_SNAP_EPSILON_PX) {
                target
            } else {
                next
            }
        };
        self.last.x = settle(offset.x, next.x, self.target.x);
        self.last.y = settle(offset.y, next.y, self.target.y);
        *offset = self.last;
        if self.last == self.target {
            self.cancel();
        }
    }

    pub fn schedule(
        input: &Rc<RefCell<Self>>,
        offset: &Rc<RefCell<Point<Pixels>>>,
        view: EntityId,
        window: &Window,
    ) {
        let mut state = input.borrow_mut();
        if state.frame_pending || !state.active {
            return;
        }
        state.frame_pending = true;
        let input = Rc::downgrade(input);
        let offset = Rc::downgrade(offset);
        window.on_next_frame(move |window, cx: &mut App| {
            let (Some(input), Some(offset)) = (input.upgrade(), offset.upgrade()) else {
                return;
            };
            let before = *offset.borrow();
            let mut state = input.borrow_mut();
            state.frame_pending = false;
            state.advance(&mut offset.borrow_mut(), cx.background_executor().now());
            drop(state);
            if *offset.borrow() != before {
                cx.notify(view);
            }
            Self::schedule(&input, &offset, view, window);
        });
    }
}
