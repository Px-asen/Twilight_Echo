//! The stage of the streaming home: the local home's card, holding what plays now or, when
//! nothing does, today's songs to leaf through.

use super::super::home_variants::echo::{Print, Stage, codec_label, flow, playhead, screen_fade, stage_geometry, stage_ground, stage_title};
use super::*;
use twilight_ui::nova;

impl Env<'_> {
    pub(super) fn stage(&self, w: &mut Window, cx: &mut App) -> AnyElement {
        let (tn, mo) = (&self.tn, &self.mo);
        let g = stage_geometry(self.cw, mo.vh);
        let lead = self.lead.as_ref();
        let playing = lead.is_some_and(|l| l.active) && self.view.model.playback.is_playing;
        let waiting = lead.is_none() && self.s.waiting();
        let (_, probe, visible) = seen("online-echo-seen-stage", mo, w, cx);
        if mo.on && (playing || waiting) && visible {
            mo.want.set(true);
        }
        let play_k = glide("online-echo-play", if playing || waiting { 1. } else { 0. }, 0.7, mo, w, cx);
        let b = mo.beat(Some(mo.enter));
        let shown = lead.map_or_else(Shown::default, |l| Shown { id: l.card.id.clone(), title: l.card.title.clone(), art: l.art.clone() });
        let (was, t) = swap("online-echo-swap", shown.clone(), mo, w, cx);
        // A new record brings its words in again, on the same beats as the entrance.
        let words_b = if t < 90. { mo.beat(Some(t + 0.35)) } else { b.clone() };

        let print = Print {
            screen: screen_fade("online-echo-screen", shown.art.as_deref(), mo, w, cx),
            ink: tn.a,
            dark: self.k.dark,
            spot: lead.is_none(),
            grow: b.lin(0.12, 1.6),
            swell: play_k,
            phase: flow("online-echo-flow", play_k, mo, w, cx),
        };
        let mut el = div()
            .relative()
            .w(px(g.w))
            .h(px(g.h))
            .rounded(px(g.r))
            .overflow_hidden()
            .child(probe)
            .children(stage_ground(&g, tn.paper, b.out(0., 0.7), print, w, cx));
        el = match lead {
            Some(l) => el
                .children(self.cover(&g, l, &shown, was, t, b.out(0.18, 1.1), w, cx))
                .child(self.words(&g, l, playing, &words_b, w, cx))
                .child(self.transport(&g, l, playing, &b, w, cx)),
            None => el.child(self.invite(&g, &b, w, cx)),
        };
        el.into_any_element()
    }

    /// The cover, and for a moment the one it replaces sliding out from under it.
    #[allow(clippy::too_many_arguments)]
    fn cover(&self, g: &Stage, l: &Lead, shown: &Shown, was: Option<Shown>, t: f32, k: f32, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let (tn, mo) = (&self.tn, &self.mo);
        let (x, y, s) = g.cover;
        let r = g.cover_r();
        let face = |c: &Shown| {
            div()
                .size(px(s))
                .rounded(px(r))
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                // The stand-in only without a cover: it would show through one that is fading.
                .when(c.art.is_none(), |d| {
                    d.bg(tn.b).child(hei((s * 0.42).round(), FontWeight::BLACK).line_height(px((s * 0.46).round())).text_color(tn.on_b.opacity(0.85)).child(initial(&c.title)))
                })
                .when_some(c.art.as_ref(), |d, src| d.child(img(resolve_image_source(src)).absolute().inset_0().size_full().rounded(px(r)).object_fit(ObjectFit::Cover)))
        };
        let (state, hv) = hover("online-hv-cover", mo, w, cx);
        let turn = quart(t / 0.6);
        let dir = self.turn.read(cx).dir;
        let mut out = vec![];
        if let Some(was) = was.filter(|c| !c.id.is_empty()) {
            out.push(div().absolute().left(px(x)).top(px(y)).size(px(s)).child(posed(face(&was).relative().opacity(1. - turn), 1., -36. * dir * turn, 0.)).into_any_element());
        }
        let mut front = face(shown).relative();
        // On a dense screen the cover outgrows that picture and gets the original.
        if s * w.scale_factor() > 500. && let Some(src) = self.view.online_art(&l.card.row, ArtworkSize::Scene, w, cx) {
            front = front.child(img(resolve_image_source(&src)).absolute().inset_0().size_full().rounded(px(r)).object_fit(ObjectFit::Cover));
        }
        let veil = div().absolute().inset_0().size_full().rounded(px(r)).bg(hex(0x000000).opacity(0.34 * hv)).flex().items_center().justify_center();
        let light = hex(0xfbfbfa).opacity(hv);
        let label = if l.active { self.t("打开歌词", "Open lyrics") } else { self.t("播放", "Play") };
        let veil = if l.active { veil.child(hei(14., FontWeight::BOLD).text_color(light).child(label)) } else { veil.child(play_pause_mark(light, s * 0.16, 0.)) };
        let button = control("od-cover", div().size(px(s)).rounded(px(r)))
            .focus_visible(move |s| s.border_2().border_color(hex(0xfbfbfa)))
            .aria_label(label)
            .on_hover(track_hover(&state))
            .child(front)
            .child(veil);
        let button = if l.active { button.on_click(self.act(A::OpenPlayingLyrics)) } else { button.on_click(self.play(&l.card)) };
        let scale = (0.94 + 0.06 * k) * (1. + 0.02 * hv);
        out.push(div().absolute().left(px(x)).top(px(y)).size(px(s)).child(posed(button.opacity(k * turn), scale, 36. * dir * (1. - turn), 6. * (1. - k))).into_any_element());
        out
    }

    fn words(&self, g: &Stage, l: &Lead, playing: bool, b: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo, c) = (self.k, self.tn, &self.mo, &l.card);
        let source = self.source_of(c);
        let word: SharedString = if playing {
            self.t("正在播放", "Now playing").into()
        } else if l.active {
            self.t("已暂停", "Paused").into()
        } else {
            match c.rail {
                Rail::Songs => self.s.songs_title.clone().into(),
                Rail::Recent => self.t("上次听到这里", "Last played").into(),
                Rail::Lists => self.s.lists_title.clone().into(),
            }
        };
        let mut chips: Vec<String> = vec![];
        if let Some(p) = self.s.provider.iter().chain(&self.s.options).find(|p| p.id == source) {
            chips.push(p.name.clone());
        }
        if l.active {
            let play = &self.view.model.playback;
            let lossy = codec_label(&play.codec).is_some_and(|(name, lossy)| {
                chips.push(name);
                lossy
            });
            if let Some(d) = play.bit_depth.filter(|d| *d > 0 && !lossy) {
                chips.push(format!("{d} bit"));
            }
            if let Some(r) = play.sample_rate_hz.filter(|r| *r > 0) {
                chips.push(khz(r));
            }
        }
        let mut state = div().h(px(24.)).flex().items_center().gap(px(10.)).child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).whitespace_nowrap().text_color(k.mute).child(word));
        if !chips.is_empty() {
            state = state.child(div().ml(px(6.)).w(px(1.)).h(px(12.)).bg(k.hair));
        }
        for (i, text) in chips.into_iter().enumerate() {
            let ck = back(b.lin(0.6 + i as f32 * 0.07, 0.6));
            // Names are set in the page's type, formats in figures.
            let label = if text.is_ascii() { mono(10.5) } else { hei(11., FontWeight::MEDIUM) };
            state = state.child(posed(
                div().h(px(22.)).px(px(9.)).rounded_full().border_1().border_color(k.ink.opacity(0.16)).flex().items_center().opacity(ck.min(1.)).child(label.whitespace_nowrap().text_color(k.mute).child(text)),
                0.6 + 0.4 * ck,
                0.,
                0.,
            ));
        }

        let mut meta = div().mt(px(12.)).w(px(g.tw)).flex().items_center().gap(px(10.)).overflow_hidden();
        if c.rail == Rail::Lists {
            meta = meta.child(hei(15., FontWeight::MEDIUM).line_height(px(24.)).truncate().text_color(k.mute).child(self.s.count_words(c, self.locale)));
        } else {
            let artist = c.artist.trim().to_string();
            if !artist.is_empty() {
                let go = if source == "local" {
                    Some(A::OpenArtistByName(artist.clone()))
                } else {
                    (self.s.search && self.s.provider.as_ref().is_some_and(|p| p.id == source)).then(|| A::Analytics(AnalyticsAction::OpenProviderArtist(source.clone(), artist.clone())))
                };
                let (state, hv) = hover("online-hv-artist", mo, w, cx);
                let hv = if go.is_some() { hv } else { 0. };
                let text = |hv: f32| hei(17., FontWeight::MEDIUM).line_height(px(24.)).truncate().text_color(mix(k.ink.opacity(0.86), k.ink, hv)).child(artist.clone());
                let room = div().flex_shrink_0().max_w(px(g.tw * 0.6));
                meta = match go {
                    Some(a) => meta.child(
                        control("od-artist", room)
                            .role(Role::Link)
                            .focus_visible(move |s| s.bg(k.ink.opacity(0.08)))
                            .on_hover(track_hover(&state))
                            .on_click(self.act(a))
                            .child(text(hv))
                            .child(div().h(px(1.)).w(relative(hv)).bg(k.ink.opacity(0.6))),
                    ),
                    None => meta.child(room.child(text(0.))),
                };
            }
            if !c.album.trim().is_empty() {
                meta = meta
                    .when(!c.artist.trim().is_empty(), |d| d.child(div().size(px(4.)).rounded_full().bg(tn.a).flex_shrink_0()))
                    .child(hei(15., FontWeight::MEDIUM).line_height(px(24.)).min_w_0().truncate().text_color(k.mute).child(c.album.clone()));
            }
        }
        div()
            .absolute()
            .left(px(g.tx))
            .top(px(g.ty))
            .w(px(g.tw))
            .flex()
            .flex_col()
            .child(rise(div().child(state), b.out(0.35, 0.9), 12.))
            .child(rise(div().child(stage_title("online-echo-title", &c.title, g, k.ink)), b.out(0.45, 1.0), 26.))
            .child(rise(div().child(meta), b.out(0.58, 1.0), 18.))
            .into_any_element()
    }

    fn transport(&self, g: &Stage, l: &Lead, playing: bool, b: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo, c) = (self.k, self.tn, &self.mo, &l.card);
        let play = &self.view.model.playback;
        let duration = if l.active && play.duration_sec > 0. { play.duration_sec } else { c.secs as f64 };
        let line_k = b.out(0.7, 1.1);
        let time = |s: f64, c: Hsla| figure(12., FontWeight::MEDIUM).text_color(c).child(clock_text(s));
        let line = div().w_full().h(px(22.)).flex().items_center().gap(px(14.));
        let line = if l.active {
            let position = playhead("online-echo-progress", &c.id, play.position_sec, playing, duration, mo, w, cx);
            let ratio = if duration > 0. { (position / duration).clamp(0., 1.) as f32 } else { 0. };
            line.child(time(position, k.ink)).child(self.seek(ratio, line_k, w, cx)).child(time(duration, k.mute))
        } else {
            line.child(self.pager(l, line_k, w, cx)).when(duration > 0., |d| d.child(time(duration, k.mute)))
        };

        let (state, hv) = hover("online-hv-play", mo, w, cx);
        let label = if playing { self.t("暂停", "Pause") } else if l.active { self.t("继续播放", "Resume") } else { self.t("播放", "Play") };
        let button = control("od-hero-play", div().size(px(60.)).rounded_full().flex().items_center().justify_center())
            .bg(mix(tn.a, tn.b, hv))
            .focus_visible(move |s| s.border_2().border_color(k.ink))
            .aria_label(label)
            .on_hover(track_hover(&state));
        let ink = mix(tn.on_a, tn.on_b, hv);
        let busy = !c.id.is_empty() && self.s.pending == c.id;
        let mark = glide("online-echo-hero-mark", if playing { 1. } else { 0. }, 0.3, mo, w, cx);
        let button = if busy {
            let turn = spin("online-echo-hero-wait", true, mo, w, cx);
            button.child(reload_mark(ink, 20., turn, 1.9))
        } else {
            button.child(play_pause_mark(ink, 20., mark))
        };
        let button = if l.active { button.on_click(self.act(A::ToggleDashboardCurrent(c.id.clone()))) } else { button.on_click(self.play(c)) };
        let mut row = div().flex().items_center().gap(px(12.)).child(posed(button, 1. + 0.06 * hv, 0., 0.));
        if l.active {
            let fav = play.is_favorite;
            let slot = if fav { ThemeIconSlot::PlaybackFavoriteActive } else { ThemeIconSlot::PlaybackFavorite };
            let words = if fav { self.t("取消喜欢", "Remove from favourites") } else { self.t("喜欢", "Add to favourites") };
            row = row
                .child(div().w(px(4.)))
                .child(self.ghost("od-prev", ThemeIconSlot::PlaybackPrevious, k.ink, self.t("上一首", "Previous"), w, cx).on_click(self.act(A::StepPlayback(-1))))
                .child(self.ghost("od-next", ThemeIconSlot::PlaybackNext, k.ink, self.t("下一首", "Next"), w, cx).on_click(self.act(A::StepPlayback(1))))
                .child(div().flex_1())
                .child(self.ghost("od-favorite", slot, if fav { tn.accent } else { k.ink }, words, w, cx).on_click(self.act(A::TogglePlaybackFavorite(Some(c.id.clone())))));
        } else if l.of > 1 {
            row = row
                .child(div().w(px(4.)))
                .child(self.ghost("od-prev", ThemeIconSlot::PlaybackPrevious, k.ink, self.t("上一首", "Previous"), w, cx).on_click(self.leaf((l.at + l.of - 1) % l.of, -1.)))
                .child(self.ghost("od-next", ThemeIconSlot::PlaybackNext, k.ink, self.t("换一首", "Another one"), w, cx).on_click(self.leaf((l.at + 1) % l.of, 1.)))
                .child(div().ml(px(6.)).child(figure(13., FontWeight::MEDIUM).text_color(k.mute).child(format!("{} / {}", l.at + 1, l.of))));
        }
        div()
            .absolute()
            .left(px(g.tx))
            .bottom(px(g.pad))
            .w(px(g.tw))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(rise(div().w_full().child(line), b.out(0.7, 1.0), 14.))
            .child(rise(div().w_full().child(row), b.out(0.82, 1.0), 18.))
            .into_any_element()
    }

    /// Turns the stage to another of today's songs.
    fn leaf(&self, to: usize, dir: f32) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let turn = self.turn.clone();
        move |_, w, cx| {
            turn.update(cx, |t, _| {
                t.i = to;
                t.dir = dir;
            });
            w.refresh();
        }
    }

    fn seek(&self, ratio: f32, line_k: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn) = (self.k, self.tn);
        let (state, hv) = hover("online-hv-seek", &self.mo, w, cx);
        let bounds: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let thick = 3. + 2. * hv;
        let (set, get, actions) = (bounds.clone(), bounds, self.view.actions.clone());
        div()
            .id("od-seek")
            .role(Role::Slider)
            .aria_label(self.t("播放进度", "Playback position"))
            .relative()
            .flex_1()
            .h(px(22.))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, _, _| {
                if let Some(b) = get.get() {
                    let r = ((ev.position.x - b.origin.x) / b.size.width).clamp(0., 1.);
                    actions.dispatch(&A::SeekPlaybackRatio(r as f64));
                }
            })
            .on_hover(track_hover(&state))
            .child(canvas(move |b, _, _| set.set(Some(b)), |_, _, _, _| {}).absolute().inset_0().size_full())
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(11. - thick / 2.))
                    .h(px(thick))
                    .w(relative(line_k))
                    .rounded_full()
                    .bg(k.ink.opacity(0.1))
                    .child(div().h_full().w(relative(ratio)).rounded_full().bg(tn.a)),
            )
            .child(div().absolute().left(relative(ratio * line_k)).top(px(4.)).ml(px(-7.)).size(px(14.)).rounded_full().bg(tn.a).opacity(hv))
            .into_any_element()
    }

    /// Where a song's progress would run, today's songs as a row of short lines to turn to.
    fn pager(&self, l: &Lead, line_k: f32, w: &mut Window, cx: &mut App) -> AnyElement {
        let mut row = div().flex_1().h(px(22.)).flex().gap(px(5.));
        for i in 0..l.of {
            let (state, hv) = hover(format!("online-hv-page-{i}"), &self.mo, w, cx);
            let on = glide(format!("online-echo-page-{i}"), if i == l.at { 1. } else { 0. }, 0.35, &self.mo, w, cx);
            let thick = 3. + 2. * hv;
            let grow = ((line_k * l.of as f32) - i as f32).clamp(0., 1.);
            let accent = self.tn.accent;
            row = row.child(
                control(format!("od-page-{i}"), div().flex_1().h_full())
                    .focus_visible(move |s| s.border_1().border_color(accent))
                    .aria_label(format!("{} / {}", i + 1, l.of))
                    .on_hover(track_hover(&state))
                    .on_click(self.leaf(i, if i < l.at { -1. } else { 1. }))
                    .child(div().absolute().left_0().top(px(11. - thick / 2.)).h(px(thick)).w(relative(grow)).rounded_full().bg(mix(self.k.ink.opacity(0.12 + 0.16 * hv), self.tn.a, on))),
            );
        }
        row.into_any_element()
    }

    fn ghost(&self, id: &'static str, slot: ThemeIconSlot, icon: Hsla, label: &'static str, w: &mut Window, cx: &mut App) -> Stateful<Div> {
        let k = self.k;
        let (state, hv) = hover(format!("online-hv-{id}"), &self.mo, w, cx);
        control(id, div().size(px(44.)).flex_shrink_0().rounded_full().border_1().flex().items_center().justify_center())
            .border_color(k.ink.opacity(0.14 + 0.16 * hv))
            .bg(k.ink.opacity(0.05 * hv))
            .focus_visible(move |s| s.border_2().border_color(k.ink))
            .aria_label(label)
            .on_hover(track_hover(&state))
            .child(ThemeIcon::new(slot).size(px(16.)).color(icon))
    }

    /// The stage without a song: what is going on, and the one thing to do about it.
    fn invite(&self, g: &Stage, b: &Beat, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, s) = (self.k, self.tn, &self.s);
        let none = s.provider.is_none();
        let (title, body, cta): (String, String, Option<(&'static str, String, Option<A>)>) = if s.waiting() {
            let body = if self.locale.is_en() { format!("Getting today's songs from {}…", s.label) } else { format!("正在取来{}今天的歌…", spaced(&s.label)) };
            (self.t("马上就好", "Just a moment").into(), body, None)
        } else if !s.asked || !none && !s.error.is_empty() {
            (self.t("暂时连不上", "Can't connect").into(), s.error.clone(), Some(("od-retry", self.t("重试", "Try again").into(), None)))
        } else {
            let (label, action) = s.primary(self.locale);
            let title = if none { self.t("把音乐接进来", "Bring your music in") } else { s.reason(self.locale) };
            let body = if !s.error.is_empty() {
                s.error.clone()
            } else if none {
                self.t("接入一个在线音源，这里每天都会有新的歌。", "Connect a source and new songs arrive here every day.").into()
            } else {
                s.label.clone()
            };
            (title.into(), body, Some((if none { "od-primary" } else { "od-empty" }, label, Some(action))))
        };
        let button = cta.map(|(id, label, action)| {
            let (state, hv) = hover(format!("online-hv-{id}"), &self.mo, w, cx);
            let fg = mix(tn.on_a, tn.on_b, hv);
            let el = control(id, div().h(px(52.)).px(px(26.)).rounded_full().flex().items_center().gap(px(12.)))
                .bg(mix(tn.a, tn.b, hv))
                .focus_visible(move |s| s.border_2().border_color(k.ink))
                .aria_label(label.clone())
                .on_hover(track_hover(&state))
                .child(hei(15., FontWeight::BOLD).line_height(px(20.)).whitespace_nowrap().text_color(fg).child(label))
                .child(posed(arrow(fg, 1.6).w(px(16.)).h(px(10.)), 1., 3. * hv, 0.));
            let el = match action {
                Some(a) => el.on_click(self.act(a)),
                None => el.on_click(self.reload()),
            };
            posed(el, 1. + 0.04 * hv, 0., 0.)
        });
        let ts = headline_size(&title, g.tw, &[46., 40., 34., 28.]);
        div()
            .absolute()
            .left(px(g.tx))
            .top(px(g.ty))
            .bottom(px(g.pad))
            .w(px(g.tw))
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(rise(hei(ts, FontWeight::BOLD).line_height(px((nova::text(ts) * 1.2).round())).line_clamp(2).text_color(k.ink).child(title), b.out(0.4, 1.0), 24.))
                    .child(rise(hei(16., FontWeight::MEDIUM).mt(px(16.)).max_w(px(420.)).line_height(px(26.)).line_clamp(3).text_color(k.mute).child(body), b.out(0.52, 1.0), 18.)),
            )
            .children(button.map(|x| rise(div().flex().child(x), b.out(0.66, 1.0), 16.)))
            .into_any_element()
    }
}
