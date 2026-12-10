//! The isolated WorkshopPreviewScene specimens: no provider, account or playback commands.
//! Values and conditional branches follow workshopPreviewData.ts and WorkshopPreviewScene.vue.
use super::*;
use gpui::{prelude::*, *};

fn track(index: usize) -> (&'static str, &'static str, &'static str, String) {
    let seconds = 180 + index * 3;
    (
        ["夜空中的旋律", "初夏的风", "Twilight Echo", "遥远的星光"][index % 4],
        ["示例歌手", "Hatsune Miku"][index % 2],
        ["青色回忆", "星海"][index % 2],
        format!("{}:{:02}", seconds / 60, seconds % 60),
    )
}
pub(crate) fn render(
    surface: WorkshopSurface,
    state: WorkshopPreviewState,
    theme: &ActiveThemeState,
    width: f32,
) -> AnyElement {
    let empty = state == WorkshopPreviewState::Empty;
    let content = if surface == WorkshopSurface::StreamingHome {
        shared_home(empty, state == WorkshopPreviewState::Loading, theme, width)
    } else {
        library(
            empty,
            state == WorkshopPreviewState::Loading,
            state == WorkshopPreviewState::Selected,
            theme,
            width,
        )
    };
    let key = format!(
        "appearance-workshop-{}-{}",
        surface.as_str(),
        state.as_str()
    );
    div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(key.clone(), bounds, cx)
        })
        .id("workshop-streaming-scene")
        .relative()
        .size_full()
        .overflow_y_scroll()
        .pr(px(if empty { 0. } else { 10. }))
        .pt(px(44.))
        .pb(px(28.))
        .child(content)
        .into_any_element()
}

fn shared_home(empty: bool, loading: bool, theme: &ActiveThemeState, width: f32) -> Div {
    use crate::streaming_components::{
        Document,
        home::{Home, Section, Track},
    };
    let tracks = (0..6)
        .map(|i| {
            let (title, artist, album, _) = track(i);
            Track {
                id: format!("workshop-preview:{i}"),
                title: title.into(),
                artist: artist.into(),
                album: album.into(),
                duration: (180 + i * 3) as f64,
                cover: None,
            }
        })
        .collect();
    let sections = if empty {
        vec![]
    } else {
        vec![Section {
            title: "每日推荐".into(),
            tracks,
            ..Default::default()
        }]
    };
    div().w_full().child(Document {
        fill: false,
        has_player: false,
        theme: theme.clone(),
        child: Home {
            label: "主题预览".into(),
            accent: String::new(),
            logged_in: true,
            locked: false,
            loading,
            error: String::new(),
            sections,
            playlists: vec![],
            current: None,
            supports_discovery: false,
            width: (width - if empty { 0. } else { 10. }).max(200.),
            dark: theme.tone == ThemeTone::Dark,
            on_action: None,
            rankings: None,
        }
        .into_any_element(),
    })
}

fn library(
    empty: bool,
    loading: bool,
    selected: bool,
    theme: &ActiveThemeState,
    width: f32,
) -> Div {
    use crate::streaming_components::{Document, css, detail as d, toolbar::Toolbar};
    let dark = theme.tone == ThemeTone::Dark;
    let count = if empty { 0 } else { 48 };
    let actions = vec![
        d::button(
            "workshop-detail-play",
            &["stage-btn", "stage-btn-primary"],
            "播放全部",
            "play",
            empty || loading,
            None,
        ),
        d::button(
            "workshop-detail-shuffle",
            &["stage-btn", "stage-btn-ghost"],
            "随机",
            "arrow-right-arrow-left",
            empty || loading,
            None,
        ),
    ];
    let mut root = d::column()
        .w_full()
        .child(d::Hero {
            kind: "playlist".into(),
            title: "主题预览歌单".into(),
            explicit: false,
            count_label: "48 首".into(),
            count,
            duration: if empty {
                0.
            } else {
                (0..48).map(|i| 180. + i as f64 * 3.).sum()
            },
            description: String::new(),
            intro: String::new(),
            cover: None,
            glyph: "list".into(),
            dark,
            viewport: width,
            actions,
        })
        .child(Toolbar {
            id: "workshop-detail".into(),
            query: String::new(),
            sort: "default",
            descending: false,
            count,
            total: count,
            refreshing: false,
            on_change: None,
        });
    if empty {
        root = root.child(d::empty(false, "playlist"));
    } else {
        let mut rows = d::column();
        for i in 0..48 {
            let (title, artist, album, _) = track(i);
            let heart = css::control(
                div()
                    .id(SharedString::from(format!("workshop-detail-heart-{i}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(d::icon("heart", &[])),
                css::semantic(css::DETAIL, "button", &["row-like"]),
                None,
            )
            .into_any_element();
            rows = rows.child(d::TrackRow {
                element: div().id(SharedString::from(format!("workshop-detail-row-{i}"))),
                focus: None,
                index: i,
                id: format!("workshop-preview:{i}"),
                title: title.into(),
                artists: vec![(artist.into(), None)],
                album: album.into(),
                duration: (180 + i * 3) as f64,
                cover: None,
                current: false,
                selected: selected && i == 1,
                part: None,
                previous_is_part: false,
                viewport: width,
                dark,
                no_like: false,
                inert: true,
                animate: false,
                play: None,
                open_title: None,
                open_album: None,
                heart: Some(heart),
            });
        }
        root = root.child(d::surface(
            d::column()
                .child(d::heading(width, false))
                .child(d::surface(rows, "ul", &["stage-rows"])),
            "div",
            &["stage-list"],
        ));
    }
    div().w_full().child(Document {
        fill: false,
        has_player: false,
        theme: theme.clone(),
        child: d::root(root, "playlist").into_any_element(),
    })
}
