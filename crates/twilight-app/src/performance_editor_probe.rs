use super::*;
use std::path::Path;
type Db = twilight_db::TwilightDb;
pub(super) fn seed(db: &Db) -> anyhow::Result<()> {
    upsert_tracks(
        db,
        &[TrackInput {
            id: "twin-track".into(),
            source: "local".into(),
            file_path: "D:/nonexistent-fixture/twin.flac".into(),
            title: "Fixture Native Twin File".into(),
            artist: "AE".into(),
            ..Default::default()
        }],
    )?;
    db.write(|c|{c.execute_batch("DELETE FROM catalog_pending WHERE track_id='twin-track'; INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,payload,availability) VALUES('twin-source','twin-source','local','twin-track','twin-rec','{}','indexed');")?;c.execute_batch(include_str!("../../../scripts/fixtures/performance-editor.sql"))?;Ok(())})?;
    Ok(())
}
async fn press(h: H, id: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    people_personal_probe::reveal(h, id, cx).await?;
    click(h, id, cx)
}
fn view(v: &Value) -> &Value {
    &v["view"]["state"]
}
async fn select_work(h: H, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let page = wait(h, |s| s["page"]["items"].is_array(), cx).await?;
    let i = page["page"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v["id"] == "noct-work")
        .unwrap();
    press(h, &format!("people-item-{i}"), cx).await?;
    wait(h, |s| view(s)["detail"]["entity"]["id"] == "noct-work", cx).await?;
    Ok(())
}
async fn find_name(h: H, id: &str, prefix: &str, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let s = wait(
        h,
        |s| {
            view(s)["relations"]["items"]
                .as_array()
                .is_some_and(|items| items.iter().any(|r| r["entity"]["id"] == id))
        },
        cx,
    )
    .await?;
    let i = view(&s)["relations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|r| r["entity"]["id"] == id)
        .unwrap();
    press(h, &format!("people-perf-{prefix}-{i}"), cx).await
}
fn orders(db: &Db, id: &str) -> anyhow::Result<Vec<String>> {
    Ok(db.read(|c|{let mut stmt=c.prepare("SELECT to_id FROM music_exploration_relations e JOIN music_exploration_sets s ON s.id=e.set_id WHERE from_id=?1 AND kind='performance_recording' AND origin='manual' ORDER BY position")?;Ok(stmt.query_map([id],|r|r.get(0))?.collect::<Result<Vec<_>,_>>()?)})?)
}
pub(super) async fn exercise(
    h: H,
    out: &Path,
    rt: &Arc<TwilightRuntime>,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let db = rt.app().db();
    frame(h, cx).await?;
    click(h, "catalog-search-input", cx)?;
    for k in ["n", "o", "c", "t", "u", "r", "n", "e"] {
        key(h, k, cx)?;
    }
    select_work(h, cx).await?;
    press(h, "people-perf-new", cx).await?;
    wait(h, |v| view(v)["editor"]["workId"] == "noct-work", cx).await?;
    press(h, "people-perf-title", cx).await?;
    key(h, "x", cx)?;
    press(h, "people-perf-cancel", cx).await?;
    wait(h, |v| view(v)["editor"].is_null(), cx).await?;
    press(h, "people-perf-new", cx).await?;
    press(h, "people-perf-title", cx).await?;
    for k in ["l", "i", "v", "e"] {
        key(h, k, cx)?;
    }
    press(h, "people-perf-search", cx).await?;
    for k in ["g", "l", "a", "s", "s"] {
        key(h, k, cx)?;
    }
    press(h, "people-picker-scope", cx).await?;
    frame(h, cx).await?;
    click(h, "people-picker-scope-opt-1", cx)?;
    press(h, "people-perf-find", cx).await?;
    wait(h, |v| view(v)["picker"]["total"] == 14, cx).await?;
    press(h, "people-perf-next", cx).await?;
    wait(h, |v| view(v)["picker"]["offset"] == 12, cx).await?;
    people_personal_probe::reveal(h, "people-perf-prev", cx).await?;
    snap(h, out, "catalog", cx)?;
    press(h, "people-picker-scope", cx).await?;
    frame(h, cx).await?;
    click(h, "people-picker-scope-opt-0", cx)?;
    press(h, "people-perf-find", cx).await?;
    wait(h, |v| view(v)["picker"]["total"] == 2, cx).await?;
    // Focus the real recording action with a pointer, then exercise complete
    // keyboard down/up pairs. Each activation must add exactly one occurrence.
    press(h, "people-perf-add-1", cx).await?;
    wait(
        h,
        |v| {
            view(v)["editor"]["recordings"]
                .as_array()
                .is_some_and(|r| r.len() == 1)
        },
        cx,
    )
    .await?;
    key(h, "ctrl-enter", cx)?;
    frame(h, cx).await?;
    anyhow::ensure!(
        view(&state(h, cx)?)["editor"]["recordings"]
            .as_array()
            .unwrap()
            .len()
            == 1,
        "modified Enter activated the recording button"
    );
    for (stroke, expected) in [("enter", 2), ("space", 3)] {
        key(h, stroke, cx)?;
        wait(
            h,
            |v| {
                view(v)["editor"]["recordings"]
                    .as_array()
                    .is_some_and(|r| r.len() == expected)
            },
            cx,
        )
        .await?;
    }
    snap(h, out, "keyboard-added-once", cx)?;
    press(h, "people-perf-remove-0", cx).await?;
    wait(
        h,
        |v| {
            view(v)["editor"]["recordings"]
                .as_array()
                .is_some_and(|r| r.len() == 2)
        },
        cx,
    )
    .await?;
    for (stroke, expected) in [("enter", 1), ("space", 0)] {
        key(h, stroke, cx)?;
        wait(
            h,
            |v| {
                view(v)["editor"]["recordings"]
                    .as_array()
                    .is_some_and(|r| r.len() == expected)
            },
            cx,
        )
        .await?;
    }
    snap(h, out, "keyboard-removed-once", cx)?;
    for i in ["1", "0", "1"] {
        press(h, &format!("people-perf-add-{i}"), cx).await?;
    }
    press(h, "people-perf-up-2", cx).await?;
    press(h, "people-perf-down-1", cx).await?;
    press(h, "people-perf-remove-1", cx).await?;
    press(h, "people-perf-add-0", cx).await?;
    let draft = wait(
        h,
        |v| {
            view(v)["editor"]["recordings"]
                .as_array()
                .is_some_and(|x| x.len() == 3)
                && view(v)["editor"]["title"] == "live"
        },
        cx,
    )
    .await?;
    let ids = |v: &Value| {
        view(v)["editor"]["recordings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    anyhow::ensure!(ids(&draft) == ["twin-rec", "twin-rec", "noct-rec"]);
    people_personal_probe::reveal(h, "people-perf-title", cx).await?;
    snap(h, out, "draft", cx)?;
    people_personal_probe::reveal(h, "people-perf-add-1", cx).await?;
    snap(h, out, "picker", cx)?;
    press(h, "people-perf-save", cx).await?;
    wait(
        h,
        |v| view(v)["notice"] == "人工演绎已保存。" && !view(v)["relations"].is_null(),
        cx,
    )
    .await?;
    let id: String = db.read(|c| {
        Ok(c.query_row(
            "SELECT id FROM music_exploration_items WHERE kind='performance' AND title='live'",
            [],
            |r| r.get(0),
        )?)
    })?;
    anyhow::ensure!(orders(db, &id)? == ["twin-rec", "twin-rec", "noct-rec"]);
    let page = state(h, cx)?;
    let idx = view(&page)["relations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v["entity"]["id"] == id)
        .unwrap();
    press(h, &format!("people-relation-{idx}"), cx).await?;
    wait(h, |v| view(v)["detail"]["entity"]["id"] == id, cx).await?;
    press(h, "people-perf-edit-current", cx).await?;
    wait(h, |v| view(v)["editor"]["id"] == id, cx).await?;
    people_personal_probe::reveal(h, "people-perf-title", cx).await?;
    snap(h, out, "current", cx)?;
    press(h, "people-perf-cancel", cx).await?;
    press(h, "people-back", cx).await?;
    wait(h, |v| view(v)["detail"]["entity"]["id"] == "noct-work", cx).await?;
    find_name(h, &id, "edit", cx).await?;
    wait(h, |v| view(v)["editor"]["id"] == id, cx).await?;
    press(h, "people-perf-up-2", cx).await?;
    // Create a real collision after the save button is visible, before dispatching its click.
    people_personal_probe::reveal(h, "people-perf-save", cx).await?;
    db.write(|c| {
        c.execute_batch("UPDATE music_exploration_state SET revision=revision+1 WHERE id=1")?;
        Ok(())
    })?;
    click(h, "people-perf-save", cx)?;
    let stale = wait(
        h,
        |v| {
            view(v)["blocked"] == true
                && view(v)["error"]
                    .as_str()
                    .is_some_and(|s| s.contains("保留"))
        },
        cx,
    )
    .await?;
    anyhow::ensure!(ids(&stale) == ["twin-rec", "noct-rec", "twin-rec"]);
    people_personal_probe::reveal(h, "people-card-retry", cx).await?;
    snap(h, out, "conflict", cx)?;
    press(h, "people-card-retry", cx).await?;
    wait(h, |v| v["view"]["ready"] == true, cx).await?;
    db.write(|c|{c.execute_batch("CREATE TRIGGER unavailable_editor BEFORE INSERT ON music_exploration_relations WHEN NEW.kind='performance_recording' BEGIN SELECT RAISE(ABORT,'fixture storage unavailable'); END")?;Ok(())})?;
    press(h, "people-perf-save", cx).await?;
    wait(h, |v| view(v)["uncertain"] == true, cx).await?;
    anyhow::ensure!(orders(db, &id)? == ["twin-rec", "twin-rec", "noct-rec"]);
    db.write(|c| {
        c.execute_batch("DROP TRIGGER unavailable_editor")?;
        Ok(())
    })?;
    press(h, "people-card-retry", cx).await?;
    wait(
        h,
        |v| v["view"]["ready"] == true && v["view"]["canSave"] == false,
        cx,
    )
    .await?;
    people_personal_probe::reveal(h, "people-perf-ack", cx).await?;
    snap(h, out, "uncertain", cx)?;
    press(h, "people-perf-ack", cx).await?;
    press(h, "people-perf-save", cx).await?;
    wait(
        h,
        |v| {
            view(v)["editor"].is_null()
                && view(v)["notice"] == "人工演绎已保存。"
                && v["view"]["ready"] == true
        },
        cx,
    )
    .await?;
    anyhow::ensure!(orders(db, &id)? == ["twin-rec", "noct-rec", "twin-rec"]);
    find_name(h, &id, "delete", cx).await?;
    wait(h, |v| view(v)["deleteId"] == id, cx).await?;
    people_personal_probe::reveal(h, "people-perf-keep", cx).await?;
    snap(h, out, "delete", cx)?;
    press(h, "people-perf-keep", cx).await?;
    wait(h, |v| view(v)["deleteId"].is_null(), cx).await?;
    anyhow::ensure!(orders(db, &id)?.len() == 3);
    find_name(h, &id, "delete", cx).await?;
    press(h, "people-perf-confirm-delete", cx).await?;
    wait(
        h,
        |v| view(v)["notice"] == "人工演绎已删除；录音仍保留。" && v["view"]["ready"] == true,
        cx,
    )
    .await?;
    people_personal_probe::reveal(h, "people-card-retry", cx).await?;
    snap(h, out, "deleted", cx)?;
    anyhow::ensure!(orders(db, &id)?.is_empty());
    // The unified scroll must actually reach the virtual song table below the expanded graph.
    let mut reached = false;
    for _ in 0..14 {
        frame(h, cx).await?;
        reached = h.update(cx, |_, w, cx| {
            hidden(w)?;
            let audit = &cx.global::<twilight_ui::audit::NativeUiAudit>().elements;
            let area = audit["people-card-bounds"][0];
            let y = area[1] + area[3] * 0.5;
            if audit
                .get("sl-row-0")
                .and_then(|v| v.first())
                .is_some_and(|r| r[1] >= area[1] && r[1] + r[3] <= area[1] + area[3])
            {
                return Ok::<_, anyhow::Error>(true);
            }
            w.dispatch_event(
                gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                    position: gpui::point(px(area[0] + 50.), px(y)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-420.))),
                    ..Default::default()
                }),
                cx,
            );
            Ok(false)
        })??;
        if reached {
            break;
        }
    }
    anyhow::ensure!(
        reached,
        "expanded details must not hide or remove the song table"
    );
    snap(h, out, "songs-after-detail", cx)?;
    people_personal_probe::reveal(h, "people-collapse", cx).await?;
    click(h, "people-collapse", cx)?;
    wait(h, |v| v["selected"] == "", cx).await?;
    fs::write(
        out.join("receipts.json"),
        serde_json::to_vec_pretty(
            &json!({"id":id,"work":"noct-work","create":["twin-rec","twin-rec","noct-rec"],"edit":["twin-rec","noct-rec","twin-rec"],"deleteEdges":0,"songsReachable":true}),
        )?,
    )?;
    Ok(())
}
