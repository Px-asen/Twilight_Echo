use super::*;
use chrono::{Local, TimeZone};
use twilight_core::cloud_drive::{SelectedFile, Task};
use twilight_ui::{ActiveThemeState, BohrPalette, icons::prime_icon};
#[derive(Clone)]
enum Action {
    Open,
    Top,
    Locate,
    Refresh,
    Choose,
    More,
    SignIn,
    Play(usize),
    Download(usize),
    Upload(String),
    Remove(String),
    Cancel(String),
}
fn do_action(v: &mut CloudLibrary, a: Action, cx: &mut Context<CloudLibrary>) {
    match a {
        Action::Top => {
            v.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
            cx.notify()
        }
        Action::Locate => {
            v.locate_current(cx);
        }
        Action::Open => v.open(cx),
        Action::Refresh => v.load(false, cx),
        Action::Choose => v.choose(cx),
        Action::More => v.load(true, cx),
        Action::SignIn => (v.signal)(Signal::Login),
        Action::Play(i) => v.play(i, cx),
        Action::Download(i) => v.download(i, cx),
        Action::Upload(h) => v.upload(h, cx),
        Action::Remove(h) => {
            v.board.remove(&h);
            v.transfer = v.board.snapshot();
            cx.notify()
        }
        Action::Cancel(id) => {
            if !v.board.cancel(&id) {
                v.alert("传输任务已结束，无法取消".into(), cx)
            }
            cx.notify()
        }
    }
}
fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn label(s: impl Into<String>, n: f32, fg: Hsla, bold: bool) -> Div {
    div()
        .text_size(px(n))
        .text_color(fg)
        .min_w_0()
        .when(bold, |d| d.font_weight(FontWeight::BOLD))
        .child(s.into())
}
fn audit(id: &str, inner: impl IntoElement) -> Div {
    let id = id.to_owned();
    div()
        .on_children_prepainted(move |b, _, cx| twilight_ui::audit::record(id.clone(), b, cx))
        .child(inner)
}
fn human(n: Option<u64>) -> String {
    let Some(n) = n else {
        return "未知大小".into();
    };
    if n < 1024 {
        return format!("{n} B");
    }
    let mut f = n as f64 / 1024.;
    let mut u = "KB";
    for unit in ["MB", "GB", "TB"] {
        if f < 1024. {
            break;
        }
        f /= 1024.;
        u = unit
    }
    if f >= 100. {
        format!("{f:.0} {u}")
    } else {
        format!("{f:.1} {u}")
    }
}
fn desc(t: &Task) -> String {
    if let Some(e) = &t.error {
        return e.clone();
    }
    if let Some(p) = t.percent() {
        format!(
            "{} · {p}% · {} / {}",
            t.message,
            human(Some(t.bytes)),
            human(t.total)
        )
    } else {
        format!("{} · {}", t.message, human(Some(t.bytes)))
    }
}
fn bar(t: &Task, p: &BohrPalette) -> Div {
    div()
        .w_full()
        .h(px(3.))
        .bg(p.subtle_bg)
        .rounded_full()
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(t.percent().unwrap_or(12) as f32 / 100.))
                .bg(p.primary),
        )
}
#[allow(clippy::too_many_arguments)]
fn btn(
    id: &str,
    icon: &str,
    text: &str,
    hint: &str,
    primary: bool,
    enabled: bool,
    action: Action,
    p: &BohrPalette,
    cx: &mut Context<CloudLibrary>,
) -> Div {
    let fg = if primary {
        rgb(0x111111).into()
    } else if matches!(action, Action::Cancel(_)) {
        p.danger
    } else {
        p.neutral_700
    };
    let key = action.clone();
    let b = row()
        .id(SharedString::from(id.to_owned()))
        .role(Role::Button)
        .aria_label(hint.to_owned())
        .focusable()
        .tab_stop(enabled)
        .justify_center()
        .h(px(if text.is_empty() { 34. } else { 38. }))
        .px(px(if text.is_empty() { 9. } else { 14. }))
        .gap(px(7.))
        .rounded(px(if text.is_empty() { 8. } else { 32. }))
        .border_1()
        .border_color(if primary { p.primary } else { p.card_border })
        .bg(if primary { p.primary } else { p.subtle_bg })
        .when(id == "cloud-more", |b| {
            b.w_full().h(px(42.)).rounded(px(12.))
        })
        .text_color(fg)
        .when(enabled, |b| {
            b.cursor_pointer()
                .hover(|b| b.opacity(0.83))
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    do_action(v, action.clone(), cx)
                }))
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        do_action(v, key.clone(), cx)
                    }
                }))
        })
        .when(!enabled, |b| b.opacity(0.55))
        .when(!icon.is_empty(), |b| b.child(prime_icon(icon, px(14.), fg)))
        .when(!text.is_empty(), |b| b.child(label(text, 13., fg, true)));
    audit(id, b).when(id == "cloud-more", |d| d.w_full())
}
fn preferred<'a>(rows: &'a [Task], upload: bool, target: &str) -> Option<&'a Task> {
    let matches = |t: &&Task| t.upload == upload && t.target == target;
    rows.iter()
        .filter(matches)
        .find(|t| t.active())
        .or_else(|| rows.iter().rev().find(matches))
}
impl CloudLibrary {
    fn title(&self, p: &BohrPalette) -> Div {
        col()
            .w_full()
            .pt(px(13.))
            .child(
                row()
                    .w_full()
                    .h(px(76.))
                    .border_b_1()
                    .border_color(p.card_border)
                    .child(label("音乐云盘", 26., p.fg, true)),
            )
            .pb(px(14.))
    }
    fn outer(&self, p: &BohrPalette, small: bool) -> Div {
        col()
            .w_full()
            .px(px(if small { 18. } else { 28. }))
            .bg(p.glass_bg_strong)
            .border_x_1()
            .border_color(p.card_border)
    }
    fn state(
        &self,
        title: &str,
        sub: &str,
        icon: &str,
        action: Option<(&str, &str, Action)>,
        outer: bool,
        p: &BohrPalette,
        cx: &mut Context<Self>,
    ) -> Div {
        col()
            .w_full()
            .min_h(px(if outer { 260. } else { 220. }))
            .when(!outer, |d| d.mt(px(24.)))
            .justify_center()
            .items_center()
            .gap(px(10.))
            .rounded(px(if outer { 8. } else { 18. }))
            .border_1()
            .border_color(p.card_border)
            .when(outer, |d| d.bg(p.card_bg))
            .child(prime_icon(
                icon,
                px(if outer { 48. } else { 34. }),
                if icon == "exclamation-triangle" {
                    p.danger
                } else if outer {
                    rgb(0xcccccc).into()
                } else {
                    p.primary
                },
            ))
            .child(label(title, if outer { 18. } else { 16. }, p.fg, true))
            .child(label(sub, 13., p.fg_muted, false))
            .when_some(action, |d, (id, l, a)| {
                d.child(btn(
                    id,
                    if id == "cloud-login" { "user" } else { "" },
                    l,
                    l,
                    true,
                    true,
                    a,
                    p,
                    cx,
                ))
            })
    }
    fn heading(&self, p: &BohrPalette, small: bool, cx: &mut Context<Self>) -> Div {
        match &self.access {
            Some(Access::Disabled) => {
                return self.state(
                    "网易云音乐插件已停用",
                    "请在设置的插件页重新启用 NetEase Cloud Music。",
                    "ban",
                    None,
                    true,
                    p,
                    cx,
                );
            }
            Some(Access::Guest) => {
                return self.state(
                    "请先登录网易云音乐",
                    "登录后即可管理音乐云盘中的歌曲和传输任务",
                    "user",
                    Some(("cloud-login", "账号登录", Action::SignIn)),
                    true,
                    p,
                    cx,
                );
            }
            None if !self.error.is_empty() => {
                return self.state(
                    "云盘加载失败",
                    &self.error,
                    "exclamation-triangle",
                    Some(("cloud-retry", "重试", Action::Open)),
                    true,
                    p,
                    cx,
                );
            }
            None => {
                return self.state(
                    "正在加载云盘歌曲",
                    "正在从网易云音乐读取当前账号的云盘数据。",
                    "spinner",
                    None,
                    true,
                    p,
                    cx,
                );
            }
            _ => {}
        }
        let mut panel = self
            .outer(p, small)
            .rounded_t(px(24.))
            .border_t_1()
            .pt(px(if small { 18. } else { 28. }))
            .child(
                row()
                    .when(small, |r| r.flex_col().items_start())
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        col()
                            .gap(px(4.))
                            .child(label("网易云音乐", 12., p.primary, true))
                            .child(label("我的音乐云盘", 24., p.neutral_900, true).mt(px(2.)))
                            .child(
                                label(
                                    format!(
                                        "{} 首云盘歌曲 · 上传与下载均由主进程安全处理",
                                        self.total
                                    ),
                                    13.,
                                    p.neutral_500,
                                    false,
                                )
                                .mt(px(3.)),
                            ),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(btn(
                                "cloud-refresh",
                                if self.busy { "spinner" } else { "refresh" },
                                "刷新",
                                "刷新",
                                false,
                                !self.busy,
                                Action::Refresh,
                                p,
                                cx,
                            ))
                            .child(btn(
                                "cloud-choose",
                                "upload",
                                "选择音频",
                                "选择音频",
                                true,
                                !self.dialog,
                                Action::Choose,
                                p,
                                cx,
                            )),
                    ),
            );
        if !self.transfer.files.is_empty() {
            let mut q = col()
                .mt(px(24.))
                .p(px(18.))
                .bg(p.subtle_bg)
                .border_1()
                .border_color(p.card_border)
                .rounded(px(18.))
                .child(label("待上传文件", 16., p.fg, true))
                .child(label(
                    "一次最多选择 20 个文件，文件路径不会暴露给页面。",
                    13.,
                    p.fg_muted,
                    false,
                ));
            for (i, f) in self.transfer.files.iter().enumerate() {
                q = q.child(self.file(i, f, p, cx))
            }
            panel = panel.child(q);
        }
        if self.songs.is_empty() {
            if !self.error.is_empty() {
                panel = panel.child(self.state(
                    "云盘加载失败",
                    &self.error,
                    "exclamation-triangle",
                    Some(("cloud-retry", "重试", Action::Refresh)),
                    false,
                    p,
                    cx,
                ))
            } else if self.busy {
                panel = panel.child(self.state(
                    "正在加载云盘歌曲",
                    "正在从网易云音乐读取当前账号的云盘数据。",
                    "spinner",
                    None,
                    false,
                    p,
                    cx,
                ))
            } else {
                panel = panel.child(self.state(
                    "云盘暂时为空",
                    "选择本地音频上传后，歌曲会出现在这里并复用现有播放器。",
                    "cloud",
                    Some(("cloud-empty-choose", "选择音频", Action::Choose)),
                    false,
                    p,
                    cx,
                ))
            }
        } else {
            if !self.error.is_empty() {
                panel = panel.child(label(&self.error, 13., p.danger, false).mt(px(14.)))
            }
            panel = panel.child(
                row()
                    .mt(px(28.))
                    .mb(px(14.))
                    .justify_between()
                    .child(
                        col()
                            .gap(px(3.))
                            .child(label("云盘歌曲", 17., p.neutral_900, true))
                            .child(label(
                                format!("已加载 {} / {}", self.songs.len(), self.total),
                                12.,
                                p.neutral_500,
                                false,
                            )),
                    )
                    .child(btn(
                        "cloud-play-all",
                        "play",
                        "播放全部",
                        "播放全部",
                        true,
                        true,
                        Action::Play(0),
                        p,
                        cx,
                    )),
            );
        }
        panel
    }
    fn file(&self, i: usize, f: &SelectedFile, p: &BohrPalette, cx: &mut Context<Self>) -> Div {
        let task = preferred(&self.transfer.tasks, true, &f.handle);
        let mut actions = row().gap(px(8.));
        if let Some(t) = task.filter(|t| t.active()) {
            actions = actions.child(btn(
                &format!("cloud-upload-cancel-{i}"),
                "times",
                "",
                "取消上传",
                false,
                true,
                Action::Cancel(t.id.clone()),
                p,
                cx,
            ))
        } else {
            actions = actions
                .child(btn(
                    &format!("cloud-remove-{i}"),
                    "trash",
                    "",
                    "移除",
                    false,
                    true,
                    Action::Remove(f.handle.clone()),
                    p,
                    cx,
                ))
                .child(btn(
                    &format!("cloud-upload-{i}"),
                    "",
                    "上传",
                    "上传",
                    true,
                    true,
                    Action::Upload(f.handle.clone()),
                    p,
                    cx,
                ))
        }
        row()
            .w_full()
            .py(px(13.))
            .mt(px(if i == 0 { 12. } else { 0. }))
            .gap(px(12.))
            .border_t_1()
            .border_color(p.card_border)
            .child(
                row()
                    .size(px(40.))
                    .justify_center()
                    .bg(p.primary_soft)
                    .rounded(px(12.))
                    .child(prime_icon("file", px(18.), p.primary)),
            )
            .child(
                col()
                    .flex_1()
                    .gap(px(4.))
                    .child(label(&f.name, 13., p.fg, true).truncate())
                    .child(label(
                        format!("{} · {}", f.format.to_uppercase(), human(Some(f.size))),
                        11.,
                        p.fg_muted,
                        false,
                    ))
                    .when_some(task, |d, t| {
                        d.child(bar(t, p)).child(label(
                            desc(t),
                            11.,
                            if t.error.is_some() {
                                p.danger
                            } else {
                                p.fg_muted
                            },
                            false,
                        ))
                    }),
            )
            .child(actions)
    }
    fn song(&self, i: usize, p: &BohrPalette, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(song) = self.songs.get(i) else {
            return div();
        };
        let t = &song.track;
        let selected = self.current.as_deref().is_some_and(|id| t["id"] == id);
        let resolver = self
            .rt
            .as_deref()
            .map(crate::library_projection::CoverResolver::new);
        let uri = resolver.and_then(|r| {
            r.provider_reference(t, &["coverSource", "cover", "coverUrl", "picUrl"])
                .and_then(|s| r.display(&s, twilight_core::ArtworkSize::Row))
        });
        let ident = song
            .cloud_song_id
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| song.cloud_song_id.to_string());
        let task = preferred(&self.transfer.tasks, false, &ident);
        let act = if let Some(t) = task.filter(|t| t.active()) {
            btn(
                &format!("cloud-download-cancel-{i}"),
                "times",
                "",
                "取消下载",
                false,
                true,
                Action::Cancel(t.id.clone()),
                p,
                cx,
            )
        } else {
            btn(
                &format!("cloud-download-{i}"),
                "download",
                "",
                "下载",
                false,
                !self.dialog,
                Action::Download(i),
                p,
                cx,
            )
        };
        let a = t["artist"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("未知艺术家");
        let al = t["album"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("未知专辑");
        let title = t["title"].as_str().unwrap_or("");
        let sec = t["duration"].as_f64().unwrap_or_default().max(0.) as u64;
        let date = song
            .add_time
            .and_then(|ms| Local.timestamp_millis_opt(ms).single())
            .map(|d| d.format("%Y/%m/%d").to_string())
            .unwrap_or_else(|| "添加时间未知".into());
        let cover = row()
            .relative()
            .size(px(48.))
            .flex_shrink_0()
            .justify_center()
            .overflow_hidden()
            .rounded(px(10.))
            .bg(p.card_bg)
            .child(prime_icon("volume-up", px(18.), p.primary))
            .when_some(uri, |d, u| {
                d.child(
                    div().absolute().inset_0().child(
                        img(twilight_ui::resolve_image_source(&u))
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded(px(10.)),
                    ),
                )
            })
            .child(
                row()
                    .absolute()
                    .inset_0()
                    .justify_center()
                    .bg(rgba(0x00000072))
                    .rounded(px(10.))
                    .when(!selected, |d| {
                        d.opacity(0.).group_hover("cloud-song", |d| d.opacity(1.))
                    })
                    .child(prime_icon("play", px(16.), rgb(0xffffff))),
            );
        let element = row()
            .id(("cloud-track", i))
            .group("cloud-song")
            .role(Role::Button)
            .aria_label(title.to_string())
            .focusable()
            .tab_stop(true)
            .relative()
            .h(px(SONG_HEIGHT))
            .w_full()
            .overflow_hidden()
            .rounded(px(14.))
            .px(px(12.))
            .gap(px(14.))
            .bg(if selected {
                p.primary_soft
            } else {
                p.subtle_bg
            })
            .border_1()
            .border_color(if selected {
                p.primary_line
            } else {
                rgba(0).into()
            })
            .cursor_pointer()
            .hover(|d| d.bg(p.primary_soft).border_color(p.primary_line))
            .focus_visible(|d| d.border_color(p.primary))
            .on_click(cx.listener(move |s, _, _, cx| s.play(i, cx)))
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                    cx.stop_propagation();
                    s.play(i, cx)
                }
            }))
            .child(cover)
            .child(
                col()
                    .flex_1()
                    .gap(px(4.))
                    .child(
                        label(title, 14., p.fg, true)
                            .line_height(px(23.1))
                            .truncate(),
                    )
                    .child(
                        label(format!("{a} · {al}"), 11., p.fg_muted, false)
                            .line_height(px(18.15))
                            .truncate(),
                    )
                    .child(
                        label(&song.file_name, 11., p.fg_muted, false)
                            .line_height(px(18.15))
                            .opacity(0.72)
                            .truncate(),
                    ),
            )
            .when(width > 680., |d| {
                d.child(
                    col()
                        .w(px(if width <= 900. { 100. } else { 120. }))
                        .child(label(
                            t["format"].as_str().unwrap_or("audio").to_uppercase(),
                            11.,
                            p.fg_muted,
                            false,
                        ))
                        .child(label(human(t["size"].as_u64()), 11., p.fg_muted, false)),
                )
            })
            .when(width > 900., |d| {
                d.child(
                    col()
                        .w(px(130.))
                        .child(label(
                            format!("{}:{:02}", sec / 60, sec % 60),
                            11.,
                            p.fg_muted,
                            false,
                        ))
                        .child(label(date, 11., p.fg_muted, false)),
                )
            })
            .child(act)
            .when_some(task, |d, t| {
                d.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(bar(t, p)),
                )
            });
        self.outer(p, width <= 680.)
            .pb(px(8.))
            .child(audit(&format!("cloud-row-{i}"), element))
    }
    fn footer(&self, p: &BohrPalette, small: bool, cx: &mut Context<Self>) -> Div {
        if self.session().is_none() {
            return div().h(px(80.));
        }
        let mut group = self
            .outer(p, small)
            .pb(px(if small { 18. } else { 28. }))
            .rounded_b(px(24.))
            .border_b_1();
        if self.more {
            group = group.child(row().w_full().justify_center().mt(px(6.)).child(btn(
                "cloud-more",
                if self.busy { "spinner" } else { "" },
                if self.busy {
                    "正在加载"
                } else {
                    "加载更多"
                },
                "加载更多",
                false,
                !self.busy,
                Action::More,
                p,
                cx,
            )))
        }
        let tasks = self
            .transfer
            .tasks
            .iter()
            .rev()
            .filter(|t| !t.upload || !self.transfer.files.iter().any(|f| f.handle == t.target))
            .take(8)
            .collect::<Vec<_>>();
        if !tasks.is_empty() {
            let mut box_ = col()
                .mt(px(24.))
                .p(px(18.))
                .border_1()
                .border_color(p.card_border)
                .bg(p.subtle_bg)
                .rounded(px(18.))
                .child(label("最近传输", 16., p.fg, true));
            for t in tasks {
                box_ = box_.child(
                    row()
                        .gap(px(12.))
                        .py(px(13.))
                        .border_t_1()
                        .border_color(p.card_border)
                        .child(prime_icon(
                            if t.upload { "upload" } else { "download" },
                            px(16.),
                            p.primary,
                        ))
                        .child(
                            col()
                                .flex_1()
                                .child(label(&t.file_name, 13., p.fg, true).truncate())
                                .child(label(
                                    desc(t),
                                    11.,
                                    if t.error.is_some() {
                                        p.danger
                                    } else {
                                        p.fg_muted
                                    },
                                    false,
                                )),
                        )
                        .when(t.active(), |d| {
                            d.child(btn(
                                &format!("cloud-cancel-{}", t.id),
                                "times",
                                "",
                                "取消传输",
                                false,
                                true,
                                Action::Cancel(t.id.clone()),
                                p,
                                cx,
                            ))
                        }),
                )
            }
            group = group.child(box_);
        }
        col().w_full().pb(px(110.)).child(group)
    }
}
impl Render for CloudLibrary {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.global::<ActiveThemeState>().palette.clone();
        let width = w.viewport_size().width.as_f32();
        let pad = if width <= 640. {
            22.
        } else if width <= 900. {
            24.
        } else {
            (width * 0.06).clamp(36., 84.)
        };
        let view = cx.entity();
        let n = self.songs.len();
        let state = self.list.clone();
        let viewport = state.viewport_bounds();
        let vh = viewport.size.height;
        let offset = -state.scroll_px_offset_for_scrollbar().y;
        let max = state.max_offset_for_scrollbar().y;
        let has_locator = !self.songs.is_empty();
        let palette = p.clone();
        let locate = has_locator
            && !self.current_rows.is_empty()
            && !self.current_rows.iter().any(|&i| {
                state
                    .bounds_for_item(i)
                    .is_some_and(|r| r.bottom() > viewport.top() && r.top() < viewport.bottom())
            });
        let bar = state.clone();
        let entity = cx.entity();
        let mut base = col()
            .relative()
            .size_full()
            .pl(px(pad))
            .pr(px(pad + if max > px(0.) { 10. } else { 0. }))
            .child(
                list(state, move |i, _, cx| {
                    view.update(cx, |s, cx| {
                        let node = match i {
                            0 => s.title(&p),
                            1 => s.heading(&p, width <= 680., cx),
                            i if i < 2 + n => s.song(i - 2, &p, width, cx),
                            _ => s.footer(&p, width <= 680., cx),
                        };
                        node.into_any_element()
                    })
                })
                .size_full(),
            );
        if vh > px(0.) && max >= px(8.) {
            let scrollbar =
                twilight_ui::OverlayScrollbar::new("cloud-scrollbar", vh, vh + max, offset)
                    .near(w.mouse_position().x.as_f32() > width - 22.)
                    .on_scroll_ratio(move |ratio, w, cx| {
                        bar.set_offset_from_scrollbar(point(
                            px(0.),
                            -bar.max_offset_for_scrollbar().y * ratio,
                        ));
                        entity.update(cx, |_, cx| cx.notify());
                        w.refresh()
                    });
            base = base.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(10.))
                    .child(scrollbar),
            );
            let top = vh >= px(320.) && offset.as_f32() >= (vh.as_f32() * 0.5).clamp(240., 420.);
            for (visible, id, icon, name, bottom, action) in [
                (
                    top,
                    "cloud-top",
                    "arrow-up",
                    "回到顶部",
                    if has_locator { 64. } else { 16. },
                    Action::Top,
                ),
                (
                    locate,
                    "cloud-locate",
                    "bullseye",
                    "定位正在播放的歌曲",
                    16.,
                    Action::Locate,
                ),
            ] {
                if visible {
                    let key = action.clone();
                    let button = row()
                        .id(id)
                        .role(Role::Button)
                        .aria_label(name)
                        .focusable()
                        .tab_stop(true)
                        .occlude()
                        .size(px(40.))
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(palette.card_border)
                        .bg(palette.card_bg)
                        .cursor_pointer()
                        .hover(|d| d.bg(palette.hover_bg))
                        .on_click(cx.listener(move |s, _, _, cx| do_action(s, action.clone(), cx)))
                        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
                            if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                                do_action(s, key.clone(), cx);
                                cx.stop_propagation()
                            }
                        }))
                        .child(prime_icon(
                            icon,
                            px(17.),
                            if palette.is_dark {
                                rgb(0x60a5fa)
                            } else {
                                rgb(0x2563eb)
                            },
                        ));
                    base = base.child(
                        div()
                            .absolute()
                            .bottom(px(bottom))
                            .right(px(26.))
                            .child(audit(id, button)),
                    )
                }
            }
        }
        if let Some((_, note)) = &self.notice {
            base = base.child(
                div()
                    .absolute()
                    .top(px(12.))
                    .right(px(22.))
                    .max_w(px(420.))
                    .rounded(px(12.))
                    .px(px(16.))
                    .py(px(12.))
                    .bg(palette.card_bg)
                    .border_1()
                    .border_color(palette.danger)
                    .child(label(note, 13., palette.fg, false)),
            );
        }
        base
    }
}
