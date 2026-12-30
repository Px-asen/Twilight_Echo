//! The setup chapters: what each one says, and what it holds.
//!
//! Every chapter is a short list of blocks. The page lays them out in a column and lets them
//! settle in one after another, so a chapter only decides what to show and in which order.
use super::{
    Look, Page, WelcomeView, art,
    kit::{self, Art, Seg},
    mix,
};
use crate::dialogs::onboarding::{Action, Model};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    SharedString, Styled, StyledImage, canvas, div, prelude::FluentBuilder, px,
};
use serde_json::{Value, json};
use std::rc::Rc;
use twilight_core::onboarding::Scene;
use twilight_ui::{BohrInput, BohrSlider, UiLocale, l};

/// The headline and the line under it for each chapter.
pub(super) fn chapter_words(scene: Scene, locale: UiLocale) -> (&'static str, &'static str) {
    match scene {
        Scene::Welcome => (
            l(locale, "让它看起来像你", "Make it yours"),
            l(
                locale,
                "主题、颜色与背景都会立刻生效，你可以边看边调。",
                "Theme, colour and background apply right away, so you can tune them as you look.",
            ),
        ),
        Scene::Usage => (
            l(locale, "你平时怎么听歌？", "How do you listen?"),
            l(locale, "接下来的几步会按你的选择准备。", "The next few steps follow your answer."),
        ),
        Scene::Local => (
            l(locale, "把你的音乐带进来", "Bring your music in"),
            l(
                locale,
                "选择存放音乐的文件夹，曲目、封面与歌词会在后台慢慢整理好。",
                "Choose the folders that hold your music. Tracks, covers and lyrics are sorted out quietly in the background.",
            ),
        ),
        Scene::Streaming => (
            l(locale, "接入在线曲库", "Connect streaming"),
            l(
                locale,
                "登录网易云音乐后，歌单、收藏与每日推荐都会出现在这里。",
                "Sign in to NetEase Cloud Music and your playlists, likes and daily picks appear right here.",
            ),
        ),
        Scene::Player => (
            l(locale, "播放，按你的节奏", "Playback, your way"),
            l(
                locale,
                "播放栏的形态、播放页的背景，以及歌与歌之间如何衔接。",
                "The shape of the player bar, the backdrop of the playing page, and how one song leads into the next.",
            ),
        ),
        Scene::Audio => (
            l(locale, "听见每一个细节", "Hear every detail"),
            l(
                locale,
                "选一个输出设备，试听一下，再决定要不要把它交给 Twilight Echo 独占。",
                "Pick an output, give it a listen, then decide whether Twilight Echo should have it to itself.",
            ),
        ),
        Scene::System => (
            l(locale, "安静地待在桌面上", "At home on your desktop"),
            l(
                locale,
                "关上窗口以后、在别的应用里时，它应该怎样陪着你。",
                "How it should keep you company once the window is closed, or while you work in other apps.",
            ),
        ),
        Scene::Finish => (
            l(locale, "一切就绪", "All set"),
            l(locale, "这些选择随时都能在设置里修改。", "You can change any of this later in Settings."),
        ),
    }
}

pub(super) fn page_name(page: Page, locale: UiLocale) -> &'static str {
    match page {
        Page::Edition => l(locale, "界面", "Interface"),
        Page::Scene(s) => match s {
            Scene::Welcome => l(locale, "外观", "Appearance"),
            Scene::Usage => l(locale, "听歌方式", "Listening"),
            Scene::Local => l(locale, "本地曲库", "Library"),
            Scene::Streaming => l(locale, "在线音乐", "Streaming"),
            Scene::Player => l(locale, "播放", "Playback"),
            Scene::Audio => l(locale, "声音", "Sound"),
            Scene::System => l(locale, "桌面", "Desktop"),
            Scene::Finish => l(locale, "完成", "Done"),
        },
    }
}

fn pick(key: &str, v: impl Into<Value>) -> Action {
    Action::Pick(key.into(), v.into())
}

fn live(key: &str, v: impl Into<Value>) -> Action {
    Action::Live(key.into(), v.into())
}

fn index_of(options: &[&str], v: &Value) -> Option<usize> {
    options.iter().position(|o| v == *o)
}

/// Width of each card when `n` sit side by side across the column.
fn across(look: Look, n: usize) -> f32 {
    let gap = 14. * look.k;
    ((look.width - gap * (n as f32 - 1.)) / n as f32).floor()
}

fn cards_row(look: Look, cards: Vec<AnyElement>) -> AnyElement {
    div().w_full().flex().flex_row().gap(px(14. * look.k)).children(cards).into_any_element()
}

/// A heading over a group of controls.
fn section(look: Look, title: &'static str, body: AnyElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10. * look.k))
        .pt(px(8. * look.k))
        .child(kit::label(look, title))
        .child(body)
        .into_any_element()
}

fn text(look: Look, size: f32, color: gpui::Hsla, s: impl Into<SharedString>) -> gpui::Div {
    div().text_size(px(size * look.k)).line_height(px(size * look.k * 1.5)).text_color(color).child(s.into())
}

/// A canvas that keeps painting while it is on screen.
fn living(paint: impl Fn(&mut gpui::Window, gpui::Bounds<gpui::Pixels>) + 'static) -> impl IntoElement {
    canvas(|_, _, _| {}, move |b, _, w, _| paint(w, b)).size_full()
}

impl WelcomeView {
    pub(super) fn chapter_blocks(&mut self, look: Look, m: &Model, scene: Scene, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match scene {
            Scene::Welcome => self.appearance(look, m, cx),
            Scene::Usage => self.usage(look, m, cx),
            Scene::Local => self.library(look, m, cx),
            Scene::Streaming => self.streaming(look, m, cx),
            Scene::Player => self.player(look, m, cx),
            Scene::Audio => self.sound(look, m, cx),
            Scene::System => self.desktop(look, m, cx),
            Scene::Finish => vec![],
        }
    }

    fn appearance(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { k, tone, locale, clock, .. } = look;
        let theme = match m.live["theme"].as_str() {
            Some("dark") => 2,
            Some("light" | "pureWhite") => 1,
            _ => 0,
        };
        let width = across(look, 3);
        let accent = tone.accent;
        let mut themes = vec![];
        for (i, value, title, desc) in [
            (0, "system", l(locale, "跟随系统", "System"), l(locale, "随系统切换明暗模式", "Follows the system appearance")),
            (1, "pureWhite", l(locale, "浅色", "Light"), l(locale, "明亮通透，适合白天", "Bright and airy for the day")),
            (2, "dark", l(locale, "深色", "Dark"), l(locale, "沉静深邃，适合夜晚", "Calm and deep for the night")),
        ] {
            let r = 11. * k;
            let paint = Art::Paint(Rc::new(move |w, b, _| art::paint_theme(w, b, i, accent, clock, r)));
            themes.push(self.choice(
                look,
                &format!("theme-{value}"),
                paint,
                title,
                desc,
                theme == i,
                true,
                width,
                move |this, _, cx| this.act(live("theme", value), cx),
                cx,
            ));
        }

        let dark = tone.dark;
        let current = m.live[if dark { "darkAccentColor" } else { "lightAccentColor" }].as_str().unwrap_or("blue").to_string();
        let mut swatches = div().flex().flex_row().flex_wrap().gap(px(4. * k));
        for (id, name) in [
            ("blue", l(locale, "蓝", "Blue")),
            ("violet", l(locale, "紫罗兰", "Violet")),
            ("rose", l(locale, "玫瑰", "Rose")),
            ("amber", l(locale, "琥珀", "Amber")),
            ("emerald", l(locale, "翠绿", "Emerald")),
            ("slate", l(locale, "石板", "Slate")),
        ] {
            swatches = swatches.child(self.swatch(look, id, name, current == id, cx));
        }

        let g = &m.live["appBackground"]["global"];
        let image = g["kind"] == "image";
        let colors = if dark {
            [
                ("#17181a", l(locale, "炭黑", "Charcoal")),
                ("#111214", l(locale, "墨黑", "Ink")),
                ("#09090b", l(locale, "纯黑", "Black")),
                ("#0f172a", l(locale, "深石板", "Slate")),
                ("#111827", l(locale, "深海", "Deep Sea")),
                ("#17172a", l(locale, "夜靛", "Indigo")),
            ]
        } else {
            [
                ("#f4f4f7", l(locale, "纸白", "Paper")),
                ("#f8fafc", l(locale, "雪白", "Snow")),
                ("#f1f5f9", l(locale, "雾灰", "Mist")),
                ("#eff6ff", l(locale, "蓝雾", "Blue Mist")),
                ("#eef2ff", l(locale, "靛雾", "Indigo Mist")),
                ("#f5f3ff", l(locale, "紫雾", "Violet Mist")),
            ]
        };
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(14. * k)).pt(px(4. * k));
        for (hexv, name) in colors {
            let sel = !image && g[if dark { "dark" } else { "light" }].as_str().is_some_and(|s| s.eq_ignore_ascii_case(hexv));
            chips = chips.child(self.backdrop_chip(look, hexv, name, sel, cx));
        }
        chips = chips.child(self.picture_chip(look, m, image, cx));
        let backdrop = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10. * k))
            .px(px(18. * k))
            .py(px(14. * k))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2. * k))
                    .child(text(look, 14., tone.ink, l(locale, "背景", "Background")).font_weight(FontWeight::MEDIUM))
                    .child(text(look, 12.5, tone.soft, l(locale, "窗口的底色，也可以换成一张你喜欢的图片。", "The window's base colour, or a picture you love."))),
            )
            .child(chips)
            .into_any_element();

        let density = index_of(&["compact", "standard", "comfortable"], &m.live["uiDensity"]);
        let density = self.segmented(
            look,
            "density",
            vec![
                Seg::new(l(locale, "紧凑", "Compact"), live("uiDensity", "compact")),
                Seg::new(l(locale, "标准", "Standard"), live("uiDensity", "standard")),
                Seg::new(l(locale, "舒展", "Roomy"), live("uiDensity", "comfortable")),
            ],
            density.or(Some(1)),
            cx,
        );
        let motion = index_of(&["system", "full", "reduced", "off"], &m.live["motionPreference"]);
        let motion = self.segmented(
            look,
            "motion",
            vec![
                Seg::new(l(locale, "跟随系统", "System"), live("motionPreference", "system")),
                Seg::new(l(locale, "完整", "Full"), live("motionPreference", "full")),
                Seg::new(l(locale, "减弱", "Reduced"), live("motionPreference", "reduced")),
                Seg::new(l(locale, "关闭", "Off"), live("motionPreference", "off")),
            ],
            motion.or(Some(0)),
            cx,
        );
        let panel = kit::panel(
            look,
            vec![
                kit::row(
                    look,
                    l(locale, "主题色", "Accent"),
                    Some(l(locale, "按钮、进度条与选中状态都会用到它。", "Used for buttons, progress and selection.").into()),
                    swatches,
                )
                .into_any_element(),
                backdrop,
                kit::row(look, l(locale, "界面密度", "Density"), Some(l(locale, "列表与卡片之间留多少空隙。", "How much room lists and cards get.").into()), density)
                    .into_any_element(),
                kit::row(look, l(locale, "动效", "Motion"), Some(l(locale, "过渡与动画的丰富程度。", "How much the interface animates.").into()), motion)
                    .into_any_element(),
            ],
        );
        vec![cards_row(look, themes), panel]
    }

    fn picture_chip(&mut self, look: Look, m: &Model, image: bool, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, tone, locale, .. } = look;
        let key = SharedString::from("bg-picture");
        let hv = self.hover_of(&key);
        let v = self.glide("bgc-picture", if image { 1. } else { 0. }, 0.45);
        let path = m.live["imagePath"].as_str().filter(|p| image && !p.is_empty()).map(str::to_string);
        let radius = 10. * k;
        let mut face = div()
            .relative()
            .w(px(48. * k))
            .h(px(34. * k))
            .rounded(px(radius))
            .flex()
            .items_center()
            .justify_center()
            .bg(mix(tone.well, tone.surface_hover, hv))
            .border_1()
            .border_color(mix(tone.edge, tone.accent, v));
        face = match path {
            Some(p) => face.child(
                gpui::img(twilight_ui::icons::resolve_image_source(&p))
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(px(radius))
                    .object_fit(ObjectFit::Cover),
            ),
            None => face.child(kit::icon("image-square", 17. * k, mix(tone.soft, tone.ink, hv))),
        };
        let caption = if image { l(locale, "更换图片", "Change") } else { l(locale, "图片", "Picture") };
        let el = div()
            .id(ElementId::Name(key.clone()))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8. * k))
            .child(face)
            .child(
                div()
                    .text_size(px(11.5 * k))
                    .line_height(px(11.5 * k * 1.3))
                    .text_color(mix(tone.soft, tone.ink, v.max(hv * 0.6)))
                    .child(caption),
            );
        let pick = self.clicky(el, key, true, |this, _, cx| this.act(Action::Picture, cx), cx).into_any_element();
        if !image {
            return pick;
        }
        let clear = {
            let key = SharedString::from("bg-clear");
            let hv = self.hover_of(&key);
            let el = div()
                .id(ElementId::Name(key.clone()))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8. * k))
                .child(
                    div()
                        .w(px(34. * k))
                        .h(px(34. * k))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(mix(tone.well, tone.danger.opacity(0.14), hv))
                        .child(kit::icon("x", 14. * k, mix(tone.soft, tone.danger, hv))),
                )
                .child(div().text_size(px(11.5 * k)).line_height(px(11.5 * k * 1.3)).text_color(tone.soft).child(l(locale, "移除", "Remove")));
            self.clicky(el, key, true, |this, _, cx| this.act(live("clearPicture", true), cx), cx).into_any_element()
        };
        div().flex().flex_row().gap(px(14. * k)).child(pick).child(clear).into_any_element()
    }

    fn usage(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { locale, clock, tone, .. } = look;
        let current = &m.flow.draft["usage"];
        let width = across(look, 3);
        let accent = tone.accent;
        let night = tone.night;
        let mut cards = vec![];
        for (i, value, title, desc) in [
            (0, "local", l(locale, "本地音乐", "My files"), l(locale, "整理硬盘里的收藏", "Organise the music on your drives")),
            (1, "streaming", l(locale, "在线音乐", "Streaming"), l(locale, "网易云的歌单与推荐", "NetEase playlists and picks")),
            (2, "both", l(locale, "两者兼有", "Both"), l(locale, "本地与在线放在一起", "Local and online, side by side")),
        ] {
            let paint = Art::Paint(Rc::new(move |w, b, v| art::paint_usage(w, b, i, v, accent, clock, night)));
            cards.push(self.choice(
                look,
                &format!("usage-{value}"),
                paint,
                title,
                desc,
                current == value,
                true,
                width,
                move |this, _, cx| this.act(pick("usage", value), cx),
                cx,
            ));
        }
        vec![
            cards_row(look, cards),
            kit::note(
                look,
                l(
                    locale,
                    "这只决定接下来问些什么。之后随时可以在设置里添加文件夹，或登录在线账号。",
                    "This only decides what comes next. You can add folders or sign in any time from Settings.",
                ),
            ),
        ]
    }

    fn library(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { k, tone, locale, clock, .. } = look;
        let d = &m.flow.draft;
        let folders: Vec<String> = m.live["folders"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
        let mut rows = vec![];
        for (i, path) in folders.iter().enumerate() {
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| path.clone());
            let key = SharedString::from(format!("folder-remove-{i}"));
            let hv = self.hover_of(&key);
            let target = path.clone();
            let remove = div()
                .id(ElementId::Name(key.clone()))
                .size(px(30. * k))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(tone.danger.opacity(0.12 * hv))
                .child(kit::icon("x", 14. * k, mix(tone.soft, tone.danger, hv)));
            let remove = self.clicky(remove, key, true, move |this, _, cx| this.act(Action::Remove(target.clone()), cx), cx);
            rows.push(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(14. * k))
                    .px(px(18. * k))
                    .py(px(12. * k))
                    .child(
                        div()
                            .size(px(36. * k))
                            .flex_shrink_0()
                            .rounded(px(11. * k))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(tone.accent.opacity(0.13))
                            .child(kit::icon("folder-notch", 18. * k, tone.accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(text(look, 14., tone.ink, name).font_weight(FontWeight::MEDIUM).truncate())
                            .child(text(look, 12., tone.soft, path.clone()).truncate()),
                    )
                    .child(remove)
                    .into_any_element(),
            );
        }
        let key = SharedString::from("folder-add");
        let hv = self.hover_of(&key);
        let empty = folders.is_empty();
        let add = div()
            .id(ElementId::Name(key.clone()))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14. * k))
            .px(px(18. * k))
            .py(px(if empty { 20. } else { 12. } * k))
            .child(
                div()
                    .size(px(36. * k))
                    .flex_shrink_0()
                    .rounded(px(11. * k))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(mix(tone.well, tone.accent.opacity(0.16), hv))
                    .child(kit::icon("folder-simple-plus", 18. * k, mix(tone.soft, tone.accent, hv.max(if empty { 1. } else { 0. })))),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        text(look, 14., mix(tone.ink, tone.accent, hv * 0.4), if empty { l(locale, "选择音乐文件夹", "Choose a music folder") } else { l(locale, "再添加一个文件夹", "Add another folder") })
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(text(
                        look,
                        12.,
                        tone.soft,
                        l(locale, "可以添加多个，比如“音乐”文件夹和外接硬盘里的收藏。", "Add as many as you like, such as Music and an external drive."),
                    )),
            )
            .child(div().relative().left(px(3. * k * hv)).child(kit::icon("arrow-right", 15. * k, tone.faint)));
        rows.push(self.clicky(add, key, true, |this, _, cx| this.act(Action::Folder, cx), cx).into_any_element());
        let mut blocks = vec![kit::panel(look, rows)];

        // How the library is coming along.
        let scan = &m.live["scanProgress"];
        let tracks = m.live["tracks"].as_u64().unwrap_or(0);
        let status = if scan.is_object() {
            let (cur, total) = (scan["current"].as_u64().unwrap_or(0), scan["total"].as_u64().unwrap_or(0));
            Some(if scan["phase"] == "enumerating" || total == 0 {
                l(locale, "正在查找音乐文件…", "Looking for music files…").to_string()
            } else if locale.is_en() {
                format!("Sorting out your library · {cur} / {total}")
            } else {
                format!("正在整理曲库 · {cur} / {total}")
            })
        } else if tracks > 0 {
            Some(if locale.is_en() { format!("{tracks} tracks in your library") } else { format!("曲库中已有 {tracks} 首歌曲") })
        } else {
            None
        };
        if let Some(status) = status {
            let busy = scan.is_object();
            let accent = tone.accent;
            blocks.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10. * k))
                    .px(px(4. * k))
                    .child(div().w(px(14. * k)).h(px(12. * k)).child(living(move |w, b| {
                        if busy {
                            art::paint_busy(w, b, clock, accent)
                        } else {
                            let c = b.center();
                            super::cards::disc(w, c.x.as_f32(), c.y.as_f32(), 3.5 * k, accent);
                        }
                    })))
                    .child(text(look, 13., tone.soft, status))
                    .into_any_element(),
            );
        }

        let on = |key: &str| d[key] == true;
        let tiles = vec![
            self.tile(
                look,
                "watchLibrary",
                "arrow-counter-clockwise",
                l(locale, "自动同步", "Keep in sync"),
                l(locale, "文件夹里有新歌时，自动收进曲库。", "New songs in your folders join the library by themselves."),
                on("watchLibrary"),
                pick("watchLibrary", !on("watchLibrary")),
                cx,
            ),
            self.tile(
                look,
                "autoAnalyzeBpm",
                "waveform",
                l(locale, "分析节拍", "Find the tempo"),
                l(locale, "在后台识别每首歌的 BPM，让衔接更自然。", "Detect each song's BPM in the background for smoother mixes."),
                on("autoAnalyzeBpm"),
                pick("autoAnalyzeBpm", !on("autoAnalyzeBpm")),
                cx,
            ),
            self.tile(
                look,
                "onlineLyricsFallback",
                "music-notes",
                l(locale, "在线补全歌词", "Fetch lyrics"),
                l(locale, "本地没有歌词时，从网络上找来。", "When a song has no lyrics, look them up online."),
                on("onlineLyricsFallback"),
                pick("onlineLyricsFallback", !on("onlineLyricsFallback")),
                cx,
            ),
        ];
        blocks.push(kit::grid(look, tiles));
        blocks
    }

    fn streaming(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { k, locale, .. } = look;
        let d = &m.flow.draft;
        let login = d["wantsStreamingLogin"] == true;
        let width = across(look, 2);
        let cards = vec![
            self.choice(
                look,
                "login-now",
                Art::Glyph("qr-code"),
                l(locale, "现在登录", "Sign in now"),
                l(locale, "设置完成后扫码登录网易云音乐。", "Scan a code to sign in once setup is done."),
                login,
                true,
                width,
                |this, _, cx| this.act(pick("wantsStreamingLogin", true), cx),
                cx,
            ),
            self.choice(
                look,
                "login-later",
                Art::Glyph("clock-counter-clockwise"),
                l(locale, "稍后再说", "Maybe later"),
                l(locale, "先四处看看，需要时再从侧栏登录。", "Look around first and sign in from the sidebar when you need it."),
                !login,
                true,
                width,
                |this, _, cx| this.act(pick("wantsStreamingLogin", false), cx),
                cx,
            ),
        ];

        let quality = index_of(&["auto", "standard", "exhigh", "lossless", "hires"], &d["ncmPlaybackQuality"]);
        let quality = self.segmented(
            look,
            "quality",
            vec![
                Seg::new(l(locale, "自动", "Auto"), pick("ncmPlaybackQuality", "auto")),
                Seg::new(l(locale, "标准", "Standard"), pick("ncmPlaybackQuality", "standard")),
                Seg::new(l(locale, "极高", "Higher"), pick("ncmPlaybackQuality", "exhigh")),
                Seg::new(l(locale, "无损", "Lossless"), pick("ncmPlaybackQuality", "lossless")),
                Seg::new("Hi-Res", pick("ncmPlaybackQuality", "hires")),
            ],
            quality,
            cx,
        );
        let cache = index_of(&["provider", "off"], &d["cachePolicy"]["streamingAudio"]);
        let cache = self.segmented(
            look,
            "cache",
            vec![
                Seg::new(l(locale, "跟随来源", "As provided"), pick("cachePolicy.streamingAudio", "provider")),
                Seg::new(l(locale, "不缓存", "Off"), pick("cachePolicy.streamingAudio", "off")),
            ],
            cache,
            cx,
        );
        let mode = m.live["proxyMode"].as_str().unwrap_or("auto").to_string();
        let proxy = index_of(&["auto", "custom", "off"], &m.live["proxyMode"]);
        let proxy = self.segmented(
            look,
            "proxy",
            vec![
                Seg::new(l(locale, "自动", "Auto"), live("proxyMode", "auto")),
                Seg::new(l(locale, "自定义", "Custom"), live("proxyMode", "custom")),
                Seg::new(l(locale, "关闭", "Off"), live("proxyMode", "off")),
            ],
            proxy,
            cx,
        );
        let mut rows = vec![
            kit::row(look, l(locale, "音质", "Quality"), Some(l(locale, "在线播放时优先使用的音质。", "The quality to prefer when streaming.").into()), quality)
                .into_any_element(),
            kit::row(look, l(locale, "音频缓存", "Audio cache"), Some(l(locale, "听过的歌留在本地，再听时更快。", "Keep played songs on disk so they start faster next time.").into()), cache)
                .into_any_element(),
            kit::row(look, l(locale, "网络代理", "Proxy"), Some(l(locale, "连接在线服务时经过的代理。", "The proxy used to reach online services.").into()), proxy)
                .into_any_element(),
        ];
        if mode == "custom" {
            let host = m.live["proxyHost"].as_str().unwrap_or("").to_string();
            let port = m.live["proxyPort"].as_u64().filter(|p| *p > 0).map(|p| p.to_string()).unwrap_or_default();
            let this = cx.entity().downgrade();
            let that = this.clone();
            let fields = div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(10. * k))
                .px(px(18. * k))
                .pb(px(16. * k))
                .child(
                    div().flex_1().child(
                        BohrInput::new("welcome-proxy-host", host)
                            .placeholder(l(locale, "代理地址，例如 127.0.0.1", "Host, e.g. 127.0.0.1"))
                            .commit_on_blur()
                            .track_focus(self.fields[0].clone())
                            .on_change(move |v, _, cx| {
                                let _ = this.update(cx, |view, cx| view.act(live("proxyHost", v), cx));
                            }),
                    ),
                )
                .child(
                    div().w(px(120. * k)).child(
                        BohrInput::new("welcome-proxy-port", port)
                            .placeholder(l(locale, "端口", "Port"))
                            .commit_on_blur()
                            .track_focus(self.fields[1].clone())
                            .on_change(move |v, _, cx| {
                                let _ = that.update(cx, |view, cx| view.act(live("proxyPort", v), cx));
                            }),
                    ),
                );
            rows.push(fields.into_any_element());
        }
        let panel = kit::panel(look, rows);
        let on = |key: &str| d[key] == true;
        let tiles = vec![
            self.tile(
                look,
                "ncmListeningSyncEnabled",
                "chart-line-up",
                l(locale, "同步听歌记录", "Sync listening"),
                l(locale, "把播放记录同步回网易云，推荐会更懂你。", "Send plays back to NetEase so its picks know you better."),
                on("ncmListeningSyncEnabled"),
                pick("ncmListeningSyncEnabled", !on("ncmListeningSyncEnabled")),
                cx,
            ),
            self.tile(
                look,
                "wantsPluginMarket",
                "circles-three-plus",
                l(locale, "逛逛扩展中心", "Browse extensions"),
                l(locale, "完成后打开扩展中心，接入更多音源与功能。", "Open Extensions afterwards for more sources and features."),
                on("wantsPluginMarket"),
                pick("wantsPluginMarket", !on("wantsPluginMarket")),
                cx,
            ),
        ];
        vec![
            cards_row(look, cards),
            panel,
            kit::grid(look, tiles),
            kit::note(
                look,
                l(
                    locale,
                    "无损与 Hi-Res 需要相应的会员权益，暂时用不了时会自动换成能播放的最高音质。",
                    "Lossless and Hi-Res need a matching membership; otherwise the best available quality is used.",
                ),
            ),
        ]
    }

    fn player(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { k, tone, locale, clock, .. } = look;
        let d = &m.flow.draft;
        let bar = &d["playerBar"];
        let mode = index_of(&["standard", "compact", "mini"], &bar["mode"]);
        let vis = index_of(&["visible", "autoHide", "hidden"], &bar["visibility"]);
        let bg = index_of(&["fluid", "blur", "solid"], &d["nowPlayingBackground"]);
        let mv = self.glide("pv-mode", mode.unwrap_or(0) as f32, 0.7);
        let vv = self.glide("pv-vis", vis.unwrap_or(0) as f32, 0.6);
        let bv = self.glide("pv-bg", bg.unwrap_or(0) as f32, 0.8);
        let (accent, night) = (tone.accent, tone.night);
        let preview = div()
            .relative()
            .w_full()
            .h(px((look.width * 0.36).round()))
            .rounded(px(18. * k))
            .bg(tone.surface)
            .border_1()
            .border_color(tone.edge)
            .child(living(move |w, b| art::paint_player(w, b, mv, vv, bv, accent, clock, night, k)))
            .into_any_element();

        let standard = mode == Some(0);
        let mode_seg = self.segmented(
            look,
            "bar-mode",
            vec![
                Seg::new(l(locale, "标准", "Standard"), pick("playerBar.mode", "standard")),
                Seg::new(l(locale, "紧凑", "Compact"), pick("playerBar.mode", "compact")),
                Seg::new(l(locale, "迷你胶囊", "Mini"), pick("playerBar.mode", "mini")),
            ],
            mode,
            cx,
        );
        let vis_seg = self.segmented(
            look,
            "bar-vis",
            vec![
                Seg::new(l(locale, "常显", "Always"), pick("playerBar.visibility", "visible")),
                Seg::new(l(locale, "靠近时浮现", "On approach"), pick("playerBar.visibility", "autoHide")).enabled(!standard),
                Seg::new(l(locale, "隐藏", "Hidden"), pick("playerBar.visibility", "hidden")),
            ],
            vis,
            cx,
        );
        let bg_seg = self.segmented(
            look,
            "np-bg",
            vec![
                Seg::new(l(locale, "流体流光", "Fluid"), pick("nowPlayingBackground", "fluid")),
                Seg::new(l(locale, "封面模糊", "Blurred cover"), pick("nowPlayingBackground", "blur")),
                Seg::new(l(locale, "纯色", "Solid"), pick("nowPlayingBackground", "solid")),
            ],
            bg,
            cx,
        );
        let dj = d["autoMixMode"] == "dj";
        let mut mixes = vec![
            Seg::new(l(locale, "关闭", "Off"), pick("autoMixMode", "off")),
            Seg::new(l(locale, "自然过渡", "Smooth"), pick("autoMixMode", "natural")),
        ];
        if dj {
            mixes.push(Seg::new(l(locale, "DJ 混音", "DJ"), pick("autoMixMode", "dj")));
        }
        let mix_seg = self.segmented(look, "automix", mixes, index_of(&["off", "natural", "dj"], &d["autoMixMode"]), cx);
        let act_seg = self.segmented(
            look,
            "activation",
            vec![
                Seg::new(l(locale, "单击播放", "Single click"), pick("trackActivationMode", "singleClick")),
                Seg::new(l(locale, "双击播放", "Double click"), pick("trackActivationMode", "doubleClick")),
            ],
            index_of(&["singleClick", "doubleClick"], &d["trackActivationMode"]),
            cx,
        );
        let bar_panel = kit::panel(
            look,
            vec![
                kit::row(look, l(locale, "播放栏", "Player bar"), Some(l(locale, "铺满底部、悬浮的窄条，或一颗小胶囊。", "Full width, a floating strip, or a small pill.").into()), mode_seg)
                    .into_any_element(),
                kit::row(
                    look,
                    l(locale, "显示方式", "Visibility"),
                    Some(
                        if standard {
                            l(locale, "标准播放栏会一直留在底部。", "The standard bar always stays at the bottom.")
                        } else {
                            l(locale, "指针靠近窗口底部时，它才浮现出来。", "It can wait until the pointer nears the bottom edge.")
                        }
                        .into(),
                    ),
                    vis_seg,
                )
                .into_any_element(),
                kit::row(look, l(locale, "播放页背景", "Playing page"), Some(l(locale, "正在播放页面铺在歌词后面的颜色。", "What sits behind the lyrics on the playing page.").into()), bg_seg)
                    .into_any_element(),
            ],
        );
        let flow_panel = kit::panel(
            look,
            vec![
                kit::row(look, l(locale, "歌曲衔接", "Transitions"), Some(l(locale, "上一首结束时，下一首如何接上。", "How the next song picks up as one ends.").into()), mix_seg)
                    .into_any_element(),
                kit::row(look, l(locale, "点歌方式", "Play from lists"), Some(l(locale, "在列表里点一下还是点两下开始播放。", "One click or two to play from a list.").into()), act_seg)
                    .into_any_element(),
            ],
        );
        vec![preview, bar_panel, flow_panel]
    }

    fn sound(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { k, tone, locale, clock, .. } = look;
        let d = &m.flow.draft;
        let devices = &m.devices;
        let mut rows = vec![];
        if m.discover {
            let soft = tone.soft;
            rows.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12. * k))
                    .px(px(18. * k))
                    .py(px(18. * k))
                    .child(div().w(px(30. * k)).h(px(14. * k)).child(living(move |w, b| art::paint_dots(w, b, clock, soft))))
                    .child(text(look, 13.5, tone.soft, l(locale, "正在读取输出设备…", "Reading output devices…")))
                    .into_any_element(),
            );
        } else if !m.audio_error.is_empty() {
            let retry = self.pill(look, "devices-retry", Some("arrow-counter-clockwise"), l(locale, "重新读取", "Retry"), true, |this, cx| this.act(Action::Devices, cx), cx);
            rows.push(kit::row(look, l(locale, "没能读取到设备", "Couldn't read devices"), None, retry).into_any_element());
            rows.push(twilight_shell::user_notice::setup_message(locale, &m.audio_error, "welcome-devices-error")
                .text_color(tone.soft).text_size(px(13.)).into_any_element());
        }
        if devices.is_object() {
            let entries: Vec<Value> = std::iter::once(json!({"id":"auto","label": l(locale, "系统默认", "System default")}))
                .chain(devices["devices"].as_array().into_iter().flatten().cloned())
                .collect();
            for (i, v) in entries.iter().enumerate() {
                rows.push(self.device_row(look, i, v, devices, cx));
            }
        }

        let playing = m.tone;
        let amp = self.glide("tone-amp", if playing { 1. } else { 0. }, 0.6);
        let (accent, faint) = (tone.accent, tone.faint);
        let test = self.pill(
            look,
            "tone",
            Some(if playing { "square" } else { "headphones" }),
            if playing { l(locale, "停止", "Stop") } else { l(locale, "试听", "Test") },
            devices.is_object(),
            |this, cx| this.act(Action::Tone, cx),
            cx,
        );
        let vol = m.live["volume"].as_f64().unwrap_or(0.7);
        let this = cx.entity().downgrade();
        let slider = BohrSlider::new("welcome-volume", vol * 100., 0., 100.)
            .colors(tone.accent, tone.track, gpui::white())
            .on_change(move |v, _, _, cx| {
                let _ = this.update(cx, |view, cx| view.act(Action::Volume(v / 100.), cx));
            });
        let listen = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(14. * k))
            .px(px(18. * k))
            .py(px(14. * k))
            .child(test)
            .child(div().flex_1().min_w(px(120. * k)).h(px(30. * k)).child(living(move |w, b| art::paint_wave(w, b, clock, amp, accent, faint))))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10. * k))
                    .child(kit::icon("speaker-hifi", 16. * k, tone.soft))
                    .child(div().w(px(130. * k)).child(slider))
                    .child(text(look, 12.5, tone.soft, format!("{:.0}%", vol * 100.)).w(px(36. * k))),
            )
            .into_any_element();
        rows.push(listen);
        let panel = kit::panel(look, rows);

        let exclusive_ok = devices["exclusiveAvailable"] == true;
        let exclusive = d["audioExclusiveMode"] == true;
        let width = across(look, 2);
        let cards = vec![
            self.choice(
                look,
                "shared",
                Art::Glyph("intersect"),
                l(locale, "共享模式", "Shared"),
                l(locale, "与其他应用一起发声，省心的默认选择。", "Plays alongside other apps. The easy default."),
                !exclusive,
                true,
                width,
                |this, _, cx| this.act(pick("audioExclusiveMode", false), cx),
                cx,
            ),
            self.choice(
                look,
                "exclusive",
                Art::Glyph("lock-simple"),
                l(locale, "独占模式", "Exclusive"),
                if exclusive_ok {
                    l(locale, "绕过系统混音，按位精确输出，不做重采样。", "Bypasses the system mixer for bit-exact output.")
                } else {
                    l(locale, "当前设备不支持独占输出。", "This device can't be used exclusively.")
                },
                exclusive,
                exclusive_ok,
                width,
                |this, _, cx| this.act(pick("audioExclusiveMode", true), cx),
                cx,
            ),
        ];
        let gain = self.switch_row(
            look,
            "gain",
            l(locale, "响度均衡", "Even out loudness"),
            l(locale, "抹平不同专辑之间的音量差异，深夜切歌不再被吓一跳。", "Smooths volume jumps between albums, so late-night skips never startle."),
            m.live["gain"] == true,
            Action::Gain,
            cx,
        );
        vec![
            panel,
            cards_row(look, cards),
            kit::panel(look, vec![gain]),
            kit::note(
                look,
                l(
                    locale,
                    "DSD、ASIO 等进阶选项在 设置 → 播放 里。",
                    "DSD, ASIO and other advanced options live in Settings → Playback.",
                ),
            ),
        ]
    }

    fn device_row(&mut self, look: Look, i: usize, v: &Value, devices: &Value, cx: &mut Context<Self>) -> AnyElement {
        let Look { k, tone, locale, .. } = look;
        let id = v["id"].as_str().unwrap_or("").to_string();
        let name = v["label"].as_str().filter(|s| !s.is_empty()).or_else(|| v["name"].as_str()).unwrap_or(&id).to_string();
        let on = devices["device"] == id.as_str();
        let mut specs = vec![];
        if let Some(n) = v["channelCount"].as_u64().filter(|n| *n > 0) {
            specs.push(format!("{n}ch"));
        }
        let max = |key: &str| v[key].as_array().into_iter().flatten().filter_map(Value::as_u64).max();
        if let Some(hz) = max("sampleRates").filter(|v| *v > 0) {
            specs.push(if hz % 1000 == 0 { format!("{}kHz", hz / 1000) } else { format!("{:.1}kHz", hz as f64 / 1000.) });
        }
        if let Some(bits) = max("bitDepths").filter(|v| *v > 0) {
            specs.push(format!("{bits}bit"));
        }
        let hint = if !specs.is_empty() {
            specs.join(" · ")
        } else if i == 0 {
            l(locale, "跟随系统默认输出", "Follows the default audio output").to_string()
        } else if v["isDefault"] == true {
            l(locale, "系统默认设备", "System default device").to_string()
        } else {
            l(locale, "输出设备", "Output device").to_string()
        };
        let tags = format!("{name} {id} {}", v["backend"].as_str().unwrap_or("")).to_lowercase();
        let glyph = if i == 0 {
            "desktop"
        } else if ["speaker", "soundbar", "monitor", "音响", "音箱", "扬声器", "喇叭"].iter().any(|x| tags.contains(x)) {
            "speaker-hifi"
        } else if ["usb", "dac", "asio", "hifi", "exclusive"].iter().any(|x| tags.contains(x)) {
            "cpu"
        } else {
            "headphones"
        };
        let dsd = if v["nativeDsdSupportState"] == "verified" || v["supportsNativeDsd"] == true {
            Some("Native DSD")
        } else if v["dopSupportState"] == "verified" || v["supportsDop"] == true {
            Some("DoP")
        } else {
            None
        };
        let exclusive = v["supportsExclusive"] == true || i == 0 && devices["exclusiveAvailable"] == true;
        let key = SharedString::from(format!("device-{i}"));
        let hv = self.hover_of(&key);
        let sel = self.glide(&format!("dev-{i}"), if on { 1. } else { 0. }, 0.45);
        let tag = |s: &'static str| {
            div()
                .px(px(7. * k))
                .py(px(1. * k))
                .rounded_full()
                .bg(tone.accent.opacity(0.12))
                .text_size(px(11. * k))
                .line_height(px(11. * k * 1.45))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tone.accent)
                .child(s)
        };
        let check_tone = tone;
        let el = div()
            .id(ElementId::Name(key.clone()))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14. * k))
            .px(px(18. * k))
            .py(px(12. * k))
            .bg(tone.well.opacity(hv * 0.7))
            .child(
                div()
                    .size(px(36. * k))
                    .flex_shrink_0()
                    .rounded(px(11. * k))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(mix(tone.well, tone.accent.opacity(0.16), sel))
                    .child(kit::icon(glyph, 18. * k, mix(tone.soft, tone.accent, sel))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(text(look, 14., tone.ink, name).font_weight(FontWeight::MEDIUM).truncate())
                    .child(text(look, 12., tone.soft, hint).truncate()),
            )
            .when_some(dsd, |d, s| d.child(tag(s)))
            .when(exclusive, |d| d.child(tag(l(locale, "可独占", "Exclusive"))))
            .child(
                div().size(px(18. * k)).flex_shrink_0().child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, w, _| super::cards::paint_check(w, b, sel, check_tone.faint, check_tone.accent, gpui::white()),
                    )
                    .size_full(),
                ),
            );
        self.clicky(el, key, !on, move |this, _, cx| this.act(Action::Device(id.clone()), cx), cx).into_any_element()
    }

    fn desktop(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { locale, .. } = look;
        let d = &m.flow.draft;
        let close = d["closeWindowBehavior"].as_str().unwrap_or("tray").to_string();
        let width = across(look, 3);
        let mut cards = vec![];
        for (value, glyph, title, desc) in [
            ("quit", "power", l(locale, "直接退出", "Quit"), l(locale, "关上窗口，音乐也一起停下。", "Closing the window stops the music too.")),
            ("tray", "tray", l(locale, "收进托盘", "To the tray"), l(locale, "音乐继续，从系统托盘唤回。", "Music keeps going; bring it back from the tray.")),
            (
                "miniPlayer",
                "picture-in-picture",
                l(locale, "迷你播放器", "Mini player"),
                l(locale, "收起主窗口，留下一个小播放器。", "Tuck the window away and keep a small player."),
            ),
        ] {
            cards.push(self.choice(
                look,
                &format!("close-{value}"),
                Art::Glyph(glyph),
                title,
                desc,
                close == value,
                true,
                width,
                move |this, _, cx| this.act(pick("closeWindowBehavior", value), cx),
                cx,
            ));
        }
        let on = |key: &str| d[key] == true;
        let resume = d["playbackResumeMode"] != "off";
        let system = vec![
            self.tile(
                look,
                "smtcEnabled",
                "music-note-simple",
                l(locale, "系统媒体控件", "Media controls"),
                l(locale, "在锁屏和音量浮窗里显示正在播放。", "Show what's playing on the lock screen and volume flyout."),
                on("smtcEnabled"),
                pick("smtcEnabled", !on("smtcEnabled")),
                cx,
            ),
            self.tile(
                look,
                "taskbarThumbarButtonsEnabled",
                "rows",
                l(locale, "任务栏按钮", "Taskbar buttons"),
                l(locale, "在任务栏缩略图上切歌、暂停。", "Skip and pause from the taskbar preview."),
                on("taskbarThumbarButtonsEnabled"),
                pick("taskbarThumbarButtonsEnabled", !on("taskbarThumbarButtonsEnabled")),
                cx,
            ),
            self.tile(
                look,
                "globalShortcuts",
                "lightning",
                l(locale, "全局快捷键", "Global shortcuts"),
                l(locale, "在任何应用里都能用快捷键控制播放。", "Control playback with shortcuts from any app."),
                on("globalShortcuts"),
                pick("globalShortcuts", !on("globalShortcuts")),
                cx,
            ),
            self.tile(
                look,
                "playbackResumeMode",
                "clock-counter-clockwise",
                l(locale, "接着上次听", "Pick up where you left off"),
                l(locale, "下次打开时，回到上次的歌和进度。", "Reopen on the same song, at the same moment."),
                resume,
                pick("playbackResumeMode", if resume { "off" } else { "trackAndPosition" }),
                cx,
            ),
            self.tile(
                look,
                "launchAtLogin",
                "power",
                l(locale, "开机启动", "Open at login"),
                l(locale, "登录系统后自动打开。", "Open at login."),
                on("launchAtLogin"),
                pick("launchAtLogin", !on("launchAtLogin")),
                cx,
            ),
            self.tile(
                look,
                "discordRpcEnabled",
                "compass",
                l(locale, "Discord 状态", "Discord status"),
                l(locale, "在 Discord 上展示你正在听的歌。", "Show what you're listening to on Discord."),
                on("discordRpcEnabled"),
                pick("discordRpcEnabled", !on("discordRpcEnabled")),
                cx,
            ),
        ];
        let mini = &d["miniPlayer"];
        let top = mini["alwaysOnTop"] == true;
        let taskbar = mini["showInTaskbar"] == true;
        let finish = on("openMiniPlayerOnFinish");
        let minis = vec![
            self.tile(
                look,
                "miniPlayer.alwaysOnTop",
                "push-pin",
                l(locale, "总在最前", "Always on top"),
                l(locale, "迷你播放器浮在其他窗口之上。", "The mini player floats above other windows."),
                top,
                pick("miniPlayer.alwaysOnTop", !top),
                cx,
            ),
            self.tile(
                look,
                "miniPlayer.showInTaskbar",
                "square",
                l(locale, "占用任务栏", "In the taskbar"),
                l(locale, "迷你播放器也在任务栏上占一个位置。", "Give the mini player its own taskbar button."),
                taskbar,
                pick("miniPlayer.showInTaskbar", !taskbar),
                cx,
            ),
            self.tile(
                look,
                "openMiniPlayerOnFinish",
                "picture-in-picture",
                l(locale, "完成后打开", "Open when done"),
                l(locale, "设置完成后，直接换成迷你播放器。", "Switch straight to the mini player after setup."),
                finish,
                pick("openMiniPlayerOnFinish", !finish),
                cx,
            ),
        ];
        vec![
            section(look, l(locale, "关闭窗口时", "When the window closes"), cards_row(look, cards)),
            section(look, l(locale, "与系统相处", "System integration"), kit::grid(look, system)),
            section(look, l(locale, "迷你播放器", "Mini player"), kit::grid(look, minis)),
        ]
    }

    pub(super) fn finish_blocks(&mut self, look: Look, m: &Model, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Look { k, tone, locale, clock, .. } = look;
        let d = &m.flow.draft;
        let steps = m.flow.steps();
        let seen = |s: Scene| steps.contains(&s) && m.flow.visited.contains(&s);
        let mut facts: Vec<(Page, &'static str, String)> = vec![(
            Page::Edition,
            l(locale, "界面", "Interface"),
            match self.selected {
                super::Edition::Nova => l(locale, "新版", "Nova"),
                super::Edition::Classic => l(locale, "经典版", "Classic"),
            }
            .into(),
        )];
        facts.push((
            Page::Scene(Scene::Welcome),
            l(locale, "外观", "Appearance"),
            match m.live["theme"].as_str() {
                Some("dark") => l(locale, "深色", "Dark"),
                Some("light" | "pureWhite") => l(locale, "浅色", "Light"),
                _ => l(locale, "跟随系统", "System"),
            }
            .into(),
        ));
        if seen(Scene::Usage) {
            facts.push((
                Page::Scene(Scene::Usage),
                l(locale, "听歌方式", "Listening"),
                match d["usage"].as_str() {
                    Some("local") => l(locale, "本地音乐", "My files"),
                    Some("streaming") => l(locale, "在线音乐", "Streaming"),
                    Some("both") => l(locale, "本地与在线", "Both"),
                    _ => l(locale, "未选择", "Not chosen"),
                }
                .into(),
            ));
        }
        if seen(Scene::Local) {
            let n = m.live["folders"].as_array().map_or(0, Vec::len);
            facts.push((
                Page::Scene(Scene::Local),
                l(locale, "曲库", "Library"),
                if n == 0 {
                    l(locale, "稍后添加", "Add later").into()
                } else if locale.is_en() {
                    format!("{n} folder{}", if n == 1 { "" } else { "s" })
                } else {
                    format!("{n} 个文件夹")
                },
            ));
        }
        if seen(Scene::Streaming) {
            facts.push((
                Page::Scene(Scene::Streaming),
                l(locale, "在线", "Streaming"),
                if d["wantsStreamingLogin"] == true { l(locale, "完成后登录", "Sign in next") } else { l(locale, "稍后登录", "Sign in later") }.into(),
            ));
        }
        if seen(Scene::Player) {
            facts.push((
                Page::Scene(Scene::Player),
                l(locale, "播放栏", "Player bar"),
                match d["playerBar"]["mode"].as_str() {
                    Some("mini") => l(locale, "迷你胶囊", "Mini"),
                    Some("compact") => l(locale, "紧凑", "Compact"),
                    _ => l(locale, "标准", "Standard"),
                }
                .into(),
            ));
        }
        if seen(Scene::Audio) {
            facts.push((
                Page::Scene(Scene::Audio),
                l(locale, "声音", "Sound"),
                if d["audioExclusiveMode"] == true { l(locale, "独占输出", "Exclusive") } else { l(locale, "共享输出", "Shared") }.into(),
            ));
        }
        if seen(Scene::System) {
            facts.push((
                Page::Scene(Scene::System),
                l(locale, "关闭窗口", "On close"),
                match d["closeWindowBehavior"].as_str() {
                    Some("quit") => l(locale, "直接退出", "Quit"),
                    Some("miniPlayer") => l(locale, "迷你播放器", "Mini player"),
                    _ => l(locale, "收进托盘", "Tray"),
                }
                .into(),
            ));
        }

        let mut chips = div().w(px(look.width)).flex().flex_row().flex_wrap().justify_center().gap(px(10. * k));
        for (i, (page, name, value)) in facts.into_iter().enumerate() {
            let key = SharedString::from(format!("fact-{i}"));
            let hv = self.hover_of(&key);
            let el = div()
                .id(ElementId::Name(key.clone()))
                .h(px(36. * k))
                .px(px(15. * k))
                .rounded_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8. * k))
                .bg(mix(tone.surface, tone.surface_hover, hv))
                .border_1()
                .border_color(mix(tone.edge, tone.accent.opacity(0.5), hv))
                .child(div().text_size(px(12.5 * k)).text_color(tone.soft).child(name))
                .child(div().w(px(1.)).h(px(12. * k)).bg(tone.hair))
                .child(div().text_size(px(13. * k)).font_weight(FontWeight::MEDIUM).text_color(tone.ink).child(value));
            chips = chips.child(self.clicky(el, key, true, move |this, _, cx| this.jump(page, cx), cx));
        }
        let mut blocks = vec![chips.into_any_element()];

        if seen(Scene::Local) {
            let scan = &m.live["scanProgress"];
            let tracks = m.live["tracks"].as_u64().unwrap_or(0);
            let busy = scan.is_object();
            let status = if busy {
                let (cur, total) = (scan["current"].as_u64().unwrap_or(0), scan["total"].as_u64().unwrap_or(0));
                if total == 0 {
                    l(locale, "正在查找音乐文件，可以先去听歌了。", "Still finding music files. Feel free to start listening.").to_string()
                } else if locale.is_en() {
                    format!("Sorting out your library · {cur} / {total}. Feel free to start listening.")
                } else {
                    format!("正在整理曲库 · {cur} / {total}，可以先去听歌了。")
                }
            } else if tracks > 0 {
                if locale.is_en() { format!("{tracks} tracks are ready for you.") } else { format!("{tracks} 首歌已经准备好了。") }
            } else {
                String::new()
            };
            if !status.is_empty() {
                let accent = tone.accent;
                blocks.push(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10. * k))
                        .child(div().w(px(14. * k)).h(px(12. * k)).child(living(move |w, b| {
                            if busy {
                                art::paint_busy(w, b, clock, accent)
                            } else {
                                let c = b.center();
                                super::cards::disc(w, c.x.as_f32(), c.y.as_f32(), 3.5 * k, accent);
                            }
                        })))
                        .child(text(look, 13., tone.soft, status))
                        .into_any_element(),
                );
            }
        }

        let lyrics = self.switch_row(
            look,
            "lyrics",
            l(locale, "桌面歌词", "Desktop lyrics"),
            l(locale, "让正在播放的歌词浮在桌面上，现在就能看看效果。", "Float the current lyrics on your desktop. Try it now."),
            m.live["lyrics"] == true,
            Action::Lyrics,
            cx,
        );
        blocks.push(div().w(px((420. * k).min(look.width))).child(kit::panel(look, vec![lyrics])).into_any_element());
        blocks
    }
}
