//! Echo online home: the default preset's landing page when streaming leads.
//!
//! It is the local home's twin. Both share one layout: the greeting, a stage tinted by the
//! cover with its halftone echo, a row of four, a shelf of sleeves whose records slide out, and
//! numbered songs beside a ring. Here all of it serves online music: the stage holds the current
//! track or today's songs to leaf through, the four are the places online music lives in, the
//! shelf is playlists, and the ring is today's songs, an arc each in the colour of its cover.
//!
//! Every word is a real label in the UI language; there are no decorative Latin captions.
//!
//! Motion is derived from time during render. Frames are only requested while something moves:
//! the entrance, a section revealing itself, a hover, a change of record, or the swell while
//! music plays and the stage is on screen.

#[path = "online_echo_below.rs"]
mod below;
#[path = "online_echo_stage.rs"]
mod stage;

use super::echo_kit::*;
use super::online_feed::{Feed, Rail, val};
use super::shelf_echo::menu_panel;
use super::types::AnalyticsAction;
use super::{LocalPagesAction as A, LocalPagesView};
use chrono::{DateTime, FixedOffset};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels,
    Role, SharedString, Stateful, Window, canvas, div, fill, img, point, px, relative, size,
};
use serde_json::Value;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use twilight_core::ArtworkSize;
use twilight_theme::ThemeIconSlot;
use twilight_ui::{ActiveLocaleState, ThemeIcon, UiLocale, l, nova, resolve_image_source};

/// Entrance choreography length; entrance frames stop being requested after it.
const ENTER_END: f32 = 2.2;
// ---------------------------------------------------------------------------------------------
// What the page shows
// ---------------------------------------------------------------------------------------------

/// One song or playlist, ready to draw.
#[derive(Clone)]
struct Card {
    rail: Rail,
    idx: usize,
    id: String,
    title: String,
    artist: String,
    album: String,
    secs: f32,
    count: u64,
    row: Value,
    art: Option<String>,
}

struct Source {
    id: String,
    name: String,
    color: Option<Hsla>,
}

/// One render's reading of the feed.
struct Snap {
    recent: Vec<Card>,
    recent_error: String,
    songs_title: String,
    songs: Vec<Card>,
    lists_title: String,
    lists: Vec<Card>,
    from_library: bool,
    loading: bool,
    error: String,
    pending: String,
    picker: bool,
    /// The feed has asked the provider at least once.
    asked: bool,
    provider: Option<Source>,
    options: Vec<Source>,
    label: String,
    discover: bool,
    search: bool,
    library: bool,
    recommendations: bool,
    bili: bool,
    login: bool,
    locked: bool,
}

/// Covers already resolved, so a moving page does not look every file up on every frame. Misses
/// are asked again each time, and hits now and then, since a cached picture can be replaced.
#[derive(Default)]
struct Art(HashMap<String, (Instant, String)>);

impl LocalPagesView {
    fn online_art(&self, row: &Value, size: ArtworkSize, w: &mut Window, cx: &mut App) -> Option<String> {
        let resolve = self.online_artwork.as_ref()?;
        let key = format!("{size:?}{}{}", val(row, "id"), val(row, "cover"));
        let cache = w.use_keyed_state("online-echo-art", cx, |_, _| Art::default());
        if let Some((at, url)) = cache.read(cx).0.get(&key)
            && at.elapsed() < Duration::from_secs(3)
        {
            return Some(url.clone());
        }
        let url = resolve(row, size).filter(|u| !u.trim().is_empty())?;
        cache.update(cx, |c, _| {
            if c.0.len() > 160 {
                c.0.clear();
            }
            c.0.insert(key, (Instant::now(), url.clone()));
        });
        Some(url)
    }

    fn online_card(&self, rail: Rail, idx: usize, row: Value, size: ArtworkSize, w: &mut Window, cx: &mut App) -> Card {
        Card {
            rail,
            idx,
            id: val(&row, "id"),
            title: val(&row, if rail == Rail::Lists { "name" } else { "title" }),
            artist: val(&row, "artist"),
            album: val(&row, "album"),
            secs: row["duration"].as_f64().unwrap_or(0.).max(0.) as f32,
            count: row["trackCount"].as_u64().unwrap_or(0),
            art: self.online_art(&row, size, w, cx),
            row,
        }
    }

    fn online_snap(&self, feed: &Entity<Feed>, locale: UiLocale, w: &mut Window, cx: &mut App) -> Snap {
        let name = |id: &str, n: &str| if id == "ncm" { l(locale, "网易云音乐", "NetEase Cloud Music").to_owned() } else { n.to_owned() };
        let live = feed.read(cx);
        let scope = live.ctx.as_ref();
        let has = |m: &str| scope.is_some_and(|c| c.supports(m));
        let source = |p: &twilight_core::twilight_plugins::types::TwilightMediaProviderRegistration| Source {
            id: p.id.clone(),
            name: name(&p.id, &p.name),
            color: p.ui.as_ref().and_then(|u| u.color.as_deref()).and_then(twilight_ui::parse_css_color),
        };
        let provider = scope.and_then(|c| c.active.as_ref()).map(source);
        let rows = [(Rail::Recent, live.recent.clone()), (Rail::Songs, live.songs.1.clone()), (Rail::Lists, live.lists.1.clone())];
        let mut snap = Snap {
            recent: vec![],
            recent_error: plain_error(&live.recent_error),
            songs_title: if provider.as_ref().is_some_and(|p| p.id == "ytm") && live.songs.0 == "YouTube Music" {
                l(locale, "为你推荐", "For you").to_owned()
            } else {
                live.songs.0.clone()
            },
            songs: vec![],
            lists_title: live.lists.0.clone(),
            lists: vec![],
            from_library: live.from_library,
            loading: live.loading,
            error: plain_error(&live.error),
            pending: live.pending.clone(),
            picker: live.picker,
            asked: scope.is_some(),
            label: provider.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| l(locale, "在线音乐", "Online music").into()),
            options: scope.map(|c| c.options.iter().map(source).collect()).unwrap_or_default(),
            discover: has("fetchDiscoveryPlaylists"),
            search: has("searchSongs"),
            library: scope.is_some_and(|c| c.dashboard_library_available()),
            recommendations: scope.is_some_and(|c| c.dashboard_has_recommendations()),
            bili: scope.is_some_and(|c| c.dashboard_uses_favorites()),
            login: scope.is_some_and(|c| c.active.is_some() && !c.logged_in),
            locked: scope.is_some_and(|c| c.home_locked()),
            provider,
        };
        for (rail, rows) in rows {
            // Songs are small covers in rows, playlists whole sleeves.
            let size = match rail {
                Rail::Songs => ArtworkSize::Row,
                Rail::Recent => ArtworkSize::Grid,
                Rail::Lists => ArtworkSize::Full,
            };
            let cards: Vec<Card> = rows.into_iter().enumerate().map(|(idx, row)| self.online_card(rail, idx, row, size, w, cx)).collect();
            match rail {
                Rail::Recent => snap.recent = cards,
                Rail::Songs => snap.songs = cards,
                Rail::Lists => snap.lists = cards,
            }
        }
        snap
    }
}

impl Snap {
    /// The records the idle stage leafs through: today's songs, else what was played last, else
    /// playlists. While songs are still on their way it stays blank rather than showing something
    /// that is about to be replaced.
    fn deck(&self) -> &[Card] {
        if self.songs.is_empty() && self.waiting() {
            return &[];
        }
        [&self.songs, &self.recent, &self.lists].into_iter().find(|v| !v.is_empty()).map_or(&[], |v| v.as_slice())
    }

    /// The first answer from the source is still to come.
    fn waiting(&self) -> bool {
        self.loading || !self.asked && self.error.is_empty()
    }

    fn has_content(&self) -> bool {
        !self.songs.is_empty() || !self.lists.is_empty()
    }

    fn count_words(&self, c: &Card, locale: UiLocale) -> String {
        let n = c.count;
        if self.pending == c.id {
            l(locale, "正在准备播放…", "Preparing playback…").into()
        } else if self.bili && self.from_library {
            if locale.is_en() { format!("{n} video{}", if n == 1 { "" } else { "s" }) } else { format!("{n} 个视频") }
        } else if n > 0 {
            if locale.is_en() { format!("{n} track{}", if n == 1 { "" } else { "s" }) } else { format!("{n} 首歌曲") }
        } else {
            self.label.clone()
        }
    }

    /// The one thing to do next when the page has no songs of its own.
    fn primary(&self, locale: UiLocale) -> (String, A) {
        let id = self.provider.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        if self.provider.is_none() {
            (l(locale, "接入在线音源", "Connect a source").into(), A::OpenPluginsTool)
        } else if self.discover {
            (l(locale, "发现歌单", "Discover playlists").into(), A::NavigatePage("discover".into()))
        } else if self.login {
            (if locale.is_en() { format!("Sign in to {}", self.label) } else { format!("登录{}", spaced(&self.label)) }, A::OpenOnlineLogin(id))
        } else if self.library && self.from_library {
            (
                if self.bili { l(locale, "全部收藏夹", "All favorites") } else { l(locale, "我的音乐库", "My library") }.into(),
                A::NavigatePage("library".into()),
            )
        } else if self.search {
            (l(locale, "搜索在线音乐", "Search online music").into(), A::NavigatePage("search".into()))
        } else if self.library {
            (l(locale, "打开我的音乐库", "Open my library").into(), A::NavigatePage("library".into()))
        } else {
            (l(locale, "打开电台与播客", "Open radio & podcasts").into(), A::NavigatePage("radio".into()))
        }
    }

    /// Why the provider shows nothing.
    fn reason(&self, locale: UiLocale) -> &'static str {
        if self.login && self.bili {
            l(locale, "登录后查看收藏夹和收藏视频", "Sign in to see your saved videos")
        } else if self.login && self.library && !self.recommendations {
            l(locale, "登录后查看我的歌单", "Sign in to see your playlists")
        } else if self.login && self.library && !self.locked {
            l(locale, "暂无公开推荐，登录后可查看我的歌单", "No public picks. Sign in for your playlists")
        } else if self.login && self.recommendations {
            l(locale, "登录后查看推荐", "Sign in to see your picks")
        } else if self.from_library && self.bili {
            l(locale, "还没有收藏夹", "No favorites yet")
        } else if self.from_library {
            l(locale, "音乐库中还没有歌单", "No playlists in your library yet")
        } else if !self.recommendations && self.search {
            l(locale, "搜索歌曲或歌手", "Search for a song or artist")
        } else if !self.recommendations {
            l(locale, "此音源不提供首页推荐", "This source has no home feed")
        } else {
            l(locale, "暂无推荐内容", "Nothing recommended yet")
        }
    }
}

/// What went wrong in one line: a source's own message, without the layers it was passed
/// through or its script's stack trace.
fn plain_error(error: &str) -> String {
    let mut line = error.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    while let Some(rest) = ["plugin error: ", "JS runtime error: ", "Error: "].iter().find_map(|p| line.strip_prefix(p)).filter(|r| !r.is_empty()) {
        line = rest.trim_start();
    }
    line.to_string()
}

/// A Latin name set inside a Chinese sentence takes a space before it.
fn spaced(name: &str) -> String {
    if name.chars().next().is_some_and(|c| c.is_ascii()) { format!(" {name}") } else { name.to_string() }
}

/// `color` moved in lightness only as far as it takes to stand out on `bg`.
fn apart(color: Hsla, bg: Hsla) -> Hsla {
    let (c, b) = (to_lab(color), to_lab(bg));
    if (c[0] - b[0]).abs() >= 0.24 {
        return color;
    }
    lab(if b[0] > 0.6 { b[0] - 0.3 } else { b[0] + 0.34 }, c[1], c[2])
}

/// Crossfades between hue sets when `target` names another cover; `None` while it still loads.
/// It leaves at full speed, so a fade cut short by the next one still shows.
fn fade_hues(key: &'static str, target: Option<(String, [[f32; 3]; 3])>, plain: [[f32; 3]; 3], mo: &Mo, w: &mut Window, cx: &mut App) -> [[f32; 3]; 3] {
    let state = w.use_keyed_state(key, cx, |_, _| ToneFade { key: None, from: plain, to: plain, at: Instant::now() });
    let on = mo.on;
    let secs = nova::secs(0.95);
    let (hues, moving) = state.update(cx, |s, _| {
        let sample = |s: &ToneFade| blend_hues(s.from, s.to, quart(s.at.elapsed().as_secs_f32() / secs));
        if let Some((key, hues)) = target
            && s.key.as_deref() != Some(key.as_str())
        {
            s.from = if on && s.key.is_some() { sample(s) } else { hues };
            s.to = hues;
            s.key = Some(key);
            s.at = Instant::now();
        }
        if !on {
            return (s.to, false);
        }
        (sample(s), s.at.elapsed().as_secs_f32() < secs && s.from != s.to)
    });
    if moving {
        mo.want.set(true);
    }
    hues
}

/// A section's clock, its probe, and whether it was on screen last frame.
fn seen(key: &'static str, mo: &Mo, w: &mut Window, cx: &mut App) -> (Beat, AnyElement, bool) {
    let state = w.use_keyed_state(key, cx, |_, _| Seen { span: Rc::new(Cell::new(None)), at: None });
    let (span, at) = {
        let s = state.read(cx);
        (s.span.clone(), s.at)
    };
    let last = span.get();
    let t = match at {
        Some(at) => Some(at.elapsed().as_secs_f32() * nova::pace()),
        None => match last {
            Some((top, bottom)) if top < mo.vh - 110. && bottom > 0. => {
                state.update(cx, |s, _| s.at = Some(Instant::now()));
                mo.want.set(true);
                Some(0.)
            }
            Some(_) => None,
            None => {
                mo.want.set(mo.on || mo.want.get());
                None
            }
        },
    };
    let wake = mo.on && t.is_none();
    let vh = mo.vh;
    let probe = canvas(
        move |b, w, _| {
            let (top, bottom) = (b.origin.y.as_f32(), (b.origin.y + b.size.height).as_f32());
            span.set(Some((top, bottom)));
            if wake && top < vh - 110. && bottom > 0. {
                w.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element();
    (mo.beat(t), probe, last.is_none_or(|(top, bottom)| top < vh && bottom > 0.))
}

/// A button that keyboards and the audit can find.
fn control(id: impl Into<String>, d: Div) -> Stateful<Div> {
    let id = id.into();
    let mark = id.clone();
    d.relative()
        .child(canvas(move |b, _, cx| twilight_ui::audit::record(mark.clone(), vec![b], cx), |_, _, _, _| {}).absolute().inset_0().size_full())
        .id(SharedString::from(id))
        .role(Role::Button)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
}

// ---------------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------------

/// Which of the deck's records the idle stage is turned to, and which way it turned last.
struct Turn {
    i: usize,
    dir: f32,
    sig: String,
}

/// What the stage features: the current track, or a record of the deck to start from.
struct Lead {
    card: Card,
    art: Option<String>,
    active: bool,
    at: usize,
    of: usize,
}

/// A cover as it was last shown somewhere.
#[derive(Clone, Default)]
struct Shown {
    id: String,
    title: String,
    art: Option<String>,
}

struct Swap {
    now: Shown,
    was: Option<Shown>,
    at: Option<Instant>,
}

/// Keeps the cover that `next` replaces for as long as the change takes. Also returns the seconds
/// since it, 100 when there has been none.
fn swap(key: &'static str, next: Shown, mo: &Mo, w: &mut Window, cx: &mut App) -> (Option<Shown>, f32) {
    let state = w.use_keyed_state(key, cx, |_, _| Swap { now: next.clone(), was: None, at: None });
    let on = mo.on;
    let (was, t) = state.update(cx, |s, _| {
        if s.now.id != next.id {
            s.was = Some(std::mem::replace(&mut s.now, next));
            s.at = Some(Instant::now());
        } else {
            s.now = next;
        }
        let t = s.at.filter(|_| on).map_or(100., |at| at.elapsed().as_secs_f32() * nova::pace());
        if t > 1.6 {
            s.was = None;
            s.at = None;
            return (None, 100.);
        }
        (s.was.clone(), t)
    });
    if t < 90. {
        mo.want.set(true);
    }
    (was, t)
}

/// What every part of the page draws with.
struct Env<'a> {
    view: &'a LocalPagesView,
    feed: Entity<Feed>,
    s: Snap,
    lead: Option<Lead>,
    turn: Entity<Turn>,
    k: Kit,
    tn: Tone,
    mo: Mo,
    locale: UiLocale,
    cw: f32,
}

impl LocalPagesView {
    fn online_lead(&self, feed: &Entity<Feed>, s: &Snap, turn: &Entity<Turn>, w: &mut Window, cx: &mut App) -> Option<Lead> {
        if let Some(id) = self.model.active_track_id.as_deref() {
            let known = self.model.active_track.as_ref().filter(|t| t.id == id);
            let card = s.songs.iter().chain(&s.recent).find(|c| c.id == id).cloned().or_else(|| {
                let row = feed.read(cx).hero().filter(|r| val(r, "id") == id).or_else(|| {
                    known.map(|t| serde_json::json!({"id": t.id, "title": t.title, "artist": t.artist, "album": t.album, "duration": t.duration_sec}))
                })?;
                Some(self.online_card(Rail::Recent, usize::MAX, row, ArtworkSize::Grid, w, cx))
            });
            if let Some(mut card) = card {
                if let Some(t) = known.filter(|_| card.title.is_empty()) {
                    (card.title, card.artist, card.album) = (t.title.clone(), t.artist.clone(), t.album.clone());
                }
                let art = self.online_art(&card.row, ArtworkSize::Full, w, cx).or_else(|| card.art.clone()).or_else(|| known.and_then(|t| t.cover_url.clone()).filter(|u| !u.trim().is_empty()));
                return Some(Lead { card, art, active: true, at: 0, of: 1 });
            }
        }
        let deck = s.deck();
        let sig = deck.iter().map(|c| c.id.as_str()).collect::<Vec<_>>().join("\n");
        let at = turn.update(cx, |t, _| {
            if t.sig != sig {
                (t.i, t.dir, t.sig) = (0, 1., sig);
            }
            t.i
        });
        let card = deck.get(at)?.clone();
        // The next cover is fetched ahead, so turning to it does not wait.
        if let Some(next) = deck.get((at + 1) % deck.len()) {
            self.online_art(&next.row, ArtworkSize::Full, w, cx);
        }
        let art = self.online_art(&card.row, ArtworkSize::Full, w, cx).or_else(|| card.art.clone());
        Some(Lead { card, art, active: false, at, of: deck.len() })
    }

    /// Laid out on the local home's own margins and spacing.
    pub(super) fn render_online_echo(&self, greeting: &'static str, now: DateTime<FixedOffset>, host: f32, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(feed) = self.online_feed.clone() else { return div() };
        let mo = Mo::entrance("online-echo-entrance", self.home_chrome.motion && self.home_visual_frame.is_none(), w, cx);
        if mo.on && mo.enter < ENTER_END {
            mo.want.set(true);
        }
        let k = Kit::new(w, cx);
        let locale = ActiveLocaleState::current(cx);
        let side = nova::margin((host * 0.042).clamp(24., 64.));
        let col = host.min(nova::column(1440.));
        let cw = (col - side * 2.).max(280.);
        let s = self.online_snap(&feed, locale, w, cx);
        let turn = w.use_keyed_state("online-echo-turn", cx, |_, _| Turn { i: 0, dir: 1., sig: String::new() });
        let lead = self.online_lead(&feed, &s, &turn, w, cx);

        let plain = hue_set(&[], k.fallback);
        let target = match &lead {
            Some(l) => match &l.art {
                Some(url) => cover_info(url, w, cx).ok().map(|i| (l.card.id.clone(), hue_set(&i.hues, k.fallback))),
                None => Some((format!("plain:{}", l.card.id), plain)),
            },
            None => Some((String::new(), plain)),
        };
        let hues = fade_hues("online-echo-tone", target, plain, &mo, w, cx);
        let e = Env { view: self, feed, s, lead, turn, k, tn: tone(hues, k.page, k.dark), mo, locale, cw };

        // The local home runs under the title bar; this page starts below it.
        let top = (nova::space(76.) - 44.).max(12.);
        let column = div()
            .relative()
            .w_full()
            .max_w(px(col))
            .mx_auto()
            .px(px(side))
            .pt(px(top))
            .pb(px(136.))
            .flex()
            .flex_col()
            .child(e.header(greeting, now, w, cx))
            .child(div().mt(px(nova::space(26.))).child(e.stage(w, cx)))
            .child(e.below(w, cx));
        let page = div()
            .relative()
            .w_full()
            .font_family(nova::hei())
            .text_color(k.ink)
            .child(column)
            .children(e.sources((host - col) / 2. + side + 48., top + 48., w, cx));
        e.mo.schedule(w);
        page
    }
}

impl Env<'_> {
    fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        l(self.locale, zh, en)
    }

    fn current(&self, id: &str) -> bool {
        self.view.model.active_track_id.as_deref() == Some(id)
    }

    fn playing(&self, id: &str) -> bool {
        self.current(id) && self.view.model.playback.is_playing
    }

    /// The source a record came from.
    fn source_of(&self, c: &Card) -> String {
        let own = val(&c.row, "source");
        if !own.is_empty() {
            return own;
        }
        if c.rail != Rail::Recent {
            return self.s.provider.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        }
        c.id.split_once(':').map_or("local", |p| p.0).to_string()
    }

    /// Plays a card, or pauses it when it is the one playing.
    fn play(&self, c: &Card) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let (feed, rail, idx) = (self.feed.clone(), c.rail, c.idx);
        move |_, _, cx| feed.update(cx, |s, cx| s.play(rail, idx, cx))
    }

    fn reload(&self) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let feed = self.feed.clone();
        move |_, _, cx| {
            feed.update(cx, |s, cx| {
                if !s.loading {
                    s.reload(cx)
                }
            })
        }
    }

    fn act(&self, a: A) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let actions = self.view.actions.clone();
        move |_, _, _| actions.dispatch(&a)
    }

    // -----------------------------------------------------------------------------------------
    // Header
    // -----------------------------------------------------------------------------------------

    fn header(&self, greeting: &'static str, now: DateTime<FixedOffset>, w: &mut Window, cx: &mut App) -> AnyElement {
        let (k, tn, mo) = (self.k, self.tn, &self.mo);
        let b = mo.beat(Some(mo.enter));
        let size = nova::title(30.);
        let greet = div()
            .flex()
            .items_end()
            .gap(px(16.))
            .child(hei(size, FontWeight::BOLD).line_height(px((size * 4. / 3.).round())).whitespace_nowrap().text_color(k.ink).child(greeting))
            .when(self.cw >= 620., |d| {
                d.child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).mb(px(6.)).whitespace_nowrap().text_color(k.mute).child(date_words(now.date_naive(), self.locale.is_en())))
            });
        let mut tools = div().flex().items_center().gap(px(8.));
        if self.s.search {
            let (state, hv) = hover("online-hv-search", mo, w, cx);
            let label = self.t("搜索在线音乐", "Search online music");
            let wide = self.cw >= 860.;
            let pill = if wide { div().h(px(40.)).w(px(226.)).px(px(16.)).gap(px(10.)) } else { div().size(px(40.)).justify_center() };
            tools = tools.child(
                control("od-search", pill.flex_shrink_0().rounded_full().flex().items_center())
                    .bg(mix(k.field, tn.wash, hv))
                    .focus_visible(move |s| s.border_2().border_color(tn.accent))
                    .aria_label(label)
                    .on_hover(track_hover(&state))
                    .on_click(self.act(A::NavigatePage("search".into())))
                    .child(ThemeIcon::new(ThemeIconSlot::NavigationSearch).size(px(16.)).color(mix(k.mute, tn.accent, hv)))
                    .when(wide, |d| d.child(hei(14., FontWeight::MEDIUM).line_height(px(20.)).truncate().text_color(mix(k.mute, tn.accent, hv)).child(label))),
            );
        }
        if let Some(p) = &self.s.provider {
            let (state, hv) = hover("online-hv-picker", mo, w, cx);
            let open = glide("online-echo-picker-mark", if self.s.picker { 1. } else { 0. }, 0.3, mo, w, cx);
            let (bg, ink) = (mix(tn.wash, tn.accent, hv), mix(tn.accent, tn.on_accent, hv));
            let feed = self.feed.clone();
            tools = tools.child(
                control("od-picker", div().h(px(40.)).pl(px(16.)).pr(px(14.)).flex_shrink_0().rounded_full().flex().items_center().gap(px(10.)))
                    .bg(bg)
                    .focus_visible(move |s| s.border_2().border_color(tn.accent))
                    .aria_label(self.t("切换音源", "Switch source"))
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, cx| {
                        feed.update(cx, |s, cx| {
                            s.picker = !s.picker;
                            cx.notify()
                        })
                    })
                    .child(div().size(px(9.)).rounded_full().bg(p.color.map_or(ink, |c| apart(c, mix(tn.paper, tn.accent, hv)))))
                    .child(hei(14., FontWeight::BOLD).line_height(px(20.)).max_w(px(190.)).truncate().text_color(ink).child(p.name.clone()))
                    .child(chevron_mark(ink, 13., open, 1.7)),
            );
            let (state, hv) = hover("online-hv-refresh", mo, w, cx);
            let turn = spin("online-echo-spin", self.s.loading, mo, w, cx);
            tools = tools.child(
                control("od-refresh", div().size(px(40.)).flex_shrink_0().rounded_full().flex().items_center().justify_center())
                    .bg(mix(tn.wash, tn.accent, hv))
                    .focus_visible(move |s| s.border_2().border_color(tn.accent))
                    .aria_label(self.t("刷新", "Refresh"))
                    .on_hover(track_hover(&state))
                    .on_click(self.reload())
                    .child(reload_mark(mix(tn.accent, tn.on_accent, hv), 16., turn + hv * 0.9, 1.7)),
            );
        }
        div()
            .w_full()
            .min_h(px(40.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(rise(greet, b.out(0.05, 0.9), 14.))
            .child(rise(tools, b.out(0.2, 0.9), 14.))
            .into_any_element()
    }

    /// The source menu under its pill, over everything else.
    fn sources(&self, right: f32, top: f32, w: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let mo = &self.mo;
        let open = glide("online-echo-picker", if self.s.picker { 1. } else { 0. }, 0.24, mo, w, cx);
        if open <= 0.002 {
            return vec![];
        }
        let k = self.k;
        let close = {
            let feed = self.feed.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                feed.update(cx, |s, cx| {
                    s.picker = false;
                    cx.notify()
                })
            }
        };
        let mut panel = menu_panel("online-sources", &k).absolute().top(px(top)).right(px(right)).min_w(px(236.));
        let active = self.s.provider.as_ref().map(|p| p.id.as_str());
        for (i, o) in self.s.options.iter().enumerate() {
            let (state, hv) = hover(format!("online-hv-source-{i}"), mo, w, cx);
            let (feed, id) = (self.feed.clone(), o.id.clone());
            let on = active == Some(o.id.as_str());
            panel = panel.child(
                control(format!("od-select-{}", o.id), div().h(px(44.)).px(px(14.)).rounded(nova::rad(14.)).flex().items_center().gap(px(12.)))
                    .bg(k.ink.opacity(0.06 * hv))
                    .focus_visible(move |s| s.border_2().border_color(k.ink.opacity(0.5)))
                    .aria_label(o.name.clone())
                    .on_hover(track_hover(&state))
                    .on_click(move |_, _, cx| feed.update(cx, |s, cx| s.select(id.clone(), cx)))
                    .child(posed(div().size(px(10.)).rounded_full().bg(o.color.unwrap_or(self.tn.accent)), 1. + 0.4 * hv, 0., 0.))
                    .child(hei(14.5, if on { FontWeight::BOLD } else { FontWeight::MEDIUM }).line_height(px(20.)).flex_1().min_w_0().truncate().text_color(k.ink).child(o.name.clone()))
                    .when(on, |d| d.child(tick_mark(k.ink, 16., open, 1.8))),
            );
        }
        vec![
            div().id("online-sources-away").absolute().inset_0().occlude().when(self.s.picker, |d| d.on_click(close)).into_any_element(),
            posed(panel.opacity(open), 0.96 + 0.04 * open, 0., -8. * (1. - open)),
        ]
    }
}

/// An angle and when it last moved.
struct Roll {
    d: f32,
    at: Instant,
}

/// An angle that turns while `busy` and then finishes its last round instead of snapping back.
fn spin(key: &'static str, busy: bool, mo: &Mo, w: &mut Window, cx: &mut App) -> f32 {
    use std::f32::consts::TAU;
    let state = w.use_keyed_state(key, cx, |_, _| Roll { d: 0., at: Instant::now() });
    let on = mo.on;
    let (d, moving) = state.update(cx, |s, _| {
        let dt = s.at.elapsed().as_secs_f32().min(0.05);
        s.at = Instant::now();
        if !on {
            s.d = 0.;
        } else if busy {
            s.d = (s.d + dt * 5.6).rem_euclid(TAU);
        } else if s.d > 0. {
            s.d += dt * (1.2 + (TAU - s.d) * 3.);
            if s.d >= TAU {
                s.d = 0.;
            }
        }
        (s.d, busy || s.d > 0.)
    });
    if moving && on {
        mo.want.set(true);
    }
    d
}

/// Three bars that move while music plays; at rest they stand as a small, still wave.
fn meter(color: Hsla, side: f32, clock: f32) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let wide = side * 0.2;
            for i in 0..3 {
                let t = i as f32;
                let tall = if clock == 0. { [0.4, 0.75, 0.5][i] } else { 0.58 + 0.38 * ((clock * (6.1 + t * 1.3) + t * 1.9).sin() * 0.7 + (clock * 3.3 + t).cos() * 0.3) };
                let h = side * tall.clamp(0.2, 1.);
                let x = side * 0.5 + (t - 1.) * side * 0.34 - wide / 2.;
                let o = point(b.origin.x + px(x), b.origin.y + px((side - h) / 2.));
                w.paint_quad(fill(Bounds::new(o, size(px(wide), px(h))), color).corner_radii(px(wide / 2.)));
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
    fn an_error_is_told_in_the_sources_own_words() {
        assert_eq!(plain_error("plugin error: JS runtime error: JS runtime error: Error: 网络连接超时\n    at fetch (index.mjs:3:1)"), "网络连接超时");
        assert_eq!(plain_error("\n 音源已变化 \n"), "音源已变化");
        assert_eq!(plain_error("Error: "), "Error:");
        assert_eq!(plain_error(""), "");
    }
}
