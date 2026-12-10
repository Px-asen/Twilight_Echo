use crate::local_pages::{LocalPagesAction, LocalPagesActions, artist_style as css};
use gpui::{AnyElement, App, Div, RenderOnce, Role, ScrollHandle, Window, div, prelude::*, px};
use serde::{Deserialize, Serialize};
use twilight_core::twilight_db::music_identity::{
    CandidatePage, IdentityDetail, IdentityHistoryPage,
};
use twilight_ui::{ActiveLocaleState, UiLocale, l, native_style_scope::current};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtistIdentityEntry {
    pub id: String,
    pub title: String,
    pub sample: String,
    pub identity: IdentityDetail,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtistIdentityModel {
    pub request: u64,
    pub artist_id: String,
    pub title: String,
    pub offset: usize,
    pub total: usize,
    pub entries: Vec<ArtistIdentityEntry>,
    pub selected: Option<String>,
    #[serde(default)] pub shared: bool,
    #[serde(default)] pub saved_profile:Option<String>,
    pub candidates: Option<CandidatePage>,
    pub candidate_offset: usize,
    pub pending: bool,
    pub error: String,
    pub exact: bool,
    pub history: Option<IdentityHistoryPage>,
    pub history_offset: usize,
    pub detaching: bool,
    #[serde(default)] pub review: crate::album_rating::ReleaseModel,
    #[serde(default)] pub stamp: Option<[i64; 5]>,
}
fn semantic(tag: &str, classes: &[&str]) -> twilight_theme::native_style::Element {
    twilight_theme::native_style::Element::new(tag, classes).attribute(css::IDENTITY, "")
}
fn text(tag: &str, classes: &[&str], value: impl Into<gpui::SharedString>) -> AnyElement {
    css::node(div().min_w_0().child(value.into()), semantic(tag, classes)).into_any_element()
}
fn button(id: String, label: String, pressed: Option<bool>, enabled: bool, action: LocalPagesAction, actions: &LocalPagesActions) -> AnyElement {
    let bus = actions.clone();
    let mut node = semantic("button", &[]);
    node.state.disabled = !enabled;
    if let Some(pressed) = pressed { node = node.attribute("aria-pressed", if pressed { "true" } else { "false" }); }
    css::button(div().id(id).role(Role::Button).aria_label(label.clone()).aria_disabled(!enabled)
        .cursor_pointer().when(enabled, |d| d.on_click(move |_, _, _| bus.dispatch(&action))).child(label), node).into_any_element()
}
fn identity_label(entry: &ArtistIdentityEntry, locale: UiLocale) -> &str {
    match entry.identity.link.as_ref() {
        Some(link) if link.state == "confirmed" && link.confirmation.as_ref().is_some_and(|c| c.mode == "automatic") => l(locale, "已自动确认", "Auto-confirmed"),
        Some(link) if link.state == "confirmed" => l(locale, "身份已确认", "Confirmed"),
        Some(link) if link.state == "detached" => l(locale, "已解除关联", "Detached"),
        _ => l(locale, "待核对身份", "Pending verification"),
    }
}
pub fn inline(model: &ArtistIdentityModel, actions: &LocalPagesActions, scroll: &ScrollHandle) -> AnyElement {
    Inline { model: model.clone(), actions: actions.clone(), scroll: scroll.clone() }.into_any_element()
}
#[derive(gpui::IntoElement)]
struct Inline { model: ArtistIdentityModel, actions: LocalPagesActions, scroll: ScrollHandle }
impl RenderOnce for Inline {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        render_inline(&self.model, &self.actions, &self.scroll, w, cx)
    }
}
/// Standalone callers retain their scroll root. SongList embeds only the body
/// under its shared ArtistDetail hero and the one source-shaped page scrollport.
pub fn render(model: &ArtistIdentityModel, actions: &LocalPagesActions, _: &App) -> AnyElement {
    Standalone { model: model.clone(), actions: actions.clone() }.into_any_element()
}
#[derive(gpui::IntoElement)]
struct Standalone { model: ArtistIdentityModel, actions: LocalPagesActions }
impl RenderOnce for Standalone {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = ScrollHandle::new();
        div().id("artist-identity-scroll").size_full().overflow_y_scroll().track_scroll(&scroll)
            .child(render_inline(&self.model, &self.actions, &scroll, w, cx))
    }
}
pub fn render_inline(model: &ArtistIdentityModel, actions: &LocalPagesActions, scroll: &ScrollHandle, w: &mut Window, cx: &mut App) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let parent = current(w, cx);
    let width = css::container_width(parent.as_ref(), w);
    let context = parent.as_ref().map(|c| c.descendant(semantic("div", &["artist-identity-page"])));
    let grid_style = context.as_ref().map(|c| c.compute(semantic("ul", &["artist-identity-entries"])));
    let gap = grid_style.as_ref().map(|s| css::number(s, "column-gap", 12., w)).unwrap_or(12.);
    let columns = grid_style.as_ref().map(|s| css::fitted_columns(s, width, gap, model.entries.len())).unwrap_or(1);
    let card_width = ((width - gap * columns.saturating_sub(1) as f32) / columns as f32).max(1.);
    let selectable = !model.pending && !model.review.identity_editor.saving;
    let mut heading = div().flex().flex_col().min_w_0()
        .child(text("h3", &[], l(locale, "人物身份", "Artist Identity")))
        .child(text("p", &[], l(locale, "默认自动采用可信资料。可按来源曲目核对同名人物，并指定要展示的资料。", "Trusted profiles are adopted automatically by default. Verify namesake artists by source tracks and choose which profile to display.")));
    if !model.exact && model.total > 0 { heading = heading.child(text("p", &[], l(locale, "此分组含多位参与者，请分别核对各自的身份。", "This group contains multiple participants; verify each identity separately."))); }
    let mut body = div().id("artist-identity-page").w_full().min_w_0().flex().flex_col()
        .child(css::node(heading, semantic("header", &[])));
    if model.pending { body = body.child(text("p", &[], l(locale, "正在读取人物身份…", "Loading artist identities…"))); }
    if !model.error.is_empty() {
        body = body.child(css::node(div().id("artist-identity-error").flex().flex_wrap().role(Role::Alert).child(model.error.clone())
            .child(button("identity-retry".into(), l(locale, "重新读取人物身份", "Reload artist identities").into(), None, !model.pending,
                LocalPagesAction::ArtistIdentityPage(model.offset), actions)), semantic("p", &[])));
    }
    if !model.pending && model.error.is_empty() && model.total == 0 {
        body = body.child(text("p", &["empty"], l(locale, "暂无可核对的库内人物条目。", "No library artist entries to verify.")));
    } else if model.total > 0 {
        let mut entries = div().w_full().flex().flex_wrap().items_start();
        for entry in &model.entries {
            let selected = model.selected.as_deref() == Some(&entry.id);
            let bus = actions.clone(); let id = entry.id.clone();
            let mut node = semantic("button", &[]).attribute("aria-pressed", if selected { "true" } else { "false" });
            node.state.disabled = !selectable;
            let state = div().flex().flex_wrap().child(identity_label(entry, locale).to_owned())
                .when(selected, |d| d.child(text("em", &[], if model.shared { l(locale, "自动采用", "Automatically adopted") } else { l(locale, "正在查看", "Viewing") })));
            let card = css::button(div().id(format!("identity-card-{}", entry.id)).role(Role::Button)
                .aria_label(format!("{}，{}", entry.title, entry.sample)).aria_toggled(selected.into()).aria_disabled(!selectable)
                .w_full().min_w_0().flex().flex_col().cursor_pointer()
                .when(selectable, |d| d.on_click(move |_, _, _| bus.dispatch(&LocalPagesAction::SelectArtistIdentity(id.clone()))))
                .child(text("strong", &[], entry.title.clone()))
                .child(text("span", &[], if entry.sample.is_empty() { l(locale, "暂无来源曲目", "No source track").into() } else { entry.sample.clone() }))
                .child(css::node(state, semantic("span", &["entry-state"]))), node);
            let audit = format!("identity-entry-{}", entry.id);
            entries = entries.child(css::node(div().w(px(card_width)).flex_shrink_0()
                .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(audit.clone(), b, cx)).child(card), semantic("li", &[])));
        }
        body = body.child(css::node(entries, semantic("ul", &["artist-identity-entries"])));
    }
    if model.total > 6 {
        let mut nav = div().flex().flex_wrap().items_center().justify_end();
        nav = nav.child(button("identity-previous".into(), l(locale, "上一页条目", "Previous entries").into(), None, selectable && model.offset > 0,
            LocalPagesAction::ArtistIdentityPage(model.offset.saturating_sub(6)), actions))
            .child(text("span", &[], format!("{}–{} / {}", model.offset + 1, model.offset + model.entries.len(), model.total)))
            .child(button("identity-next".into(), l(locale, "下一页条目", "Next entries").into(), None, selectable && model.offset + model.entries.len() < model.total,
                LocalPagesAction::ArtistIdentityPage(model.offset + 6), actions));
        body = body.child(css::node(nav, semantic("nav", &[])));
    }
    if let Some(entry) = model.entries.iter().find(|e| Some(&e.id) == model.selected.as_ref()) {
        body = body.child(text("p", &["current-source"], format!("{}{}", l(locale, "当前条目：", "Current entry: "),
            if entry.sample.is_empty() { l(locale, "暂无来源曲目", "No source track") } else { &entry.sample })));
        if model.exact {
            let mut choice = div().flex().flex_wrap().items_center();
            let used = model.saved_profile.as_ref() == Some(&entry.id) && !model.shared;
            if used { choice = choice.child(text("span", &[], l(locale, "已用于艺术家资料", "Used for artist profile"))); }
            else {
                choice = choice.child(button("artist-use-profile".into(), l(locale, "用于艺术家资料", "Use for artist profile").into(), None, selectable,
                    LocalPagesAction::UseArtistProfile { id: entry.id.clone(), target: entry.identity.link.as_ref().filter(|l| l.state == "confirmed").and_then(|l| l.target_id.clone()), reset: false }, actions));
            }
            if model.saved_profile.is_some() { choice = choice.child(button("artist-auto-profile".into(), l(locale, "恢复自动选择", "Restore auto selection").into(), None, selectable,
                LocalPagesAction::UseArtistProfile { id: entry.id.clone(), target: None, reset: true }, actions)); }
            body = body.child(css::surface(choice, "div", &["artist-profile-choice"]));
        }
        if model.review.identity.is_some() {
            let bus = actions.clone(); let generation = model.review.generation;
            let send = std::rc::Rc::new(move |intent| bus.dispatch(&LocalPagesAction::ArtistIdentityReview(generation, intent)));
            body = body.child(crate::album_rating::entity_identity(&model.review, Some("艺人"), "ai-identity-", true, send, scroll, w, cx));
        }
    }
    css::node(body, semantic("div", &["artist-identity-page"]).attribute(css::DETAIL, "")
        .attribute("aria-busy", if model.pending || model.review.busy { "true" } else { "false" })).into_any_element()
}
