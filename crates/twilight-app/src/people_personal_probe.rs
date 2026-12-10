//! The search result, pointer events, SQLite receipts and GPU frames come from the same hidden application.
use super::*;
use twilight_core::twilight_db::{
    PreferenceState, music_preferences::exploration as pref, music_tags as tags,
};
fn bounds(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<Option<[f32; 4]>> {
    h.update(cx, |_, _, cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements
            .get(key)
            .and_then(|v| v.first())
            .copied()
    })
}
fn visible_area(h: H, cx: &mut AsyncApp) -> anyhow::Result<Option<[f32; 4]>> {
    h.update(cx, |v, w, cx| {
        let area = cx.global::<twilight_ui::audit::NativeUiAudit>()
            .elements.get("people-card-bounds").and_then(|b| b.first()).copied()?;
        let shell = v.shell.read(cx);
        let theme = twilight_ui::ActiveThemeState::for_window(w, cx);
        let geometry = shell.resolve_geometry_with_theme(theme);
        let top = area[1].max(geometry.frame.titlebar_height);
        let mut bottom = (area[1] + area[3]).min(w.viewport_size().height.as_f32());
        if shell.model.window.has_player_bar && !geometry.player_bar.presentation.hidden
            && (!geometry.player_bar.presentation.auto_hide || shell.model.auto_hide_revealed)
        {
            if let Some(player) = geometry.custom_grid.as_ref()
                .map_or(Some(geometry.player_bar.bounds), |g| g.player_bar)
            {
                bottom = bottom.min(player.y);
            }
        }
        Some([area[0], top, area[2], (bottom - top).max(0.)])
    })
}
pub(super) async fn reveal(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..14 {
        frame(h, cx).await?;
        // The scrollport extends behind floating chrome. A point inside its
        // bounds is not necessarily exposed to the page's hitboxes.
        let Some(area) = visible_area(h, cx)? else {
            continue;
        };
        let Some(b) = bounds(h, id, cx)? else {
            continue;
        };
        let y = b[1] + b[3] / 2.;
        let lo = area[1] + 12.;
        let hi = area[1] + area[3] - 12.;
        if b[1] >= lo && b[1] + b[3] <= hi {
            return Ok(());
        }
        let center = (lo + hi) / 2.;
        h.update(cx, |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(area[0] + area[2] * 0.5), px(center)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                        px(0.),
                        px((center - y).clamp(-500., 500.)),
                    )),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
    }
    anyhow::bail!(
        "not visible: {id}, bounds {:?}, container {:?}",
        bounds(h, id, cx)?,
        visible_area(h, cx)?
    )
}
async fn press(h: H, key: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let id = format!("people-personal-{key}");
    reveal(h, &id, cx).await?;
    click(h, &id, cx)?;
    frame(h, cx).await
}
async fn select(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let page = state(h, cx)?;
    let i = page["page"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|p| p["id"] == id)
        .ok_or_else(|| anyhow::anyhow!("missing {id}"))?;
    let key = format!("people-item-{i}");
    reveal(h, &key, cx).await?;
    click(h, &key, cx)?;
    wait(h, |s| s["card"]["detail"]["entity"]["id"] == id, cx).await?;
    Ok(())
}
pub(super) async fn exercise(
    h: H,
    out: &std::path::Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    frame(h, cx).await?;
    click(h, "catalog-search-input", cx)?;
    for k in ["n", "o", "c", "t", "u", "r", "n", "e"] {
        key(h, k, cx)?;
    }
    let page = wait(h, |v| v["page"]["total"] == 13, cx).await?;
    let person = page["page"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["kind"] == "artist")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let db = rt.app().db();
    let work = "noct-work";
    select(h, work, cx).await?;
    press(h, "pref-favorite", cx).await?;
    anyhow::ensure!(
        pref::detail(db, work, "work")?.value.unwrap().state == PreferenceState::Favorite,
        "favorite not committed"
    );
    reveal(h, "people-personal-pref-ban", cx).await?;
    // A second editor writes between the displayed read and the click. No command replay.
    let external = pref::detail(db, "noct-person-11", "artist")?;
    pref::set(
        db,
        "noct-person-11",
        "artist",
        &external.token,
        PreferenceState::Favorite,
        10,
    )?;
    click(h, "people-personal-pref-ban", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        pref::detail(db, work, "work")?.value.unwrap().state == PreferenceState::Favorite
    );
    reveal(h, "people-personal-pref-discard", cx).await?;
    snap(h, out, "preference-conflict", cx)?;
    press(h, "pref-refresh", cx).await?;
    press(h, "pref-save", cx).await?;

    anyhow::ensure!(
        pref::detail(db, work, "work")?.value.unwrap().state == PreferenceState::Ban,
        "organization-only ban"
    );
    snap(h, out, "work-preference", cx)?;
    press(h, "tags-toggle", cx).await?;
    press(h, "tags-create-input", cx).await?;
    for k in ["n", "i", "g", "h", "t"] {
        key(h, k, cx)?;
        frame(h, cx).await?
    }
    press(h, "tags-create", cx).await?;
    let tag = tags::list_all_tags(db)?
        .into_iter()
        .find(|t| t.name == "night")
        .ok_or_else(|| anyhow::anyhow!("create tag not committed"))?;
    press(h, "tags-rename-0", cx).await?;
    press(h, "tags-rename-input", cx).await?;
    key(h, "ctrl-a", cx)?;
    for k in ["d", "u", "s", "k"] {
        key(h, k, cx)?;
        frame(h, cx).await?
    }
    press(h, "tags-save-name", cx).await?;
    anyhow::ensure!(
        tags::list_all_tags(db)?
            .iter()
            .any(|t| t.id == tag.id && t.name == "dusk")
    );
    press(h, "tags-assign-0", cx).await?;
    anyhow::ensure!(
        tags::snapshot(db, work, &Default::default(), None)?
            .assigned
            .total
            == 1
    );
    press(h, "tags-show-0", cx).await?;
    reveal(h, "people-personal-tags-assign-0", cx).await?;
    snap(h, out, "work-tag", cx)?;
    press(h, "tags-toggle", cx).await?;
    select(h, &person, cx).await?;
    press(h, "tags-toggle", cx).await?;
    press(h, "tags-assign-0", cx).await?;
    let q = tags::Query {
        selected: Some(tag.id.clone()),
        ..Default::default()
    };
    let d = tags::snapshot(db, &person, &q, None)?.selected.unwrap();
    anyhow::ensure!(d.members.total == 2 && d.recordings.total == 0);
    press(h, "tags-toggle", cx).await?;
    press(h, "pref-favorite", cx).await?;
    snap(h, out, "artist-preference", cx)?;
    select(h, work, cx).await?;
    reveal(h, "people-personal-pref-ban", cx).await?;
    snap(h, out, "work-return", cx)?;
    let returned = pref::detail(db, work, "work")?.value.unwrap().state;
    anyhow::ensure!(returned == PreferenceState::Ban);
    press(h, "pref-ban", cx).await?;
    let cleared = pref::detail(db, work, "work")?.value.unwrap().state;
    anyhow::ensure!(cleared == PreferenceState::None);
    press(h, "tags-toggle", cx).await?;
    press(h, "tags-delete-0", cx).await?;
    reveal(h, "people-personal-tags-delete-confirm", cx).await?;
    snap(h, out, "delete-confirmation", cx)?;
    press(h, "tags-delete-cancel", cx).await?;
    anyhow::ensure!(tags::list_all_tags(db)?.len() == 1);
    press(h, "tags-delete-0", cx).await?;
    press(h, "tags-delete-confirm", cx).await?;
    anyhow::ensure!(tags::list_all_tags(db)?.is_empty());
    fs::write(
        out.join("actions.json"),
        serde_json::to_vec_pretty(
            &json!({"work":work,"person":person,"workPreferenceAfterReturn":returned,"workPreferenceAfterCancel":cleared,"personPreference":pref::detail(db,&person,"artist")?.value.unwrap().state,"tagMembers":d.members.items,"expandedRecordings":d.recordings.total,"tagsAfterConfirmedDelete":tags::list_all_tags(db)?.len(),"hiddenWindow":true}),
        )?,
    )?;
    Ok(())
}
