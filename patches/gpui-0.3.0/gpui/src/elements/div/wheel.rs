use crate::{App, EntityId, OngoingScroll, Pixels, Point, ScrollDelta, Window};
use gpui_scheduler::Instant;
use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

const GLIDE: Duration = Duration::from_millis(150);

#[derive(Debug, Default)]
pub(crate) struct ScrollInput {
    pub gesture: OngoingScroll,
    pub max_offset: Point<Pixels>,
    target: Point<Pixels>,
    last: Point<Pixels>,
    steps: VecDeque<(Instant, Point<Pixels>)>,
    frame_pending: bool,
}

impl ScrollInput {
    pub fn cancel(&mut self) {
        self.steps.clear();
    }

    pub fn is_discrete(delta: ScrollDelta) -> bool {
        // Windows also sends fractional lines for high-resolution wheels.
        matches!(delta, ScrollDelta::Lines(p) if p.x.fract() == 0. && p.y.fract() == 0.)
    }

    pub fn push(&mut self, offset: Point<Pixels>, delta: Point<Pixels>, now: Instant) {
        let remaining = self.target - offset;
        if self.steps.is_empty()
            || self.last != offset
            || remaining.x.as_f32() * delta.x.as_f32() < 0.
            || remaining.y.as_f32() * delta.y.as_f32() < 0.
        {
            self.cancel();
            self.last = offset;
            self.target = offset;
        }
        let target = (self.target + delta).clamp(&-self.max_offset, &Point::default());
        if target != self.target {
            self.steps.push_back((now, target - self.target));
            self.target = target;
        }
    }

    fn advance(&mut self, offset: &mut Point<Pixels>, now: Instant) {
        if self.steps.is_empty() || *offset != self.last {
            self.cancel();
            return;
        }
        // Each notch eases independently. A burst adds velocity without
        // restarting earlier steps, even when several arrive in one frame.
        let mut next = self.target;
        self.steps.retain(|&(start, delta)| {
            let elapsed = now.duration_since(start);
            if elapsed >= GLIDE {
                return false;
            }
            let t = elapsed.as_secs_f32() / GLIDE.as_secs_f32();
            next -= delta * ((1. - t).powi(3) * (1. + 3. * t));
            true
        });
        self.last = next.clamp(&-self.max_offset, &Point::default());
        *offset = self.last;
    }

    pub fn schedule(
        input: &Rc<RefCell<Self>>,
        offset: &Rc<RefCell<Point<Pixels>>>,
        view: EntityId,
        window: &Window,
    ) {
        let mut state = input.borrow_mut();
        if state.frame_pending || state.steps.is_empty() {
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
