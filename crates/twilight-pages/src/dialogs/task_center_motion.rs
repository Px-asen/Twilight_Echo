use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use twilight_ui::presence_motion::{Effect, FlowScope, Presence, Timing};

#[derive(Default)]
struct RecordStack {
    ids: Option<Vec<String>>,
    rows: BTreeMap<String, Presence>,
    flow: FlowScope,
    origin: Point<Pixels>,
}
pub(super) fn records(
    items: Vec<(String, AnyElement)>,
    tier: u32,
    w: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = w
        .use_keyed_state("task-center-record-motion", cx, |_, _| {
            Rc::new(RefCell::new(RecordStack::default()))
        })
        .read(cx)
        .clone();
    let t = Timing::new(tier, Effect::Record, w, cx);
    let ids = items.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let new = ids.iter().cloned().collect::<BTreeSet<_>>();
    let mut s = state.borrow_mut();
    let mounted = s.ids.is_some();
    if s.ids.as_ref() != Some(&ids) {
        s.flow.relocate_records(t.reflow_exit, t.tier);
    }
    let flow = s.flow.clone();
    let mut root=div().relative().ml(px(-8.)).mr(px(-8.)).flex().flex_col().flex_none();
    for (id, body) in items {
        let p = s.rows.entry(id.clone()).or_insert_with(|| {
            if mounted {
                Presence::closed()
            } else {
                Presence::default()
            }
        });
        if let Some(el) = p.render(
            &format!("history-{id}"),
            Some(body),
            Effect::Record,
            t,
            None,
            None,
            w,
            cx,
        ) {
            root = root.child(flow.wrap(&id, el));
        }
    }
    let prev = s.origin;
    s.rows.retain(|id, p| {
        if new.contains(id) {
            return true;
        }
        let Some(b) = p.bounds() else { return false };
        if let Some(el) = p.render(
            &format!("history-{id}"),
            None,
            Effect::Record,
            t,
            None,
            None,
            w,
            cx,
        ) {
            root.extend([div()
                .absolute()
                .top(b.top() - prev.y)
                .left(b.left() - prev.x)
                .child(el)
                .into_any_element()]);
            true
        } else {
            false
        }
    });
    s.ids = Some(ids);
    drop(s);
    root.child(
        canvas(
            move |b, _, _| {
                state.borrow_mut().origin = b.origin;
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0(),
    )
    .into_any_element()
}
