//! Below the stage, section for section where the local home has its own: the four ways into
//! online music, playlists as sleeves, today's songs around a ring of their own colours, and
//! recent plays.

use super::super::home_variants::echo::{footer, vinyl};
use super::*;
use std::f32::consts::{PI, TAU};

/// Each song's share of the ring as its start and end, in turns. Lengths are kept within reason so
/// a live set does not squeeze the others out; unknown ones count as an ordinary song.
fn shares(secs: &[f32]) -> Vec<(f32, f32)> {
    let weight = |s: &f32| if *s > 1. { s.clamp(90., 480.) } else { 220. };
    let total: f32 = secs.iter().map(weight).sum::<f32>().max(1.);
    let mut at = 0.;
    secs.iter()
        .map(|s| {
            let from = at;
            at += weight(s) / total;
            (from, at)
        })
        .collect()
}

/// The song under a point of the ring's square, `None` in the middle and outside.
fn arc_at(x: f32, y: f32, side: f32, inner: f32, parts: &[(f32, f32)]) -> Option<usize> {
    let (dx, dy) = (x - side / 2., y - side / 2.);
    let r = (dx * dx + dy * dy).sqrt();
    if r < inner || r > side / 2. + 2. {
        return None;
    }
    let turn = ((dy.atan2(dx) + PI / 2.) / TAU).rem_euclid(1.);
    parts.iter().position(|(a, b)| turn >= *a && turn < *b)
}

/// How many sleeves go in a row: all of them when they stay large enough, else rows without holes.
fn sleeve_cols(cw: f32, gap: f32, n: usize) -> (usize, f32) {
    let side = |c: usize| (cw - gap * (c - 1) as f32) / c as f32;
    let cols = [n, 6, 3, 2].into_iter().filter(|c| (1..=6).contains(c) && *c <= n.max(1)).find(|c| side(*c) >= 126.).unwrap_or(2);
    (cols, side(cols).min(216.).floor())
}

impl Env<'_> {
    pub(super) fn below(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let s = &self.s;
        let mut out = div().w_full().flex().flex_col();
        if let Some(notice) = self.notice(w, cx) {
            out = out.child(div().mt(px(nova::space(28.))).child(notice));
        }
        out = out.child(div().mt(px(nova::space(64.))).child(self.entries(w, cx)));
        let blank = s.waiting() && !s.has_content();
        if !s.lists.is_empty() {
            out = out.child(div().mt(px(nova::space(88.))).child(self.lists(w, cx)));
        } else if blank {
            out = out.child(div().mt(px(nova::space(88.))).child(self.blank_lists()));
        }
        if !s.songs.is_empty() {
            out = out.child(div().mt(px(nova::space(96.))).child(self.songs(w, cx)));
        }
        if !s.recent.is_empty() || !s.recent_error.is_empty() {
            out = out.child(div().mt(px(nova::space(96.))).child(self.recent(w, cx)));
        }
        out.child(footer(self.k.mute, self.tn.accent)).into_any_element()
    }

    /// One quiet line for what the stage does not say: a sign-in, an error, or a source with
    /// nothing to show while recent plays fill the stage.
    fn notice(&self, w: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let s = &self.s;
        self.lead.as_ref()?;
        let id = s.provider.as_ref().map(|p| p.id.clone());
        let retry = !s.error.is_empty() && !s.loading;
        let (text, key, label, action): (String, &'static str, String, Option<A>) = if retry {
            (s.error.clone(), "od-retry", self.t("重试", "Try again").into(), None)
        } else if s.has_content() {
            let id = id.filter(|_| s.login)?;
            let text = if self.locale.is_en() { format!("Sign in to {} for picks made for you.", s.label) } else { format!("登录{}，让推荐更懂你。", spaced(&s.label)) };
            (text, "od-login", self.t("去登录", "Sign in").into(), Some(A::OpenOnlineLogin(id)))
        } else if s.waiting() {
            return None;
        } else {
            let (label, action) = s.primary(self.locale);
            let none = s.provider.is_none();
            let text = if none { self.t("接入一个在线音源，这里每天都会有新的歌。", "Connect a source and new songs arrive here every day.") } else { s.reason(self.locale) };
            (text.into(), if none { "od-primary" } else { "od-empty" }, label, Some(action))
        };
        let (state, hv) = hover(format!("online-hv-{key}"), &self.mo, w, cx);
        let (k, tn) = (self.k, self.tn);
        let ink = mix(tn.accent, tn.on_accent, hv);
        let button = control(key, div().h(px(36.)).px(px(16.)).flex_shrink_0().rounded_full().flex().items_center().gap(px(9.)))
            .bg(mix(tn.wash, tn.accent, hv))
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .aria_label(label.clone())
            .on_hover(track_hover(&state))
            .child(hei(13.5, FontWeight::BOLD).line_height(px(20.)).whitespace_nowrap().text_color(ink).child(label))
            .child(posed(arrow(ink, 1.6).w(px(15.)).h(px(10.)), 1., 3. * hv, 0.));
        let button = match action {
            Some(a) => button.on_click(self.act(a)),
            None => button.on_click(self.reload()),
        };
        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(18.))
                .child(hei(14.5, FontWeight::MEDIUM).line_height(px(22.)).min_w_0().line_clamp(2).text_color(k.soft).child(text))
                .child(button)
                .into_any_element(),
        )
    }

    /// A section's title, an optional count beside it, and the way to all of it.
    #[allow(clippy::too_many_arguments)]
    fn heading(&self, title: String, aside: Option<String>, tail: Option<AnyElement>, mark: (usize, Hsla), b: &Beat) -> AnyElement {
        let k = self.k;
        let size = nova::title(22.);
        let left = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(posed(glyph(mark.0, mark.1, 14.), back(b.lin(0., 0.7)).max(0.01), 0., 0.))
            .child(hei(size, FontWeight::BOLD).line_height(px((size * 30. / 22.).round())).min_w_0().truncate().text_color(k.ink).child(title))
            .children(aside.map(|a| hei(13., FontWeight::MEDIUM).line_height(px(18.)).mt(px(4.)).whitespace_nowrap().text_color(k.mute).child(a)));
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(20.))
            .child(rise(left, b.out(0., 0.9), 14.))
            .children(tail.map(|t| rise(div().flex_shrink_0().child(t), b.out(0.1, 0.9), 14.)))
            .into_any_element()
    }

    fn link(&self, id: &'static str, label: &'static str, action: A, w: &mut Window, cx: &mut App) -> AnyElement {
        let tn = self.tn;
        let (state, hv) = hover(format!("online-hv-{id}"), &self.mo, w, cx);
        let ink = mix(self.k.mute, tn.accent, hv);
        control(id, div().h(px(32.)).rounded(px(8.)).flex().items_center().gap(px(10.)))
            .role(Role::Link)
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .aria_label(label)
            .on_hover(track_hover(&state))
            .on_click(self.act(action))
            .child(hei(13., FontWeight::MEDIUM).line_height(px(18.)).whitespace_nowrap().text_color(ink).child(label))
            .child(posed(arrow(ink, 1.4).w(px(16.)).h(px(10.)), 1., 4. * hv, 0.))
            .into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Ways in
    // -----------------------------------------------------------------------------------------

    /// Where the local home counts its library: the places online music lives in, each a link.
    fn entries(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo, s) = (self.k, self.tn, &self.mo, &self.s);
        let (b, probe, _) = seen("online-echo-seen-entries", mo, w, cx);
        let id = s.provider.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        let mut items: Vec<(&'static str, &'static str, String, A, usize)> = vec![];
        if s.discover {
            items.push(("od-discover", self.t("发现音乐", "Discover"), self.t("按风格和场景找歌单", "Playlists by style and mood").into(), A::NavigatePage("discover".into()), 0));
        }
        if s.library {
            let (sub, go) = if s.login {
                (self.t("登录后查看你的歌单", "Sign in to see your playlists"), A::OpenOnlineLogin(id))
            } else {
                (self.t("收藏的歌曲和歌单", "Your saved songs and playlists"), A::NavigatePage("library".into()))
            };
            items.push(("od-library", self.t("我的在线音乐", "My online music"), sub.into(), go, 1));
        }
        items.push(("od-radio", self.t("电台与播客", "Radio & podcasts"), self.t("网络电台和播客节目", "Stations and shows").into(), A::NavigatePage("radio".into()), 2));
        let n = s.options.len();
        items.push(if s.provider.is_some() && s.discover && s.library {
            let sub = if self.locale.is_en() { format!("{n} connected") } else { format!("已接入 {n} 个") };
            ("od-manage", self.t("管理音源", "Manage sources"), sub, A::OpenPluginsTool, 3)
        } else {
            ("od-plugins", self.t("接入更多音源", "Connect more sources"), self.t("在扩展中心安装", "From the extension centre").into(), A::OpenPluginsTool, 5)
        });
        items.push(("od-local", self.t("添加本地音乐", "Add local music"), self.t("选择一个音乐文件夹", "Choose a music folder").into(), A::OpenImportSettings, 4));
        items.truncate(4);
        let cols = if self.cw >= 760. { items.len() } else { 2 };
        let col_w = (self.cw / cols as f32).floor();
        let set = tn.set();
        let mut grid = div().relative().w_full().flex().flex_wrap().child(probe);
        for (i, (id, label, sub, action, kind)) in items.into_iter().enumerate() {
            let (state, hv) = hover(format!("online-hv-{id}"), mo, w, cx);
            let (color, on) = set[i % 3];
            let pop = back(b.lin(0.1 + i as f32 * 0.08, 0.7)).max(0.01);
            let first = i % cols == 0;
            let cell = control(id, div().w(px(col_w)).pl(px(if first { 0. } else { 28. })).pr(px(16.)).py(px(4.)).flex().flex_col())
                .role(Role::Link)
                .focus_visible(move |s| s.rounded(px(8.)).bg(tn.wash))
                .aria_label(label)
                .on_hover(track_hover(&state))
                .on_click(self.act(action))
                .when(i >= cols, |d| d.mt(px(28.)))
                .when(!first, |d| d.child(div().absolute().left_0().top(px(6.)).bottom(px(6.)).w(px(1.)).bg(k.hair)))
                .child(posed(pictogram(kind, color, on, 34., hv), pop, 0., 0.))
                .child(
                    div()
                        .mt(px(16.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(hei(18., FontWeight::BOLD).line_height(px(25.)).min_w_0().truncate().text_color(mix(k.ink, tn.accent, hv)).child(label))
                        .child(posed(arrow(tn.accent.opacity(hv), 1.5).w(px(15.)).h(px(10.)), 1., -6. + 6. * hv, 0.)),
                )
                .child(hei(13., FontWeight::MEDIUM).mt(px(3.)).line_height(px(19.)).truncate().text_color(k.mute).child(sub));
            grid = grid.child(rise(cell, b.out(0.05 + i as f32 * 0.08, 0.8), 22.));
        }
        grid.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Playlists
    // -----------------------------------------------------------------------------------------

    fn blank_lists(&self) -> AnyElement {
        let mo = &self.mo;
        mo.want.set(true);
        let gap = 32.;
        let (cols, side) = sleeve_cols(self.cw, gap, 6);
        let breath = |i: usize| if mo.on { 0.05 + 0.025 * (mo.clock * 3. - i as f32 * 0.6).sin() } else { 0.05 };
        let tile = |i: usize| {
            let c = self.k.ink.opacity(breath(i));
            div()
                .w(px(side))
                .flex()
                .flex_col()
                .child(div().size(px(side)).rounded(nova::rad(10.)).bg(c))
                .child(div().mt(px(16.)).h(px(12.)).w(px(side * 0.7)).rounded_full().bg(c))
                .child(div().mt(px(9.)).h(px(10.)).w(px(side * 0.4)).rounded_full().bg(c))
        };
        div()
            .w_full()
            .child(div().h(px(20.)).w(px(118.)).rounded_full().bg(self.k.ink.opacity(breath(0))))
            .child(div().mt(px(30.)).w_full().flex().gap(px(gap)).children((0..cols).map(tile)))
            .into_any_element()
    }

    fn lists(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo, s) = (self.k, self.tn, &self.mo, &self.s);
        let (b, probe, _) = seen("online-echo-seen-lists", mo, w, cx);
        let tail = if s.from_library {
            let label = if s.bili { self.t("全部收藏夹", "All favorites") } else { self.t("我的音乐库", "My library") };
            Some(self.link("od-more-library", label, A::NavigatePage("library".into()), w, cx))
        } else {
            s.discover.then(|| self.link("od-more-playlists", self.t("更多歌单", "More playlists"), A::NavigatePage("discover".into()), w, cx))
        };
        let head = self.heading(s.lists_title.clone(), None, tail, (0, tn.a), &b);
        let gap = if self.cw >= 900. { 32. } else { 24. };
        let n = s.lists.len();
        let (cols, side) = sleeve_cols(self.cw, gap, n);
        let set = tn.set();
        let open = side * 0.17;
        let hovers: Vec<_> = (0..n).map(|i| hover(format!("online-hv-list-{i}"), mo, w, cx)).collect();
        let mut out = div().relative().child(probe).child(head);
        for (r, cards) in s.lists.chunks(cols).enumerate() {
            let mut row = div().mt(px(if r == 0 { 26. } else { 30. })).w_full().flex().gap(px(gap));
            for (j, c) in cards.iter().enumerate() {
                let i = r * cols + j;
                let (state, hv) = hovers[i].clone();
                // The hovered sleeve steps left and its neighbours make room for the record.
                let push: f32 = (0..cards.len()).map(|o| hovers[r * cols + o].1 * if o < j { open } else { -open }).sum();
                let rk = b.out(0.15 + i as f32 * 0.07, 1.0);
                let peek = (b.lin(0.55 + i as f32 * 0.09, 1.1) * PI).sin().max(0.) * 0.2;
                let slide = (2. * open * hv).max(side * peek);
                let busy = !c.id.is_empty() && s.pending == c.id;
                let show = if busy { 1. } else { hv };
                let mark: AnyElement = if busy {
                    let turn = spin("online-echo-list-wait", true, mo, w, cx);
                    reload_mark(tn.on_accent, 15., turn, 1.8).into_any_element()
                } else {
                    play_pause_mark(tn.on_accent, 14., 0.).into_any_element()
                };
                let (fill, on) = set[i % 3];
                let sleeve = div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size(px(side))
                    .rounded(nova::rad(10.))
                    .overflow_hidden()
                    .bg(fill)
                    .child(glyph(i + 1, set[(i + 1) % 3].0, (side * 0.62).round()).absolute().right(px(-side * 0.06)).bottom(px(-side * 0.06)))
                    .child(hei((side * 0.3).round(), FontWeight::BLACK).absolute().left(px(14.)).top(px(10.)).line_height(px((side * 0.34).round())).text_color(on.opacity(0.9)).child(initial(&c.title)))
                    .when_some(c.art.as_ref(), |d, src| d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(nova::rad(10.)).object_fit(ObjectFit::Cover)))
                    .child(div().absolute().left(px(12.)).bottom(px(12.)).size(px(40.)).rounded_full().bg(tn.accent).flex().items_center().justify_center().opacity(show).child(mark));
                let art = div().relative().size(px(side)).child(posed(vinyl(c.art.as_deref(), side, false, mo), 1., slide, 0.)).child(posed(sleeve, 1., 0., -4. * hv));
                let tile = control(format!("od-list-{i}"), div().w(px(side)).flex_shrink_0().flex().flex_col())
                    .focus_visible(move |s| s.rounded(px(10.)).bg(tn.wash))
                    .aria_label(c.title.clone())
                    .on_hover(track_hover(&state))
                    .on_click(self.play(c))
                    .child(art)
                    .child(hei(14., FontWeight::MEDIUM).mt(px(14.)).line_height(px(20.)).line_clamp(2).text_color(mix(k.ink, tn.accent, hv)).child(c.title.clone()))
                    .child(hei(12.5, FontWeight::MEDIUM).mt(px(2.)).line_height(px(18.)).truncate().text_color(k.mute).child(s.count_words(c, self.locale)));
                row = row.child(posed(tile.opacity(rk), 1., push, 30. * (1. - rk)));
            }
            out = out.child(row);
        }
        out.into_any_element()
    }

    // -----------------------------------------------------------------------------------------
    // Today's songs
    // -----------------------------------------------------------------------------------------

    /// A song's own colour, from its cover, at one lightness for all so the ring reads as a set.
    fn song_color(&self, c: &Card, i: usize, w: &mut Window, cx: &mut App) -> Hsla {
        let hue = c.art.as_ref().and_then(|u| cover_hues(u, w, cx).ok()).and_then(|h| h.first().copied());
        match hue.filter(|_| fixed_hues().is_none()) {
            Some(h) if polar(h).2 >= 0.03 => field_at(h, if self.k.dark { 0.72 } else { 0.66 } + if sunny(h) { 0.1 } else { 0. }, polar(h).2.clamp(0.1, 0.15) * nova::chroma()),
            _ => mix(self.tn.set()[i % 3].0, self.k.page, 0.2),
        }
    }

    fn songs(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo) = (self.k, self.tn, &self.mo);
        let songs = &self.s.songs;
        let n = songs.len();
        let (b, probe, _) = seen("online-echo-seen-songs", mo, w, cx);
        let minutes = songs.iter().map(|c| c.secs as f64).sum::<f64>() / 60.;
        let mut aside = if self.locale.is_en() { format!("{n} track{}", if n == 1 { "" } else { "s" }) } else { format!("{n} 首") };
        if minutes >= 1. {
            aside = format!("{aside} · {}", duration_words(minutes, self.locale.is_en()));
        }

        // Everything at once, or the one of these that already plays.
        let held = songs.iter().find(|c| self.current(&c.id));
        let running = held.is_some_and(|c| self.playing(&c.id));
        let tail = {
            let (state, hv) = hover("online-hv-play-all", mo, w, cx);
            let ink = mix(tn.accent, tn.on_accent, hv);
            let label = if running { self.t("暂停", "Pause") } else if held.is_some() { self.t("继续播放", "Resume") } else { self.t("播放全部", "Play all") };
            control("od-play-all", div().h(px(36.)).pl(px(15.)).pr(px(18.)).rounded_full().flex().items_center().gap(px(9.)))
                .bg(mix(tn.wash, tn.accent, hv))
                .focus_visible(move |s| s.border_2().border_color(tn.accent))
                .aria_label(label)
                .on_hover(track_hover(&state))
                .on_click(self.play(held.unwrap_or(&songs[0])))
                .child(play_pause_mark(ink, 12., if running { 1. } else { 0. }))
                .child(hei(13.5, FontWeight::BOLD).line_height(px(20.)).whitespace_nowrap().text_color(ink).child(label))
                .into_any_element()
        };
        let head = self.heading(self.s.songs_title.clone(), Some(aside), Some(tail), (1, tn.b), &b);

        // Pointing at a row and at its arc is the same thing.
        let arc = w.use_keyed_state("online-echo-arc", cx, |_, _| None::<usize>);
        let pointed = *arc.read(cx);
        let mut states = Vec::with_capacity(n);
        let mut hvs = Vec::with_capacity(n);
        for i in 0..n {
            let (s, v) = hover(format!("online-hv-song-{i}"), mo, w, cx);
            let a = glide(format!("online-echo-arc-{i}"), if pointed == Some(i) { 1. } else { 0. }, 0.22, mo, w, cx);
            states.push(s);
            hvs.push(v.max(a));
        }
        let colors: Vec<Hsla> = songs.iter().enumerate().map(|(i, c)| self.song_color(c, i, w, cx)).collect();
        let ring = (self.cw >= 900.).then(|| self.ring(&arc, &hvs, &colors, &b, w, cx));

        let cols = if self.cw >= 620. { 2 } else { 1 };
        let per = n.div_ceil(cols).max(1);
        let mut columns: Vec<Div> = (0..n.div_ceil(per)).map(|_| div().flex_1().min_w_0().flex().flex_col().gap(px(2.))).collect();
        for (i, c) in songs.iter().enumerate() {
            let hv = hvs[i];
            let (current, playing) = (self.current(&c.id), self.playing(&c.id));
            let cover = div()
                .relative()
                .size(px(40.))
                .flex_shrink_0()
                .rounded(nova::rad(8.))
                .overflow_hidden()
                .bg(tn.wash)
                .child(div().absolute().inset_0().flex().items_center().justify_center().child(hei(16., FontWeight::BOLD).text_color(tn.accent).child(initial(&c.title))))
                .when_some(c.art.as_ref(), |d, src| d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(nova::rad(8.)).object_fit(ObjectFit::Cover)));
            let lit = hv.max(if current { 1. } else { 0. });
            let mark: AnyElement = if current && hv < 0.5 {
                if playing && mo.on {
                    mo.want.set(true);
                }
                meter(tn.accent, 15., if playing && mo.on { mo.clock } else { 0. }).into_any_element()
            } else {
                play_pause_mark(tn.accent.opacity(lit), 13., if playing { 1. } else { 0. }).into_any_element()
            };
            let index = div()
                .relative()
                .w(px(24.))
                .h(px(20.))
                .flex_shrink_0()
                .child(figure(13., FontWeight::SEMIBOLD).absolute().left_0().top(px(2.)).text_color(k.mute).opacity(1. - lit).child(format!("{:02}", i + 1)))
                .child(div().absolute().left_0().top_0().h(px(20.)).flex().items_center().opacity(lit).child(mark));
            let row = control(format!("od-song-{i}"), div().w_full().min_w_0().h(px(nova::row(58.))).px(px(12.)).rounded(nova::rad(14.)).flex().items_center().gap(px(12.)))
                .bg(tn.wash.opacity(hv))
                .focus_visible(move |s| s.border_2().border_color(tn.accent))
                .aria_label(format!("{} · {}", c.title, c.artist))
                .on_hover(track_hover(&states[i]))
                .on_click(self.play(c))
                .child(self.view.home_track_marker(&c.id))
                .child(div().w(px(4.)).h(px(20. + 8. * lit)).rounded_full().flex_shrink_0().bg(colors[i]))
                .child(index)
                .child(cover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).truncate().text_color(if current { tn.accent } else { k.ink }).child(c.title.clone()))
                        .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).truncate().text_color(k.mute).child(c.artist.clone())),
                )
                .when(c.secs > 0., |d| d.child(figure(12.5, FontWeight::MEDIUM).flex_shrink_0().text_color(mix(k.mute, k.ink, hv)).child(clock_text(c.secs as f64))));
            let column = std::mem::replace(&mut columns[i / per], div());
            columns[i / per] = column.child(rise(div().w_full().child(row), b.out(0.25 + (i % per) as f32 * 0.06 + (i / per) as f32 * 0.1, 1.0), 16.));
        }
        let body = div().mt(px(24.)).w_full().flex().items_center().gap(px(28.)).children(ring).child(div().flex_1().min_w_0().flex().gap(px(16.)).children(columns));
        div().relative().child(probe).child(head).child(body).into_any_element()
    }

    /// Today's songs as one ring, an arc each in the colour of its cover and as long as the song.
    /// The song pointed at, or else the one that plays, shows its cover inside.
    fn ring(&self, arc: &Entity<Option<usize>>, hvs: &[f32], colors: &[Hsla], b: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo) = (self.k, self.tn, &self.mo);
        let songs = &self.s.songs;
        let side = (self.cw * 0.215).clamp(196., 284.).floor();
        let stroke = (side * 0.042).round().max(8.);
        let d = (side - stroke * 2. - side * 0.13).round();
        let secs: Vec<f32> = songs.iter().map(|c| c.secs).collect();
        let parts = shares(&secs);
        let held = songs.iter().position(|c| self.current(&c.id));
        let any = hvs.iter().copied().fold(0., f32::max);
        let focus = hvs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).filter(|(_, v)| **v > 0.5).map(|(i, _)| i).or(held).unwrap_or(0);
        let play = &self.view.model.playback;
        let done = if play.duration_sec > 0. { (play.position_sec / play.duration_sec).clamp(0., 1.) as f32 } else { 0. };
        let sweep = b.lin(0.15, 1.5);
        let sweep = cubic_io(sweep);

        let r = side / 2. - stroke / 2. - 4.;
        // Round ends reach past an arc's own ends; this keeps neighbours apart.
        let trim = (stroke / 2. + 2.) / r;
        let arcs: Vec<(f32, f32, Hsla, f32, Option<f32>)> = parts
            .iter()
            .enumerate()
            .map(|(i, (from, to))| {
                let (a0, a1) = (from * TAU - PI / 2. + trim, to * TAU - PI / 2. - trim);
                let end = (sweep * TAU - PI / 2.).min(a1);
                let color = colors[i];
                (a0, end, color.opacity(color.a * (1. - 0.66 * any * (1. - hvs[i]))), hvs[i], (held == Some(i)).then_some(done))
            })
            .collect();
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let o = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                let c = side / 2.;
                let line = |w: &mut Window, a0: f32, a1: f32, wide: f32, color: Hsla| {
                    let a1 = a1.max(a0 + 0.004);
                    stroke_line(w, o, &arc_pts(c, c, r, a0, a1), false, wide, color);
                    for a in [a0, a1] {
                        dot(w, o, (c + r * a.cos(), c + r * a.sin()), wide / 2., color);
                    }
                };
                for (a0, a1, color, hv, done) in &arcs {
                    if a1 <= a0 {
                        continue;
                    }
                    let wide = stroke + 5. * hv;
                    // What has played of the current song is filled in, the rest waits.
                    match done {
                        Some(t) => {
                            line(w, *a0, *a1, wide, mix(k.page, *color, 0.35));
                            line(w, *a0, a0 + (a1 - a0) * t, wide, *color);
                        }
                        None => line(w, *a0, *a1, wide, *color),
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        let c = &songs[focus];
        let art = self.view.online_art(&c.row, ArtworkSize::Full, w, cx).or_else(|| c.art.clone());
        let next = Shown { id: c.id.clone(), title: c.title.clone(), art };
        let (was, t) = swap("online-echo-disc", next.clone(), mo, w, cx);
        let face = |c: &Shown| {
            div()
                .absolute()
                .inset_0()
                .size_full()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(c.art.is_none(), |v| v.bg(tn.b).child(hei(d * 0.36, FontWeight::BLACK).line_height(px(d * 0.44)).text_color(tn.on_b.opacity(0.85)).child(initial(&c.title))))
                .when_some(c.art.as_ref(), |v, src| v.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded_full().object_fit(ObjectFit::Cover)))
        };
        let (state, hv) = hover("online-hv-disc", mo, w, cx);
        let playing = self.playing(&c.id);
        let label = if playing { self.t("暂停", "Pause") } else { self.t("播放", "Play") };
        let disc = control("od-disc", div().size(px(d)).rounded_full())
            .focus_visible(move |s| s.border_2().border_color(tn.accent))
            .aria_label(format!("{label} · {}", c.title))
            .on_hover(track_hover(&state))
            .on_click(self.play(c))
            .children(was.as_ref().map(&face))
            .child(face(&next).opacity(quart(t / 0.45)))
            .child(div().absolute().inset_0().size_full().rounded_full().bg(hex(0x000000).opacity(0.34 * hv)).flex().items_center().justify_center().child(posed(
                play_pause_mark(hex(0xfbfbfa).opacity(hv), d * 0.2, if playing { 1. } else { 0. }),
                0.7 + 0.3 * hv,
                0.,
                0.,
            )));

        let span: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let (set, get) = (span.clone(), span);
        let (aim, leave, hit) = (arc.clone(), arc.clone(), arc.clone());
        let feed = self.feed.clone();
        let inner = d / 2. + 3.;
        let grown = b.out(0.1, 1.2);
        let el = div()
            .id("online-echo-ring")
            .relative()
            .size(px(side))
            .flex_shrink_0()
            .child(canvas(move |b, _, _| set.set(Some(b)), |_, _, _, _| {}).absolute().inset_0().size_full())
            .child(paint)
            .on_mouse_move(move |ev: &MouseMoveEvent, w, cx| {
                let Some(b) = get.get() else { return };
                let i = arc_at((ev.position.x - b.origin.x).as_f32(), (ev.position.y - b.origin.y).as_f32(), side, inner, &parts);
                if *aim.read(cx) != i {
                    aim.update(cx, |s, _| *s = i);
                    w.refresh();
                }
            })
            .on_hover(move |over, w, cx| {
                if !*over && leave.read(cx).is_some() {
                    leave.update(cx, |s, _| *s = None);
                    w.refresh();
                }
            })
            .when(arc.read(cx).is_some(), |d| {
                d.cursor_pointer().on_click(move |_, _, cx| {
                    if let Some(i) = *hit.read(cx) {
                        feed.update(cx, |s, cx| s.play(Rail::Songs, i, cx));
                    }
                })
            })
            .child(div().absolute().left(px((side - d) / 2.)).top(px((side - d) / 2.)).size(px(d)).child(posed(disc, 1. + 0.02 * hv, 0., 0.)));
        posed(el.opacity(b.out(0.1, 0.8)), 0.9 + 0.1 * grown, 0., 0.)
    }

    // -----------------------------------------------------------------------------------------
    // Recent plays
    // -----------------------------------------------------------------------------------------

    fn recent(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo) = (self.k, self.tn, &self.mo);
        let (b, probe, _) = seen("online-echo-seen-recent", mo, w, cx);
        let tail = self.link("od-history", self.t("查看全部", "View all"), A::NavigatePage("recent".into()), w, cx);
        let head = self.heading(self.t("最近播放", "Recently played").into(), None, Some(tail), (2, mix(tn.c, tn.a, 0.25)), &b);
        let mut out = div().relative().w_full().child(probe).child(head);
        if !self.s.recent_error.is_empty() {
            let (state, hv) = hover("online-hv-history-retry", mo, w, cx);
            let feed = self.feed.clone();
            out = out.child(
                control("od-history-retry", div().mt(px(14.)).h(px(32.)).flex().items_center().gap(px(12.)))
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, cx| {
                        feed.update(cx, |s, cx| {
                            s.read_recent(cx);
                            cx.notify()
                        })
                    })
                    .child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).truncate().text_color(k.mute).child(self.s.recent_error.clone()))
                    .child(hei(14., FontWeight::BOLD).line_height(px(20.)).whitespace_nowrap().text_color(mix(tn.accent, k.ink, 0.3 * hv)).child(self.t("重试", "Try again"))),
            );
        }
        let cols = if self.cw >= 860. { 3 } else if self.cw >= 560. { 2 } else { 1 };
        let mut grid = div().mt(px(26.)).w_full().grid().grid_cols(cols as u16).gap(px(16.));
        for (i, c) in self.s.recent.iter().enumerate() {
            let (state, hv) = hover(format!("online-hv-recent-{i}"), mo, w, cx);
            let (current, playing) = (self.current(&c.id), self.playing(&c.id));
            let lit = hv.max(if current { 1. } else { 0. });
            if playing && mo.on && hv < 0.5 {
                mo.want.set(true);
            }
            let r = nova::rad(10.);
            let (fill, on) = tn.set()[i % 3];
            let cover = div()
                .relative()
                .size(px(60.))
                .flex_shrink_0()
                .rounded(r)
                .overflow_hidden()
                .bg(fill)
                .flex()
                .items_center()
                .justify_center()
                .child(hei(24., FontWeight::BLACK).text_color(on.opacity(0.9)).child(initial(&c.title)))
                .when_some(c.art.as_ref(), |d, src| d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(r).object_fit(ObjectFit::Cover)));
            let mark: AnyElement =
                if playing && hv < 0.5 { meter(tn.on_accent, 15., if mo.on { mo.clock } else { 0. }).into_any_element() } else { play_pause_mark(tn.on_accent, 13., if playing { 1. } else { 0. }).into_any_element() };
            let card = control(format!("od-recent-{i}"), div().w_full().h(px(84.)).pl(px(12.)).pr(px(18.)).rounded(nova::rad(18.)).flex().items_center().gap(px(16.)))
                .bg(mix(tn.paper, tn.wash, hv))
                .focus_visible(move |s| s.border_2().border_color(tn.accent))
                .aria_label(format!("{} · {}", c.title, c.artist))
                .on_hover(track_hover(&state))
                .on_click(self.play(c))
                .child(self.view.home_track_marker(&c.id))
                .child(posed(cover, 1. + 0.04 * hv, 0., 0.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(hei(14.5, FontWeight::SEMIBOLD).line_height(px(21.)).truncate().text_color(if current { tn.accent } else { k.ink }).child(c.title.clone()))
                        .child(hei(12.5, FontWeight::MEDIUM).line_height(px(18.)).truncate().text_color(k.mute).child(c.artist.clone())),
                )
                .child(posed(div().size(px(36.)).flex_shrink_0().rounded_full().bg(tn.accent).flex().items_center().justify_center().opacity(lit).child(mark), 0.8 + 0.2 * lit, 8. * (1. - lit), 0.));
            grid = grid.child(rise(div().min_w_0().child(card), b.out(0.1 + i as f32 * 0.06, 0.9), 20.));
        }
        if self.s.recent.is_empty() { out.into_any_element() } else { out.child(grid).into_any_element() }
    }
}

/// Flat signs for the ways on, each with one small movement of its own as `k` goes to 1: the
/// needle turns, the spines lean apart, the waves spread, the faders slide, the record drops, the
/// plus turns over.
fn pictogram(kind: usize, color: Hsla, paper: Hsla, side: f32, k: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let o = (b.origin.x.as_f32(), b.origin.y.as_f32());
            let s = side;
            let mid = s / 2.;
            match kind {
                0 => {
                    dot(w, o, (mid, mid), mid, color);
                    let a = -PI / 4. + k * PI;
                    let (dx, dy) = (a.cos(), a.sin());
                    let (len, wide) = (s * 0.32, s * 0.1);
                    fill_polys(w, o, &[vec![(mid + dx * len, mid + dy * len), (mid - dy * wide, mid + dx * wide), (mid - dx * len, mid - dy * len), (mid + dy * wide, mid - dx * wide)]], paper);
                }
                1 => {
                    let wide = s * 0.2;
                    for (i, tall) in [0.78, 1., 0.88].into_iter().enumerate() {
                        let x = s * 0.02 + i as f32 * s * 0.27;
                        let lean = if i == 2 { (0.16 + 0.2 * k) * s } else { 0. };
                        let y = s * (1. - tall);
                        fill_polys(w, o, &[vec![(x + lean, y), (x + lean + wide, y), (x + wide, s), (x, s)]], color);
                    }
                }
                2 => {
                    dot(w, o, (s * 0.16, s * 0.84), s * 0.14, color);
                    for i in 1..=2 {
                        let r = s * (0.36 * i as f32 + 0.06 * k * i as f32);
                        stroke_line(w, o, &arc_pts(s * 0.16, s * 0.84, r, -PI / 2., 0.), false, s * 0.13, color);
                    }
                }
                3 => {
                    for (i, (at, to)) in [(0.68, 0.3), (0.3, 0.72), (0.56, 0.4)].into_iter().enumerate() {
                        let y = s * (0.16 + 0.34 * i as f32);
                        stroke_line(w, o, &[(0., y), (s, y)], false, s * 0.085, color);
                        let x = s * (at + (to - at) * k);
                        dot(w, o, (x, y), s * 0.17, paper);
                        dot(w, o, (x, y), s * 0.125, color);
                    }
                }
                5 => {
                    dot(w, o, (mid, mid), mid, color);
                    let a = k * PI / 2.;
                    for a in [a, a + PI / 2.] {
                        let (dx, dy) = (a.cos() * s * 0.24, a.sin() * s * 0.24);
                        stroke_line(w, o, &[(mid - dx, mid - dy), (mid + dx, mid + dy)], false, s * 0.1, paper);
                    }
                }
                _ => {
                    let y = s * (0.3 + 0.12 * k);
                    dot(w, o, (mid, y), s * 0.28, color);
                    dot(w, o, (mid, y), s * 0.08, paper);
                    fill_polys(w, o, &[vec![(0., s * 0.66), (s * 0.14, s * 0.66), (s * 0.14, s * 0.86), (s * 0.86, s * 0.86), (s * 0.86, s * 0.66), (s, s * 0.66), (s, s), (0., s)]], color);
                }
            }
        },
    )
    .w(px(side))
    .h(px(side))
    .flex_shrink_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_closes_and_every_song_has_its_place_on_it() {
        for secs in [vec![200.; 12], vec![0., 3000., 12., 240.], vec![180.]] {
            let parts = shares(&secs);
            assert!((parts.last().unwrap().1 - 1.).abs() < 1e-4);
            for (i, (a, b)) in parts.iter().enumerate() {
                assert!(b - a > 0.02);
                let t = ((a + b) / 2.) * TAU - PI / 2.;
                assert_eq!(arc_at(100. + 94. * t.cos(), 100. + 94. * t.sin(), 200., 80., &parts), Some(i));
            }
            assert_eq!(arc_at(100., 100., 200., 80., &parts), None);
            assert_eq!(arc_at(1., 1., 200., 80., &parts), None);
        }
    }

    #[test]
    fn sleeves_fill_their_rows_and_fit_the_page() {
        for cw in [280., 420., 760., 986., 1318.] {
            for n in 1..=6 {
                let (cols, side) = sleeve_cols(cw, 24., n);
                assert!(cols >= 1 && side >= 120., "{cw} {n}: {cols} of {side}");
                assert!(side * cols as f32 + 24. * (cols - 1) as f32 <= cw + 0.5, "{cw} {n}");
            }
        }
        assert_eq!(sleeve_cols(1318., 32., 6).0, 6);
        assert_eq!(sleeve_cols(760., 24., 6).0, 3);
    }
}
