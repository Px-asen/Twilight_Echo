use super::SettingsPageView;
use super::helpers::SectionColors;
use super::types::*;
use super::super::WorkspacePalette;
use crate::native_style_scope::NativeStyleElement as _;
use crate::controls::{BohrButton, BohrButtonVariant, BohrSelect, BohrSwitch, SelectOption};
use crate::icons::prime_icon;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, FontWeight, Hsla, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, px, rgb, rgba,
};
use twilight_theme::ThemeIconSlot;

impl SettingsPageView {
    pub(super) fn render_library(&self, mut pane: gpui::Div, pal: &WorkspacePalette, sc: &SectionColors, window: &mut Window, cx: &mut App) -> gpui::Div {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model;
        let dark = sc.dark;
                let ink = if dark { rgb(0xf7f7f2) } else { rgb(0x1a1a1a) };
                let muted = if dark { rgb(0x9b9b9b) } else { rgb(0x64748b) };
                let border_c = if dark {
                    rgba(0xffffff1a)
                } else {
                    rgba(0x0f172a1a)
                };
                let mut folders = div()
                    .w(px(256.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.0));
                if m.library_folders.is_empty() {
                    folders = folders.child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .border_1()
                            .border_dashed()
                            .border_color(border_c)
                            .text_size(px(12.0))
                            .line_height(px(19.8))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::l(locale, "暂未添加任何文件夹", "No folders added yet")),
                    );
                }
                for (index, folder) in m.library_folders.iter().enumerate() {
                    let path = folder.clone();
                    let remove = self.actions.on_remove_library_folder.clone();
                    folders = folders.child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .items_center()
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(border_c)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.0))
                                    .text_ellipsis()
                                    .child(folder.clone()),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("remove-folder-{index}")))
                                    .cursor_pointer()
                                    .child("×")
                                    .on_click(move |_, window, app| {
                                        if let Some(callback) = &remove {
                                            callback(path.clone(), window, app);
                                        }
                                    }),
                            ),
                    );
                }
                let add = self.actions.on_add_library_folder.clone();
                folders = folders.child(
                    BohrButton::new(
                        "settings-add-folder",
                        crate::l(locale, "添加文件夹", "Add Folder"),
                    )
                        .h(px(40.0))
                        .border_dashed()
                        .icon(ThemeIconSlot::LibraryAdd)
                        .on_click(move |_, window, app| {
                            if let Some(callback) = &add {
                                callback(window, app);
                            }
                        }),
                );
                let toggle = self.actions.on_toggle_library_diagnostics.clone();
                let scan = self.actions.on_scan_library.clone();
                let mut diagnostics = div()
                    .id("settings-scan-diagnostics")
                    .mt(px(24.0))
                    .rounded(px(14.0))
                    .bg(gpui::Hsla::from(ink).opacity(0.03))
                    .border_1()
                    .border_color(border_c)
                    .flex()
                    .flex_col()
                    .text_color(ink)
                    .child(
                        div()
                            .on_children_prepainted(|bounds, _, cx| {
                                crate::audit::record("settings-scan-toggle".into(), bounds, cx)
                            })
                            .id("settings-scan-toggle")
                            .px(px(16.0))
                            .py(px(14.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .line_height(px(23.1))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(crate::l(locale, "扫描与诊断", "Scan & Diagnostics")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .line_height(px(19.2))
                                            .text_color(muted)
                                            .child(if locale.is_en() {
                                                format!("{} scan folder(s)", m.library_folders.len())
                                            } else {
                                                format!("{} 个扫描目录", m.library_folders.len())
                                            }),
                                    ),
                            )
                            .child(prime_icon(
                                if m.library_diagnostics_open {
                                    "chevron-up"
                                } else {
                                    "chevron-down"
                                },
                                px(14.),
                                muted,
                            ))
                            .on_click(move |_, window, app| {
                                if let Some(callback) = &toggle {
                                    callback(window, app);
                                }
                            }),
                    );
                if m.library_diagnostics_open {
                    let stack_rows = self.available_width < 1080.;
                    let genre_input =
                        window.use_keyed_state("settings-genre-editor", cx, |window, cx| {
                            crate::settings_text_input::SettingsTextInput::new(
                                "settings-genre-separators".into(),
                                m.genre_separators.clone(),
                                window,
                                cx,
                            )
                        });
                    if let Some(scroll) = &self.scroll_state {
                        let focus = genre_input.read(cx).focus_handle();
                        scroll.update(cx, |state, _| {
                            state.focus.insert("genre-separators".into(), focus);
                        });
                    }
                    genre_input.update(cx, |input, _| {
                        input.configure(
                            &m.genre_separators,
                            m.genre_input_revision,
                            self.actions.on_genre_separators.clone(),
                        )
                    });
                    let mut details = div()
                        .p(px(16.0))
                        .border_t_1()
                        .border_color(border_c)
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().mt(px(4.)).mb(px(16.)).text_size(px(13.)).line_height(px(21.45)).text_color(muted)
                            .child(crate::l(locale, "歌曲未显示或信息不完整时，可以查看扫描状态、重新扫描或停止信息补全。", "Check scan status, rescan, or stop metadata enrichment if tracks are missing or incomplete.")))
                        .child(self.target("genre-separators", div().px(px(16.)).py(px(14.)).flex().items_center().justify_between().gap(px(24.0))
                            .child(div().flex_1().flex().flex_col().gap(px(4.0))
                                .child(div().text_size(px(15.0)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).child(crate::l(locale, "流派分隔符", "Genre Separators")))
                                .child(div().text_size(px(12.0)).line_height(px(19.8)).text_color(muted).child(crate::l(locale, "将标签中的多个字符识别为不同流派；默认支持 ,，;；、/。", "Split multi-genre tags on these characters; defaults include , ， ; ； 、 /."))))
                            .child(genre_input)))
                        .child(div().h(px(1.)).bg(border_c));
                    let mut watcher_rows = div()
                        .w(px(520.))
                        .max_w_full()
                        .min_w_0()
                        .flex_shrink(1.)
                        .flex()
                        .flex_col()
                        .gap(px(8.));
                    for watcher in &m.library_watchers {
                        let mut row = div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .w_full()
                            .min_w_0()
                            .text_size(px(13.0))
                            .child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis_middle()
                                    .child(watcher.path.clone()),
                            )
                            .child(div().text_color(muted).child(watcher.status.clone()))
                            .child(div().text_color(muted).child(watcher.times.clone()));
                        if let Some(error) = &watcher.error {
                            row = row.child(div().text_color(rgb(0xf87171)).child(error.clone()));
                        }
                        watcher_rows = watcher_rows.child(row);
                    }
                    if !m.library_watchers.is_empty() {
                        details = details.child(self.target("watcher-status", div().px(px(16.)).py(px(14.)).flex().items_start().gap(px(24.)).when(stack_rows, |s| s.flex_col().gap(px(12.)))
                            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                                .child(div().text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).child(crate::l(locale, "媒体库监控状态", "Library Watcher Status")))
                                .child(div().text_size(px(12.)).line_height(px(19.8)).text_color(muted).child(crate::l(locale, "各根目录的监听状态；无法实时监听时，会定时检查文件夹变动。", "Watch status per root folder; falls back to periodic polling when live watching is unavailable."))))
                            .child(watcher_rows.when(stack_rows, |s| s.w_full()))))
                            .child(div().h(px(1.)).bg(border_c));
                    }
                    let mut controls = div().flex().justify_end().gap(px(8.0)).flex_wrap();
                    controls = controls.child(
                        BohrButton::new(
                            "settings-scan-library",
                            crate::l(locale, "完整重扫", "Full Rescan"),
                        )
                            .disabled(
                                m.library_scan_busy
                                    || m.library_reset_pending
                                    || m.library_folders.is_empty(),
                            )
                            .on_click(move |_, window, app| {
                                if let Some(callback) = &scan {
                                    callback(window, app);
                                }
                            }),
                    );
                    for (visible, id, label, command) in [
                        (
                            m.library_scan.can_pause,
                            "settings-scan-pause",
                            crate::l(locale, "暂停", "Pause"),
                            LibraryScanCommand::Pause(m.library_scan.job_id),
                        ),
                        (
                            m.library_scan.can_resume,
                            "settings-scan-resume",
                            crate::l(locale, "继续扫描", "Resume"),
                            LibraryScanCommand::Resume(m.library_scan.job_id),
                        ),
                        (
                            m.library_scan.can_cancel,
                            "settings-scan-cancel",
                            crate::l(locale, "取消", "Cancel"),
                            LibraryScanCommand::Cancel(m.library_scan.job_id),
                        ),
                    ] {
                        if visible {
                            let callback = self.actions.on_control_library_scan.clone();
                            controls = controls.child(
                                BohrButton::new(id, label)
                                    .variant(BohrButtonVariant::Secondary)
                                    .on_click(move |_, window, app| {
                                        if let Some(callback) = &callback {
                                            callback(command, window, app);
                                        }
                                    }),
                            );
                        }
                    }
                    let reset = self.actions.on_reset_library.clone();
                    let revision = m.library_revision;
                    controls = controls.child(
                        BohrButton::new(
                            "settings-reset-library",
                            if m.library_reset_pending {
                                crate::l(locale, "重置中…", "Resetting…")
                            } else {
                                crate::l(locale, "重置库", "Reset Library")
                            },
                        )
                        .variant(BohrButtonVariant::Danger)
                        .disabled(m.library_scan_busy || m.library_reset_pending)
                        .on_click(move |_, window, cx| {
                            if let Some(reset) = &reset {
                                reset(revision, window, cx);
                            }
                        }),
                    );
                    let mut scan_panel = div()
                        .w(px(520.))
                        .max_w_full()
                        .min_w_0()
                        .flex_shrink(1.)
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(18.))
                                .text_color(muted)
                                .child(m.library_scan_status.clone()),
                        );
                    if m.library_scan.job_id > 0 {
                        scan_panel = scan_panel.child(div().text_size(px(13.0)).text_color(muted).child(
                            if locale.is_en() {
                                format!(
                                    "Checked {} files · Parsed {} files · Persisted {} tracks · Failed {} files",
                                    m.library_scan.checked_files, m.library_scan.parsed_files,
                                    m.library_scan.persisted_tracks, m.library_scan.failed_files,
                                )
                            } else {
                                format!(
                                    "检查文件 {} 个　解析元数据 {} 个文件　已入库曲目 {} 首　失败文件 {} 个",
                                    m.library_scan.checked_files, m.library_scan.parsed_files,
                                    m.library_scan.persisted_tracks, m.library_scan.failed_files,
                                )
                            },
                        ));
                        if !m.library_scan.current_path.is_empty() {
                            scan_panel = scan_panel.child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .text_ellipsis_middle()
                                    .child(m.library_scan.current_path.clone()),
                            );
                        }
                    }
                    if let Some(error) = &m.library_scan.error {
                        scan_panel = scan_panel.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(13.0))
                                .text_color(rgb(0xf87171))
                                .child(error.clone()),
                        );
                    }
                    if !m.library_reset_message.is_empty() {
                        scan_panel = scan_panel.child(
                            div()
                                .text_size(px(13.))
                                .text_color(rgb(0x86efac))
                                .child(m.library_reset_message.clone()),
                        );
                    }
                    details = details.child(self.target("library-rescan", div().px(px(16.)).py(px(14.)).flex().items_start().gap(px(24.)).when(stack_rows, |s| s.flex_col().gap(px(12.)))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                            .child(div().text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).child(crate::l(locale, "完整重扫", "Full Rescan")))
                            .child(div().text_size(px(12.)).line_height(px(19.8)).text_color(muted)
                                .child(crate::l(locale, "显式重新解析全部本地文件的 metadata 与封面；可暂停或取消。同目录 CUE：单音频 + 唯一 `.cue`，≤2 MiB，UTF-8/GBK/GB18030。", "Re-parse metadata and covers for all local files; pause or cancel anytime. Same-folder CUE: single audio + unique `.cue`, ≤2 MiB, UTF-8/GBK/GB18030."))))
                        .child(scan_panel.when(stack_rows, |s| s.w_full()).child(controls))));
                    diagnostics = diagnostics.child(self.present("library-scan-diagnostics",details));
        }else{diagnostics=diagnostics.child(self.disclosure("library-scan-diagnostics",None));}
                pane = pane.child(
                    div()
                        .rounded(px(20.0))
                        .border_1()
                        .border_color(border_c)
                        .bg(if dark { rgb(0x181818) } else { rgb(0xffffff) })
                        .shadow(vec![gpui::BoxShadow { color: gpui::Hsla::from(rgb(0)).opacity(if dark {0.22} else {0.06}), offset: gpui::point(px(0.),px(10.)), blur_radius:px(28.), spread_radius:px(0.), inset:false }])
                        .p(px(24.0))
                        .flex()
                        .flex_col()
                        .text_color(ink)
                        .css_scope("section", &["glass-card","preview-section"]).css_id("library")
                        .child(super::helpers::group_heading(crate::l(locale, "本地媒体库", "Local Library"), ink).mb(px(8.)))
                        .child(self.target("library-folders",
                            div()
                                .flex()
                                .justify_between()
                                .gap(px(24.0))
                                .px(px(16.0))
                                .py(px(14.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(div().text_size(px(15.0)).line_height(px(21.0)).font_weight(FontWeight::MEDIUM).child(crate::l(locale, "扫描文件夹", "Scan Folders")))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .line_height(px(19.8))
                                                .text_color(muted)
                                                .child(crate::l(locale, "添加包含您本地音乐文件的目录。", "Add folders containing your local music files.")),
                                        ),
                                )
                                .child(folders),
                        ))
                        .child(div().h(px(1.0)).bg(rgba(0xf7f7f217)))
                        .child({
                            let callback = self.actions.on_toggle_bool.clone();
                            self.target("watch-library", div().flex().items_center().justify_between().gap(px(24.0)).px(px(16.0)).py(px(14.0))
                                .child(div().flex_1().flex().flex_col().gap(px(4.0))
                                    .child(div().text_size(px(15.0)).line_height(px(21.0)).font_weight(FontWeight::MEDIUM).child(crate::l(locale, "实时监控文件夹变动", "Watch Folders Automatically")))
                                    .child(div().text_size(px(12.0)).line_height(px(19.8)).text_color(muted).child(crate::l(locale, "当添加新音乐时自动同步到媒体库，无需手动刷新。", "Sync new music to your library automatically without manual refreshes."))))
                                .child(BohrSwitch::new("settings-watch-library", m.watch_library).settings_style()
                                    .on_toggle(move |value,w,a| { if let Some(callback)=&callback { callback("watchLibrary",value,w,a); } })))
                        })
                        .child(div().mt(px(24.0)).child(self.render_music_metadata(pal,window,cx)))
                        .child(self.disclosure_flow.wrap("scan-diagnostics-group",diagnostics)),
                );
        pane
    }
}

impl SettingsPageView {
    fn render_music_metadata(
        &self,
        pal: &WorkspacePalette,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let locale = crate::ActiveLocaleState::current(cx);
        let m = &self.model.music_metadata;
        let theme=crate::ActiveThemeState::for_window(window,cx);
        let css=|key:&str|theme.and_then(|t|t.runtime.css_variables.get(key)).and_then(|v|crate::parse_css_color(v));
        let ink=css("--te-settings-text").unwrap_or_else(||if pal.is_dark{rgb(0xf7f7f2).into()}else{rgb(0x1a1a1a).into()});
        let muted=css("--te-settings-text-muted").unwrap_or_else(||if pal.is_dark{rgb(0x9b9b9b).into()}else{rgb(0x626b78).into()});
        let detail=css("--text-secondary").unwrap_or(ink);
        let rim=css("--te-settings-control-border").unwrap_or_else(||if pal.is_dark{pal.card_border}else{gpui::Hsla::from(rgb(0x0f172a)).opacity(0.06)});
        let toggle = self.actions.on_music_metadata.clone();
        let key_toggle=toggle.clone();
        let mut group = div()
            .id("music-metadata")
            .rounded(px(14.0))
            .border_1()
            .border_color(rim).text_color(ink)
            .bg(ink.opacity(0.03))
            .flex()
            .flex_col()
            .child(
                div()
                    .on_children_prepainted(|bounds, _, cx| {
                        crate::audit::record("music-metadata-toggle".into(), bounds, cx)
                    })
                    .id("music-metadata-toggle").hover(move|s|s.bg(ink.opacity(0.04))).role(gpui::Role::Button).focusable().tab_stop(true).aria_expanded(m.open)
                    .on_key_down(move|e,w,cx|{if matches!(e.keystroke.key.as_str(),"enter"|"space"){if let Some(cb)=&key_toggle{cb(MusicMetadataCommand::ToggleOpen,w,cx)}w.prevent_default();cx.stop_propagation();}})
                    .px(px(16.0))
                    .py(px(14.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::l(locale, "音乐库资料", "Music Library Info")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(19.2))
                                    .text_color(muted)
                                    .child(if locale.is_en() {
                                        format!(
                                            "New imports {} · Backfill {} · {} source(s)",
                                            if m.new_imports { "On" } else { "Off" },
                                            if m.history { "On" } else { "Off" },
                                            m.sources.len()
                                        )
                                    } else {
                                        format!(
                                            "新入库{} · 历史回填{} · {} 个资料源",
                                            if m.new_imports { "已开启" } else { "未开启" },
                                            if m.history { "已开启" } else { "未开启" },
                                            m.sources.len()
                                        )
                                    }),
                            ),
                    )
                    .child(div().text_color(muted).child(prime_icon(
                        if m.open { "chevron-up" } else { "chevron-down" },
                        px(14.),
                        muted,
                    )))
                    .on_click(move |_, w, a| {
                        if let Some(callback) = &toggle {
                            callback(MusicMetadataCommand::ToggleOpen, w, a);
                        }
                    }),
            );
        if m.open {
            let menu = self.actions.on_music_metadata.clone();
            let language = self.actions.on_music_metadata.clone();
            // The source setting-list is contiguous. Individual rows, not the
            // disclosure, own their padding, typography and separators.
            let setting_row=|title:&str,note:&str,right:gpui::AnyElement|{
                div().w_full().min_h(px(56.)).py(px(14.)).px(px(16.)).rounded(px(12.)).flex().items_center().justify_between().gap(px(24.))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.))
                        .child(div().text_size(px(15.)).line_height(px(21.)).font_weight(FontWeight::MEDIUM).child(title.to_owned()))
                        .child(div().text_size(px(12.)).line_height(px(19.8)).text_color(muted).child(note.to_owned())))
                    .child(right)
            };
            let scope_toggle=|id:&'static str,target:&'static str,title:&str,note:&str,checked:bool|{
                let cb=self.actions.on_toggle_bool.clone();
                self.target(target,setting_row(title,note,BohrSwitch::new(format!("{}-b-{id}",self.id),checked).settings_style()
                    .on_toggle(move|v,w,cx|if let Some(cb)=&cb{cb(id,v,w,cx)}).into_any_element()))
            };
            // The user's AcoustID key, which AcoustID asks of every lookup from 2027.
            let acoustid_account = m.acoustid.then(|| {
                let button = |id: &'static str, label: &'static str, command: MusicMetadataCommand, disabled: bool| {
                    let cb = self.actions.on_music_metadata.clone();
                    BohrButton::new(id, label).variant(BohrButtonVariant::Secondary).disabled(disabled)
                        .on_click(move |_, w, a| if let Some(cb) = &cb { cb(command.clone(), w, a) })
                };
                let mut note = match m.acoustid_state.as_str() {
                    "approved" => crate::l(locale, "已关联，指纹识别使用你自己的 AcoustID 账号。", "Linked: fingerprint lookups use your own AcoustID account.").to_owned(),
                    "pending" if locale.is_en() => format!("Sign in and approve on the AcoustID page that opened (code {}). It takes effect on its own.", m.acoustid_code),
                    "pending" => format!("请在打开的 AcoustID 页面登录并确认（验证码 {}），确认后自动生效。", m.acoustid_code),
                    "declined" => crate::l(locale, "已拒绝关联。2027 年 1 月 1 日起，未关联账号将无法使用指纹识别。", "Link declined. From 1 January 2027, fingerprint lookups need a linked account.").to_owned(),
                    "" => crate::l(locale, "2027 年 1 月 1 日起，AcoustID 要求每位用户关联自己的免费账号才能继续指纹识别。", "From 1 January 2027, AcoustID asks each user to link their own free account for fingerprint lookups.").to_owned(),
                    _ => crate::l(locale, "关联已失效，请重新关联。", "The link is no longer valid; link again.").to_owned(),
                };
                if !m.acoustid_error.is_empty() {
                    note = format!("{note} {}", m.acoustid_error);
                }
                let actions = div().flex().gap(px(8.)).flex_shrink_0();
                let actions = match m.acoustid_state.as_str() {
                    "approved" => actions.child(button("metadata-acoustid-unlink", crate::l(locale, "取消关联", "Unlink"), MusicMetadataCommand::AcoustidUnlink, m.acoustid_busy)),
                    "pending" => actions
                        .child(button("metadata-acoustid-open", crate::l(locale, "打开确认页", "Open Approval Page"), MusicMetadataCommand::AcoustidOpen, m.acoustid_url.is_empty()))
                        .child(button("metadata-acoustid-cancel", crate::l(locale, "取消", "Cancel"), MusicMetadataCommand::AcoustidUnlink, m.acoustid_busy)),
                    _ => actions.child(button("metadata-acoustid-link", if m.acoustid_busy { crate::l(locale, "正在关联…", "Linking…") } else { crate::l(locale, "关联账号", "Link Account") }, MusicMetadataCommand::AcoustidLink, m.acoustid_busy)),
                };
                setting_row(crate::l(locale, "AcoustID 账号", "AcoustID Account"), &note, actions.into_any_element())
            });
            // fanart.tv asks apps to name it as the source and invite users to contribute.
            let fanart_credit = m.fanart.then(|| {
                let cb = self.actions.on_music_metadata.clone();
                let visit = BohrButton::new("metadata-fanart-open", crate::l(locale, "访问 fanart.tv", "Visit fanart.tv"))
                    .variant(BohrButtonVariant::Secondary)
                    .on_click(move |_, w, a| if let Some(cb) = &cb { cb(MusicMetadataCommand::FanartOpen, w, a) });
                setting_row(
                    crate::l(locale, "图片来自 fanart.tv 社区", "Pictures from the fanart.tv community"),
                    crate::l(locale, "这些艺人图片由 fanart.tv 的用户上传和维护。缺少或想换的图片，欢迎到 fanart.tv 补充。", "These artist pictures are uploaded and curated by fanart.tv users. Missing one or want a better one? You can add it on fanart.tv."),
                    div().flex_shrink_0().child(visit).into_any_element(),
                )
            });
            let mut content = div().p(px(16.0)).border_t_1().border_color(rim)
                .flex().flex_col().text_size(px(14.)).line_height(px(23.1))
                .child(div().mt(px(4.)).mb(px(16.)).text_size(px(13.)).line_height(px(21.45)).text_color(muted).child(crate::l(
                    locale,
                    "本地与已加入音乐库的平台歌曲共用资料。先核对身份，再补介绍及可用资料；不按同名强行关联。",
                    "Local tracks and platform tracks added to your library share metadata. Identities are verified first before enriching bios and details — never matched blindly by name.",
                )))
                .child(div().flex().items_center().justify_between().gap(px(16.0))
                    .child(if m.pending_setup {
                        crate::l(locale, "导入歌曲后可一次开启全部资料获取。", "Import tracks to enable all metadata fetching in one click.")
                    } else {
                        crate::l(locale, "自动补全艺人、专辑与歌曲资料。", "Automatically enrich artist, album, and track metadata.")
                    })
                    .child(super::metadata_soft_button::MetadataSoftButton{id:"metadata-enable-all",label:crate::l(locale,"开启全部资料获取","Enable All Metadata"),command:MusicMetadataCommand::EnableAll,callback:self.actions.on_music_metadata.clone(),disabled:m.policy_loading,tier:self.tier()}))
                .child(div().line_height(px(24.5)).text_color(detail).child(crate::l(
                    locale,
                    "开启后，会向所选资料源发送歌曲、艺人和专辑名称、已有外部 ID、必要的曲序与时长；不上传音频、本地文件路径或播放历史。手动介绍不会被自动覆盖。",
                    "When enabled, track/artist/album names, existing external IDs, and essential track index/duration are sent to selected sources. Audio, local file paths, and play history are never uploaded, and manual edits are never overwritten.",
                )))
                .child(scope_toggle("metadataNewImports","metadata-new-imports",
                    crate::l(locale, "自动补全新入库资料", "Enrich New Imports Automatically"),
                    crate::l(locale, "在后台补充新加入的本地与平台歌曲资料。", "Fetch metadata in the background for newly added local and streaming tracks."),
                    m.new_imports,
                ))
                .child(scope_toggle("metadataHistory","metadata-history",
                    crate::l(locale, "回填已有音乐库资料", "Backfill Existing Library"),
                    crate::l(locale, "在后台分批处理已有歌曲；关闭后撤销对应自动需求，保留已存资料。", "Process existing library tracks in background batches; turning off cancels pending jobs while keeping saved metadata."),
                    m.history,
                ))
                .child(self.target("metadata-language",setting_row(crate::l(locale, "资料首选语言", "Preferred Metadata Language"),crate::l(locale, "缺少首选语言时显示实际可用语言，不自动翻译。", "Falls back to available languages when the preferred one is missing; no machine translation."),BohrSelect::new("metadata-language", m.language.clone(), vec![
                        SelectOption::new("", crate::l(locale, "跟随界面语言", "Follow UI language")),
                        SelectOption::new("zh-Hans", "简体中文"),
                        SelectOption::new("zh-Hant", "繁體中文"),
                        SelectOption::new("en", "English"),
                    ])
                        .w(px(200.0)).open(m.language_menu_open)
                        .on_toggle(move |open, w, a| { if let Some(callback) = &menu { callback(MusicMetadataCommand::LanguageMenu(open), w, a); } })
                        .on_select(move |value, w, a| { if let Some(callback) = &language { callback(MusicMetadataCommand::Language(value.to_string()), w, a); } }).into_any_element())))
                .child(scope_toggle("metadataNcmFallback","metadata-ncm-fallback",
                    crate::l(locale, "网易云资料兜底", "NetEase Metadata Fallback"),
                    crate::l(locale, "公共资料缺失时补充艺人简介与头像，并保存在本地。", "Fill in missing artist bios and avatars from NetEase and store locally."),
                    m.ncm_fallback,
                ))
                .child(scope_toggle("metadataAcoustid","metadata-acoustid",
                    crate::l(locale, "AcoustID 音频指纹", "AcoustID Audio Fingerprints"),
                    crate::l(locale, "没有 ISRC 的本地歌曲，用前两分钟音频算出指纹交给 AcoustID 核对录音；只发送指纹与时长，不上传音频。", "For local tracks without ISRCs, a fingerprint of the first two minutes is checked with AcoustID. Only the fingerprint and duration are sent, never the audio."),
                    m.acoustid,
                ))
                .children(acoustid_account)
                .child(scope_toggle("metadataFanart","metadata-fanart",
                    crate::l(locale, "fanart.tv 艺人图片", "fanart.tv Artist Pictures"),
                    crate::l(locale, "其他来源都没有图片的艺人，按 MusicBrainz ID 向 fanart.tv 查询社区上传的艺人照片；只发送该 ID。", "Artists without a picture from other sources are looked up on fanart.tv by MusicBrainz ID for community-uploaded photos. Only the ID is sent."),
                    m.fanart,
                ))
                .children(fanart_credit)
                .child(self.target("metadata-sources",div().pt(px(16.)).border_t_1().border_color(pal.card_border).flex().items_center().justify_between()
                 .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(crate::l(locale, "资料源", "Metadata Sources")))
                 .child(super::metadata_soft_button::MetadataSoftButton{id:"metadata-check-availability",label:crate::l(locale,"检查可用性","Check Availability"),command:MusicMetadataCommand::Availability,callback:self.actions.on_music_metadata.clone(),disabled:m.policy_loading,tier:self.tier()})));
            if m.policy_loading {
                content = content.child(crate::l(locale, "正在读取资料源能力…", "Loading metadata source capabilities…"));
            }
            if !m.source_blocker.is_empty() {
                content = content.child(div().child(m.source_blocker.clone()));
                if m.can_reread_legacy {
                    let cb = self.actions.on_music_metadata.clone();
                    content = content.child(
                        self.target(
                            "metadata-legacy-source",
                            BohrButton::new(
                                "metadata-reread-legacy",
                                if m.rereading_legacy {
                                    crate::l(locale, "正在读取旧版曲库…", "Reading legacy library…")
                                } else {
                                    crate::l(locale, "重新读取旧版曲库", "Re-read Legacy Library")
                                },
                            )
                            .disabled(m.rereading_legacy)
                            .on_click(move |_, w, a| {
                                if let Some(cb) = &cb {
                                    cb(MusicMetadataCommand::ReconcileLegacy, w, a)
                                }
                            }),
                        ),
                    );
                }
            }
            for message in [&m.policy_message, &m.policy_error] {
                if !message.is_empty() {
                    content = content.child(div().text_color(muted).child(message.clone()));
                }
            }
            if m.can_complete_legacy {
                let cb = self.actions.on_music_metadata.clone();
                content = content.child(BohrButton::new("metadata-complete-offline", crate::l(locale, "离线完成旧库迁移", "Finish Legacy Migration Offline"))
                    .disabled(m.rereading_legacy).on_click(move |_, w, a| {
                        if let Some(cb) = &cb { cb(MusicMetadataCommand::CompleteLegacyOffline, w, a); }
                    }));
            }
            if m.offline_confirmation {
                content = content.child(div().child(crate::l(locale,
                    "适用于原版已无法运行的情况。将在私有副本中补齐索引，保留已提交曲库并取消未提交的平台批次。完成后当前资料将独立使用，不再自动读取原版后续变更。",
                    "Finish indexing a private copy when the original app is unavailable. Keep committed library data and cancel unpublished batches. This profile will then operate independently and stop importing future changes from the original.")));
                let cancel = self.actions.on_music_metadata.clone();
                let confirm = self.actions.on_music_metadata.clone();
                content = content.child(div().flex().gap(px(8.))
                    .child(BohrButton::new("metadata-offline-cancel", crate::l(locale,"取消","Cancel")).on_click(move |_,w,a| {if let Some(cb)=&cancel {cb(MusicMetadataCommand::CancelLegacyOffline,w,a);}}))
                    .child(BohrButton::new("metadata-offline-confirm", crate::l(locale,"完成迁移","Finish Migration")).on_click(move |_,w,a| {if let Some(cb)=&confirm {cb(MusicMetadataCommand::ConfirmLegacyOffline,w,a);}})));
            }
            if !m.offline_message.is_empty() {
                content = content.child(div().text_color(muted).child(m.offline_message.clone()));
            }
            let mut options = m.source_options.clone();
            for id in &m.sources {
                if !options.iter().any(|o| o.provider == *id) {
                    options.push(MetadataSourceOption {
                        provider: id.clone(),
                        label: id.clone(),
                        available: false,
                        descriptions: vec![crate::l(locale, "尚未读取资料源能力", "Source capabilities not loaded yet").into()],
                    })
                }
            }
            for option in options {
                let cb = self.actions.on_music_metadata.clone();
                let id = option.provider;
                let selected = m.sources.contains(&id);
                let key = format!("metadata-source-{id}");
                let audit = key.clone();
                let label = option.label;
                let mut copy = div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(14.)).line_height(px(23.1)).font_weight(FontWeight::SEMIBOLD).child(label.clone()));
                for line in option.descriptions {
                    copy = copy.child(div().mt(px(4.)).text_color(detail).child(line));
                }
                let enabled = selected || option.available && !m.policy_loading;
                let mark = div()
                    .mt(px(4.))
                    .size(px(14.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if selected { pal.primary } else { muted })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |d| {
                        d.bg(pal.primary)
                            .child(prime_icon("check", px(12.), rgb(0xffffff)))
                    });
                let mut entry = div()
                    .id(key.clone())
                    .accessibility_id(key.clone())
                    .role(gpui::Role::CheckBox)
                    .aria_toggled(selected.into())
                    .aria_label(label)
                    .flex()
                    .py(px(16.))
                    .items_start()
                    .gap(px(12.))
                    .child(mark)
                    .child(copy);
                if enabled {
                    let focus = window
                        .use_keyed_state(format!("{key}-focus"), cx, |_, cx| cx.focus_handle())
                        .read(cx)
                        .clone();
                    let focus_color = pal.primary;
                    let fh = focus.clone();
                    let command = if selected {
                        MusicMetadataCommand::RemoveSource(id)
                    } else {
                        MusicMetadataCommand::AddSource(id)
                    };
                    let click = cb.clone();
                    let click_cmd = command.clone();
                    entry = entry
                        .track_focus(&focus)
                        .tab_stop(true)
                        .cursor_pointer()
                        .focus_visible(move |s| s.border_1().border_color(focus_color))
                        .on_click(move |_, w, a| {
                            fh.focus(w, a);
                            if let Some(cb) = &click {
                                cb(click_cmd.clone(), w, a)
                            }
                        })
                        .on_key_down(move |e, w, a| {
                            if matches!(e.keystroke.key.as_str(), "space" | "enter") {
                                if let Some(cb) = &cb {
                                    cb(command.clone(), w, a)
                                }
                                w.prevent_default();
                                a.stop_propagation();
                            }
                        });
                } else {
                    entry = entry.opacity(0.5);
                }
                content = content.child(
                    div()
                        .on_children_prepainted(move |bounds, _, cx| {
                            crate::audit::record(audit.clone(), bounds, cx)
                        })
                        .child(entry),
                );
            }
            if m.sources.is_empty() {
                content = content.child(crate::l(
                    locale,
                    "尚未选择资料源，自动任务暂不执行。",
                    "No metadata sources selected; automatic tasks are paused.",
                ));
            } else if m.new_imports || m.history {
                content = content.child(crate::l(
                    locale,
                    "已保留自动补全设置。此原生预览仅执行手动提交的识别和资料更新。",
                    "Auto-enrichment preferences saved. This native preview runs manually submitted lookups and updates only.",
                ));
            }
            let cb=self.actions.on_music_metadata.clone();let keys=cb.clone();
            content=content.child(div().id("metadata-configuration").focusable().tab_stop(true).role(gpui::Role::Button)
                .aria_expanded(m.configuration_open).mt(px(4.)).flex().items_center().gap(px(5.)).cursor_pointer()
                .child(crate::icons::prime_icon(if m.configuration_open{"caret-down"}else{"caret-right"},px(10.),ink))
                .child(crate::l(locale,"多来源与 API 配置","Sources & API Configuration"))
                .on_click(move|_,w,cx|if let Some(cb)=&cb{cb(MusicMetadataCommand::Configuration,w,cx)})
                .on_key_down(move|e,w,cx|if matches!(e.keystroke.key.as_str(),"enter"|"space"){if let Some(cb)=&keys{cb(MusicMetadataCommand::Configuration,w,cx)}w.prevent_default();cx.stop_propagation();}));
            if m.configuration_open {
                for line in [
                    crate::l(
                        locale,
                        "VocaDB 补充 Vocaloid、UTAU 与同人音乐；TheAudioDB 补充多语言简介和授权图片；Discogs 补充人物介绍与发行说明。各来源分别核对身份，不按同名合并。",
                        "VocaDB enriches Vocaloid, UTAU, and doujin releases; TheAudioDB provides multilingual bios and licensed artwork; Discogs adds artist notes and release details. Identities are verified per source rather than merged by name.",
                    ),
                    crate::l(
                        locale,
                        "在启动应用前配置 TWILIGHT_METADATA_THEAUDIODB_KEY；Discogs 名称搜索需要 TWILIGHT_METADATA_DISCOGS_TOKEN，已确认 ID 的资料查询无需 Token。更改后重启。",
                        "Set TWILIGHT_METADATA_THEAUDIODB_KEY before launch; Discogs name search requires TWILIGHT_METADATA_DISCOGS_TOKEN (verified ID lookups need no token). Restart after changing env vars.",
                    ),
                    crate::l(
                        locale,
                        "TheAudioDB 的公开 Key 123 仅用于开发，应用商店发布需订阅。VocaDB 和 Discogs 的图片不继承文本许可，缺少图片授权时保留空态；Discogs 资料六小时后到期，需显式更新。",
                        "TheAudioDB public key 123 is for development only; store releases require a subscription. VocaDB and Discogs images do not inherit text licenses and remain empty without image rights; Discogs data expires after 6 hours until explicitly refreshed.",
                    ),
                    "This application uses Discogs’ API but is not affiliated with, sponsored or endorsed by Discogs. ‘Discogs’ is a trademark of Zink Media, LLC.",
                ] {
                    content = content.child(div().text_color(muted).child(line));
                }
            }
            group = group.child(self.present("music-metadata",content));
        }else{group=group.child(self.disclosure("music-metadata",None));}
        group
    }
}
