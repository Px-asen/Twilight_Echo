//! A bounded page has many songs but only a few CSS states. Share immutable styles,
//! not focus handles, hover targets, transitions, or row identity.
use super::{row_motion::node, *};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use twilight_theme::native_style::{ComputedStyle, Element};
use twilight_ui::native_style_scope::StyleContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Row {
        hover: bool,
        focus: bool,
        visible: bool,
    },
    Edge {
        hover: bool,
    },
    Title,
    Artist,
    Album,
    Favorite {
        liked: bool,
        enabled: bool,
        hover: bool,
    },
    Link {
        album: bool,
        enabled: bool,
        hover: bool,
        focus: bool,
        visible: bool,
    },
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Classes {
    active: bool,
    selected: bool,
}
impl Classes {
    fn row(self) -> Element {
        let mut n = node("tr", &["track-row"]);
        if self.active {
            n.classes.push("track-playing".into());
        }
        if self.selected {
            n.classes.push("track-selected".into());
        }
        n
    }
}
struct Cache {
    body: StyleContext,
    styles: RefCell<HashMap<(Classes, Part), Rc<ComputedStyle>>>,
}
#[derive(Clone)]
pub(super) struct Table(Rc<Cache>);
impl Table {
    pub(super) fn for_body(body: StyleContext, w: &mut Window, cx: &mut App) -> Self {
        let state = w.use_keyed_state("search-result-component-css", cx, |_, _| None::<Self>);
        if let Some(existing) = state
            .read(cx)
            .as_ref()
            .filter(|c| c.0.body.same_cascade(&body))
        {
            return existing.clone();
        }
        let fresh = Self(Rc::new(Cache {
            body,
            styles: Default::default(),
        }));
        state.update(cx, |v, _| *v = Some(fresh.clone()));
        fresh
    }
    pub(super) fn row(&self, active: bool, selected: bool) -> Row {
        Row {
            table: self.clone(),
            classes: Classes { active, selected },
        }
    }
}
pub(super) struct Row {
    table: Table,
    classes: Classes,
}
impl Row {
    pub(super) fn style(&self, part: Part) -> Rc<ComputedStyle> {
        let cache = &self.table.0;
        let key = (self.classes, part);
        if let Some(css) = cache.styles.borrow().get(&key) {
            return css.clone();
        }
        let mut n = self.classes.row().attribute("data-te-interactive", "");
        let value = match part {
            Part::Row {
                hover,
                focus,
                visible,
            } => {
                n.state.hover = hover;
                n.state.focus = focus;
                n.state.focus_visible = visible;
                cache.body.compute(n)
            }
            Part::Edge { hover } => {
                let mut row = self.classes.row();
                row.state.hover = hover;
                let mut td = node("td", &["col-info"]);
                td.state.hover = hover;
                cache.body.descendant(row).compute(td)
            }
            p => {
                let row = cache.body.descendant(n);
                match p {
                    Part::Title | Part::Artist => {
                        row.descendant(node("td", &["col-info"])).compute(node(
                            "div",
                            &[if p == Part::Title {
                                "track-title"
                            } else {
                                "track-artist"
                            }],
                        ))
                    }
                    Part::Album => row.compute(node("td", &["col-album"])),
                    Part::Favorite {
                        liked,
                        enabled,
                        hover,
                    } => {
                        let mut n = node("button", &["btn-like"]);
                        if liked {
                            n.classes.push("liked".into())
                        }
                        n.state.disabled = !enabled;
                        n.state.hover = hover;
                        row.descendant(node("td", &["col-like"])).compute(n)
                    }
                    Part::Link {
                        album,
                        enabled,
                        hover,
                        focus,
                        visible,
                    } => {
                        let parent = if album {
                            row.descendant(node("td", &["col-album"]))
                        } else {
                            row.descendant(node("td", &["col-info"]))
                                .descendant(node("div", &["track-artist"]))
                        };
                        let mut n = if enabled {
                            node("button", &["metadata-link"])
                        } else {
                            node("span", &[])
                        };
                        n.state.hover = hover;
                        n.state.focus = focus;
                        n.state.focus_visible = visible;
                        parent.compute(n)
                    }
                    _ => unreachable!(),
                }
            }
        };
        let style = Rc::new(value);
        cache.styles.borrow_mut().insert(key, style.clone());
        style
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use twilight_theme::native_style::NativeStylesheet;
    #[core::prelude::v1::test]
    fn shared_css_separates_interaction_states_and_invalidates_cascade_changes() {
        let sheet = Arc::new(
            NativeStylesheet::parse(
                ".track-title { color:var(--probe-ink) } .track-row:hover { color:red }",
            )
            .unwrap(),
        );
        let make = |ink: &str, width: f32| {
            StyleContext::document(
                sheet.clone(),
                [("--probe-ink".into(), ink.into())].into_iter().collect(),
                &Default::default(),
            )
            .with_viewport(width, 700.)
        };
        let body = make("blue", 900.);
        assert!(body.same_cascade(&make("blue", 900.)));
        assert!(!body.same_cascade(&make("green", 900.)));
        assert!(!body.same_cascade(&make("blue", 700.)));
        let table = Table(Rc::new(Cache {
            body,
            styles: Default::default(),
        }));
        let first = table.row(false, false);
        let second = table.row(false, false);
        assert!(Rc::ptr_eq(
            &first.style(Part::Title),
            &second.style(Part::Title)
        ));
        let hot = first.style(Part::Row {
            hover: true,
            focus: false,
            visible: false,
        });
        let cold = second.style(Part::Row {
            hover: false,
            focus: false,
            visible: false,
        });
        assert_ne!(hot.properties.get("color"), cold.properties.get("color"));
    }
}
