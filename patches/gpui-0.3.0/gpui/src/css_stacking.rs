//! Lexicographic CSS stacking paths shared by painting and pointer targeting.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CssStackingStyle {
    pub identity: u64,
    pub z_index: Option<i32>,
    pub isolate: bool,
}
pub(crate) type StackingKey = Vec<(i64, i64, u64)>;
#[derive(Clone, Debug, Default)]
pub(crate) struct StackingCursor {
    frames: Vec<StackFrame>,
    sequence: u64,
    current: StackingKey,
}
#[derive(Clone, Debug)]
struct StackFrame {
    identity: Option<u64>,
    context: StackingKey,
}
impl StackingCursor {
    pub fn active(&self) -> bool {
        !self.frames.is_empty()
    }
    pub fn begin(&mut self, style: Option<CssStackingStyle>, isolate: bool, anchor: usize) -> bool {
        if style.is_none() && (!isolate || !self.active()) {
            return false;
        }
        if let Some(style) = style
            && self
                .frames
                .last()
                .is_some_and(|f| f.identity == Some(style.identity))
        {
            return false;
        }
        self.sequence += 1;
        let own_context =
            !self.active() || isolate || style.is_some_and(|s| s.isolate || s.z_index.is_some());
        let mut context = self
            .frames
            .last()
            .map(|f| f.context.clone())
            .unwrap_or_else(|| vec![(anchor as i64, 0, 0)]);
        if self.active() && own_context {
            let z = style.and_then(|s| s.z_index).unwrap_or(0);
            context.push((i64::from(z.signum()), i64::from(z), self.sequence));
        }
        self.current = context.clone();
        self.current
            .push((if own_context { -2 } else { 0 }, 0, self.sequence));
        self.frames.push(StackFrame {
            identity: style.map(|s| s.identity),
            context,
        });
        true
    }
    pub fn content(&mut self) {
        if let Some(frame) = self.frames.last() {
            self.sequence += 1;
            self.current = frame.context.clone();
            self.current.push((0, 0, self.sequence));
        }
    }
    pub fn end(&mut self) {
        self.frames.pop();
        self.current.clear();
        self.content();
    }
    pub fn key(&self, order: usize) -> StackingKey {
        if !self.active() {
            return vec![(order as i64, 0, 0)];
        }
        let mut key = self.current.clone();
        key.push((0, 0, order as u64));
        key
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
