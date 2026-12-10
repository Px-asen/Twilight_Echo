//! Bounded search selection, including a real SQLite page replacement.
use super::*;

pub(super) fn seed(rt: &TwilightRuntime, profile: &Path) -> anyhow::Result<()> {
    use twilight_core::twilight_db::library::{TrackInput, upsert_tracks};
    rt.app().update_settings(|s| {
        s.track_activation_mode = twilight_core::TrackActivationMode::DoubleClick
    })?;
    let tracks = (0..36)
        .map(|i| {
            let id = format!("w{i:02}");
            TrackInput {
                file_path: profile
                    .join("music")
                    .join(format!("{id}.wav"))
                    .to_string_lossy()
                    .into_owned(),
                title: format!("{id} Sample"),
                id,
                artist: "Windowband".into(),
                album: "Window".into(),
                source: "local".into(),
                duration: 45.,
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    upsert_tracks(rt.app().db(), &tracks)?;
    Ok(())
}

pub(super) async fn search(h: H, c: &mut AsyncApp, text: &str, total: usize) -> anyhow::Result<()> {
    pointer(h, "native-search-input", true, c)?;
    key(h, "ctrl-a", c)?;
    c.update_window(h.into(), |_, w, cx| {
        let mut k = Keystroke::parse("a")?;
        k.key_char = Some(text.into());
        w.dispatch_keystroke(k, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    ready(h, c, "song search", |s| {
        s["query"] == text && s["loading"] == false && s["total"] == total
    })
    .await?;
    settle(c, 120).await;
    draw(h, c)
}

pub(super) async fn click(
    h: H,
    c: &mut AsyncApp,
    row: usize,
    modifiers: Modifiers,
    count: usize,
) -> anyhow::Result<()> {
    let id = format!("search-result-{row}-hit");
    reveal(h, c, &id).await?;
    let [x, y, width, _] = rect(h, &id, c)?;
    c.update_window(h.into(), |_, w, cx| {
        let position = point(px(x + width - 18.), px(y + 12.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                modifiers,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: count,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                modifiers,
                click_count: count,
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(c, 100).await;
    draw(h, c)
}

async fn wheel(h: H, c: &mut AsyncApp, delta: f32) -> anyhow::Result<()> {
    c.update_window(h.into(), |_, w, cx| {
        let position = point(px(540.), px(374.));
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(c, 130).await;
    draw(h, c)
}
async fn reveal(h: H, c: &mut AsyncApp, id: &str) -> anyhow::Result<()> {
    for _ in 0..4 {
        let b = rect(h, id, c)?;
        let mid = b[1] + b[3] * 0.5;
        if (45.0..600.0).contains(&mid) {
            return Ok(());
        }
        wheel(h, c, 350. - mid).await?;
    }
    anyhow::bail!(
        "cannot scroll search surface to {id}: {:?}",
        rect(h, id, c)?
    )
}
async fn page_button(h: H, c: &mut AsyncApp, id: &str) -> anyhow::Result<()> {
    reveal(h, c, id).await?;
    pointer(h, id, true, c)
}

fn sample(
    h: H,
    c: &mut AsyncApp,
    out: &Path,
    sequence: &mut Vec<Value>,
    name: &str,
    selected: &[usize],
    photo: bool,
) -> anyhow::Result<Value> {
    draw(h, c)?;
    let v=h.update(c,|app,w,_| {
        let state=app.shared.lock().unwrap();let m=&state.streaming;
        let playback=app.runtime.as_ref().unwrap().app().playback().snapshot();
        let queue=playback.window.as_ref().unwrap();
        if photo {w.render_to_image()?.save(out.join(format!("{name}.png")))?;}
        Ok::<_,anyhow::Error>(json!({"name":name,"ids":m.search_tracks.iter().map(|t|&t.id).collect::<Vec<_>>(),"selected":m.search_tracks.iter().enumerate().filter(|(_,t)|m.selected_track_ids.contains(&t.id)).map(|(i,_)|i).collect::<Vec<_>>(),"anchor":m.search_status.selection_anchor,"query":m.search_query,"offset":m.search_status.offset,"total":m.search_total,"queueId":queue.queue.id,"queueRevision":queue.queue.revision,"current":queue.current.as_ref().map(|r|&r.track_id),"transport":format!("{:?}",playback.clock.state)}))
    })??;
    sequence.push(v.clone());
    fs::write(
        out.join("sequence.json"),
        serde_json::to_vec_pretty(sequence)?,
    )?;
    anyhow::ensure!(
        v["selected"] == json!(selected),
        "{name}: expected {selected:?}: {v}"
    );
    Ok(v)
}

pub(super) async fn run(h: H, c: &mut AsyncApp, out: &Path) -> anyhow::Result<()> {
    search(h, c, "Mira", 5).await?;
    let mut rows = Vec::new();
    let plain = Modifiers::default();
    let ctrl = Modifiers {
        control: true,
        ..plain
    };
    let meta = Modifiers {
        platform: true,
        ..plain
    };
    let shift = Modifiers {
        shift: true,
        ..plain
    };
    macro_rules! check {
        ($name:literal,$ids:expr) => {
            sample(h, c, out, &mut rows, $name, $ids, false)?
        };
    }
    let initial = check!("initial", &[]);
    click(h, c, 3, shift, 1).await?;
    check!("no-anchor-shift", &[]);
    click(h, c, 0, ctrl, 1).await?;
    click(h, c, 3, meta, 1).await?;
    check!("ctrl-and-platform", &[0, 3]);
    click(h, c, 1, shift, 1).await?;
    sample(
        h,
        c,
        out,
        &mut rows,
        "range-replaces-disjoint",
        &[1, 2, 3],
        true,
    )?;
    click(
        h,
        c,
        4,
        Modifiers {
            control: true,
            ..shift
        },
        1,
    )
    .await?;
    check!("ctrl-shift-keeps-anchor", &[3, 4]);
    click(h, c, 2, plain, 1).await?;
    check!("plain-toggle", &[2, 3, 4]);
    pointer(h, "search-clear-selection", true, c)?;
    settle(c, 100).await;
    check!("toolbar-clear", &[]);
    click(h, c, 1, shift, 1).await?;
    check!("no-anchor-after-clear", &[]);
    key(h, "ctrl-a", c)?;
    settle(c, 100).await;
    check!("select-all", &[0, 1, 2, 3, 4]);
    click(h, c, 2, shift, 1).await?;
    let before = check!("all-anchor-zero", &[0, 1, 2]);
    anyhow::ensure!(
        before["queueId"] == initial["queueId"]
            && before["queueRevision"] == initial["queueRevision"],
        "selection altered playback queue"
    );
    pointer(h, "search-clear-selection", true, c)?;
    settle(c, 100).await;
    click(h, c, 2, ctrl, 1).await?;
    click(h, c, 2, plain, 1).await?;
    click(h, c, 2, plain, 2).await?;
    for _ in 0..80 {
        if h.update(c, |a, _, _| {
            a.runtime
                .as_ref()
                .unwrap()
                .app()
                .playback()
                .snapshot()
                .window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .is_some_and(|r| r.track_id == "a5")
        })? {
            break;
        }
        settle(c, 50).await;
    }
    let activated = check!("double-after-last-selected", &[]);
    anyhow::ensure!(
        activated["current"] == "a5" && activated["transport"] == "Playing",
        "double-click did not play intended row {activated}"
    );
    h.update(c, |a, _, _| {
        a.runtime.as_ref().unwrap().app().playback().pause()
    })??;
    click(h, c, 0, ctrl, 1).await?;
    search(h, c, "Daybreak", 1).await?;
    check!("changed-query-overlapping-track", &[]);
    search(h, c, "Windowband", 36).await?;
    click(h, c, 2, ctrl, 1).await?;
    check!("first-page-checked", &[2]);
    let header = rect(h, "native-search-header", c)?;
    wheel(h, c, -520.).await?;
    let moved = rect(h, "native-search-header", c)?;
    anyhow::ensure!(
        (header[1] - moved[1] - 520.).abs() < 2.,
        "search header did not scroll with table: {header:?} -> {moved:?}"
    );
    h.update(c,|_,w,cx|{w.render_to_image()?.save(out.join("long-scrolled.png"))?;fs::write(out.join("document-scroll.json"),serde_json::to_vec_pretty(&json!({"beforeHeader":header,"afterHeader":moved,"scroll":cx.global::<twilight_ui::audit::NativeUiAudit>().values.get("search-document-scroll")}))?)?;Ok::<_,anyhow::Error>(())})??;
    pointer(h, "search-document-top", true, c)?;
    let mut ys = vec![];
    // Observe committed frames only. Forcing a second synchronous layout here can
    // consume the interval we are trying to sample after the click.
    for _ in 0..140 {
        let Some(y) = c.update(|cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get("native-search-header")
                .and_then(|b| b.first())
                .map(|b| b[1])
        }) else {
            settle(c, 12).await;
            continue;
        };

        ys.push(y);
        if (y - header[1]).abs() < 1. {
            break;
        }
        settle(c, 12).await;
    }
    let actual = c.update(|cx| {
        cx.global::<twilight_ui::audit::NativeUiAudit>()
            .values
            .get("search-document-return-motion")
            .and_then(|v| serde_json::from_str::<Value>(v).ok())
    });
    fs::write(
        out.join("return-to-top.json"),
        serde_json::to_vec_pretty(&json!({"nativeScroll":actual,"header":ys}))?,
    )?;
    anyhow::ensure!(
        actual
            .as_ref()
            .is_some_and(|v| v["samples"].as_array().is_some_and(|s| s
                .iter()
                .any(|v| v[1].as_f64().is_some_and(|y| y > -490. && y < -60.))))
            && ys.last().is_some_and(|y| (*y - header[1]).abs() < 1.),
        "scroll-to-top did not animate/reach header: {actual:?}, {ys:?}"
    );
    page_button(h, c, "search-next").await?;
    ready(h, c, "second page", |s| {
        s["offset"] == 30 && s["loading"] == false
    })
    .await?;
    check!("second-page-drops-missing", &[]);
    click(h, c, 1, shift, 1).await?;
    check!("page-two-no-selection", &[]);
    page_button(h, c, "search-previous").await?;
    ready(h, c, "back to first page", |s| {
        s["offset"] == 0 && s["loading"] == false
    })
    .await?;
    click(h, c, 29, ctrl, 1).await?;
    let old = check!("old-last-selected", &[29]);
    h.update(c, |a, _, _| {
        use twilight_core::twilight_db::library::{TrackInput, get_track_by_id, upsert_tracks};
        let db = a.runtime.as_ref().unwrap().app().db();
        let track = get_track_by_id(db, "a1")?.unwrap();
        upsert_tracks(
            db,
            &[TrackInput {
                id: track.id,
                file_key: track.file_key,
                file_path: track.portable_path,
                title: track.title,
                artist: "Windowband".into(),
                album: track.album,
                source: track.source,
                duration: track.duration,
                added_at: track.added_at,
                codec: track.codec,
                sample_rate: track.sample_rate,
                bits_per_sample: track.bits_per_sample,
                is_lossless: true,
                ..Default::default()
            }],
        )?;
        Ok::<_, anyhow::Error>(())
    })??;
    page_button(h, c, "search-next").await?;
    ready(h, c, "overlapping second page", |s| {
        s["offset"] == 30 && s["total"] == 37 && s["loading"] == false
    })
    .await?;
    let replaced = check!("overlap-new-page", &[0]);
    anyhow::ensure!(replaced["ids"][0] == old["ids"][29]);
    click(h, c, 2, shift, 1).await?;
    sample(
        h,
        c,
        out,
        &mut rows,
        "old-ordinal-clamped-to-new-page",
        &[2, 3, 4, 5, 6],
        true,
    )?;
    fs::write(
        out.join("result.json"),
        serde_json::to_vec_pretty(&json!({"passed":true,"sequence":rows}))?,
    )?;
    Ok(())
}
