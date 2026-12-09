use super::*;
use twilight_pages::local_pages::{album_card, artist_style as css};
use twilight_ui::{ActiveLocaleState, native_style_scope::current};

impl Profile {
    pub(super) fn shelf_view(&self, p: &BohrPalette, width: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.sections.page;
        let offset = data["offset"].as_u64().unwrap_or(0) as usize;
        let total = data["total"].as_u64().unwrap_or(0) as usize;
        let overview = self.sections.tab == Tab::Overview;
        let context = current(w, cx).map(|c| c.descendant(css::semantic("section", &["artist-detail-page"]))
            .descendant(css::semantic("div", &[]).attribute("id", if overview { "artist-panel-overview" } else { "artist-panel-albums" }))
            .descendant(css::semantic("section", &["artist-discography"])));
        let grid_style = context.as_ref().map(|c| c.compute(css::semantic("div", &["artist-album-grid"])));
        let columns = grid_style.as_ref().map(|s| css::grid_columns(s, 6)).unwrap_or(6).clamp(1, 64);
        let gap = grid_style.as_ref().map(|s| css::number(s, "column-gap", 20., w)).unwrap_or(20.);
        let padding = grid_style.as_ref().map(|s| css::number(s, "padding-left", 0., w) + css::number(s, "padding-right", 0., w)).unwrap_or(0.);
        let card_width = ((width - padding - columns.saturating_sub(1) as f32 * gap) / columns as f32).max(1.);
        let title = css::surface(row().items_baseline().child("本地专辑")
            .when(!data.is_null(), |d| d.child(css::text("span", &[], total.to_string()))), "h3", &[]);
        let mut heading = row().justify_between().flex_wrap()
            .child(css::surface(col().child(css::text("span", &["artist-section-kicker"], "在音乐库中")).child(title), "div", &[]));
        if overview && total > 6 {
            heading = heading.child(css::button(row().id("artist-all-albums").role(gpui::Role::Button)
                .aria_label("查看全部专辑").cursor_pointer()
                .child("查看全部").child(prime_icon("arrow-right", px(14.), p.primary))
                .on_click(cx.listener(|s, _, _, _| (s.signal)(Signal::Albums))), css::semantic("button", &["artist-text-button"])));
        }
        let mut root = col().w_full().child(css::surface(heading, "header", &["artist-section-heading"]));
        if !self.sections.error.is_empty() {
            root = root.child(css::surface(row().id("artist-album-error").flex_wrap().role(gpui::Role::Alert)
                .child(format!("专辑读取失败：{}", self.sections.error))
                .child(button("shelf-retry", "重试", false, !self.sections.loading, p,
                    cx.listener(move |s, _, _, cx| s.shelf(offset, cx)))), "p", &[]));
        } else if self.sections.loading && data.is_null() {
            root = root.child(css::surface(div().id("artist-album-loading").role(gpui::Role::Status).child("正在读取本地专辑…"), "p", &["artist-empty-copy"]));
        } else if total == 0 {
            root = root.child(css::text("p", &["artist-empty-copy"], "音乐库中暂无这位艺术家的专辑。"));
        } else {
            let rows = data["items"].as_array().map(Vec::as_slice).unwrap_or_default();
            // The column allocation is authoritative; flex wrap can drop a
            // column when repeated fractional widths slightly exceed the row.
            let mut grid = div().grid().grid_cols(columns as u16)
                .items_start().w_full();
            for (index, item) in rows.iter().take(if overview { 6 } else { 12 }).enumerate() {
                let id = val(item, "id").to_owned();
                let signal = self.signal.clone();
                let cover = self.rt.as_ref().and_then(|r| crate::library_projection::CoverResolver::new(r).resolve(item["cover"].as_str()));
                let card = album_card::contents(col().id(SharedString::from(format!("artist-release-{id}")))
                    .relative().w(px(card_width)).role(gpui::Role::Button)
                    .aria_label(format!("打开专辑 {}，{}", val(item, "title"), val(item, "artist")))
                    .cursor_pointer().on_click(move |_, _, _| signal(Signal::OpenAlbum(id.clone()))),
                    album_card::Contents { title: val(item, "title").to_owned(), artist: val(item, "artist").to_owned(),
                        date: item["releaseDate"].as_str().map(str::to_owned), count: None,
                        cover, side: None, dark: p.is_dark }, ActiveLocaleState::current(cx));
                grid = grid.child(audit(&format!("album-{index}"), css::button(card, css::album_card()))
                    .min_w_0());
            }
            root = root.child(audit("album-grid", css::surface(grid, "div", &["artist-album-grid"])));
        }
        if !overview && total > 12 {
            let mut nav = row().id("artist-album-pagination").justify_end().flex_wrap().aria_label("艺术家专辑分页");
            for (id, title, target, enabled) in [("shelf-prev", "上一页专辑", offset.saturating_sub(12), offset > 0),
                ("shelf-next", "下一页专辑", offset + 12, offset + 12 < total)] {
                if id == "shelf-next" { nav = nav.child(css::text("span", &[], format!("{} / {}", offset / 12 + 1, total.div_ceil(12)))); }
                nav = nav.child(button(id, title, false, enabled && !self.sections.loading, p,
                    cx.listener(move |s, _, _, cx| s.shelf(target, cx))));
            }
            root = root.child(css::surface(nav, "nav", &["artist-album-pagination"]));
        }
        let root = css::surface(root, "section", &["artist-discography"])
            .css_attribute("aria-busy", if self.sections.loading { "true" } else { "false" });
        let root = if overview { root.preceding_siblings(vec![css::semantic("div", &["artist-overview"])]) } else { root };
        root.into_any_element()
    }
}
