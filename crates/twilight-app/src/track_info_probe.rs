//! Hidden native TrackInfo interactions against the same metadata fixture as Electron.
use super::*;
#[path = "version_entries_probe.rs"]
mod version_entries;
pub(super) fn seed(rt: &TwilightRuntime) -> anyhow::Result<()> {
    while !db::local_catalog::backfill_batch(rt.app().db(), 200)?.complete {}
    let s = db::music_ratings::RecordingSelection::read(rt.app().db(), "local", "a1", 0, None)?;
    let id = s.detail.unwrap().entity_id;
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../scripts/fixtures/track-info-data.json"
    ))?;
    rt.app().db().write(|tx|{
        let target=fixture["target"].as_str().unwrap();let r=&fixture["reference"];
        tx.execute("INSERT INTO identity_targets(id,provider,kind,external_id,name) VALUES(?1,?2,?3,?4,'01 · Daybreak')",(target,r["provider"].as_str(),r["kind"].as_str(),r["value"].as_str()))?;
        tx.execute("INSERT INTO metadata_identity_refs(provider,kind,id_type,value,target_id) VALUES(?1,?2,?3,?4,?5)",(r["provider"].as_str(),r["kind"].as_str(),r["idType"].as_str(),r["value"].as_str(),target))?;
        tx.execute("INSERT INTO metadata_identity_links(id,entity_id,kind,revision,target_id,state) VALUES('track-info-link',?1,'recording',1,?2,'confirmed') ON CONFLICT(entity_id,kind) DO UPDATE SET revision=1,target_id=excluded.target_id,state='confirmed'",(&id,target))?;
        tx.execute("INSERT INTO metadata_credit_sets(target_id,provider,revision,truncated) VALUES(?1,'musicbrainz',1,0)",[target])?;
        for(i,c)in fixture["credits"].as_array().unwrap().iter().enumerate(){tx.execute("INSERT INTO metadata_credits(target_id,provider,position,payload) VALUES(?1,'musicbrainz',?2,?3)",(target,i as i64,c.to_string()))?;}
        Ok(())
    })?;
    Ok(())
}
async fn reach(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    for _ in 0..20 {
        frame(h, cx).await?;
        let b = cx.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|v| v.first())
                .copied()
        });
        if b.is_some_and(|b| b[1] + b[3] / 2. > 8. && b[1] + b[3] / 2. < 660.) {
            return press(h, id, false, cx).await;
        }
        scroll(
            h,
            if b.is_some_and(|b| b[1] < 8.) {
                220.
            } else {
                -220.
            },
            cx,
        )
        .await?;
    }
    anyhow::bail!("TrackInfo control not reachable: {id}")
}
fn capture(h: H, out: &Path, name: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    shot(h, out, name, cx)?;
    h.update(cx, |v, _, cx| {
        fs::write(
            out.join(format!("{name}-model.json")),
            serde_json::to_vec_pretty(&v.dialogs_host.read(cx).model.track_info).unwrap(),
        )
    })??;
    Ok(())
}
fn checkpoint(h: H, out: &Path, phase: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    use std::io::Write;
    let state = h.update(cx, |v, w, cx| {
        let m = &v.dialogs_host.read(cx).model.track_info;
        json!({"phase":phase,"focus":format!("{:?}",w.focused(cx)),"tab":m.active_tab,
            "draft":m.recording.draft,"ratingError":m.recording.error,
            "metadataError":m.metadata.error,"dialog":format!("{:?}",v.dialogs_host.read(cx).model.active_dialog)})
    })?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out.join("track-info-stages.jsonl"))?;
    writeln!(file, "{state}")?;
    Ok(())
}
async fn open_info(
    h: H,
    index: usize,
    cx: &mut AsyncApp,
) -> anyhow::Result<Option<gpui::FocusHandle>> {
    frame(h, cx).await?;
    let trigger = cx.update_window(h.into(), |_, w, cx| {
        hidden(w)?;
        let b = cx.global::<twilight_ui::audit::NativeUiAudit>().elements
            [&format!("sl-row-{index}-title")][0];
        let position = gpui::point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
        w.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        let trigger = w.focused(cx);
        w.dispatch_event(
            gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: gpui::MouseButton::Left,
                position,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        Ok::<_, anyhow::Error>(trigger)
    })??;
    ready(h, cx).await?;
    Ok(trigger)
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    checkpoint(h, out, "exercise-start", cx)?;
    let result = exercise_body(h, out, rt, cx).await;
    if result.is_err() {
        let _ = capture(h, out, "info-failure", cx);
    }
    fs::write(
        out.join("track-info-run.json"),
        serde_json::to_vec_pretty(
            &json!({"passed":result.is_ok(),"error":result.as_ref().err().map(|e|format!("{e:#}")),"phase":"before-window-close"}),
        )?,
    )?;
    let closed = h.update(cx, |_, w, _| w.remove_window());
    fs::write(
        out.join("track-info-window-closed.json"),
        serde_json::to_vec_pretty(
            &json!({"closed":closed.is_ok(),"error":closed.as_ref().err().map(|e|format!("{e:#}"))}),
        )?,
    )?;
    result?;
    closed?;
    Ok(())
}
async fn exercise_body(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let trigger = open_info(h, 1, cx).await?;
    capture(h, out, "info-local-all", cx)?;
    let m = h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.track_info.metadata.clone()
    })?;
    anyhow::ensure!(
        m.error.is_empty() && m.credits["total"] == 2,
        "metadata: {} {:?}",
        m.error,
        m.detail
    );
    let id = m.review.scope_entity;
    reach(h, "ti-tab-curation", cx).await?;
    capture(h, out, "info-local-rating", cx)?;
    for n in 0..12 {
        checkpoint(h, out, &format!("keyboard-{n}-before-tab"), cx)?;
        key(h, "tab", cx)?;
        checkpoint(h, out, &format!("keyboard-{n}-after-tab"), cx)?;
        key(h, "end", cx)?;
        checkpoint(h, out, &format!("keyboard-{n}-after-end"), cx)?;
        ready(h, cx).await?;
        checkpoint(h, out, &format!("keyboard-{n}-settled"), cx)?;
        if h.update(cx, |v, _, cx| {
            v.dialogs_host.read(cx).model.track_info.recording.draft == Some(10)
        })? {
            break;
        }
    }
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.track_info.recording.draft == Some(10)
    })?);
    capture(h, out, "info-rating-draft", cx)?;
    checkpoint(h, out, "before-rating-save", cx)?;
    reach(h, "ti-rating-save", cx).await?;
    ready(h, cx).await?;
    anyhow::ensure!(
        db::music_ratings::recording_detail(rt.app().db(), &id)?
            .value
            .unwrap()
            .steps
            == Some(10)
    );
    capture(h, out, "info-rating-saved", cx)?;
    reach(h, "ti-rating-refresh", cx).await?;
    reach(h, "ti-rating-history", cx).await?;
    scroll(h, -1000., cx).await?;
    capture(h, out, "info-rating-history", cx)?;
    reach(h, "ti-tab-credits", cx).await?;
    capture(h, out, "info-local-credits", cx)?;
    reach(h, "ti-credits-refresh", cx).await?;
    capture(h, out, "info-credits-refreshed", cx)?;
    reach(h, "ti-identity-read-identity", cx).await?;
    reach(h, "ti-identity-identity-history", cx).await?;
    scroll(h, -1000., cx).await?;
    capture(h, out, "info-identity-history", cx)?;
    key(h, "enter", cx)?;
    ready(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .track_info
            .metadata
            .review
            .history
            .is_none())?,
        "Enter must toggle identity history exactly once"
    );
    key(h, "enter", cx)?;
    ready(h, cx).await?;
    let saved_rating = db::music_ratings::recording_detail(rt.app().db(), &id)?;
    rt.app().db().write(|tx| {
        tx.execute(
            "DELETE FROM metadata_credits WHERE target_id='track-info-recording'",
            [],
        )?;
        Ok(())
    })?;
    reach(h, "ti-credits-refresh", cx).await?;
    capture(h, out, "info-credits-empty", cx)?;
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        v.dialogs_host.read(cx).model.track_info.metadata.credits["total"] == 0
    })?);
    rt.app().db().write(|tx|{for(i,c)in m.credits["items"].as_array().unwrap().iter().enumerate(){tx.execute("INSERT INTO metadata_credits(target_id,provider,position,payload) VALUES('track-info-recording','musicbrainz',?1,?2)",(i as i64,c.to_string()))?;}Ok(())})?;
    reach(h, "ti-credits-refresh", cx).await?;
    reach(h, "ti-credits-person-0", cx).await?;
    for _ in 0..15 {
        frame(h, cx).await?;
        if h.update(cx, |v, _, cx| {
            v.dialogs_host
                .read(cx)
                .track_exploration
                .as_ref()
                .is_some_and(|p| !p.read(cx).card.is_null())
        })? {
            break;
        }
    }
    scroll(h, -1000., cx).await?;
    capture(h, out, "info-credit-exploration", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .track_exploration
            .as_ref()
            .is_some_and(|p| {
                let p = p.read(cx);
                !p.card.is_null() && p.card["detail"]["entity"].is_null() && p.card_error.is_empty()
            }))?,
        "exact-reference exploration did not resolve"
    );
    reach(h, "ti-credits-exploration-close", cx).await?;
    checkpoint(h, out, "exploration-closed", cx)?;
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    checkpoint(h, out, "escape-after-exploration", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .active_dialog
            .is_none())?,
        "Escape must close after its focused exploration control disappears"
    );
    anyhow::ensure!(
        h.update(cx, |_, w, cx| w.focused(cx))? == trigger,
        "closing TrackInfo must return focus to its song title trigger"
    );
    rt.app().db().write(|tx|{tx.execute("UPDATE metadata_identity_links SET state='unresolved',target_id=NULL,revision=revision+1 WHERE entity_id=?",[&id])?;Ok(())})?;
    let trigger = open_info(h, 1, cx).await?;
    capture(h, out, "info-local-unconfirmed", cx)?;
    anyhow::ensure!(rt.app().db().read(|c| Ok(c.query_row("SELECT state='unresolved' AND target_id IS NULL FROM metadata_identity_links WHERE entity_id=?", [&id], |r| r.get::<_, bool>(0))?))?, "unconfirmed source link must be stored without a target");
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        let m = &v.dialogs_host.read(cx).model.track_info.metadata;
        m.detail["link"].is_null() && m.detail["targetId"].is_null() && m.credits.is_null()
    })?);
    key(h, "escape", cx)?;
    ready(h, cx).await?;
    checkpoint(h, out, "escape-after-unconfirmed", cx)?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .active_dialog
            .is_none())?,
        "Escape must close the unconfirmed dialog"
    );
    anyhow::ensure!(
        h.update(cx, |_, w, cx| w.focused(cx))? == trigger,
        "unconfirmed TrackInfo must restore its trigger"
    );
    let trigger = open_info(h, 0, cx).await?;
    capture(h, out, "info-online-empty", cx)?;
    let close_focus = h.update(cx, |_, w, cx| w.focused(cx))?;
    for _ in 0..6 {
        key(h, "tab", cx)?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        h.update(cx, |_, w, cx| w.focused(cx))? == close_focus,
        "Tab must stay inside the six-control empty dialog"
    );
    for _ in 0..6 {
        key(h, "shift-tab", cx)?;
        frame(h, cx).await?;
    }
    anyhow::ensure!(
        h.update(cx, |_, w, cx| w.focused(cx))? == close_focus,
        "Shift+Tab must wrap inside the dialog"
    );
    anyhow::ensure!(h.update(cx, |v, _, cx| {
        let m = &v.dialogs_host.read(cx).model.track_info;
        m.metadata.selection.total == 0
            && m.metadata.error.is_empty()
            && m.recording.selection.total == 0
    })?);
    key(h, "enter", cx)?;
    ready(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, cx| v
            .dialogs_host
            .read(cx)
            .model
            .active_dialog
            .is_none())?,
        "Enter on close must dismiss TrackInfo"
    );
    anyhow::ensure!(
        h.update(cx, |_, w, cx| w.focused(cx))? == trigger,
        "Enter close must restore its trigger"
    );
    fs::write(
        out.join("track-info-result.json"),
        serde_json::to_vec_pretty(
            &json!({"hidden":true,"realCatalog":true,"keyboardDraftSaved":true,"recording":id,"savedRating":saved_rating,"realRating":db::music_ratings::recording_detail(rt.app().db(),&id)?,"credits":m.credits["items"]}),
        )?,
    )?;
    if std::env::var_os("TWILIGHT_GPUI_VERSION_ENTRIES").is_some() {
        version_entries::run(h, out, rt, cx).await?;
    }
    Ok(())
}
