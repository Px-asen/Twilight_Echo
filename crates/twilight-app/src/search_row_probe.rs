use super::*;
#[path = "search_probe_input.rs"]
mod search_input;

fn move_to(h: H, c: &mut AsyncApp, x: f32, y: f32) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                ..Default::default()
            }),
            cx,
        );
    })?;
    draw(h, c)
}
fn snap(h: H, c: &mut AsyncApp, out: &Path, name: &str) -> anyhow::Result<Value> {
    draw(h, c)?;
    let state=h.update(c,|a,w,cx| {
        let audit=cx.global::<twilight_ui::audit::NativeUiAudit>();
        let shared=a.shared.lock().unwrap();let m=&shared.streaming;
        let values=audit.values.iter().filter(|(k,_)|k.contains("search-row-transition")||k.contains("search-favorite-transition")||k.contains("search-result-")||k.contains("search-favorite-")||k.starts_with("search-artist-")||k.starts_with("search-album-")||k.as_str()=="search-focused-row")
            .map(|(k,v)|(k.clone(),serde_json::from_str::<Value>(v).unwrap_or(json!(v)))).collect::<serde_json::Map<_,_>>();
        let bounds=audit.elements.iter().filter(|(k,_)|k.starts_with("search-result-")||k.ends_with("-hit")&&k.starts_with("search-favorite-")).map(|(k,v)|(k.clone(),json!(v))).collect::<serde_json::Map<_,_>>();
        w.render_to_image().unwrap().save(out.join(format!("{name}.png"))).unwrap();
        json!({"values":values,"bounds":bounds,"selected":m.selected_track_ids,"tracks":m.search_tracks.iter().map(|t|json!({"id":t.id,"liked":t.liked})).collect::<Vec<_>>(),"busy":m.search_status.busy,"page":a.shell.read(cx).model.active_page_id,"metadataLinks":m.search_status.metadata_links})
    })?;
    fs::write(
        out.join(format!("{name}.json")),
        serde_json::to_vec_pretty(&state)?,
    )?;
    Ok(state)
}
async fn focus_link(h: H, c: &mut AsyncApp, id: &str) -> anyhow::Result<()> {
    for _ in 0..80 {
        draw(h, c)?;
        if c.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .values
                .get(&format!("{id}-metadata"))
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .is_some_and(|v| v["focused"] == true)
        }) {
            return Ok(());
        }
        key(h, "tab", c)?;
        settle(c, 20).await;
    }
    anyhow::bail!("Tab did not focus {id}")
}
async fn metadata_inputs(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    for (id, kind, key_name) in [
        ("search-artist-1", "artists", "enter"),
        ("search-album-1", "albums", "space"),
    ] {
        focus_link(h, c, id).await?;
        let focused = snap(h, c, out, &format!("{id}-keyboard"))?;
        anyhow::ensure!(
            focused["values"][format!("{id}-focus")]["visible"] == true
                && focused["values"][format!("{id}-metadata")]["underlined"] == true,
            "metadata keyboard feedback missing: {focused}"
        );
        let b = rect(h, id, c)?;
        c.update_window(h.into(), |_, w, cx| {
            let position = point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.));
            let outside = point(px(550.), px(85.));
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: outside,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: outside,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
        })?;
        settle(c, 120).await;
        anyhow::ensure!(
            state(h, c)?["page"] == "search",
            "metadata press-release outside navigated"
        );
        focus_link(h, c, id).await?;
        key(h, key_name, c)?;
        ready(h, c, "metadata destination", |s| {
            s["page"] == kind && s["rows"] == 5
        })
        .await?;
        screenshot(h, c, out, &format!("{id}-destination"))?;
        pointer(h, "tb-back", true, c)?;
        ready(h, c, "metadata return", |s| {
            s["page"] == "search"
                && s["query"] == "Mira"
                && s["loading"] == false
                && s["total"] == 5
        })
        .await?;
    }
    Ok(())
}
pub(super) async fn run(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    pointer(h, "native-search-input", true, c)?;
    key(h, "ctrl-a", c)?;
    c.update_window(h.into(), |_, w, cx| {
        let mut k = Keystroke::parse("a")?;
        k.key_char = Some("Mira".into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, c, "local song results", |s| {
        s["query"] == "Mira" && s["loading"] == false && s["total"] == 5
    })
    .await?;
    settle(c, 360).await;
    move_to(h, c, 550., 85.)?;
    clock(c, 0);
    snap(h, c, out, "row-rest")?;
    let row = rect(h, "search-result-1-hit", c)?;
    move_to(h, c, row[0] + row[2] - 18., row[1] + 12.)?;
    let mut records = serde_json::Map::new();
    for ms in [0, 45, 90, 180] {
        clock(c, ms);
        records.insert(
            format!("row-{ms}"),
            snap(h, c, out, &format!("row-hover-{ms}"))?,
        );
    }
    clock(c, 300);
    move_to(h, c, 550., 85.)?;
    clock(c, 600);
    draw(h, c)?;
    let heart = rect(h, "search-favorite-0-hit", c)?;
    move_to(h, c, heart[0] + heart[2] / 2., heart[1] + heart[3] / 2.)?;
    for ms in [0, 40, 100, 200] {
        clock(c, 600 + ms);
        let s = snap(h, c, out, &format!("favorite-hover-{ms}"))?;
        if ms == 200 {
            anyhow::ensure!(
                (s["values"]["search-favorite-0-scale"]["scale"]
                    .as_f64()
                    .unwrap()
                    - 1.15)
                    .abs()
                    < 0.001,
                "favorite scale {s}"
            );
        }
        records.insert(format!("favorite-{ms}"), s);
    }
    clock(c, 850);
    move_to(h, c, 550., 85.)?;
    clock(c, 890);
    let leaving = snap(h, c, out, "favorite-leaving")?;
    move_to(h, c, heart[0] + heart[2] / 2., heart[1] + heart[3] / 2.)?;
    let reversed = snap(h, c, out, "favorite-reversed")?;
    anyhow::ensure!(
        leaving["values"]["search-favorite-0-scale"]["scale"]
            == reversed["values"]["search-favorite-0-scale"]["scale"],
        "favorite reversal jumped"
    );
    clock(c, 1150);
    draw(h, c)?;
    let queue = h.update(c, |a, _, _| {
        a.runtime
            .as_ref()
            .unwrap()
            .app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .map(|w| w.queue.clone())
    })?;
    // At x=rest.left-1 the enlarged native hitbox must own the click.
    super::super::super::drawer_motion_probe::input(
        h,
        point(px(heart[0] - 1.), px(heart[1] + heart[3] / 2.)),
        c,
    )?;
    // Favorites invalidate the search snapshot; wait for the replacement page,
    // including its readback, rather than sampling the asynchronous empty gap.
    for _ in 0..120 {
        draw(h, c)?;
        if h.update(c, |a, _, _| {
            let s = a.shared.lock().unwrap();
            !s.streaming.search_loading
                && s.streaming.search_tracks.len() == 5
                && s.streaming.search_tracks[0].liked
        })? {
            break;
        }
        settle(c, 50).await;
    }
    let liked = snap(h, c, out, "favorite-edge-click")?;
    anyhow::ensure!(
        liked["tracks"][0]["liked"] == true,
        "enlarged favorite edge missed: {liked}"
    );
    for (i, pref) in ["reduced", "off"].into_iter().enumerate() {
        h.update(c,|a,_,_|push_event(&a.event_queue,AppEvent::AppearanceDomainEvent(super::super::super::appearance_controller::Event::SettingsCommand(twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::SetMotionPreference(pref.into())))))?;
        settle(c, 180).await;
        clock(c, 1400 + i as u64 * 400);
        move_to(h, c, 550., 85.)?;
        pointer(h, "search-favorite-0-hit", false, c)?;
        draw(h, c)?;
        let s = snap(h, c, out, &format!("favorite-{pref}"))?;
        anyhow::ensure!(
            s["values"]["search-favorite-0-scale"]["moving"] == false
                && s["values"]["search-favorite-0-scale"]["duration"] == 0.,
            "{pref} scale kept animating"
        );
        records.insert(pref.into(), s);
    }
    // Focus the real row with a non-playing press, then use its native keys.
    let row = rect(h, "search-result-0-hit", c)?;
    move_to(h, c, row[0] + row[2] - 18., row[1] + 12.)?;
    c.update_window(h.into(), |_, w, cx| {
        let p = point(px(row[0] + row[2] - 18.), px(row[1] + 12.));
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: p,
                click_count: 1,
                modifiers: Modifiers {
                    control: true,
                    ..Default::default()
                },
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: p,
                click_count: 1,
                modifiers: Modifiers {
                    control: true,
                    ..Default::default()
                },
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(c, 100).await;
    key(h, "down", c)?;
    settle(c, 80).await;
    let down = snap(h, c, out, "row-keyboard-down")?;
    anyhow::ensure!(
        down["values"]["search-focused-row"] == 1,
        "arrow did not focus next row: {down}"
    );
    anyhow::ensure!(
        down["values"]["search-result-1-focus"]["visible"] == true
            && down["values"]["search-result-1-focus"]["width"] == 2.,
        "row keyboard outline missing: {down}"
    );
    key(h, "space", c)?;
    settle(c, 80).await;
    let selected = snap(h, c, out, "row-keyboard-select")?;
    c.update_window(h.into(), |_, w, cx| {
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke::parse("space").unwrap(),
                is_held: true,
                prefer_character_input: false,
            }),
            cx,
        );
    })?;
    settle(c, 80).await;
    let repeat = snap(h, c, out, "row-keyboard-repeat")?;
    anyhow::ensure!(
        repeat["selected"] == selected["selected"],
        "holding Space toggled selection again"
    );
    metadata_inputs(h, c, out).await?;
    let after = h.update(c, |a, _, _| {
        a.runtime
            .as_ref()
            .unwrap()
            .app()
            .playback()
            .snapshot()
            .window
            .as_ref()
            .map(|w| w.queue.clone())
    })?;
    fs::write(
        out.join("queue-preservation.json"),
        serde_json::to_vec_pretty(&json!({"before":queue,"after":after}))?,
    )?;
    anyhow::ensure!(queue == after, "favorite/selection altered playback queue");
    let before = h.update(c, |a, _, _| {
        let rt = a.runtime.as_ref().unwrap();
        let snapshot = rt.app().playback().snapshot().window.unwrap();
        let page = twilight_core::twilight_db::queue::read_queue_page(
            rt.app().db(),
            &snapshot.queue.id,
            0,
            200,
        )?;
        Ok::<_, anyhow::Error>((snapshot.queue, page.items))
    })??;
    search_input::context_row(h, 1, c)?;
    settle(c, 180).await;
    draw(h, c)?;
    pointer(h, "search-row-menu-1-item-next", true, c)?;
    ready(h, c, "context Play Next", |s| s["busy"] == false).await?;
    settle(c, 150).await;
    let next = h.update(c, |a, _, _| {
        let rt = a.runtime.as_ref().unwrap();
        let snapshot = rt.app().playback().snapshot().window.unwrap();
        let page = twilight_core::twilight_db::queue::read_queue_page(
            rt.app().db(),
            &snapshot.queue.id,
            0,
            200,
        )?;
        Ok::<_, anyhow::Error>((snapshot.queue, page.items))
    })??;
    anyhow::ensure!(
        before.0.id == next.0.id
            && before.0.selected_entry_id == next.0.selected_entry_id
            && next.1.len() == before.1.len() + 1,
        "Play Next changed selected occurrence or lost queue entries"
    );
    let position = before
        .1
        .iter()
        .position(|e| Some(&e.entry_id) == before.0.selected_entry_id.as_ref())
        .unwrap();
    anyhow::ensure!(next.1[position + 1].track_id == "a2", "Play Next used another selected row, not the clicked track");
    anyhow::ensure!(
        next.1
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != position + 1)
            .map(|(_, e)| &e.entry_id)
            .eq(before.1.iter().map(|e| &e.entry_id)),
        "Play Next did not insert immediately after current"
    );
    snap(h, c, out, "row-context-play-next")?;
    records.insert("enlargedEdgeClick".into(), true.into());
    records.insert("arrowMovesFocus".into(), true.into());
    records.insert("heldSpaceDoesNotRetoggle".into(), true.into());
    records.insert("queuePreserved".into(), true.into());
    records.insert("metadataKeyboardAndReleaseCancellation".into(), true.into());
    records.insert(
        "contextPlayNextPreservesOrderAndCurrent".into(),
        true.into(),
    );
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(&records)?,
    )?;
    Ok(())
}
