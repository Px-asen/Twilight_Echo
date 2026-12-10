use super::*;
pub(super) async fn settle(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..3 {
        cx.update_window(h.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })?;
        delay(25, cx).await;
    }
    Ok(())
}
async fn take(h: H, name: &str, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    settle(h, cx).await?;
    let model=h.update(cx,|v,_,cx|{let s=v.shared.lock().unwrap();let d=&v.dialogs_host.read(cx).model;
        json!({"metadata":&s.settings_workspace.music_metadata,"filter":d.task_archive.filter(),"open":d.task_center_open,"dnd":d.do_not_disturb,
            "shownGeneration":d.task_archive.generation,"gen":v.archive.model.generation,"writing":d.task_archive.writing,"loading":d.task_archive.loading,"history":d.task_archive.notices,"toasts":v.notice_store.active.iter().map(|a|a.message.to_string()).collect::<Vec<_>>()})
    })?;
    let (mut data,pic)=cx.update_window(h.into(),|_,w,cx|{let a=cx.global::<twilight_ui::audit::NativeUiAudit>();
        Ok::<_,anyhow::Error>((json!({"boxes":a.elements,"values":a.values,"viewport":[w.viewport_size().width.as_f32(),w.viewport_size().height.as_f32()]}),w.render_to_image()?))
    })??;
    data["model"] = model;
    fs::write(
        out.join(format!("layout-{name}.json")),
        serde_json::to_vec_pretty(&data)?,
    )?;
    pic.save(out.join(format!("layout-{name}.png")))?;
    Ok(())
}
pub(super) async fn run(h: H, out: &Path, cx: &mut AsyncApp) -> anyhow::Result<()> {
    h.update(cx, |v, w, cx| {
        v.set_active_tool(Some(TitleBarTool::Settings), cx);
        v.shared.lock().unwrap().settings_workspace.active_section = SettingsSectionKey::Library;
        v.refresh_settings_projection();
        w.refresh();
        cx.notify();
    })?;
    delay(400, cx).await;
    take(h, "collapsed", out, cx).await?;
    click(h, "music-metadata-toggle", cx)?;
    delay(550, cx).await;
    take(h, "open", out, cx).await?;
    cx.update_window(h.into(), |_, w, cx| {
        let a = cx.global::<twilight_ui::audit::NativeUiAudit>();
        let y = a
            .elements
            .get("metadata-source-musicbrainz")
            .and_then(|a| a.first())
            .map(|b| b[1])
            .unwrap_or(990.);
        w.dispatch_event(
            PlatformInput::Scroll(gpui::ScrollEvent {
                position: gpui::point(px(750.), px(360.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(90. - y))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    delay(140, cx).await;
    take(h, "sources", out, cx).await?;
    click(h, "tb-notifications", cx)?;
    delay(500, cx).await;
    settle(h, cx).await?;
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ac = count.clone();
    h.update(cx, |v, _, cx| {
        for (kind, label) in [
            (ToastKind::Info, "歌曲已加入播放队列"),
            (ToastKind::Success, "歌单导出完成"),
            (ToastKind::Warning, "找不到部分本地文件"),
        ] {
            let mut req = GlobalNoticeRequest::new(kind, label).sticky(true);
            if kind == ToastKind::Success {
                let n = ac.clone();
                req = req.action("查看", move |_, _| {
                    n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                })
            }
            v.push_global_notice(req, cx);
        }
    })?;
    delay(420, cx).await;
    take(h, "center", out, cx).await?;
    click(h, "tc-filter-active", cx)?;
    delay(120, cx).await;
    take(h, "active", out, cx).await?;
    click(h, "tc-close", cx)?;
    delay(200, cx).await;
    settle(h, cx).await?;
    click(h, "tb-notifications", cx)?;
    delay(260, cx).await;
    take(h, "reopen", out, cx).await?;
    click(h, "tc-filter-all", cx)?;
    delay(120, cx).await;
    take(h, "all", out, cx).await?;
    click(h, "tc-dnd", cx)?;
    delay(120, cx).await;
    take(h, "quiet", out, cx).await?;
    h.update(cx, |v, _, cx| {
        for text in ["静音时的请求", "静音时的新内容"] {
            let n = count.clone();
            v.push_global_notice(
                GlobalNoticeRequest::new(ToastKind::Warning, text)
                    .dedupe_key("quiet-layout")
                    .action("处理", move |_, _| {
                        n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }),
                cx,
            );
        }
    })?;
    delay(320, cx).await;
    take(h, "quiet-push", out, cx).await?;
    let snapshot = h.update(cx, |v, _, cx| {
        let m = &v.dialogs_host.read(cx).model;
        (
            m.do_not_disturb,
            v.notice_store.active.len(),
            m.task_archive.filter().to_string(),
            m.task_archive
                .notices
                .iter()
                .filter(|n| n.message.starts_with("静音时"))
                .count(),
        )
    })?;
    anyhow::ensure!(
        snapshot == (true, 0, "all".into(), 1),
        "DND/filter/dedupe {snapshot:?}"
    );
    click(h, "tc-notice-0-action", cx)?;
    until(
        h,
        "quiet action",
        |_, _| count.load(std::sync::atomic::Ordering::SeqCst) == 1,
        cx,
    )
    .await?;
    click(h, "tc-clear", cx)?;
    until(
        h,
        "clear",
        |v, cx| {
            v.dialogs_host
                .read(cx)
                .model
                .task_archive
                .notices
                .is_empty()
        },
        cx,
    )
    .await?;
    fs::write(
        out.join("layout-result.json"),
        serde_json::to_vec_pretty(
            &json!({"dnd":true,"stableDedupe":true,"inboxActionRuns":1,"clearHistory":true}),
        )?,
    )?;
    Ok(())
}
