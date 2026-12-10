//! The same paged genre editor is embedded in the genre drawer and in Library Inbox.
use gpui::{Context, EventEmitter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use twilight_core::twilight_db::{TwilightDb, genre_store};
use twilight_ui::{ActiveLocaleState, UiLocale, l};
mod view;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub name: String,
    pub name_en: String,
    pub parent_id: Option<String>,
    pub ancestor_ids: Vec<String>,
    pub child_count: usize,
    pub user_modified: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Raw {
    pub provider: String,
    pub normalized: String,
    pub value: String,
    pub target_count: usize,
    pub ignored: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Page<T> {
    pub revision: i64,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<T>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pages {
    pub tree: Page<Node>,
    pub unmapped: Page<Raw>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Mode {
    Create,
    Update,
    CreateMap,
}
#[derive(Clone, Debug, Serialize)]
pub struct Draft {
    pub mode: Mode,
    pub id: Option<String>,
    pub name: String,
    pub en: String,
    pub parent: Option<String>,
    pub parent_label: String,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct State {
    pub opened: bool,
    pub busy: bool,
    pub saving: bool,
    pub error: String,
    pub blocked: bool,
    pub notice: String,
    pub pages: Option<Pages>,
    pub revision: Option<i64>,
    pub crumbs: Vec<(String, String)>,
    pub tree_search: String,
    pub tree_input: String,
    pub raw_search: String,
    pub raw_input: String,
    pub include_ignored: bool,
    pub tree_offset: usize,
    pub raw_offset: usize,
    pub draft: Option<Draft>,
    pub picking: bool,
    pub raw: Option<Raw>,
    pub target: Option<Node>,
}
impl State {
    pub fn ready(&self) -> bool {
        self.opened
            && !self.busy
            && !self.saving
            && !self.blocked
            && self.error.is_empty()
            && self.revision.is_some()
            && self.pages.is_some()
    }
    fn parent_allowed(&self, n: &Node) -> bool {
        self.draft
            .as_ref()
            .and_then(|d| d.id.as_ref())
            .is_none_or(|id| n.id != *id && !n.ancestor_ids.contains(id))
    }
    fn can_save(&self) -> bool {
        self.ready()
            && self.draft.as_ref().is_some_and(|d| {
                !d.name.trim().is_empty()
                    && !d.en.trim().is_empty()
                    && (d.mode != Mode::CreateMap || self.raw.is_some())
            })
    }
    fn queries(&self) -> (Value, Value) {
        let mut t = json!({"offset":self.tree_offset,"limit":20});
        if self.tree_search.is_empty() {
            t["parentId"] = json!(self.crumbs.last().map(|p| &p.0))
        } else {
            t["search"] = self.tree_search.clone().into()
        }
        let mut r = json!({"offset":self.raw_offset,"limit":20,"includeIgnored":self.include_ignored,"search":self.raw_search});
        if let Some(rev) = self.revision {
            t["revision"] = rev.into();
            r["revision"] = rev.into()
        }
        (t, r)
    }
}
#[derive(Clone, Debug)]
enum Act {
    Toggle,
    Refresh,
    TreeInput(String),
    RawInput(String),
    Search(bool),
    Clear,
    Root,
    Branch(Node),
    Crumb(usize),
    Page(bool, usize),
    Include,
    Select(Node),
    Create(bool),
    Name(bool, String),
    Pick,
    Parent(Option<Node>),
    Cancel,
    Raw(Raw),
    Target(Node),
    Save,
    Map,
    Ignore(bool),
}
pub struct Changed;
pub struct Workspace {
    pub inbox: bool,
    db: TwilightDb,
    pub state: State,
    generation: u64,
}
impl EventEmitter<Changed> for Workspace {}
impl Workspace {
    pub fn new(db: TwilightDb, inbox: bool) -> Self {
        Self {
            db,
            inbox,
            state: State::default(),
            generation: 0,
        }
    }
    /// Removing this surface must also stop its revision observer and forget its local drafts.
    pub fn unmount(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.state = State::default();
        cx.notify()
    }
    pub fn open(&mut self, cx: &mut Context<Self>) {
        if !self.state.opened {
            self.act(Act::Toggle, cx)
        }
    }
    fn observe(&self, cx: &mut Context<Self>) {
        let generation = self.generation;
        let db = self.db.clone();
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                if !weak
                    .update(cx, |v, _| v.generation == generation && v.state.opened)
                    .unwrap_or(false)
                {
                    return;
                }
                let db = db.clone();
                let rev = cx
                    .background_executor()
                    .spawn(async move {
                        twilight_core::twilight_db::library::get_browse_revision(&db, "genres")
                    })
                    .await;
                if let Ok(rev) = rev {
                    let _ = weak.update(cx, |v, cx| {
                        let s = &mut v.state;
                        if v.generation == generation
                            && s.opened
                            && !s.busy
                            && !s.saving
                            && !s.blocked
                            && s.revision.is_some_and(|r| r != rev)
                        {
                            s.blocked = true;
                            s.error = l(
                                ActiveLocaleState::current(cx),
                                "分类已在其他位置更新，请重新读取并核对后再操作；输入已保留。",
                                "Genres were updated elsewhere. Reload and verify before making changes; your input is kept.",
                            )
                            .into();
                            cx.notify()
                        }
                    });
                }
            }
        })
        .detach()
    }
    fn read(&mut self, cx: &mut Context<Self>) {
        let s = &mut self.state;
        if !s.opened {
            return;
        }
        s.busy = true;
        s.error.clear();
        let generation = self.generation;
        let (t, r) = s.queries();
        let db = self.db.clone();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            genre_store::workspace_read(&db, &t, &r)
                .map_err(|e| e.to_string())
                .and_then(|v| serde_json::from_value::<Pages>(v).map_err(|e| e.to_string()))
        });
        cx.spawn(async move |weak, cx| {
            let ret = task.await;
            let _ = weak.update(cx, |v, cx| {
                if v.generation != generation || !v.state.opened {
                    return;
                }
                let s = &mut v.state;
                s.busy = false;
                match ret {
                    Err(e) => {
                        s.error = e;
                        s.blocked = true
                    }
                    Ok(p)
                        if p.tree.revision != p.unmapped.revision
                            || s.revision.is_some_and(|r| r != p.tree.revision) =>
                    {
                        s.error = l(
                            ActiveLocaleState::current(cx),
                            "分类已发生变化，请重新读取后再操作。",
                            "Genres changed. Reload before continuing.",
                        )
                        .into();
                        s.blocked = true
                    }
                    Ok(p) => {
                        s.revision = Some(p.tree.revision);
                        s.blocked = false;
                        let reset_t = s.tree_offset > 0 && s.tree_offset >= p.tree.total;
                        let reset_r = s.raw_offset > 0 && s.raw_offset >= p.unmapped.total;
                        if reset_t || reset_r {
                            if reset_t {
                                s.tree_offset = 0
                            }
                            if reset_r {
                                s.raw_offset = 0
                            }
                            v.read(cx);
                            return;
                        }
                        if let Some(selected) = &s.raw {
                            s.raw = p
                                .unmapped
                                .items
                                .iter()
                                .find(|r| {
                                    r.provider == selected.provider
                                        && r.normalized == selected.normalized
                                })
                                .cloned();
                            if s.raw.is_none() {
                                s.target = None;
                            }
                        }
                        s.pages = Some(p);
                    }
                }
                cx.notify();
            });
        })
        .detach()
    }
    fn write(
        &mut self,
        map: bool,
        req: Value,
        notice: &'static str,
        clear: bool,
        cx: &mut Context<Self>,
    ) {
        self.state.saving = true;
        self.state.error.clear();
        self.state.notice.clear();
        cx.notify();
        let generation = self.generation;
        let db = self.db.clone();
        let task = cx.background_executor().spawn(async move {
            (if map {
                genre_store::workspace_map(&db, &req)
            } else {
                genre_store::workspace_edit(&db, &req)
            })
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |weak, cx| {
            let ret = task.await;
            let _ = weak.update(cx, |v, cx| {
                if ret.is_ok() {
                    cx.emit(Changed)
                }
                if generation != v.generation {
                    return;
                }
                let s = &mut v.state;
                s.saving = false;
                match ret {
                    Ok(rev) => {
                        s.revision = Some(rev);
                        s.notice = notice.into();
                        s.raw = None;
                        s.target = None;
                        s.picking = false;
                        if clear {
                            s.draft = None
                        }
                        v.read(cx);
                    }
                    Err(e) => {
                        let locale = ActiveLocaleState::current(cx);
                        s.blocked = true;
                        s.error = match locale {
                            UiLocale::ZhCn => {
                                format!("操作未确认：{e} 请重新读取并核对后再操作；输入已保留。")
                            }
                            UiLocale::EnUs => format!(
                                "Action unconfirmed: {e} Reload and verify before continuing; your input is kept."
                            ),
                        };
                        cx.notify()
                    }
                }
            });
        })
        .detach()
    }
    fn act(&mut self, a: Act, cx: &mut Context<Self>) {
        let locale = ActiveLocaleState::current(cx);
        let s = &mut self.state;
        if s.saving {
            return;
        }
        match a {
            Act::Toggle => {
                s.opened = !s.opened;
                self.generation = self.generation.wrapping_add(1);
                s.busy = false;
                if s.opened {
                    s.revision = None;
                    s.blocked = false;
                    self.read(cx);
                    self.observe(cx)
                }
            }
            Act::Refresh if s.opened && !s.busy => {
                s.revision = None;
                s.blocked = false;
                self.read(cx)
            }
            Act::TreeInput(v) => s.tree_input = v,
            Act::RawInput(v) => s.raw_input = v,
            Act::Name(en, v) => {
                if let Some(d) = &mut s.draft {
                    if en { d.en = v } else { d.name = v }
                }
            }
            _ if s.busy || !s.opened => return,
            Act::Search(tree) => {
                if tree {
                    s.tree_search = s.tree_input.trim().to_owned();
                    s.tree_offset = 0
                } else {
                    s.raw_search = s.raw_input.trim().to_owned();
                    s.raw_offset = 0;
                    s.raw = None;
                    s.target = None
                }
                self.read(cx)
            }
            Act::Clear => {
                s.tree_search.clear();
                s.tree_input.clear();
                s.tree_offset = 0;
                self.read(cx)
            }
            Act::Root | Act::Branch(_) | Act::Crumb(_) => {
                match a {
                    Act::Root => s.crumbs.clear(),
                    Act::Crumb(i) => s.crumbs.truncate(i + 1),
                    Act::Branch(n) => {
                        if !s.tree_search.is_empty() {
                            s.crumbs.clear()
                        }
                        s.crumbs.push((n.id, n.name));
                    }
                    _ => unreachable!(),
                }
                s.tree_search.clear();
                s.tree_input.clear();
                s.tree_offset = 0;
                self.read(cx)
            }
            Act::Page(tree, offset) => {
                if tree {
                    s.tree_offset = offset
                } else {
                    s.raw_offset = offset
                }
                self.read(cx)
            }
            Act::Include => {
                s.include_ignored = !s.include_ignored;
                s.raw_search = s.raw_input.trim().to_owned();
                s.raw_offset = 0;
                s.raw = None;
                s.target = None;
                self.read(cx)
            }
            Act::Select(n) => {
                let cur_parent = l(locale, "当前上级（未更改）", "Current parent (unchanged)");
                let no_parent = l(locale, "无上级（根流派）", "None (Root genre)");
                let label = n
                    .parent_id
                    .as_ref()
                    .map(|id| {
                        s.crumbs
                            .iter()
                            .find(|p| p.0 == *id)
                            .map_or(cur_parent, |p| &p.1)
                    })
                    .unwrap_or(no_parent)
                    .to_owned();
                s.draft = Some(Draft {
                    mode: Mode::Update,
                    id: Some(n.id),
                    name: n.name,
                    en: n.name_en,
                    parent: n.parent_id,
                    parent_label: label,
                });
                s.picking = false;
                s.notice.clear();
            }
            Act::Cancel => {
                s.draft = None;
                s.picking = false
            }
            _ if !s.ready() => return,
            Act::Create(raw) => {
                if raw && s.raw.is_none() {
                    return;
                }
                let p = s.crumbs.last();
                s.picking = false;
                s.draft = Some(Draft {
                    mode: if raw { Mode::CreateMap } else { Mode::Create },
                    id: None,
                    name: if raw {
                        s.raw.as_ref().unwrap().value.clone()
                    } else {
                        String::new()
                    },
                    en: String::new(),
                    parent: p.map(|p| p.0.clone()),
                    parent_label: p
                        .map_or(l(locale, "无上级（根流派）", "None (Root genre)"), |p| &p.1)
                        .into(),
                });
            }
            Act::Pick => s.picking = s.draft.is_some(),
            Act::Parent(n) => {
                if n.as_ref().is_some_and(|n| !s.parent_allowed(n)) {
                    return;
                }
                if let Some(d) = &mut s.draft {
                    d.parent = n.as_ref().map(|n| n.id.clone());
                    d.parent_label = n.map_or_else(
                        || l(locale, "无上级（根流派）", "None (Root genre)").into(),
                        |n| n.name,
                    );
                    s.picking = false
                }
            }
            Act::Raw(r) => {
                s.raw = Some(r);
                s.target = None;
                if s.draft.as_ref().is_some_and(|d| d.mode == Mode::CreateMap) {
                    s.draft = None;
                    s.picking = false
                }
                s.notice.clear()
            }
            Act::Target(n) if s.raw.is_some() => s.target = Some(n),
            Act::Save if s.can_save() => {
                let d = s.draft.as_ref().unwrap();
                let mut vals =
                    json!({"name":d.name.trim(),"nameEn":d.en.trim(),"parentId":d.parent});
                if d.mode == Mode::CreateMap {
                    let r = s.raw.as_ref().unwrap();
                    let req = json!({"revision":s.revision,"provider":r.provider,"value":r.value,"create":vals});
                    self.write(
                        true,
                        req,
                        l(
                            locale,
                            "已创建流派并映射此来源原词。",
                            "Created genre and mapped raw term.",
                        ),
                        true,
                        cx,
                    )
                } else {
                    let update = d.mode == Mode::Update;
                    vals["revision"] = json!(s.revision);
                    vals["action"] = if update { "update" } else { "create" }.into();
                    if update {
                        vals["genreId"] = json!(d.id)
                    }
                    self.write(
                        false,
                        vals,
                        if update {
                            l(locale, "流派层级已更新。", "Genre hierarchy updated.")
                        } else {
                            l(locale, "流派已创建。", "Genre created.")
                        },
                        true,
                        cx,
                    )
                }
            }
            Act::Map | Act::Ignore(_) => {
                let Some(r) = &s.raw else { return };
                let mut req = json!({"revision":s.revision,"provider":r.provider,"value":r.value});
                let msg = if let Act::Ignore(ignored) = a {
                    req["genreId"] = Value::Null;
                    req["ignored"] = ignored.into();
                    if ignored {
                        l(
                            locale,
                            "已忽略此来源原词，原始内容仍保留。",
                            "Ignored this raw term; original metadata is preserved.",
                        )
                    } else {
                        l(locale, "已恢复为待整理原词。", "Restored to unmapped terms.")
                    }
                } else {
                    let Some(n) = &s.target else { return };
                    req["genreId"] = n.id.clone().into();
                    l(locale, "此来源原词已映射。", "Mapped raw term.")
                };
                self.write(true, req, msg, false, cx);
            }
            _ => return,
        }
        cx.notify();
    }
}
