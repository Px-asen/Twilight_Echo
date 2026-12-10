//! Input, timeline and scroll checks for the native reader. Switch documents via
//! the same occurrence/generation callback as the real provider.
use super::*;
use twilight_pages::playing_music::{LyricVoiceLayerModel, LyricWordItem};

fn plain(text: &str, i: usize) -> LyricLineModel {
    LyricLineModel {
        row_key: format!("plain-{i}"),
        start_sec: None,
        end_sec: None,
        timed: false,
        text: text.into(),
        translation: None,
        romanization: None,
        words: vec![],
        voices: vec![],
    }
}

pub(super) fn document(occurrence: &str) -> Vec<LyricLineModel> {
    if occurrence == "probe-plain" {
        return (0..18)
            .map(|i| plain(&format!("自由阅读 · 第 {} 行", i + 1), i))
            .collect();
    }
    if occurrence == "probe-voices" {
        let voices:Vec<LyricVoiceLayerModel>=serde_json::from_value(serde_json::json!([
          {"voice_key":"lead","lane":"center","role":"lead","start_sec":10.0,"end_sec":16.0,"text":"在晨雾中寻找方向","translation":"Through the mist","romanization":null,"words":[{"text":"在晨雾中","start_sec":10.0,"end_sec":13.0},{"text":"寻找方向","start_sec":13.0,"end_sec":16.0}]},
          {"voice_key":"harmony","lane":"center","role":"harmony","start_sec":11.0,"end_sec":15.0,"text":"在远方","translation":"In the distance","romanization":null,"words":[{"text":"在远方","start_sec":11.0,"end_sec":15.0}]}])).unwrap();
        return vec![
            plain("音频档案", 0),
            LyricLineModel {
                row_key: "duet".into(),
                start_sec: Some(10.),
                timed: true,
                voices,
                ..plain("在晨雾中寻找方向", 1)
            },
            LyricLineModel {
                row_key: "overlap".into(),
                start_sec: Some(12.),
                timed: true,
                words: vec![LyricWordItem {
                    text: "光".into(),
                    start_sec: 12.,
                    end_sec: 15.,
                }],
                ..plain("光", 2)
            },
        ];
    }
    [
        (0., "声音档案 / SOUND ARCHIVE", "Sound archive"),
        (4., "在晨雾中寻找方向", "Finding our way through the mist"),
        (8., "让微光穿过无声的海", "Let the light cross a silent sea"),
        (
            12.,
            "每一次回声，都有新的坐标",
            "Every echo finds a new coordinate",
        ),
        (17., "我们仍向未知的远方", "Onward, into the unknown"),
        (22., "", ""),
        (27., "终将在此留下回响", "Will leave their echoes here"),
        (
            32.,
            "继续，直到星河的另一端",
            "Until the other side of the stars",
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (time, text, translation))| LyricLineModel {
        row_key: format!("line-{i}"),
        start_sec: Some(time),
        end_sec: None,
        timed: true,
        text: text.into(),
        translation: (!translation.is_empty()).then(|| translation.into()),
        romanization: None,
        words: Vec::new(),
        voices: Vec::new(),
    })
    .collect::<Vec<_>>()
}

pub(super) async fn exercise(
    h: WindowHandle<RhineView>,
    cx: &mut AsyncApp,
    out: &Path,
    events: &Arc<Mutex<Vec<String>>>,
) -> Result<()> {
    let playback = h.update(cx, |v, _, _| v.playback.clone())?;
    let update = |cx: &mut AsyncApp, occurrence: &str, position: f64| -> Result<()> {
        let mut p = playback.clone();
        p.occurrence = Some(occurrence.into());
        p.clock.as_mut().unwrap().position = position;
        h.update(cx, |v, _, cx| v.set_playback(p, cx))?;
        Ok(())
    };
    let row = |cx: &mut AsyncApp, id: &str| -> Result<[f32; 4]> {
        cx.update_window(h.into(), |_, _, cx| {
            cx.global::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .get(id)
                .and_then(|b| b.first())
                .copied()
                .with_context(|| format!("expected native reader row {id}"))
        })?
    };
    let fresh = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            cx.global_mut::<twilight_ui::audit::NativeUiAudit>()
                .elements
                .clear()
        })
    };
    let wheel = |cx: &mut AsyncApp, dy: f32| -> Result<()> {
        cx.update_window(h.into(), |_, w, cx| {
            hidden(w)?;
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(890.), px(565.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    ..Default::default()
                }),
                cx,
            );
            Ok::<_, anyhow::Error>(())
        })??;
        Ok(())
    };
    update(cx, playback.occurrence.as_deref().unwrap(), 24.)?;
    frame(h, cx).await?;
    snap(h, cx, out, "lyrics-timed-interlude")?;
    click(h, cx, "rhine-lyric-line-5")?;
    anyhow::ensure!(
        events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.starts_with("Seek {")
                && e.contains("fixture-occurrence-1")
                && e.contains("seconds: 22.0")),
        "interlude row did not seek to its timestamp"
    );
    wheel(cx, -110.)?;
    fresh(cx);
    frame(h, cx).await?;
    let follow = row(cx, "rhine-lyric-follow")?;
    snap(h, cx, out, "lyrics-manual-follow")?;
    click(h, cx, "rhine-lyric-follow")?;
    fresh(cx);
    frame(h, cx).await?;
    anyhow::ensure!(
        row(cx, "rhine-lyric-follow").is_err(),
        "follow did not resume"
    );
    update(cx, "probe-plain", 0.)?;
    fresh(cx);
    frame(h, cx).await?;
    let first = row(cx, "rhine-lyric-plain-0")?;
    snap(h, cx, out, "lyrics-plain")?;
    let before = events
        .lock()
        .unwrap()
        .iter()
        .filter(|e| e.starts_with("Seek {"))
        .count();
    click(h, cx, "rhine-lyric-plain-0")?;
    anyhow::ensure!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.starts_with("Seek {"))
            .count()
            == before,
        "plain text sent a seek"
    );
    wheel(cx, -100.)?;
    fresh(cx);
    frame(h, cx).await?;
    let moved = row(cx, "rhine-lyric-plain-0")?;
    anyhow::ensure!(
        moved[1] < first[1] - 50. && row(cx, "rhine-lyric-follow").is_err(),
        "plain read offset or free browsing is incorrect"
    );
    update(cx, "probe-voices", 13.)?;
    fresh(cx);
    frame(h, cx).await?;
    row(cx, "rhine-lyric-duet")?;
    snap(h, cx, out, "lyrics-overlap-translation")?;
    click(h, cx, "rhine-lyric-translation")?;
    fresh(cx);
    frame(h, cx).await?;
    snap(h, cx, out, "lyrics-overlap-original")?;
    click(h, cx, "rhine-lyric-translation")?;
    let track_id = playback.current.as_ref().unwrap().id.clone();
    h.update(cx, |v, _, cx| v.set_playback(playback, cx))?;
    frame(h, cx).await?;
    click(h, cx, "rhine-lyric-locate")?;
    fresh(cx);
    frame(h, cx).await?;
    anyhow::ensure!(
        h.update(cx, |v, _, _| v.mode)? == ReadingMode::Album,
        "title did not locate the playing album"
    );
    let located = row(cx, &format!("rhine-track-{track_id}"))?;
    anyhow::ensure!(
        located[1] >= 0. && located[1] + located[3] <= 960.,
        "located track is not visible"
    );
    snap(h, cx, out, "lyrics-located-album")?;
    click(h, cx, "rhine-open-lyrics")?;
    frame(h, cx).await?;
    std::fs::write(
        out.join("reader-receipt.json"),
        serde_json::to_vec_pretty(
            &serde_json::json!({"interludeSeekSeconds":22,"timedManualFollowBounds":follow,"plainFirstBounds":first,"plainScrolledBounds":moved,"plainSentSeek":false,"plainFollowControl":false,"overlapTime":13,"occurrenceRestored":true}),
        )?,
    )?;
    Ok(())
}
