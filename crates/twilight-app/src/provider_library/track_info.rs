//! Provider rows retain their provider identity when opening the shared info dialog.
use super::*;
use twilight_pages::dialogs::{TrackTagEditorModel, track_info::TrackInfoDialogModel};

impl TwilightDesktopApp {
    pub(super) fn open_provider_track_info(
        &mut self,
        track: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let text = |key: &str| track[key].as_str().unwrap_or_default().to_owned();
        let id = text("id");
        if id.is_empty() {
            return;
        }
        let provider = text("source");
        if provider == "local" && self.load_track_info_dialog(&id, 0, cx) {
            return;
        }
        let recording = self
            .runtime
            .as_ref()
            .map(|rt| {
                twilight_core::recording_editor::RecordingEditor::open(
                    rt.app().db(),
                    &provider,
                    &id,
                )
            })
            .unwrap_or_default();
        let cover_url = self.runtime.as_ref().and_then(|rt| {
            let resolver = crate::library_projection::CoverResolver::new(rt);
            let cover = resolver.provider_reference(
                &track,
                &["coverSource", "cover", "coverUrl", "picUrlSource", "picUrl"],
            )?;
            resolver.display(&cover, twilight_core::ArtworkSize::Grid)
        });
        let duration = track["duration"]
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.)
            .unwrap_or(0.);
        let source_label = track["sourceLabel"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&provider)
            .to_owned();
        let editor = TrackTagEditorModel {
            track_id: id,
            title: text("title"),
            artist: text("artist"),
            album: text("album"),
            album_artist: track["albumArtist"]
                .as_str()
                .unwrap_or_else(|| track["artist"].as_str().unwrap_or_default())
                .to_owned(),
            codec_summary: source_label.clone(),
            ..Default::default()
        };
        let info = TrackInfoDialogModel {
            recording,
            version_source_key: twilight_core::twilight_db::playlist_migration::source_key(&track)
                .ok(),
            duration_ms: (duration * 1000.).round() as u64,
            bitrate_kbps: track["bitrate"].as_u64().unwrap_or(0) as u32,
            file_size_bytes: track["fileSize"].as_u64().unwrap_or(0),
            cover_url,
            identity_summary: format!("曲目来源：{source_label}"),
            version_count: 1,
            ..Default::default()
        };
        self.dialogs_host.update(cx, |host, cx| {
            host.model.track_editor = editor;
            host.model.track_info = info;
            host.model.active_dialog = Some(DialogKind::TrackInfo);
            cx.notify();
        });
        self.sync_recording_personal(cx);
        self.open_track_metadata(cx);
    }
}
