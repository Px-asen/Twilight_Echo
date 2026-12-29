//! The default preset's playlist discovery.
//!
//! The page opens on a spotlight rather than a stage: the page's lead playlist with its cover
//! large and unframed, wiped in by a block of the page's colour, its name in display type, its
//! curator, its figures and the two ways on. On a wide page the first five stand beside it as a
//! numbered index; pointing at a row brings that playlist into the spotlight, its figures roll
//! over and the whole page takes on its colours. Below the spotlight the sort, the editors' picks
//! and the categories sit as flat controls with gliding markers, then the page's other
//! playlists, then a pager whose number rolls as the pages turn.

use super::echo::*;
// The discovery pages keep their own kit; the local pages' one comes in with the glob below.
use super::echo::Kit;
use super::*;
use gpui::{Entity, Role, canvas};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use twilight_pages::local_pages::echo_kit::*;

/// Playlists per page, as the providers page them.
const PAGE: usize = 30;
/// How long a newly chosen playlist takes to settle into the spotlight.
const SWAP_SECS: f32 = 0.42;
/// Rows of the index beside the spotlight, the spotlight's own included.
const INDEX_ROWS: usize = 5;
/// The narrowest page with room for the index.
const INDEX_MIN_W: f32 = 1080.;
/// Width of one segment of the sort switch.
const SEG: f32 = 64.;
/// Tag chips.
const CHIP_H: f32 = 38.;

/// Which of the page's lead playlists the spotlight shows, and when it last changed.
pub(super) struct Spot {
    page: String,
    pub(super) sel: usize,
    prev: Option<usize>,
    at: Instant,
}

fn long_ago() -> Instant {
    Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now)
}

/// Rows of the index beside the spotlight; none on a page too narrow for it.
fn index_len(items: usize, cw: f32) -> usize {
    let n = if cw >= INDEX_MIN_W { items.min(INDEX_ROWS) } else { 0 };
    if n >= 2 { n } else { 0 }
}

/// Playlists the header shows, so the grid below starts after them.
fn lead_len(items: usize, cw: f32) -> usize {
    if items == 0 { 0 } else { index_len(items, cw).max(1) }
}

/// Plays as the page says them, the unit fixed by the final value so a counting figure keeps it.
fn plays_parts(shown: f64, total: f64) -> (String, &'static str) {
    let shown = shown.max(0.);
    if total >= 1e8 {
        (format!("{:.1}", shown / 1e8), "亿次")
    } else if total >= 1e4 {
        (grouped((shown / 1e4).round() as u64), "万次")
    } else {
        (grouped(shown.round() as u64), "次")
    }
}

/// Paper a step darker than the page, for controls at rest.
fn well(k: &Kit) -> Hsla {
    mix(k.page, k.ink, if k.dark { 0.06 } else { 0.04 })
}

/// The accent's wash, solid, so it mixes with other solids.
fn solid_wash(e: &Echo) -> Hsla {
    mix(e.k.page, e.tn.accent, if e.k.dark { 0.18 } else { 0.11 })
}

/// A cut gem in outline that fills as `k` goes to 1: the editors' picks.
fn gem_mark(color: Hsla, side: f32, k: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            let outline = vec![(s * 0.27, s * 0.2), (s * 0.73, s * 0.2), (s * 0.93, s * 0.42), (s * 0.5, s * 0.88), (s * 0.07, s * 0.42)];
            fill_polys(w, o, std::slice::from_ref(&outline), color.opacity(k.clamp(0., 1.)));
            stroke_line(w, o, &outline, true, 1.4, color);
            let facet = color.opacity(1. - k.clamp(0., 1.));
            stroke_line(w, o, &[(s * 0.07, s * 0.42), (s * 0.93, s * 0.42)], false, 1.2, facet);
            stroke_line(w, o, &[(s * 0.38, s * 0.2), (s * 0.3, s * 0.42), (s * 0.5, s * 0.88)], false, 1.2, facet);
            stroke_line(w, o, &[(s * 0.62, s * 0.2), (s * 0.7, s * 0.42), (s * 0.5, s * 0.88)], false, 1.2, facet);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// A thin arrow for the pager, pointing left or right.
fn pointer_mark(color: Hsla, side: f32, left: bool, width: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let f = |x: f32| if left { side - x } else { x };
            let (y, head) = (side / 2., side * 0.26);
            stroke_line(w, o, &[(f(side * 0.18), y), (f(side * 0.82), y)], false, width, color);
            stroke_line(w, o, &[(f(side * 0.82 - head), y - head), (f(side * 0.82), y), (f(side * 0.82 - head), y + head)], false, width, color);
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

/// What the stage pills carry before their label.
enum PillMark {
    Open,
    Turn(f32),
}

/// A pill on the stage; the primary one is filled with the cover's colour.
#[allow(clippy::too_many_arguments)]
fn stage_pill(e: &Echo, id: &str, label: &str, primary: bool, mark: PillMark, act: Listener, w: &mut Window, cx: &mut App) -> AnyElement {
    let tn = &e.tn;
    let (state, hv) = hover(format!("sd-hv-{id}"), &e.mo, w, cx);
    let (bg, fg) = if primary { (tn.accent, tn.on_accent) } else { (mix(solid_wash(e), tn.accent, hv), mix(tn.accent, tn.on_accent, hv)) };
    let icon = match mark {
        PillMark::Open => posed(arrow(fg, 1.6).w(px(15.)).h(px(10.)).flex_shrink_0(), 1., 3. * hv, 0.),
        PillMark::Turn(angle) => reload_mark(fg, 15., angle + 0.9 * hv, 1.6).into_any_element(),
    };
    let el = div()
        .id(SharedString::from(id.to_owned()))
        .role(Role::Button)
        .aria_label(label.to_owned())
        .focusable()
        .tab_index(0)
        .focus_visible(move |s| s.border_2().border_color(fg.opacity(0.6)))
        .h(px(44.))
        .px(px(22.))
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .gap(px(9.))
        .flex_shrink_0()
        .cursor_pointer()
        .on_hover(track_hover(&state))
        .on_click(move |ev, w, cx| {
            cx.stop_propagation();
            act(ev, w, cx)
        })
        .child(icon)
        .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).whitespace_nowrap().child(label.to_owned()));
    audit(id, posed(el, 1. + 0.035 * hv, 0., 0.)).into_any_element()
}

impl Pages {
    /// What the page is showing, so the entrance replays when it turns.
    pub(super) fn discover_phase(&self) -> String {
        let scope = self.scope.as_ref();
        let provider = scope.and_then(|s| s.active.as_ref()).map(|p| p.id.as_str()).unwrap_or("");
        let state = if scope.is_none_or(|s| s.active.is_none()) {
            if self.loading { "wait".to_string() } else { "none".to_string() }
        } else if let Some(first) = self.list.items.first() {
            format!("ready:{}:{}:{}", id(first), self.list.offset, self.hq)
        } else if self.loading {
            "loading".to_string()
        } else if !self.error.is_empty() {
            "error".to_string()
        } else {
            "empty".to_string()
        };
        format!("{provider}:{state}")
    }

    fn discover_title(&self) -> String {
        if self.hq {
            "精品歌单".into()
        } else if self.tag == "全部" {
            "全部歌单".into()
        } else {
            self.tag.clone()
        }
    }

    fn discover_sorting(&self) -> bool {
        self.scope
            .as_ref()
            .and_then(|s| s.active.as_ref())
            .and_then(|p| p.ui.as_ref()?.streaming_discovery.as_ref()?.supports_sort)
            != Some(false)
    }

    // -----------------------------------------------------------------------------------------
    // Header
    // -----------------------------------------------------------------------------------------

    pub(super) fn discover_mast(&mut self, e: &Echo, cw: f32, p: &BohrPalette, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let b = e.page_beat();
        let copy = div()
            .flex()
            .items_end()
            .gap(px(16.))
            .min_w_0()
            .child(hei(twilight_ui::nova::title(30.), FontWeight::BOLD).line_height(px(twilight_ui::nova::title(40.))).text_color(k.ink).whitespace_nowrap().child("发现歌单"))
            .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).mb(px(6.)).text_color(k.mute).truncate().child("每一张歌单，都是一次有主张的收藏"));
        let stacked = cw < 560.;
        let mut line = if stacked { col().items_start().gap(px(16.)) } else { row().justify_between().gap(px(20.)) };
        line = line.w_full().child(audit("disc-mast-copy", rise(copy, b.out(0.05, 0.9), 14.)));
        let scope = self.scope.clone();
        if let Some(scope) = scope
            && let Some(active) = scope.active.as_ref()
        {
            let switcher = self.sources.render(&scope, active, p, w, cx);
            line = line.child(rise(div().flex_shrink_0().child(switcher), b.out(0.2, 0.9), 14.));
        }
        line.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Page
    // -----------------------------------------------------------------------------------------

    pub(super) fn discover_panel(&mut self, e: &Echo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = col().w_full().pt(px(twilight_ui::nova::space(30.)));
        let provider = self.echo_provider();
        let Some(scope) = self.scope.clone().filter(|s| s.active.is_some()) else {
            let (title, msg) = if !self.error.is_empty() {
                ("加载遇到了一点问题", self.error.clone())
            } else if self.loading {
                ("正在加载", String::new())
            } else {
                ("暂无可用音源", "尚未启用提供发现歌单的音源".to_string())
            };
            let retry: Option<(&str, &str, Listener)> =
                (!self.loading).then(|| ("disc-retry", "重试", Box::new(cx.listener(|s, _, _, cx| s.load(None, true, cx))) as Listener));
            return page.child(self.echo_notice(e, title, &msg, retry, w, cx));
        };
        let mut page = page.child(self.discover_stage(e, cw, w, cx));
        if let Some(tools) = self.discover_tools(e, &scope, cw, w, cx) {
            page = page.child(div().mt(px(twilight_ui::nova::space(40.))).child(tools));
        }
        page = page.child(div().mt(px(twilight_ui::nova::space(34.))).child(self.discover_grid(e, cw, w, cx)));
        if let Some(pager) = self.discover_pager(e, w, cx) {
            page = page.child(div().mt(px(twilight_ui::nova::space(56.))).child(pager));
        }
        page.child(
            div()
                .mt(px(twilight_ui::nova::space(112.)))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .child(dots_mark(e.tn.accent, 22.))
                .child(
                    hei(12., FontWeight::MEDIUM)
                        .line_height(px(18.))
                        .text_color(e.k.mute)
                        .child(if provider.is_empty() { "暮光回响".to_string() } else { joined("歌单来自", &provider) }),
                ),
        )
    }

    // -----------------------------------------------------------------------------------------
    // Spotlight
    // -----------------------------------------------------------------------------------------

    /// The spotlight's state; it returns to the page's first playlist when the page turns.
    pub(super) fn discover_spot(&self, w: &mut Window, cx: &mut App) -> Entity<Spot> {
        let page = format!("{}:{}:{}", self.list.items.first().map(id).unwrap_or_default(), self.list.offset, self.hq);
        let state = w.use_keyed_state("sd-spot", cx, |_, _| Spot { page: String::new(), sel: 0, prev: None, at: long_ago() });
        state.update(cx, |s, _| {
            if s.page != page {
                *s = Spot { page, sel: 0, prev: None, at: long_ago() };
            }
        });
        state
    }

    /// How many of the page's playlists the header shows; the grid starts after them.
    fn discover_lead(&self, cw: f32) -> usize {
        lead_len(self.list.items.len(), cw)
    }

    /// The page's lead playlist, large and without a frame: its cover, wiped in by a block of the
    /// page's colour; its name in display type, its curator and figures; and the two ways on. On a
    /// wide page the page's first five stand beside it as a numbered index; pointing at a row
    /// brings that playlist into the spotlight and the page takes on its colours.
    fn discover_stage(&self, e: &Echo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let mo = &e.mo;
        let b = e.enter_beat();
        let pb = e.page_beat();
        let items = &self.list.items;
        let narrow = cw < 720.;
        let rows = index_len(items.len(), cw);
        if self.loading && mo.on {
            mo.want.set(true);
        }
        let spin = mo.clock * 5.2;
        let busy = glide("sd-stage-busy", if self.loading && !items.is_empty() { 1. } else { 0. }, 0.5, mo, w, cx);

        // The playlist in the spotlight, and how far the swap to it has come.
        let spot = self.discover_spot(w, cx);
        if rows < 2 && spot.read(cx).sel != 0 {
            spot.update(cx, |s, _| *s = Spot { page: s.page.clone(), sel: 0, prev: None, at: long_ago() });
        }
        let (sel, prev, at) = {
            let s = spot.read(cx);
            (s.sel.min(items.len().saturating_sub(1)), s.prev, s.at)
        };
        let swap_t = if mo.on { at.elapsed().as_secs_f32() } else { 100. };
        if swap_t < SWAP_SECS {
            mo.want.set(true);
        }
        let sk = expo(swap_t / SWAP_SECS);
        let current = items.get(sel);
        let prev = prev.filter(|_| sk < 1.).and_then(|p| items.get(p));

        let side = if narrow { (cw * 0.3).clamp(96., 150.).round() } else { twilight_ui::nova::tile((cw * 0.24).clamp(220., 300.)).round() };
        let index_w = (cw * 0.27).clamp(300., 380.).round();
        let main_w = if narrow { cw - side - 20. } else { cw - side - 44. - if rows >= 2 { index_w + 40. } else { 0. } };
        let cover = self.spot_cover(e, current, prev, side, sk, busy, w, cx);

        // ---- what the spotlight is: the page's category and the playlist's place on the page
        let title = self.discover_title();
        let label = |s: String, c: Hsla| hei(13., FontWeight::SEMIBOLD).line_height(px(20.)).whitespace_nowrap().flex_shrink_0().text_color(c).child(s);
        let note = |s: String| hei(13., FontWeight::MEDIUM).line_height(px(20.)).min_w_0().truncate().text_color(k.mute).child(s);
        let kicker = if self.loading {
            let rest = if items.is_empty() { "稍候，歌单马上就到" } else { "新的一页正在路上" };
            row().gap(px(10.)).child(reload_mark(tn.accent, 13., spin, 1.5)).child(label("正在整理".into(), tn.accent)).child(note(rest.into()))
        } else {
            let (word, rest) = match current {
                Some(_) => {
                    let place = if sel > 0 {
                        format!("本页第 {} 张", sel + 1)
                    } else if self.hq {
                        "编辑精选".into()
                    } else if self.newest {
                        "新鲜出炉".into()
                    } else {
                        "本页主打".into()
                    };
                    (title.clone(), place)
                }
                None if !self.error.is_empty() => ("加载遇到了一点问题".to_string(), self.error.clone()),
                None => ("这里暂时没有歌单".to_string(), "换一个标签看看".to_string()),
            };
            row()
                .gap(px(10.))
                .child(div().size(px(8.)).flex_shrink_0().rounded_full().bg(tn.accent))
                .child(label(word, tn.accent))
                .child(note(rest))
        };

        // ---- the name, its curator and figures
        let name = current.map(|v| string(v, "name")).unwrap_or_else(|| title.clone());
        let hs = if narrow { headline_size(&name, main_w, &[26., 22., 20.]) } else { headline_size(&name, main_w, &[46., 40., 34., 28.]) };
        let headline = hei(hs, FontWeight::BOLD)
            .line_height(px((hs * twilight_ui::nova::leading(1.16)).round()))
            .text_color(if current.is_some() { k.ink } else { k.ink.opacity(0.4) })
            .line_clamp(if narrow { 3 } else { 2 })
            .child(name);
        let creator = current.and_then(|v| v["creatorName"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned));
        let byline = creator.map(|c| {
            row()
                .gap(px(8.))
                .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).flex_shrink_0().text_color(k.mute).child("由"))
                .child(hei(14., FontWeight::SEMIBOLD).line_height(px(20.)).min_w_0().truncate().text_color(k.ink.opacity(0.78)).child(c))
                .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).flex_shrink_0().text_color(k.mute).child("整理收藏"))
        });
        // The figures roll from the last playlist's to the new one's.
        let facts = current.map(|v| {
            let ck = b.out(0.3, 1.3);
            let tracks = v["trackCount"].as_u64().unwrap_or_default();
            let plays = v["playCount"].as_u64().unwrap_or_default();
            let t_shown = glide("sd-spot-tracks", tracks as f32, 0.6, mo, w, cx) * ck;
            let p_shown = glide("sd-spot-plays", plays as f32, 0.6, mo, w, cx) * ck;
            let fact = |num: String, unit: String| {
                row()
                    .items_end()
                    .gap(px(5.))
                    .child(figure(twilight_ui::nova::title(24.), FontWeight::SEMIBOLD).line_height(px(twilight_ui::nova::title(26.))).text_color(k.ink).child(num))
                    .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).mb(px(1.)).whitespace_nowrap().text_color(k.mute).child(unit))
            };
            let mut line = row().items_end().gap(px(26.));
            if tracks > 0 {
                line = line.child(fact(grouped(t_shown.round().max(0.) as u64), "首歌曲".into()));
            }
            if plays > 0 {
                let (n, unit) = plays_parts(p_shown as f64, plays as f64);
                line = line.child(fact(n, format!("{unit}播放")));
            }
            line
        });

        let mut pills = row().flex_wrap().gap(px(10.));
        if let Some(v) = current {
            let card = v.clone();
            let open: Listener = Box::new(cx.listener(move |s, _, _, cx| s.show_detail(card.clone(), None, cx)));
            pills = pills.child(stage_pill(e, "disc-stage-open", "打开歌单", true, PillMark::Open, open, w, cx));
        }
        if !self.hq && (self.list.has_more || self.list.offset > 0) {
            let next = if self.list.has_more { self.list.offset + PAGE } else { 0 };
            let turn: Listener = Box::new(cx.listener(move |s, _, _, cx| {
                if !s.loading {
                    s.list_page(next, false, cx)
                }
            }));
            let angle = if self.loading { spin } else { 0. };
            pills = pills.child(stage_pill(e, "disc-stage-next", "换一批", false, PillMark::Turn(angle), turn, w, cx));
        }

        // A newly chosen playlist's words slide up into place.
        let fresh = |el: Div| if prev.is_some() { posed(el.opacity(sk), 1., 0., 12. * (1. - sk)) } else { el.into_any_element() };
        let kicker = rise(kicker, b.out(0.12, 0.9), 12.);
        let headline = rise(div().min_w_0().child(fresh(headline)), b.out(0.18, 0.9), 22.);
        let byline = byline.map(|el| rise(div().min_w_0().child(fresh(el)), b.out(0.26, 0.9), 14.));
        let facts = facts.map(|el| rise(el, b.out(0.34, 0.9), 12.));
        let pills = rise(pills, pb.out(0.42, 0.9), 12.);

        if narrow {
            let words = col().flex_1().min_w_0().child(kicker).child(div().mt(px(10.)).child(headline)).children(byline.map(|el| div().mt(px(8.)).child(el)));
            return col()
                .w_full()
                .on_children_prepainted(record("disc-stage"))
                .child(row().w_full().items_start().gap(px(20.)).child(cover).child(words))
                .children(facts.map(|el| div().mt(px(20.)).child(el)))
                .child(div().mt(px(16.)).child(pills))
                .into_any_element();
        }
        let top = col().min_w_0().child(kicker).child(div().mt(px(14.)).child(headline)).children(byline.map(|el| div().mt(px(12.)).child(el)));
        let bottom = col().min_w_0().children(facts.map(|el| div().mb(px(20.)).child(el))).child(pills);
        let main = col().flex_1().min_w_0().h(px(side)).pl(px(44.)).justify_between().child(top).child(bottom);
        let mut line = row().w_full().items_start().child(cover).child(main);
        if rows >= 2 {
            line = line.child(div().ml(px(40.)).flex_shrink_0().child(self.spot_index(e, &spot, rows, sel, index_w, side, w, cx)));
        }
        div().w_full().on_children_prepainted(record("disc-stage")).child(line).into_any_element()
    }

    /// The spotlight's cover. On entrance a block of the page's colour sweeps across and leaves
    /// the cover behind it; a newly chosen playlist slides in over the last one. Pointing at it
    /// lifts it off a plate of its own colour and offers the way in.
    #[allow(clippy::too_many_arguments)]
    fn spot_cover(&self, e: &Echo, v: Option<&Value>, prev: Option<&Value>, s: f32, sk: f32, busy: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (k, tn, mo) = (&e.k, &e.tn, &e.mo);
        let b = e.enter_beat();
        let radius = if s < 160. { 14. } else { 20. };
        let Some(v) = v else {
            // Nothing to show yet: a soft square that breathes while the page loads.
            let breathe = if self.loading && mo.on {
                mo.want.set(true);
                0.55 + 0.45 * (0.5 + 0.5 * (mo.clock * 2.2).sin())
            } else {
                1.
            };
            return div().size(px(s)).flex_shrink_0().rounded(px(radius)).bg(k.faint).opacity(breathe * b.out(0.05, 0.6)).into_any_element();
        };
        let key = format!("disc-card-{}", id(v));
        let (state, hv) = hover("sd-hv-spot", mo, w, cx);
        let url = cover_for(self, v, s, w);
        let hue = url.as_deref().and_then(|u| cover_info(u, w, cx).ok()).and_then(|i| i.hues.first().copied()).unwrap_or(e.hues[0]);
        let plate = at(hue, if k.dark { 0.66 } else { 0.62 } + if sunny(hue) { 0.1 } else { 0. }, 0.13);
        let face = |v: &Value, url: Option<String>| -> AnyElement {
            match url {
                Some(u) => img(twilight_ui::resolve_image_source(&u)).absolute().inset_0().size_full().rounded(px(radius)).object_fit(ObjectFit::Cover).into_any_element(),
                None => div()
                    .absolute()
                    .inset_0()
                    .rounded(px(radius))
                    .bg(tn.b)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hei((s * 0.42).round(), FontWeight::BLACK).line_height(px((s * 0.46).round())).text_color(tn.on_b.opacity(0.85)).child(initial(&string(v, "name"))))
                    .into_any_element(),
            }
        };

        // The block sweeps in from the left, covers the frame, then pulls away to the right.
        let wipe_in = b.out(0.06, 0.5);
        let wipe_out = b.out(0.5, 0.65);
        let block = div().absolute().top_0().bottom_0().left(px(s * wipe_out)).w(px((s * (wipe_in - wipe_out)).max(0.))).rounded(px(radius)).bg(tn.accent);
        let knob = div()
            .absolute()
            .left(px(s / 2. - 30.))
            .top(px(s / 2. - 30.))
            .size(px(60.))
            .rounded_full()
            .bg(tn.accent)
            .flex()
            .items_center()
            .justify_center()
            .child(posed(arrow(tn.on_accent, 1.8).w(px(20.)).h(px(13.)), 1., -3. + 3. * hv, 0.));
        let card = v.clone();
        let mut sleeve = div()
            .id(SharedString::from(key.clone()))
            .role(Role::Button)
            .aria_label(string(v, "name"))
            .focusable()
            .tab_index(0)
            .focus_visible(|d| d.border_2().border_color(hex(0xffffff)))
            .cursor_pointer()
            .relative()
            .size(px(s))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(tn.wash)
            .on_hover(track_hover(&state))
            .on_click(cx.listener(move |st, _, _, cx| st.show_detail(card.clone(), None, cx)));
        if wipe_in >= 0.995 {
            if let Some(p) = prev {
                sleeve = sleeve.child(face(p, cover_for(self, p, s, w)));
            }
            let (alpha, dx) = if prev.is_some() { (sk, 28. * (1. - sk)) } else { (1., 0.) };
            sleeve = sleeve.child(posed(div().absolute().inset_0().opacity(alpha).child(face(v, url)), 1., dx, 0.));
        }
        sleeve = sleeve
            .child(block)
            .child(div().absolute().inset_0().rounded(px(radius)).bg(hex(0x000000).opacity(0.18 * hv + 0.22 * busy)))
            .child(posed(knob.opacity(hv), 0.7 + 0.3 * hv, 0., 0.));
        let lift = 8. * hv;
        let el = div()
            .relative()
            .size(px(s))
            .flex_shrink_0()
            .child(div().absolute().inset_0().rounded(px(radius)).bg(plate).opacity(hv))
            .child(posed(sleeve, 1., -lift, -lift));
        audit(&key, el).into_any_element()
    }

    /// The page's first playlists as a numbered index beside the spotlight. A marker glides to
    /// the row in the spotlight; pointing at a row brings its playlist there, clicking opens it.
    #[allow(clippy::too_many_arguments)]
    fn spot_index(&self, e: &Echo, spot: &Entity<Spot>, rows: usize, sel: usize, width: f32, height: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (k, tn, mo) = (&e.k, &e.tn, &e.mo);
        let b = e.enter_beat();
        let rh = height / rows as f32;
        let bar_y = glide("sd-index-bar", sel as f32 * rh, 0.42, mo, w, cx);
        let mut list = div().relative().w(px(width)).h(px(height));
        for (i, v) in self.list.items.iter().take(rows).enumerate() {
            let (state, hv) = hover(format!("sd-hv-index-{i}"), mo, w, cx);
            let on = glide(format!("sd-index-on-{i}"), if i == sel { 1. } else { 0. }, 0.35, mo, w, cx);
            let name = string(v, "name");
            let plays = v["playCount"].as_u64().unwrap_or_default();
            let tracks = v["trackCount"].as_u64().unwrap_or_default();
            let figure_text = if plays > 0 { format!("{}次播放", count(plays)) } else { format!("{tracks} 首") };
            let meta = match v["creatorName"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                Some(c) => format!("{c} · {figure_text}"),
                None => figure_text,
            };
            let num = figure(20., FontWeight::SEMIBOLD)
                .line_height(px(24.))
                .w(px(42.))
                .flex_shrink_0()
                .text_color(mix(k.mute, tn.accent, on.max(hv)))
                .child(format!("{:02}", i + 1));
            let text = col()
                .flex_1()
                .gap(px(3.))
                .child(hei(15., FontWeight::MEDIUM).line_height(px(21.)).truncate().text_color(mix(k.ink, tn.accent, on * 0.85)).child(name.clone()))
                .child(hei(12., FontWeight::MEDIUM).line_height(px(17.)).truncate().text_color(k.mute).child(meta));
            let go = posed(arrow(tn.accent, 1.5).w(px(14.)).h(px(9.)).flex_shrink_0().opacity(hv), 1., -8. * (1. - hv), 0.);
            let track = track_hover(&state);
            let pick = spot.clone();
            let card = v.clone();
            let el = div()
                .id(SharedString::from(format!("disc-toc-{i}")))
                .role(Role::Link)
                .aria_label(name)
                .focusable()
                .tab_index(0)
                .absolute()
                .left_0()
                .top(px(i as f32 * rh))
                .w(px(width))
                .h(px(rh))
                .pl(px(20.))
                .pr(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .when(i > 0, |d| d.border_t_1().border_color(k.hair))
                .on_hover(move |over, w, cx| {
                    track(over, w, cx);
                    if *over && !w.last_input_was_touch() {
                        pick.update(cx, |s, _| {
                            if s.sel != i {
                                s.prev = Some(s.sel);
                                s.sel = i;
                                s.at = Instant::now();
                            }
                        });
                    }
                })
                .on_click(cx.listener(move |st, _, _, cx| st.show_detail(card.clone(), None, cx)))
                .child(num)
                .child(text)
                .child(go);
            list = list.child(rise(el, b.out(0.3 + i as f32 * 0.06, 0.8), 10.));
        }
        let bar_h = (rh * 0.44).round();
        list.child(div().absolute().left_0().top(px(bar_y + (rh - bar_h) / 2.)).w(px(3.)).h(px(bar_h)).rounded_full().bg(tn.accent).opacity(b.out(0.55, 0.6)))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Tools: sort, editors' picks, tags and the category atlas
    // -----------------------------------------------------------------------------------------

    fn discover_tools(&self, e: &Echo, scope: &DiscoveryContext, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let b = e.page_beat();
        let cats = scope.supports("fetchPlaylistCategories");
        let mut controls: Vec<AnyElement> = Vec::new();
        let mut ctrl_w = 0.;
        if !self.hq && self.discover_sorting() {
            controls.push(self.sort_switch(e, w, cx));
            ctrl_w += SEG * 2. + 8. + 10.;
        }
        if scope.supports("fetchHighQualityPlaylists") {
            controls.push(self.hq_toggle(e, w, cx));
            ctrl_w += 14. + 15. + 8. + text_width("精品", 13.5) + 18. + 10.;
        }
        if cats {
            controls.push(self.atlas_toggle(e, w, cx));
            ctrl_w += 18. + text_width("全部分类", 13.5) + 8. + 14. + 14. + 10.;
        }
        // When the atlas opened, so its rows can rise in turn.
        let opened = {
            let state = w.use_keyed_state("sd-atlas-at", cx, |_, _| None::<Instant>);
            let open = self.atlas && cats;
            state.update(cx, |s, _| {
                if !open {
                    *s = None;
                } else if s.is_none() {
                    *s = Some(Instant::now());
                }
                *s
            })
        };
        if controls.is_empty() && !cats {
            return None;
        }
        let wide = cw - ctrl_w - 32. >= 420.;
        let rail_w = if wide { cw - ctrl_w - 32. } else { cw };
        let rail = cats.then(|| self.tag_rail(e, rail_w, w, cx));
        let mut ctrl_row = div().flex().items_center().gap(px(10.)).flex_shrink_0();
        for (i, c) in controls.into_iter().enumerate() {
            ctrl_row = ctrl_row.child(rise(div().child(c), b.out(0.3 + i as f32 * 0.06, 0.8), 10.));
        }
        let mut out = col().w_full();
        out = if wide {
            out.child(div().w_full().flex().items_start().justify_between().gap(px(32.)).children(rail).child(ctrl_row))
        } else {
            out.child(ctrl_row).when_some(rail, |d, r| d.child(div().mt(px(14.)).child(r)))
        };
        if let Some(at) = opened {
            out = out.child(div().mt(px(16.)).child(self.atlas_panel(e, at, w, cx)));
        }
        Some(out.into_any_element())
    }

    /// Hottest or newest: a well with an accent marker that glides between the two.
    fn sort_switch(&self, e: &Echo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let x = glide("sd-sort-x", if self.newest { SEG } else { 0. }, 0.42, &e.mo, w, cx);
        let mut el = div()
            .relative()
            .h(px(40.))
            .p(px(4.))
            .rounded_full()
            .bg(well(k))
            .flex()
            .child(div().absolute().top(px(4.)).left(px(4. + x)).w(px(SEG)).h(px(32.)).rounded_full().bg(tn.accent));
        for (j, (newest, label, id)) in [(false, "最热", "disc-sort-hot"), (true, "最新", "disc-sort-new")].into_iter().enumerate() {
            let on = (1. - (x - j as f32 * SEG).abs() / SEG).clamp(0., 1.);
            let (state, hv) = hover(format!("sd-hv-{id}"), &e.mo, w, cx);
            let color = mix(mix(k.mute, k.ink, hv), tn.on_accent, on);
            let accent = tn.accent;
            let btn = div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .focusable()
                .tab_index(0)
                .focus_visible(move |d| d.border_2().border_color(accent))
                .w(px(SEG))
                .h(px(32.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_hover(track_hover(&state))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.newest != newest {
                        s.newest = newest;
                        s.list_page(0, false, cx)
                    }
                }))
                .child(hei(13.5, FontWeight::SEMIBOLD).line_height(px(20.)).text_color(color).child(label));
            el = el.child(audit(id, btn));
        }
        el.into_any_element()
    }

    /// The editors' picks: a gem that fills and a pill that floods with the accent when on.
    fn hq_toggle(&self, e: &Echo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let on = glide("sd-hq-on", if self.hq { 1. } else { 0. }, 0.45, &e.mo, w, cx);
        let (state, hv) = hover("sd-hv-disc-hq", &e.mo, w, cx);
        let bg = mix(mix(well(k), solid_wash(e), hv), tn.accent, on);
        let fg = mix(mix(k.ink, tn.accent, hv), tn.on_accent, on);
        let accent = tn.accent;
        let el = div()
            .id("disc-hq")
            .role(Role::Button)
            .aria_label(if self.hq { "关闭精品歌单" } else { "只看精品歌单" })
            .focusable()
            .tab_index(0)
            .focus_visible(move |d| d.border_2().border_color(accent))
            .h(px(40.))
            .pl(px(14.))
            .pr(px(18.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .bg(bg)
            .on_hover(track_hover(&state))
            .on_click(cx.listener(|s, _, _, cx| {
                s.hq = !s.hq;
                s.list = Default::default();
                s.list_page(0, false, cx)
            }))
            .child(posed(gem_mark(fg, 15., on), 1. + 0.1 * hv + 0.12 * (on * std::f32::consts::PI).sin(), 0., 0.))
            .child(hei(13.5, FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).whitespace_nowrap().child("精品"));
        audit("disc-hq", posed(el, 1. + 0.03 * hv, 0., 0.)).into_any_element()
    }

    /// Opens the category atlas; its chevron turns over as it opens.
    fn atlas_toggle(&self, e: &Echo, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let flip = glide("sd-atlas-flip", if self.atlas { 1. } else { 0. }, 0.35, &e.mo, w, cx);
        let (state, hv) = hover("sd-hv-disc-atlas", &e.mo, w, cx);
        let lit = hv.max(flip);
        let bg = mix(well(k), solid_wash(e), lit);
        let fg = mix(k.ink, tn.accent, lit);
        let accent = tn.accent;
        let el = div()
            .id("disc-atlas")
            .role(Role::Button)
            .aria_label("全部分类")
            .focusable()
            .tab_index(0)
            .focus_visible(move |d| d.border_2().border_color(accent))
            .h(px(40.))
            .pl(px(18.))
            .pr(px(14.))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .bg(bg)
            .on_hover(track_hover(&state))
            .on_click(cx.listener(|s, _, _, cx| {
                s.atlas = !s.atlas;
                cx.notify()
            }))
            .child(hei(13.5, FontWeight::SEMIBOLD).line_height(px(20.)).text_color(fg).whitespace_nowrap().child("全部分类"))
            .child(chevron_mark(fg, 14., flip, 1.6));
        audit("disc-atlas", posed(el, 1. + 0.03 * hv, 0., 0.)).into_any_element()
    }

    /// The hot tags, wrapped by hand so an accent marker can glide from one to the next.
    fn tag_rail(&self, e: &Echo, width: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let mo = &e.mo;
        let b = e.page_beat();
        let mut tags: Vec<String> = vec!["全部".into()];
        if let Some(hot) = self.catalogue["hotTags"].as_array() {
            tags.extend(hot.iter().filter_map(Value::as_str).filter(|n| *n != "全部").take(12).map(str::to_owned));
        }
        if !tags.contains(&self.tag) {
            tags.push(self.tag.clone());
        }
        let (gx, gy) = (4., 6.);
        let mut slots = Vec::with_capacity(tags.len());
        let (mut x, mut y) = (0f32, 0f32);
        for t in &tags {
            let cw = (text_width(t, 14.) + 30.).ceil();
            if x > 0. && x + cw > width {
                x = 0.;
                y += CHIP_H + gy;
            }
            slots.push((x, y, cw));
            x += cw + gx;
        }
        let height = y + CHIP_H;
        let sel = if self.hq { None } else { tags.iter().position(|t| *t == self.tag) };
        let last = w.use_keyed_state("sd-tag-last", cx, |_, _| (0f32, 0f32, 60f32));
        let goal = match sel {
            Some(i) => {
                let slot = slots[i];
                last.update(cx, |s, _| *s = slot);
                slot
            }
            None => *last.read(cx),
        };
        let shown = glide("sd-tag-shown", if sel.is_some() { 1. } else { 0. }, 0.35, mo, w, cx);
        let mx = glide("sd-tag-x", goal.0, 0.5, mo, w, cx);
        let my = glide("sd-tag-y", goal.1, 0.5, mo, w, cx);
        let mw = glide("sd-tag-w", goal.2, 0.5, mo, w, cx);
        let marker_k = shown * b.out(0.2, 0.8);
        let marker = div()
            .absolute()
            .left(px(mx))
            .top(px(my))
            .w(px(mw))
            .h(px(CHIP_H))
            .child(posed(div().size_full().rounded_full().bg(tn.accent).opacity(marker_k), 0.8 + 0.2 * marker_k, 0., 0.));
        let soft = mix(k.ink, k.page, 0.2);
        let wash = solid_wash(e);
        let mut rail = div().relative().w(px(width)).h(px(height)).child(marker);
        for (j, t) in tags.iter().enumerate() {
            let (x, y, cw) = slots[j];
            let id = format!("disc-tag-{t}");
            let (state, hv) = hover(format!("sd-hv-{id}"), mo, w, cx);
            let over = ((mx + mw).min(x + cw) - mx.max(x)).max(0.) / cw * (1. - (my - y).abs() / CHIP_H).max(0.) * marker_k;
            let hv = if sel == Some(j) { 0. } else { hv };
            let color = mix(mix(soft, tn.accent, hv), tn.on_accent, over.clamp(0., 1.));
            let name = t.clone();
            let accent = tn.accent;
            let chip = div()
                .id(SharedString::from(id.clone()))
                .role(Role::Button)
                .aria_label(t.clone())
                .focusable()
                .tab_index(0)
                .focus_visible(move |d| d.border_2().border_color(accent))
                .w(px(cw))
                .h(px(CHIP_H))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .bg(Hsla { a: hv * (1. - over).clamp(0., 1.), ..wash })
                .on_hover(track_hover(&state))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.atlas = false;
                    if s.tag != name {
                        s.tag = name.clone();
                        s.list_page(0, false, cx)
                    } else {
                        cx.notify()
                    }
                }))
                .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).text_color(color).whitespace_nowrap().child(t.clone()));
            rail = rail.child(div().absolute().left(px(x)).top(px(y)).child(rise(audit(&id, chip), b.out(0.12 + j as f32 * 0.025, 0.8), 10.)));
        }
        rail.into_any_element()
    }

    /// Every category, grouped, on a sheet of the page's paper.
    fn atlas_panel(&self, e: &Echo, at: Instant, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let tn = &e.tn;
        let mo = &e.mo;
        let t = if mo.on { at.elapsed().as_secs_f32() } else { 100. };
        let step = |delay: f32, dur: f32| {
            let x = (t - delay) / dur;
            if x < 1. {
                mo.want.set(true);
            }
            expo(x)
        };
        let mut panel = col().w_full().rounded(twilight_ui::nova::rad(24.)).bg(tn.paper).px(px(28.)).py(px(10.)).on_children_prepainted(record("disc-atlas-panel"));
        if !self.catalogue_error.is_empty() {
            let retry: Listener = Box::new(cx.listener(|s, _, _, cx| s.load_catalogue(cx)));
            panel = panel.child(
                div()
                    .py(px(18.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(20.))
                    .child(hei(14., FontWeight::MEDIUM).line_height(px(22.)).text_color(k.mute).min_w_0().child(self.catalogue_error.clone()))
                    .child(pill(e, "disc-atlas-retry", "重试", tn.accent, tn.on_accent, false, retry, w, cx)),
            );
        } else if self.catalogue.is_null() {
            mo.want.set(mo.on);
            panel = panel.child(
                div()
                    .py(px(22.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(reload_mark(tn.accent, 14., mo.clock * 5.2, 1.5))
                    .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.mute).child("正在加载分类…")),
            );
        } else if let Some(groups) = self.catalogue["groups"].as_array() {
            let soft = mix(k.ink, k.page, 0.2);
            let wash = solid_wash(e);
            for (r, g) in groups.iter().enumerate() {
                let mut tags = div().flex_1().min_w_0().flex().flex_wrap().gap(px(6.));
                if let Some(list) = g["tags"].as_array() {
                    for t in list.iter().filter_map(|v| v["name"].as_str()) {
                        let id = format!("disc-atlas-tag-{t}");
                        let (state, hv) = hover(format!("sd-hv-{id}"), mo, w, cx);
                        let on = self.tag == t && !self.hq;
                        let (bg, fg) = if on { (tn.accent, tn.on_accent) } else { (Hsla { a: hv, ..wash }, mix(soft, tn.accent, hv)) };
                        let name = t.to_owned();
                        let accent = tn.accent;
                        let chip = div()
                            .id(SharedString::from(id.clone()))
                            .role(Role::Button)
                            .aria_label(t.to_owned())
                            .focusable()
                            .tab_index(0)
                            .focus_visible(move |d| d.border_2().border_color(accent))
                            .h(px(32.))
                            .px(px(14.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .bg(bg)
                            .on_hover(track_hover(&state))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.atlas = false;
                                if s.tag != name {
                                    s.tag = name.clone();
                                    s.list_page(0, false, cx)
                                } else {
                                    cx.notify()
                                }
                            }))
                            .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).text_color(fg).whitespace_nowrap().child(t.to_owned()));
                        tags = tags.child(audit(&id, chip));
                    }
                }
                let line = div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(18.))
                    .py(px(14.))
                    .when(r > 0, |d| d.border_t_1().border_color(k.hair))
                    .child(hei(13., FontWeight::BOLD).line_height(px(18.)).pt(px(7.)).w(px(64.)).flex_shrink_0().text_color(tn.accent).child(string(g, "name")))
                    .child(tags);
                panel = panel.child(rise(line, step(0.06 + r as f32 * 0.05, 0.6), 10.));
            }
        }
        rise(panel, step(0., 0.5), 12.)
    }

    // -----------------------------------------------------------------------------------------
    // Grid
    // -----------------------------------------------------------------------------------------

    fn discover_grid(&self, e: &Echo, cw: f32, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let k = &e.k;
        let mo = &e.mo;
        let items = &self.list.items;
        let gap = 24.;
        let cols = (((cw + gap) / (twilight_ui::nova::tile(172.) + gap)).floor() as usize).clamp(2, 7);
        let side = ((cw - gap * (cols - 1) as f32) / cols as f32).floor();
        if items.is_empty() {
            if self.loading {
                if mo.on {
                    mo.want.set(true);
                }
                let mut grid = col().w_full().gap(px(36.));
                for r in 0..2 {
                    let mut line = div().w_full().flex().gap(px(gap));
                    for c in 0..cols {
                        let i = (r * cols + c) as f32;
                        let breathe = 0.55 + 0.45 * (0.5 + 0.5 * (mo.clock * 2.2 - i * 0.35).sin());
                        line = line.child(
                            col()
                                .w(px(side))
                                .opacity(breathe)
                                .child(div().size(px(side)).rounded(twilight_ui::nova::rad(18.)).bg(k.faint))
                                .child(div().mt(px(16.)).h(px(12.)).w(px(side * 0.72)).rounded_full().bg(k.faint))
                                .child(div().mt(px(10.)).h(px(10.)).w(px(side * 0.45)).rounded_full().bg(k.faint)),
                        );
                    }
                    grid = grid.child(line);
                }
                return grid.into_any_element();
            }
            if !self.error.is_empty() {
                let retry: Listener = Box::new(cx.listener(|s, _, _, cx| s.list_page(0, false, cx)));
                return self.echo_notice(e, "歌单加载失败", &self.error, Some(("disc-retry", "再试一次", retry)), w, cx);
            }
            return self.echo_notice(e, "这个频道还很安静", "换一个标签，也许就有惊喜", None, w, cx);
        }
        // The playlists in the header are not repeated here.
        let start = self.discover_lead(cw);
        let born = w.use_keyed_state("sd-card-born", cx, |_, _| HashMap::<String, Instant>::new());
        let dim = glide("sd-grid-busy", if self.loading { 1. } else { 0. }, 0.4, mo, w, cx);
        let mut grid = col().w_full().gap(px(36.)).opacity(1. - 0.45 * dim);
        for (r, part) in items[start.min(items.len())..].chunks(cols).enumerate() {
            let mut line = div().w_full().flex().items_start().gap(px(gap));
            for (c, v) in part.iter().enumerate() {
                let key = id(v);
                let at = born.update(cx, |s, _| {
                    if s.len() > 512 {
                        s.clear();
                    }
                    *s.entry(key).or_insert_with(Instant::now)
                });
                let order = ((r % 4) * cols + c).min(20) as f32;
                let k_in = if mo.on {
                    let t = at.elapsed().as_secs_f32().min(mo.enter);
                    let x = (t - 0.1 - order * 0.04) / 0.9;
                    if x < 1. {
                        mo.want.set(true);
                    }
                    expo(x)
                } else {
                    1.
                };
                line = line.child(self.echo_playlist(e, v, side, k_in, w, cx));
            }
            grid = grid.child(line);
        }
        if !self.error.is_empty() {
            grid = grid.child(hei(13., FontWeight::MEDIUM).line_height(px(20.)).text_color(k.mute).child(self.error.clone()));
        }
        grid.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Pager
    // -----------------------------------------------------------------------------------------

    fn discover_pager(&self, e: &Echo, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let k = &e.k;
        let tn = &e.tn;
        let mo = &e.mo;
        let list = &self.list;
        if self.hq {
            if !list.has_more {
                return None;
            }
            if self.more && mo.on {
                mo.want.set(true);
            }
            let more: Listener = Box::new(cx.listener(|s, _, _, cx| {
                if !s.more {
                    s.list_page(s.list.before.max(0) as usize, true, cx)
                }
            }));
            let label = if self.more { "正在加载…" } else { "继续发掘精品" };
            let angle = if self.more { mo.clock * 5.2 } else { 0. };
            return Some(div().w_full().flex().justify_center().child(stage_pill(e, "disc-more", label, false, PillMark::Turn(angle), more, w, cx)).into_any_element());
        }
        if !(list.total > PAGE || list.has_more || list.offset > 0) {
            return None;
        }
        let page_no = list.offset / PAGE + 1;
        let pages = (list.total > 0).then(|| list.total.div_ceil(PAGE));

        let button = |id: &'static str, left: bool, enabled: bool, target: usize, w: &mut Window, cx: &mut Context<Self>| {
            let (state, hv) = hover(format!("sd-hv-{id}"), mo, w, cx);
            let hv = if enabled { hv } else { 0. };
            let fg = mix(k.ink, tn.on_accent, hv);
            let accent = tn.accent;
            let el = div()
                .id(id)
                .role(Role::Button)
                .aria_label(if left { "上一页" } else { "下一页" })
                .focusable()
                .tab_index(0)
                .focus_visible(move |d| d.border_2().border_color(accent))
                .size(px(52.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(mix(k.hair, tn.accent, hv))
                .bg(Hsla { a: hv, ..tn.accent })
                .when(enabled, |d| d.cursor_pointer())
                .on_hover(track_hover(&state))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if enabled {
                        s.list_page(target, false, cx)
                    }
                }))
                .child(posed(pointer_mark(fg, 20., left, 1.6), 1., if left { -3. * hv } else { 3. * hv }, 0.));
            audit(id, posed(el.opacity(if enabled { 1. } else { 0.35 }), 1. + 0.05 * hv, 0., 0.))
        };
        let prev = button("disc-prev", true, list.offset > 0, list.offset.saturating_sub(PAGE), w, cx);
        let next = button("disc-next", false, list.has_more, list.offset + PAGE, w, cx);

        // The page number rolls up or down as the pages turn.
        let state = w.use_keyed_state("sd-pager-roll", cx, |_, _| (page_no, page_no, Instant::now()));
        let (was, at) = state.update(cx, |s, _| {
            if s.0 != page_no {
                s.1 = s.0;
                s.0 = page_no;
                s.2 = Instant::now();
            }
            (s.1, s.2)
        });
        let rk = if !mo.on || was == page_no {
            1.
        } else {
            let x = at.elapsed().as_secs_f32() / 0.7;
            if x < 1. {
                mo.want.set(true);
            }
            expo(x)
        };
        let dir = if page_no >= was { 1. } else { -1. };
        let digits = |n: usize| figure(32., FontWeight::BOLD).line_height(px(40.)).text_color(k.ink).whitespace_nowrap().child(n.to_string());
        let mut num = div().relative().h(px(40.)).overflow_hidden().child(posed(digits(page_no).opacity(rk), 1., 0., dir * 30. * (1. - rk)));
        if rk < 1. {
            num = num.child(div().absolute().right_0().top_0().child(posed(digits(was).opacity(1. - rk), 1., 0., -dir * 30. * rk)));
        }
        let of = match pages {
            Some(n) => format!("/ {n}"),
            None => "页".into(),
        };
        let mut center = col()
            .items_center()
            .gap(px(10.))
            .min_w(px(150.))
            .child(div().flex().items_end().gap(px(8.)).child(num).child(hei(15., FontWeight::MEDIUM).line_height(px(22.)).mb(px(5.)).text_color(k.mute).child(of)));
        if let Some(n) = pages.filter(|n| *n > 1) {
            let rule = 150.;
            let seg = (rule / n as f32).max(12.);
            let x = glide("sd-pager-x", (page_no.min(n) - 1) as f32 / (n - 1) as f32 * (rule - seg), 0.6, mo, w, cx);
            center = center.child(
                div()
                    .relative()
                    .w(px(rule))
                    .h(px(2.))
                    .rounded_full()
                    .bg(k.hair)
                    .child(div().absolute().top_0().left(px(x)).w(px(seg)).h(px(2.)).rounded_full().bg(tn.accent)),
            );
        }
        let b = e.page_beat();
        Some(
            rise(
                div().w_full().flex().items_center().justify_center().gap(px(28.)).child(prev).child(center).child(next),
                b.out(0.5, 0.9),
                12.,
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_starts_after_the_header() {
        assert_eq!(lead_len(0, 1400.), 0);
        assert_eq!(lead_len(30, 600.), 1);
        assert_eq!(lead_len(30, 900.), 1);
        assert_eq!(lead_len(30, 1200.), INDEX_ROWS);
        assert_eq!(lead_len(3, 1200.), 3);
        // A lone playlist has no index to stand beside.
        assert_eq!(index_len(1, 1400.), 0);
        assert_eq!(lead_len(1, 1400.), 1);
        assert_eq!(index_len(30, 1079.), 0);
    }

    #[test]
    fn plays_keep_their_final_unit_while_counting() {
        assert_eq!(plays_parts(5e8, 5e8), ("5.0".to_string(), "亿次"));
        assert_eq!(plays_parts(1e7, 5e8).1, "亿次");
        assert_eq!(plays_parts(123_456., 123_456.), ("12".to_string(), "万次"));
        assert_eq!(plays_parts(999., 999.), ("999".to_string(), "次"));
    }
}
