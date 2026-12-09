//! Settings-file actions live separately from the personal/music backup protocol.
use super::*;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use twilight_core::{
    settings::SettingsResetGroup as Group,
    settings_backup::{PluginThemes, Prepared, read_selected},
};
#[derive(Default)]
pub(super) struct State {
    pub(super) pending: Option<Pending>,
    #[cfg(feature = "visual-tests")]
    pub(super) choice: Option<PathBuf>,
}
pub(super) struct Pending {
    kind: Kind,
    prepared: Result<Prepared, String>,
}
#[derive(Clone)]
enum Kind {
    File,
    Group(Group),
}
fn write_export(path: &Path, text: &str) -> anyhow::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("未选择导出目录"))?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
impl TwilightDesktopApp {
    fn file_feedback(&mut self, busy: bool, notice: &str, error: &str, cx: &mut Context<Self>) {
        if let Ok(mut sh) = self.shared.lock() {
            let m = &mut sh.settings_workspace.system;
            m.backup_busy = busy;
            m.backup_notice = notice.into();
            m.backup_error = error.into();
        }
        self.sync_shell_chrome(cx);
        cx.notify()
    }
    fn file_busy(&self) -> bool {
        self.settings_domain.file.pending.is_some()
            || self
                .shared
                .lock()
                .is_ok_and(|s| s.settings_workspace.system.backup_busy)
    }
    pub(super) fn start_settings_file(&mut self, export: bool, cx: &mut Context<Self>) {
        if self.file_busy() {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.file_feedback(true, "", "", cx);
        #[cfg(feature = "visual-tests")]
        if let Some(path) = self.settings_domain.file.choice.take() {
            self.settings_file_selected(export, path, cx);
            return;
        }
        if export {
            let day = chrono::Utc::now().format("%Y-%m-%d");
            let f = cx.prompt_for_new_path(
                &rt.app().paths().data_dir,
                Some(&format!("twilight-echo-settings-{day}.json")),
            );
            cx.spawn(async move |h, cx| {
                let selected = f.await;
                let _ = h.update(cx, |v, cx| match selected {
                    Ok(Ok(Some(p))) => v.settings_file_selected(true, p, cx),
                    Ok(Ok(None)) => v.file_feedback(false, "", "", cx),
                    _ => v.file_feedback(false, "", "无法打开文件选择器", cx),
                });
            })
            .detach();
        } else {
            let f = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("选择 Twilight Echo 设置备份 (.json)".into()),
            });
            cx.spawn(async move |h, cx| {
                let selected = f.await;
                let _ = h.update(cx, |v, cx| match selected {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        v.settings_file_selected(false, paths[0].clone(), cx)
                    }
                    Ok(Ok(_)) => v.file_feedback(false, "", "", cx),
                    _ => v.file_feedback(false, "", "无法打开文件选择器", cx),
                });
            })
            .detach();
        }
    }
    fn settings_file_selected(&mut self, export: bool, path: PathBuf, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let task = gpui_tokio::Tokio::spawn(cx, async move {
            let mut themes = PluginThemes::new();
            if !export {
                for p in rt.list_plugins().await.into_iter().filter(|p| p.enabled) {
                    if let Some(c) = p.manifest.contributes.as_ref() {
                        for t in c["themes"].as_array().into_iter().flatten() {
                            if let Some(id) = t["id"].as_str() {
                                themes.insert(
                                    format!("{}:{id}", p.manifest.id),
                                    t["windowDefaults"].clone(),
                                );
                            }
                        }
                    }
                }
            }
            tokio::task::spawn_blocking(
                move || -> anyhow::Result<Option<Result<Prepared, String>>> {
                    if export {
                        let json = rt.app().settings().export_portable()?;
                        write_export(&path, &json)?;
                        Ok(None)
                    } else {
                        let candidate = read_selected(&path)
                            .and_then(|raw| rt.app().settings().prepare_portable(&raw, &themes));
                        Ok(Some(candidate.map_err(|e| e.to_string())))
                    }
                },
            )
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
        });
        cx.spawn(async move |h, cx| {
            let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
            let _ = h.update(cx, |v, cx| match result {
                Ok(None) => v.file_feedback(false, "设置备份已导出", "", cx),
                Ok(Some(p)) => {
                    v.settings_domain.file.pending = Some(Pending {
                        kind: Kind::File,
                        prepared: p,
                    });
                    v.file_feedback(false, "", "", cx)
                }
                Err(e) => v.file_feedback(false, "", &e, cx),
            });
        })
        .detach();
    }
    pub(super) fn stage_reset_group(&mut self, group: &str, cx: &mut Context<Self>) {
        if self.file_busy() {
            return;
        }
        let (Some(rt), Some(group)) = (self.runtime.clone(), Group::from_str_id(group)) else {
            return;
        };
        self.file_feedback(true, "", "", cx);
        let task = cx.background_executor().spawn(async move {
            rt.app()
                .settings()
                .prepare_group(group)
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |h, cx| {
            let r = task.await;
            let _ = h.update(cx, |v, cx| match r {
                Ok(p) => {
                    v.settings_domain.file.pending = Some(Pending {
                        kind: Kind::Group(group),
                        prepared: Ok(p),
                    });
                    v.file_feedback(false, "", "", cx)
                }
                Err(e) => v.file_feedback(false, "", &e, cx),
            });
        })
        .detach();
    }
    fn resolve_file_confirmation(&mut self, accept: bool, cx: &mut Context<Self>) {
        let Some(p) = self.settings_domain.file.pending.take() else {
            return;
        };
        if !accept {
            self.file_feedback(false, "", "", cx);
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let prepared = match p.prepared {
            Ok(v) => v,
            Err(e) => {
                self.file_feedback(false, "", &e, cx);
                return;
            }
        };
        self.file_feedback(true, "", "", cx);
        let k = p.kind.clone();
        let job = cx.background_executor().spawn(async move {
            rt.app()
                .restore_portable_with_host(prepared, |old, next| {
                    if old.launch_at_login != next.launch_at_login {
                        twilight_win32::hotkeys::apply_auto_launch(next.launch_at_login, None)
                            .map_err(twilight_core::CoreError::invalid_arg)?;
                    }
                    Ok(())
                })
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |h, cx| {
            let r = job.await;
            let _ = h.update(cx, |v, cx| match r {
                Err(e) => v.file_feedback(false, "", &e, cx),
                Ok(settings) => {
                    v.settings_restored_in_ui(&settings, cx);
                    let msg = match k {
                        Kind::File => "设置备份已导入",
                        Kind::Group(Group::Appearance) => "外观设置已恢复默认",
                        Kind::Group(Group::Playback) => "播放设置已恢复默认",
                        Kind::Group(Group::Lyrics) => "播放页歌词已恢复默认",
                        Kind::Group(Group::DesktopLyrics) => "桌面歌词设置已恢复默认",
                    };
                    v.file_feedback(false, msg, "", cx)
                }
            });
        })
        .detach();
    }
    pub(super) fn settings_file_overlay(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let p = self.settings_domain.file.pending.as_ref()?;
        let (message, accept) = match p.kind {
            Kind::File => ("导入设置备份会覆盖当前设置。确认继续？".to_string(), "导入"),
            Kind::Group(g) => (format!("恢复{}设置为默认值？", g.label()), "恢复默认"),
        };
        let pal = cx.global::<ActiveThemeState>().palette.clone();
        let focus = w
            .use_keyed_state("settings-file-confirm-focus", cx, |w, cx| {
                let f = cx.focus_handle();
                w.focus(&f, cx);
                f
            })
            .read(cx)
            .clone();
        let weak = cx.entity().downgrade();
        let button = |id: &'static str, label: &'static str, yes: bool| {
            let h = weak.clone();
            let button = twilight_ui::BohrButton::new(id, label)
                .variant(if yes {
                    twilight_ui::BohrButtonVariant::Primary
                } else {
                    twilight_ui::BohrButtonVariant::Secondary
                })
                .on_click(move |_, _, cx| {
                    let _ = h.update(cx, |v, cx| v.resolve_file_confirmation(yes, cx));
                });
            div()
                .flex()
                .on_children_prepainted(move |b, _, cx| {
                    twilight_ui::audit::record(id.into(), b, cx)
                })
                .child(button)
        };
        let pane = div()
            .w(px(
                (w.viewport_size().width.as_f32() - 40.).clamp(240., 450.)
            ))
            .rounded(px(14.))
            .border_1()
            .border_color(pal.card_border)
            .bg(pal.card_bg)
            .text_color(pal.fg)
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(message.clone()),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(button("settings-file-cancel", "取消", false))
                    .child(button("settings-file-confirm", accept, true)),
            );
        Some(
            div()
                .id("settings-file-confirmation")
                .role(gpui::Role::Dialog)
                .aria_label(message)
                .track_focus(&focus)
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::black().opacity(0.52))
                .on_key_down(cx.listener(|v, e: &gpui::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        v.resolve_file_confirmation(false, cx);
                        cx.stop_propagation()
                    }
                }))
                .child(pane)
                .into_any_element(),
        )
    }
}
