use super::*;

pub(super) async fn capture(
    h: WindowHandle<TwilightDesktopApp>,
    name: &str,
    out: &std::path::Path,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    click(h, "settings-search-input", cx)?;
    frame(h, cx).await?;
    for key_char in ["p", "r", "e", "v", "i", "o", "u", "s"] {
        key(h, key_char, cx)?;
    }
    frame(h, cx).await?;
    h.update(cx, |v, w, _| {
        let s = v.shared.lock().unwrap();
        let model = &s.settings_workspace;
        anyhow::ensure!(
            model.search_query == "previous",
            "search input contained {:?}",
            model.search_query
        );
        anyhow::ensure!(
            twilight_ui::workspaces::search_settings_items(&model.search_query)
                [model.search_selected]
                .id
                == "previous-action",
            "different first result"
        );
        w.render_to_image()?
            .save(out.join(format!("gpui-{name}-results.png")))?;
        Ok::<_, anyhow::Error>(())
    })??;
    key(h, "enter", cx)?;
    frame(h, cx).await?;
    let bounds = h.update(cx, |v, w, cx| {
        let s = v.shared.lock().unwrap();
        let m = &s.settings_workspace;
        anyhow::ensure!(
            m.search_query.is_empty()
                && m.active_anchor.as_deref() == Some("previous-action")
                && m.search_anchor_revision == Some(m.anchor_revision),
            "search not committed"
        );
        let marks = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
        let row = marks["settings-target-previous-action"][0];
        let nav = marks["settings-navigation"][0];
        let group = marks["settings-target-@settings-section"][0];
        anyhow::ensure!(
            row[1]
                >= if name == "compact" {
                    nav[1] + nav[3]
                } else {
                    40.
                }
                && row[1] + row[3] < w.viewport_size().height.as_f32(),
            "search target is clipped: {row:?}"
        );
        w.render_to_image()?
            .save(out.join(format!("gpui-{name}-selected.png")))?;
        Ok::<_, anyhow::Error>(serde_json::json!({"target":row,"navigation":nav,"section":group}))
    })??;
    // No second click: keyboard focus must have moved from the search input onto the actual select.
    let direction = if name == "compact" { "end" } else { "home" };
    key(h, direction, cx)?;
    frame(h, cx).await?;
    let previous = h.update(cx, |v, _, _| {
        serde_json::to_value(
            v.runtime
                .as_ref()
                .unwrap()
                .app()
                .settings()
                .snapshot()
                .previous_button_action,
        )
    })??;
    anyhow::ensure!(
        previous
            == if name == "compact" {
                "previous"
            } else {
                "restart"
            },
        "focused select did not commit: {previous}"
    );
    fs::write(
        out.join(format!("native-{name}.json")),
        serde_json::to_vec_pretty(
            &serde_json::json!({"hidden":true,"query":"previous","action":direction,"persisted":previous,"geometry":bounds}),
        )?,
    )?;
    Ok(())
}
