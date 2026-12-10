//! Drive the production export button. Substitute only the native save dialog
//! response, so the hidden probe can cover cancellation and IO failure safely.
use super::*;

fn load_fixture() -> anyhow::Result<serde_json::Value> {
    let file = std::env::var_os("TWILIGHT_GPUI_MANUAL_EXPORT")
        .ok_or_else(|| anyhow::anyhow!("manual export fixture is required"))?;
    Ok(serde_json::from_slice(&fs::read(file)?)?)
}

pub(super) fn seed(rt: &TwilightRuntime) -> anyhow::Result<()> {
    let fixture = load_fixture()?;
    let name = fixture["name"].as_str().unwrap();
    let mut items = Vec::new();
    for (index, track) in fixture["entries"].as_array().unwrap().iter().enumerate() {
        let text = |key| track[key].as_str().unwrap_or_default().to_owned();
        if index == 0 {
            db::library::upsert_tracks(rt.app().db(), &[db::library::TrackInput {
                id: text("id"), source: text("source"), title: text("title"),
                artist: text("artist"), album: text("album"), file_path: text("filePath"),
                duration: track["duration"].as_f64().unwrap(), codec: "FLAC".into(), ..Default::default()
            }])?;
        }
        items.push(personal::PlaylistItemInput {
            entry_id: Some(format!("export-{index}")), track_id: text("id"),
            source: text("source"), file_path: text("filePath"),
            snapshot_json: Some(track.to_string()), added_at: 1000 + index as i64,
        });
    }
    personal::upsert_playlist(rt.app().db(), "source", name, "manual", "", None, false, None, None, &items)?;
    Ok(())
}

async fn export(h: H, choice: Option<PathBuf>, cx: &mut AsyncApp) -> anyhow::Result<(String, Option<String>)> {
    h.update(cx, |app, _, _| app.set_manual_export_probe_choice(choice))?;
    press(h, "playlist-export-btn", false, cx).await?;
    for _ in 0..30 {
        frame(h, cx).await?;
        if let Some(result) = h.update(cx, |app, _, cx| {
            app.manual_export_probe_settled().then(|| (
                cx.global::<twilight_ui::audit::NativeUiAudit>().values
                    .get("manual-export-suggested-filename").cloned().unwrap_or_default(),
                app.local_pages.read(cx).model.maintenance.playlist_action_notice.clone(),
            ))
        })? {
            return Ok(result);
        }
    }
    anyhow::bail!("manual export click did not reach a settled result")
}

pub(super) async fn exercise(h: H, out: &Path, rt: &TwilightRuntime, cx: &mut AsyncApp) -> anyhow::Result<()> {
    let fixture = load_fixture()?;
    let files = out.join("exports");
    fs::create_dir(&files)?;
    let fail_parent = out.join("cannot-create-directory");
    fs::write(&fail_parent, b"not a directory")?;
    let mut verified = Vec::new();
    let before = personal::get_playlist_items(rt.app().db(), "source")?.into_iter()
        .map(|row| row.entry_id).collect::<Vec<_>>();
    anyhow::ensure!(before.len() == 5, "fixture must retain repeated and detached occurrences");
    let mut previous_notice = None;
    for format in ["m3u8", "m3u", "pls"] {
        if format != "m3u8" {
            press(h, "manual-export-format", false, cx).await?;
            frame(h, cx).await?;
            press(h, &format!("manual-export-{format}"), false, cx).await?;
            frame(h, cx).await?;
        }
        let document = &fixture["files"][format];
        let filename = document["name"].as_str().unwrap();
        let expected = document["contents"].as_str().unwrap().as_bytes();
        let destination = files.join(filename);
        let pick = if format == "m3u8" { files.join("without-extension") } else { destination.clone() };
        let (suggested, notice) = export(h, Some(pick.clone()), cx).await?;
        let written = if format == "m3u8" { pick.with_extension("m3u8") } else { destination };
        anyhow::ensure!(suggested == filename, "expected {filename}, got suggested {suggested}");
        let actual = fs::read(&written)?;
        anyhow::ensure!(actual == expected, "{format} bytes differ: {}", String::from_utf8_lossy(&actual));
        let expected_notice = format!("已导出 {} 歌单", format.to_ascii_uppercase());
        anyhow::ensure!(notice.as_deref() == Some(expected_notice.as_str()), "unexpected export notice: {notice:?}");
        shot(h, out, &format!("manual-export-{format}-saved"), cx)?;
        verified.push(json!({"format":format,"suggested":suggested,"written":written,"bytes":actual.len(),"notice":notice}));
        previous_notice = notice;
    }
    let (_, cancelled) = export(h, None, cx).await?;
    anyhow::ensure!(cancelled == previous_notice && fs::read_dir(&files)?.count() == 3,
        "cancel changed the previous action or wrote a file");
    shot(h, out, "manual-export-cancelled", cx)?;
    let (_, failure) = export(h, Some(fail_parent.join("write.pls")), cx).await?;
    anyhow::ensure!(failure.is_some() && failure != previous_notice && fs::read(&fail_parent)? == b"not a directory",
        "write failure missing from page history or overwrote existing data");
    shot(h, out, "manual-export-write-failed", cx)?;
    let reopened = db::TwilightDb::open(rt.app().db().path().unwrap())?;
    let after = personal::get_playlist_items(&reopened, "source")?.into_iter()
        .map(|row| row.entry_id).collect::<Vec<_>>();
    anyhow::ensure!(before == after, "export changed persisted membership order");
    let stats = h.update(cx, |_, _, cx| {
        let audit = cx.global::<twilight_ui::audit::NativeUiAudit>();
        audit.values.get("manual-stats-label-layout")
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .and_then(|layout| layout["lines"][0]["text"].as_str().map(str::to_owned))
    })?;
    fs::write(out.join("result.json"), serde_json::to_vec_pretty(&json!({
        "completed":true, "files":verified, "cancelUnchanged":true, "writeError":failure,
        "membership":after, "stats":stats, "picker":"injected response at native dialog boundary"
    }))?)?;
    Ok(())
}
