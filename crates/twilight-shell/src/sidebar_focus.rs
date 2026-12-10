//! Keep focus on the same navigation identity through repaint, expanding and collapsing groups.
use crate::view_model::{NavigationPageEntry, ShellAction, ShellActions, ShellViewModel};
use gpui::{prelude::*, *};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Clone)]
struct Group {
    id: String,
    toggle: String,
    first: String,
    expanded: bool,
}
impl Group {
    fn destination(&self, key: &str) -> Option<(&str, bool)> {
        match key {
            "right" => Some((&self.first, !self.expanded)),
            "left" => Some((&self.toggle, self.expanded)),
            _ => None,
        }
    }
}
const TOOLS: [&str; 2] = ["nav-tool-import", "nav-tool-edit-pages"];
fn tool_destination(current: &str, key: &str) -> Option<&'static str> {
    let index = TOOLS.iter().position(|name| *name == current)?;
    match key {
        "home" => Some(TOOLS[0]),
        "end" => Some(TOOLS[1]),
        "up" | "down" => Some(TOOLS[1 - index]),
        _ => None,
    }
}
#[derive(Default)]
struct Bindings {
    handles: BTreeMap<String, FocusHandle>,
    groups: BTreeMap<String, Group>,
}
#[derive(Default, Clone)]
pub(super) struct Keys(Rc<Bindings>);
#[derive(Default)]
pub struct SidebarFocus {
    keys: Keys,
    pages: Vec<NavigationPageEntry>,
    expanded: Vec<String>,
    initialized: bool,
}
impl SidebarFocus {
    pub(super) fn sync(&mut self, model: &ShellViewModel, cx: &mut App) {
        if self.initialized && self.pages == model.pages && self.expanded == model.expanded_groups {
            return;
        }
        let mut rows = BTreeMap::new();
        let mut groups = BTreeMap::new();
        let mut add = |id: String| {
            rows.entry(id.clone()).or_insert_with(|| {
                self.keys
                    .0
                    .handles
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| cx.focus_handle())
            });
        };
        for tool in TOOLS {
            add(tool.to_owned())
        }
        add("nav-empty-edit".into());
        for entry in model.pages.iter().filter(|p| p.visible) {
            if let Some(id) = entry
                .group_id
                .as_ref()
                .filter(|_| entry.group_title.is_some())
            {
                let toggle = format!("nav-group-{id}");
                let child = format!("nav-child-{}", entry.id);
                let group = groups
                    .entry(toggle.clone())
                    .or_insert_with(|| Group {
                        id: id.clone(),
                        toggle: toggle.clone(),
                        first: child.clone(),
                        expanded: model.expanded_groups.contains(id),
                    })
                    .clone();
                groups.insert(child.clone(), group);
                add(toggle);
                add(child)
            } else {
                add(format!("nav-item-{}", entry.id));
            }
        }
        self.keys = Keys(Rc::new(Bindings {
            handles: rows,
            groups,
        }));
        self.pages.clone_from(&model.pages);
        self.expanded.clone_from(&model.expanded_groups);
        self.initialized = true;
    }
    pub fn focused(&self, window: &Window) -> Option<&str> {
        self.keys
            .0
            .handles
            .iter()
            .find(|(_, h)| h.is_focused(window))
            .map(|(k, _)| k.as_str())
    }
    pub(super) fn controls(&self) -> Keys {
        self.keys.clone()
    }
}
pub(super) fn button(
    row: Stateful<Div>,
    keys: Option<&Keys>,
    id: String,
    label: &str,
    actions: ShellActions,
    action: ShellAction,
) -> Stateful<Div> {
    let handle = keys.and_then(|k| k.0.handles.get(&id)).cloned();
    let has_key_binding = handle.is_some();
    let pointer_actions = actions.clone();
    let pointer_action = action.clone();
    // Focus on press, activate only on a completed click. Moving off the row
    // before releasing must leave both the route and its marker unchanged.
    let row = row.on_click(move |event, _, _| {
        if !has_key_binding || !event.is_keyboard() {
            pointer_actions.dispatch(&pointer_action);
        }
    });
    let (Some(keys), Some(handle)) = (keys, handle) else { return row };
    let mouse = handle.clone();
    let bindings = keys.clone();
    row.role(Role::Button)
        .aria_label(label.to_owned())
        .track_focus(&handle)
        .tab_stop(true)
        .on_mouse_down(MouseButton::Left, move |_, w, cx| mouse.focus(w, cx))
        .on_key_down(move |e, w, cx| {
            let m = &e.keystroke.modifiers;
            if m.alt || m.control || m.platform {
                return;
            }
            let key = e.keystroke.key.as_str();
            let b = &bindings.0;
            if matches!(key, "enter" | "space") {
                cx.stop_propagation();
                actions.dispatch(&action);
                return;
            }
            let target = if let Some(group) = b.groups.get(&id) {
                let Some((target, toggle)) = group.destination(key) else {
                    return;
                };
                if toggle {
                    actions.dispatch(&ShellAction::ToggleGroup(group.id.clone()));
                }
                target
            } else if let Some(target) = tool_destination(&id, key) {
                target
            } else {
                return;
            };
            cx.stop_propagation();
            if let Some(next) = b.handles.get(target).cloned() {
                w.on_next_frame(move |w, cx| next.focus(w, cx));
            }
        })
}
#[cfg(test)]
mod tests {
    use super::{Group, TOOLS, tool_destination};
    #[test]
    fn arrows_focus_visible_identities_without_toggling_twice() {
        let group = Group {
            id: "library".into(),
            toggle: "header".into(),
            first: "first-visible".into(),
            expanded: false,
        };
        assert_eq!(group.destination("right"), Some(("first-visible", true)));
        assert_eq!(group.destination("left"), Some(("header", false)));
        let group = Group {
            expanded: true,
            ..group
        };
        assert_eq!(group.destination("right"), Some(("first-visible", false)));
        assert_eq!(group.destination("left"), Some(("header", true)));
        assert_eq!(group.destination("escape"), None);
    }
    #[test]
    fn tools_wrap_and_do_not_consume_page_or_history_keys() {
        assert_eq!(tool_destination(TOOLS[1], "home"), Some(TOOLS[0]));
        assert_eq!(tool_destination(TOOLS[0], "end"), Some(TOOLS[1]));
        assert_eq!(tool_destination(TOOLS[1], "down"), Some(TOOLS[0]));
        assert_eq!(tool_destination(TOOLS[0], "up"), Some(TOOLS[1]));
        assert_eq!(tool_destination(TOOLS[0], "left"), None);
        assert_eq!(tool_destination("nav-item-local-home", "down"), None);
    }
}
