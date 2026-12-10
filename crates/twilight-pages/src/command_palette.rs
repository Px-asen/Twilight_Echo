//! Native CommandPalette model and source-aligned command list.
use crate::dialogs::{DialogsAction, DialogsActions};
use gpui::{
    AnyElement, App, FontWeight, MouseButton, UniformListScrollHandle, Window, div, prelude::*, px,
    rgba,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use twilight_core::{
    AppLocale, CommandPaletteContext, NavigationPageDefinition,
    navigation::builtin_settings_search_index_for, twilight_db::library::TrackRecord,
};
use twilight_ui::{
    ActiveLocaleState, ActiveThemeState, SearchField, UiLocale, VirtualTable, l,
    workspaces::{SettingsSectionKey, settings_workspace::DEFAULT_SETTINGS_SEARCH_ITEMS},
};

struct PressMotion {
    pressed: bool,
    opacity: twilight_shell::control_transition::Tween<f32>,
}

fn press_feedback(
    element: gpui::Stateful<gpui::Div>,
    id: &str,
    disabled: Option<f32>,
    tier: u32,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    use twilight_shell::control_transition::{Timing, Tween};
    let now = std::time::Instant::now();
    let motion = window.use_keyed_state(format!("cmd-press-{id}"), cx, |_, _| PressMotion {
        pressed: false,
        opacity: Tween::new(disabled.unwrap_or(1.), now),
    });
    let timing = Timing {
        duration: match tier { 0 => 0., 120 => 0.12, _ => 0.16 },
        delay: 0.,
        curve: twilight_ui::CubicBezier { x1: 0.22, y1: 1., x2: 0.36, y2: 1. },
    };
    let (alpha, moving, pressed) = motion.update(cx, |state, _| {
        if disabled.is_some() { state.pressed = false; }
        let target = disabled.unwrap_or(if state.pressed { 0.8 } else { 1. });
        let (alpha, moving) = state.opacity.sample(target, timing, now, |a,b,t| a+(b-a)*t);
        (alpha, moving, state.pressed)
    });
    if moving { window.request_animation_frame(); }
    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
        cx.global_mut::<twilight_ui::audit::NativeUiAudit>().values.insert(
            format!("cmd-press-{id}"),
            serde_json::json!({"opacity":alpha,"pressed":pressed,"moving":moving,"duration":timing.duration}).to_string(),
        );
    }
    let down=motion.clone();let up=motion.clone();let outside=motion.clone();let key_down=motion.clone();
    element.opacity(alpha).when(disabled.is_none(), |element| element
        .on_mouse_down(MouseButton::Left, move |_,w,cx| {
            down.update(cx,|s,cx|{s.pressed=true;cx.notify()});w.refresh();
        })
        // Clear during capture, before an activated row can stop propagation.
        .capture_any_mouse_up(move |e,w,cx| {
            if e.button==MouseButton::Left {up.update(cx,|s,cx|{s.pressed=false;cx.notify()});w.refresh();}
        })
        .on_mouse_up_out(MouseButton::Left,move |_,w,cx| {
            outside.update(cx,|s,cx|{s.pressed=false;cx.notify()});w.refresh();
        })
        .capture_key_down(move |e,w,cx| {
            if matches!(e.keystroke.key.as_str(),"space"|"enter") {
                key_down.update(cx,|s,cx|{s.pressed=true;cx.notify()});w.refresh();
            }
        })
        .capture_key_up(move |e,w,cx| {
            if matches!(e.keystroke.key.as_str(),"space"|"enter") {
                motion.update(cx,|s,cx|{s.pressed=false;cx.notify()});w.refresh();
            }
        }))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Zones,
    NowPlaying,
    TogglePlay,
    Equalizer,
    UndoQueue,
    Sessions,
    SaveSession,
    History,
    ClearQueue,
    Dsp,
    Lyrics,
    Settings {
        section: SettingsSectionKey,
        anchor: Option<String>,
    },
    Track(Box<TrackRecord>),
    Song(String),
    Playlist(String),
    Page(String),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub description: String,
    pub terms: String,
    pub group: String,
    pub disabled: Option<String>,
    pub target: Target,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub rows: Vec<Row>,
    pub media: Vec<Row>,
    #[serde(default)]
    pub local_playlists: Vec<Row>,
    pub navigation: Vec<Row>,
    pub selected: usize,
    pub offset: usize,
    pub has_more: bool,
    #[serde(default)]
    pub media_has_more: bool,
    pub loading: bool,
    pub busy: bool,
    #[serde(default)]
    pub composing: bool,
    pub error: Option<String>,
    pub provider_errors: Vec<String>,
    pub failed: Option<String>,
    pub request: u64,
    pub focus_revision: u64,
}
pub fn normalized(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}
fn locale_from_ctx(ctx: &CommandPaletteContext) -> UiLocale {
    match ctx.translator.map(|t| t.locale) {
        Some(AppLocale::EnUs) => UiLocale::EnUs,
        _ => UiLocale::ZhCn,
    }
}

fn en_settings_index() -> &'static HashMap<String, (String, String)> {
    static MAP: OnceLock<HashMap<String, (String, String)>> = OnceLock::new();
    MAP.get_or_init(|| {
        builtin_settings_search_index_for(AppLocale::EnUs)
            .into_iter()
            .map(|e| (e.id, (e.title, e.terms)))
            .collect()
    })
}

fn en_setting_title_fallback(id: &str, zh_title: &str) -> String {
    if let Some((title, _)) = en_settings_index().get(id) {
        return title.clone();
    }
    match id {
        "autoMixStemMode" => "Stem enhancement".into(),
        "autoMixStemDevice" => "Stem compute device".into(),
        "autoMixStemCacheMiB" => "Stem cache capacity".into(),
        _ => zh_title.to_owned(),
    }
}

pub fn actions(ctx: &CommandPaletteContext) -> Vec<Row> {
    actions_for(ctx, locale_from_ctx(ctx))
}

pub fn actions_for(ctx: &CommandPaletteContext, locale: UiLocale) -> Vec<Row> {
    let playback_reason = if !ctx.has_current_track {
        Some(l(locale, "当前没有歌曲", "No track currently playing").into())
    } else if ctx.loading {
        Some(l(locale, "正在加载歌曲", "Loading track").into())
    } else {
        None
    };
    let no_queue = (ctx.queue_len == 0).then(|| l(locale, "队列为空", "Queue is empty").into());
    let group_op = l(locale, "操作", "Commands");
    let group_set = l(locale, "设置", "Settings");
    let mut rows = Vec::new();
    let mut add = |id: &str,
                   title: &str,
                   description: String,
                   terms: &str,
                   disabled: Option<String>,
                   target: Target| {
        rows.push(Row {
            id: id.into(),
            title: title.into(),
            description,
            terms: terms.into(),
            group: group_op.into(),
            disabled,
            target,
        })
    };
    add(
        "page:zones",
        l(locale, "打开声区", "Open Zones"),
        l(
            locale,
            "多个声区的播放、同步组与输出桥",
            "Multi-zone playback, sync groups, and output bridges",
        )
        .into(),
        "声区 zones 播放 同步组 输出桥 open zones sync groups bridges",
        None,
        Target::Zones,
    );
    add(
        "now-playing",
        l(locale, "定位正在播放", "Go to Now Playing"),
        ctx.current_track_title
            .clone()
            .unwrap_or_else(|| l(locale, "打开播放页", "Open Now Playing view").into()),
        "now playing 当前 歌曲",
        (!ctx.has_current_track)
            .then(|| l(locale, "当前没有歌曲", "No track currently playing").into()),
        Target::NowPlaying,
    );
    add(
        "play-pause",
        if ctx.playing {
            l(locale, "暂停播放", "Pause Playback")
        } else {
            l(locale, "继续播放", "Resume Playback")
        },
        l(locale, "控制当前歌曲", "Control current track").into(),
        "play pause 播放 暂停 resume",
        playback_reason,
        Target::TogglePlay,
    );
    add(
        "equalizer",
        l(locale, "打开均衡器", "Open Equalizer"),
        l(locale, "EQ 与耳机补偿", "EQ and headphone compensation").into(),
        "eq equalizer 均衡器 音效",
        None,
        Target::Equalizer,
    );
    add(
        "undo-queue",
        l(locale, "撤销队列操作", "Undo Queue Action"),
        ctx.undo_label
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| l(locale, "暂无可撤销操作", "Nothing to undo").into()),
        "undo queue 撤销 删除 排序 清空",
        (!ctx.can_undo_queue).then(|| l(locale, "暂无可撤销操作", "Nothing to undo").into()),
        Target::UndoQueue,
    );
    add(
        "save-queue-session",
        l(locale, "保存当前队列为会话", "Save Queue as Session"),
        if locale.is_en() {
            format!(
                "Current queue: {} {}",
                ctx.queue_len,
                if ctx.queue_len == 1 { "track" } else { "tracks" }
            )
        } else {
            format!("当前队列 {} 首", ctx.queue_len)
        },
        "save session 保存 队列 会话",
        no_queue.clone(),
        Target::SaveSession,
    );
    add(
        "queue-sessions",
        l(locale, "管理队列会话", "Manage Queue Sessions"),
        l(
            locale,
            "恢复、覆盖、重命名或删除已保存的会话",
            "Restore, overwrite, rename, or delete saved sessions",
        )
        .into(),
        "session restore queue 会话 队列 恢复",
        None,
        Target::Sessions,
    );
    add(
        "playback-order",
        l(locale, "查看实际播放顺序", "View Play History"),
        l(
            locale,
            "最近 200 次实际开始的播放",
            "Last 200 actual playback starts",
        )
        .into(),
        "history order 历史 实际 播放 顺序",
        None,
        Target::History,
    );
    add(
        "clear-queue",
        l(locale, "清空播放队列", "Clear Play Queue"),
        l(
            locale,
            "停止播放并清空队列，可撤销",
            "Stop playback and clear the queue (undoable)",
        )
        .into(),
        "clear queue 清空 队列",
        no_queue,
        Target::ClearQueue,
    );
    add(
        "dsp",
        l(locale, "打开 DSP 工作台", "Open DSP Workbench"),
        l(
            locale,
            "总览、均衡器、效果链、输出与资料库",
            "Overview, equalizer, effects chain, output, and library",
        )
        .into(),
        "dsp workbench dsp rack 音效 工作台 机架 场景 均衡器 效果链 输出 缓冲 资料 资料库 插件 监测 总览",
        None,
        Target::Dsp,
    );
    add(
        "lyrics",
        l(locale, "显示桌面歌词", "Show Desktop Lyrics"),
        if ctx.lyrics_visible {
            l(locale, "桌面歌词已显示", "Desktop lyrics already visible")
        } else {
            l(
                locale,
                "在桌面显示当前歌曲的歌词",
                "Show lyrics for the current track on desktop",
            )
        }
        .into(),
        "desktop lyrics 歌词 桌面",
        ctx.lyrics_visible
            .then(|| l(locale, "桌面歌词已显示", "Desktop lyrics already visible").into()),
        Target::Lyrics,
    );
    add(
        "settings",
        l(locale, "进入设置", "Open Settings"),
        l(
            locale,
            "应用偏好与音乐库设置",
            "App preferences and library settings",
        )
        .into(),
        "settings 偏好 配置",
        None,
        Target::Settings {
            section: SettingsSectionKey::Overview,
            anchor: None,
        },
    );
    add(
        "device-profiles",
        l(locale, "管理设备档案", "Manage Device Profiles"),
        l(
            locale,
            "查看与选择设备、输出策略和 DSP",
            "View and select devices, output policies, and DSP",
        )
        .into(),
        "device profile dac 耳机 输出 声卡 档案",
        None,
        Target::Settings {
            section: SettingsSectionKey::Playback,
            anchor: Some("device-profiles".into()),
        },
    );
    let en_map = en_settings_index();
    rows.extend(
        DEFAULT_SETTINGS_SEARCH_ITEMS
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let (title, terms) = if locale.is_en() {
                    let en_title = en_setting_title_fallback(item.id, item.title);
                    let extra_terms = en_map
                        .get(item.id)
                        .map(|(_, t)| t.as_str())
                        .unwrap_or(item.keywords);
                    (
                        en_title.clone(),
                        format!("{en_title} {} {extra_terms}", item.keywords),
                    )
                } else {
                    (item.title.into(), item.keywords.into())
                };
                Row {
                    id: format!("setting:{i}"),
                    title,
                    description: l(locale, "定位设置项", "Jump to setting").into(),
                    terms,
                    group: group_set.into(),
                    disabled: None,
                    target: Target::Settings {
                        section: item.section,
                        anchor: Some(item.id.into()),
                    },
                }
            }),
    );
    rows
}
pub fn rebuild(model: &mut Model, ctx: &CommandPaletteContext, query: &str) {
    rebuild_for(model, ctx, query, locale_from_ctx(ctx));
}
pub fn rebuild_for(
    model: &mut Model,
    ctx: &CommandPaletteContext,
    query: &str,
    locale: UiLocale,
) {
    let previous = model.rows.get(model.selected).map(|row| row.id.clone());
    let q = normalized(query.trim_start().strip_prefix('>').unwrap_or(query));
    let is_op = |g: &str| matches!(g, "操作" | "Commands");
    let is_set = |g: &str| matches!(g, "设置" | "Settings");
    let filtered = actions_for(ctx, locale)
        .into_iter()
        .chain(model.navigation.iter().cloned())
        .filter(|row| {
            if q.is_empty() {
                is_op(&row.group)
            } else {
                normalized(&format!("{}\0{}", row.title, row.terms)).contains(&q)
            }
        })
        .collect::<Vec<_>>();
    model.rows = filtered.iter().filter(|r| is_op(&r.group)).cloned().collect();
    model.has_more = false;
    if !query.trim_start().starts_with('>') {
        model.rows.extend(model.media.clone());
        let playlist_query = normalized(query);
        let playlists = model.local_playlists.iter()
            .filter(|row| !playlist_query.is_empty() && normalized(&row.title).contains(&playlist_query))
            .collect::<Vec<_>>();
        model.has_more = model.media_has_more || playlists.len() > model.offset + 20;
        model.rows.extend(playlists.into_iter().skip(model.offset).take(20).cloned());
    }
    model
        .rows
        .extend(filtered.into_iter().filter(|r| is_set(&r.group)));
    model.selected = previous
        .and_then(|id| {
            model
                .rows
                .iter()
                .position(|r| r.id == id && r.disabled.is_none())
        })
        .unwrap_or_else(|| {
            model
                .rows
                .iter()
                .position(|r| r.disabled.is_none())
                .unwrap_or(0)
        });
}

pub fn navigation_actions(pages: &[NavigationPageDefinition]) -> Vec<Row> {
    navigation_actions_for(pages, UiLocale::ZhCn)
}

pub fn navigation_actions_for(
    pages: &[NavigationPageDefinition],
    locale: UiLocale,
) -> Vec<Row> {
    pages
        .iter()
        .map(|page| Row {
            id: format!("page:{}", page.id),
            title: if locale.is_en() {
                format!("Open {}", page.title)
            } else {
                format!("打开{}", page.title)
            },
            description: page
                .unavailable_reason
                .clone()
                .unwrap_or_else(|| page.description.clone()),
            terms: format!("{} {}", page.title, page.description),
            group: l(locale, "操作", "Commands").into(),
            disabled: None,
            target: Target::Page(page.id.clone()),
        })
        .collect()
}

fn button(
    id: &'static str,
    label: &'static str,
    disabled: bool,
    action: DialogsAction,
    actions: &DialogsActions,
    focus: &gpui::FocusHandle,
    tier: u32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let dispatch = actions.clone();
    let border = window.scale_factor().floor() / window.scale_factor();
    press_feedback(div()
        .on_children_prepainted(move |bounds, _, cx| {
            twilight_ui::audit::record(id.into(), bounds, cx)
        })
        .id(id)
        .role(gpui::Role::Button)
        .track_focus(&focus.clone().tab_index(0).tab_stop(!disabled))
        .tab_stop(!disabled)
        .when(focus.is_focused(window) && window.last_input_was_keyboard(), |s| {
            s.relative().child(div().absolute().inset(px(-4.)).rounded(px(10.))
                .border_2().border_color(p.primary))
        })
        .px(px(8.))
        .py(px(4.))
        .rounded(px(6.))
        .border(px(border))
        .border_color(p.card_border)
        .text_size(px(12.))
        .font_weight(FontWeight::NORMAL)
        .line_height(gpui::relative(1.65))
        .when(!disabled, |s| {
            s.cursor_pointer()
                .on_click(move |_, _, _| dispatch.dispatch(&action))
        })
        .child(label), id, disabled.then_some(0.4), tier, window, cx)
        .into_any_element()
}
pub fn move_selection(model: &mut Model, delta: isize) {
    let count = model.rows.len();
    if count == 0 {
        return;
    }
    for _ in 0..count {
        model.selected = (model.selected as isize + delta).rem_euclid(count as isize) as usize;
        if model.rows[model.selected].disabled.is_none() {
            break;
        }
    }
}

pub fn render(
    model: &Model,
    query: &str,
    actions: &DialogsActions,
    scroll: UniformListScrollHandle,
    opening: bool,
    motion_tier: u32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let locale = ActiveLocaleState::current(cx);
    let p = cx.global::<ActiveThemeState>().palette.clone();
    let focus_state = window.use_keyed_state("command-palette-input-focus", cx, |window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        (focus, model.focus_revision)
    });
    let (focus, revision) = focus_state.read(cx).clone();
    let press = window.use_keyed_state("command-palette-pointer-focus", cx, |_, _| {
        (None::<gpui::FocusHandle>, false)
    });
    let handles = window.use_keyed_state("command-palette-buttons", cx, |_,cx| std::array::from_fn::<_,4,_>(|_|cx.focus_handle())).read(cx).clone();
    let [close, retry, previous, next] = &handles;
    if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
        let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
        audit.values.insert("command-palette-focus".into(),serde_json::json!({
            "input":focus.is_focused(window),"close":close.is_focused(window),
            "retry":retry.is_focused(window),"previous":previous.is_focused(window),"next":next.is_focused(window)
        }).to_string());
    }
    let mut stops = vec![close.clone()];
    if !model.busy { stops.push(focus.clone()); }
    if !model.busy && !model.loading {
        if model.error.is_some() { stops.push(retry.clone()); }
        if model.offset > 0 { stops.push(previous.clone()); }
        if model.has_more { stops.push(next.clone()); }
    }
    let key_dismiss=actions.clone();
    let edit_focus=focus.clone();
    if opening || revision != model.focus_revision {
        window.focus(&focus, cx);
        focus_state.update(cx, |state, _| state.1 = model.focus_revision);
    }
    let dismiss = actions.clone();
    let edit = actions.clone();
    let keys = actions.clone();
    let enter = actions.clone();
    let escape = actions.clone();
    let composition = actions.clone();
    let press_start = press.clone();
    let press_end = press.clone();
    let press_out = press.clone();
    let dismiss_out = actions.clone();
    let mut body = div()
        .flex()
        .flex_col()
        .w(px(680.))
        .max_w(px((window.viewport_size().width.as_f32() - 32.).max(200.)))
        .max_h(px((window.viewport_size().height.as_f32() - 64.).max(200.)))
        .pt(px(16.))
        .rounded(px(16.))
        .bg(p.card_bg)
        .border(px(window.scale_factor().floor() / window.scale_factor()))
        .border_color(p.card_border)
        .text_color(p.fg)
        .text_size(px(14.))
        .font_weight(FontWeight::NORMAL)
        .line_height(gpui::relative(1.65))
        .shadow(vec![gpui::BoxShadow {
            color: rgba(0x00000033).into(),
            offset: gpui::point(px(0.), px(18.)),
            blur_radius: px(70.),
            spread_radius: px(0.),
            inset: false,
        }])
        .overflow_hidden()
        .occlude().id("command-palette-panel").role(gpui::Role::Dialog)
        .capture_any_mouse_down(move |event, w, cx| {
            if event.button == MouseButton::Left {
                let focused = w.focused(cx);
                press_start.update(cx, |state, _| *state = (focused, true));
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            press_end.update(cx, |state, _| state.1 = false);
        })
        .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
            if press_out.read(cx).1 {
                press_out.update(cx, |state, _| state.1 = false);
                dismiss_out.dispatch(&DialogsAction::DismissModal);
            }
        })
        .capture_key_down(move |e,w,cx| {
            let key=e.keystroke.key.as_str();
            if key=="tab" {
                let backwards=e.keystroke.modifiers.shift;
                let i=stops.iter().position(|f|f.is_focused(w));
                let next=i.map(|i|if backwards {(i+stops.len()-1)%stops.len()} else {(i+1)%stops.len()})
                    .unwrap_or(if backwards{stops.len()-1}else{0});
                w.focus(&stops[next],cx);w.prevent_default();cx.stop_propagation();
            } else if key=="escape" && !edit_focus.is_focused(w) {
                key_dismiss.dispatch(&DialogsAction::DismissModal);w.prevent_default();cx.stop_propagation();
            }
        })
        .on_click(|_,_,cx|cx.stop_propagation())
        .child(
            div()
                .px(px(20.))
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(gpui::relative(1.18))
                        .child(l(locale, "命令面板", "Command Palette")),
                )
                .child(button(
                    "cmd-esc-btn",
                    "Esc",
                    false,
                    DialogsAction::DismissModal,
                    actions,
                    close,
                    motion_tier,
                    window,
                    cx,
                )),
        )
        .child(
            div().mx(px(20.)).mt(px(16.)).child(
                SearchField::new("cmd-search", query.to_string())
                    .palette_style()
                    .placeholder(l(
                        locale,
                        "歌曲、歌单、操作或设置…",
                        "Songs, playlists, actions, or settings…",
                    ))
                    .track_focus(focus)
                    .disabled(model.busy)
                    .on_change(move |q, _, _| edit.dispatch(&DialogsAction::SetCommandQuery(q)))
                    .on_composition(move |event, _, _| {
                        use twilight_ui::settings_text_input::CompositionEvent;
                        composition.dispatch(&match event {
                            CompositionEvent::Started => DialogsAction::CommandCompositionStarted,
                            CompositionEvent::Updated(text) => DialogsAction::CommandCompositionUpdated(text),
                            CompositionEvent::Ended(text) => DialogsAction::CommandCompositionEnded(text),
                        });
                    })
                    .on_navigation_key(move |key, _, _| {
                        keys.dispatch(&DialogsAction::CommandKey(key.into()))
                    })
                    .on_submit(move |_, _, cx| {
                        if cx.try_global::<twilight_ui::audit::NativeUiAudit>().is_some() {
                            let audit = cx.global_mut::<twilight_ui::audit::NativeUiAudit>();
                            let count = audit.values.get("command-palette-submit-count")
                                .and_then(|count|count.parse::<u64>().ok()).unwrap_or(0);
                            audit.values.insert("command-palette-submit-count".into(),(count+1).to_string());
                        }
                        enter.dispatch(&DialogsAction::CommandKey("enter".into()))
                    })
                    .on_cancel(move |_, _| escape.dispatch(&DialogsAction::DismissModal)),
            ),
        )
        .child(
            div()
                .mx(px(20.))
                .my(px(10.))
                .text_size(px(12.))
                .line_height(gpui::relative(1.5))
                .text_color(p.fg_muted)
                .child(l(
                    locale,
                    "↑ ↓ 选择 · Enter 执行／播放 · 输入 > 只查找操作与设置",
                    "↑ ↓ Select · Enter Run / Play · Type > for actions and settings",
                )),
        );
    if let Some(error) = &model.error {
        body = body.child(
            div()
                .mx(px(20.))
                .mb(px(10.))
                .text_color(p.danger)
                .child(error.clone())
                .child(button(
                    "cmd-retry",
                    l(locale, "重试", "Retry"),
                    model.busy || model.loading,
                    DialogsAction::CommandRetry,
                    actions,
                    retry,
                    motion_tier,
                    window,
                    cx,
                )),
        );
    }
    if model.loading || model.busy {
        body = body.child(
            div()
                .mx(px(20.))
                .text_size(px(12.))
                .text_color(p.fg_muted)
                .child(if model.busy {
                    l(locale, "正在执行…", "Running…")
                } else {
                    l(locale, "正在搜索…", "Searching…")
                }),
        );
    }
    if !model.provider_errors.is_empty() {
        body = body.child(
            div()
                .mx(px(20.))
                .my(px(10.))
                .text_size(px(12.))
                .line_height(gpui::relative(1.5))
                .text_color(p.danger)
                .child(if locale.is_en() {
                    format!(
                        "Some sources are unavailable: {}. Other results remain usable.",
                        model.provider_errors.join(", ")
                    )
                } else {
                    format!(
                        "部分音源不可用：{}。其余结果仍可使用。",
                        model.provider_errors.join("、")
                    )
                }),
        );
    }
    let rows = model.rows.clone();
    let selected = model.selected;
    let busy = model.busy;
    let dispatch = actions.clone();
    let height = 420_f32.min(window.viewport_size().height.as_f32() * 0.5);
    if rows.is_empty() {
        body = body.child(
            div()
                .h(px(height))
                .px(px(20.)).pt(px(24.)).text_center()
                .text_size(px(13.))
                .text_color(p.fg_muted)
                .when(!model.loading, |s| s.child(if model.composing {
                    l(locale, "正在输入…", "Typing…")
                } else {
                    l(locale,
                        "没有匹配的结果，试试歌曲名、歌单名或设置关键词。",
                        "No matching results. Try a song title, playlist name, or settings keyword.")
                })),
        );
    } else {
        body = body.child(
            div().px(px(8.)).h(px(height)).child(
                VirtualTable::new("command-results", rows.len(), move |range, window, cx| {
                    range
                        .map(|index| {
                            let row = &rows[index];
                            let fire = dispatch.clone();
                            let hover = dispatch.clone();
                            let retained_focus = press.clone();
                            let id = row.id.clone();
                            let audit = format!("cmd-hit-{}", row.id);
                            let disabled = busy || row.disabled.is_some();
                            let group_label = if locale.is_en() {
                                match row.group.as_str() {
                                    "操作" => "Commands",
                                    "设置" => "Settings",
                                    "歌曲" => "Tracks",
                                    "歌单" => "Playlists",
                                    other => other,
                                }
                            } else {
                                row.group.as_str()
                            };
                            press_feedback(div()
                                .on_children_prepainted({
                                    let audit = audit.clone();
                                    move |bounds, _, cx| {
                                        twilight_ui::audit::record(audit.clone(), bounds, cx)
                                    }
                                })
                                .id(audit.clone())
                                .h(px(64.))
                                .w_full()
                                .px(px(10.))
                                .py(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .rounded(p.control_radius_sm)
                                .bg(if selected == index {
                                    p.primary.opacity(0.12)
                                } else {
                                    rgba(0x00000000).into()
                                })
                                .when(!disabled, |s| s.cursor_pointer())
                                .on_mouse_move(move |_, _, _| {
                                    hover.dispatch(&DialogsAction::CommandHover(index))
                                })
                                .role(gpui::Role::ListBoxOption)
                                .on_mouse_down(MouseButton::Left, move |_,w,cx| {
                                    // The editor's outside handler runs during capture.
                                    // Restore the pre-press focus, matching pointerdown.prevent.
                                    if let Some(focus) = retained_focus.read(cx).0.clone() {
                                        w.focus(&focus,cx);
                                    }
                                    w.prevent_default();
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if !disabled {
                                        fire.dispatch(&DialogsAction::ExecuteCommand(id.clone()));
                                    }
                                })
                                .child(
                                    div()
                                        .w(px(if locale.is_en() { 58. } else { 32. }))
                                        .flex_shrink_0()
                                        .text_size(px(11.))
                                        .text_color(p.fg_muted)
                                        .child(group_label.to_owned()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.))
                                        .child(
                                            div()
                                                .text_ellipsis()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(row.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_ellipsis()
                                                .text_size(px(12.))
                                                .text_color(p.fg_muted)
                                                .child(
                                                    row.disabled
                                                        .clone()
                                                        .unwrap_or_else(|| row.description.clone()),
                                                ),
                                        ),
                                )
                                .when(selected == index && !disabled, |s| s.child("↵")),
                                &audit, disabled.then_some(0.55), motion_tier, window, cx)
                                .into_any_element()
                        })
                        .collect()
                })
                .scroll_handle(scroll),
            ),
        );
    }
    body = body.child(
        div()
            .px(px(20.))
            .py(px(12.))
            .flex()
            .justify_between()
            .items_center()
            .text_size(px(11.))
            .text_color(p.fg_muted)
            .border_t(px(window.scale_factor().floor() / window.scale_factor()))
            .border_color(p.card_border)
            .child(if model.offset == 0 {
                l(
                    locale,
                    "歌曲与歌单按来源分页",
                    "Songs and playlists are paged by source",
                )
                .into()
            } else if locale.is_en() {
                format!("Page {}", model.offset / 20 + 1)
            } else {
                format!("第 {} 页", model.offset / 20 + 1)
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button(
                        "cmd-previous",
                        l(locale, "上一页", "Previous"),
                        model.offset == 0 || model.busy || model.loading,
                        DialogsAction::CommandPage(-1),
                        actions,
                        previous,
                        motion_tier,
                        window,
                        cx,
                    ))
                    .child(button(
                        "cmd-next",
                        l(locale, "下一页", "Next"),
                        !model.has_more || model.busy || model.loading,
                        DialogsAction::CommandPage(1),
                        actions,
                        next,
                        motion_tier,
                        window,
                        cx,
                    )),
            ),
    );
    div()
        .absolute()
        .inset_0()
        .bg(rgba(0x00000066))
        .flex()
        .justify_center()
        .items_start()
        .pt(px((window.viewport_size().height.as_f32() * 0.12).min(100.)))
        .id("command-palette-backdrop")
        .on_click(move |event, _, _| {
            if !matches!(event,gpui::ClickEvent::Keyboard(_)) {dismiss.dispatch(&DialogsAction::DismissModal)}
        })
        .child(body)
        .into_any_element()
}
