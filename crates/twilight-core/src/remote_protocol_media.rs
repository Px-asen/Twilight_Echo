use super::*;
use twilight_db::{catalog, library};
impl TwilightRuntime {
    pub(super) async fn remote_protocol_artwork(&self, reference: Option<&str>) -> Option<String> {
        let mut reference = reference?.to_owned();
        if reference.starts_with("twilight-media://image/native-") {
            reference = self
                .artwork()
                .observe(&reference, crate::ArtworkSize::Grid)?
                .to_string();
        }
        let paths = self.app.paths();
        let mut roots = vec![paths.cover_cache_dir.clone()];
        if let Some(root) = &paths.legacy_userdata_dir {
            roots.extend([
                root.join("music-cache/cover-cache"),
                root.join("cover-cache"),
            ]);
        }
        tokio::task::spawn_blocking(move || {
            crate::hub::remote_catalog::read_preview(&reference, roots)
        })
        .await
        .ok()?
    }
    pub(super) async fn remote_protocol_media(
        &self,
        env: &Envelope,
        principal: Option<&str>,
    ) -> Result<Value> {
        let p = &env.payload;
        match env.name.as_str() {
            "library.info" => {
                only(p, &[])?;
                Ok(
                    json!({"libraryId":self.remote_protocol_library_id()?,"streamFormats":["flac","mp3","m4a","alac","aac","wav","ogg","opus","aiff","ape","wv"]}),
                )
            }
            "media.resolve" | "media.lyrics" => {
                only(
                    p,
                    if env.name == "media.resolve" {
                        &["libraryId", "sourceId", "sourceVersion"][..]
                    } else {
                        &["libraryId", "sourceId"]
                    },
                )?;
                let principal = principal.ok_or(Failure("FORBIDDEN"))?;
                if text(&p["libraryId"], 128)? != self.remote_protocol_library_id()? {
                    return Err(Failure("NOT_FOUND"));
                }
                let id = text(&p["sourceId"], 128)?;
                let track = self.remote_protocol_source(id)?;
                if env.name == "media.lyrics" {
                    return self.remote_protocol_lyrics(&track, id).await;
                }
                if track["source"] != "local"
                    || !track["subTrack"].is_null()
                    || !track["cueRange"].is_null()
                {
                    return Err(Failure("UNSUPPORTED_CAPABILITY"));
                }
                let raw = track["filePath"].as_str().ok_or(Failure("NOT_FOUND"))?;
                let path = std::fs::canonicalize(raw).map_err(|_| Failure("NOT_FOUND"))?;
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ![
                    "flac", "mp3", "m4a", "mp4", "alac", "aac", "wav", "wave", "ogg", "oga",
                    "opus", "aiff", "aif", "ape", "wv",
                ]
                .contains(&ext.as_str())
                {
                    return Err(Failure("UNSUPPORTED_CAPABILITY"));
                }
                let settings = self.app.settings().snapshot();
                if !settings
                    .library_folders
                    .iter()
                    .filter_map(|r| std::fs::canonicalize(r).ok())
                    .any(|r| path.starts_with(r))
                {
                    return Err(Failure("PERMISSION_EXPIRED"));
                }
                let meta = path.metadata().map_err(|_| Failure("NOT_FOUND"))?;
                if !meta.is_file() || meta.len() == 0 {
                    return Err(Failure("NOT_FOUND"));
                }
                let version = twilight_bridge::remote::file_source_version(&meta);
                if let Some(v) = p.get("sourceVersion")
                    && text(v, 256)? != version
                {
                    return Err(Failure("SOURCE_CHANGED"));
                }
                let content_type = stream_content_type(&ext).to_owned();
                let guard = self.zones.remote_server.lock().await;
                let server = guard.as_ref().ok_or(Failure("NOT_FOUND"))?;
                let grants = server.media_grants();
                let token = grants
                    .issue_phone_stream(
                        path,
                        principal.into(),
                        version.clone(),
                        Some(content_type.clone()),
                    )
                    .map_err(|_| Failure("FAILED"))?;
                let expires = grants.resolve(&token).ok_or(Failure("FAILED"))?.expires_at;
                Ok(
                    json!({"libraryId":p["libraryId"],"sourceId":id,"sourceVersion":version,"contentPath":format!("/media/{token}"),"contentType":content_type,"size":meta.len(),"expiresAt":expires,"maxRangeBytes":262144}),
                )
            }
            "lyrics.current" | "lyrics.fetchOnline" => {
                only(
                    p,
                    if env.name == "lyrics.current" {
                        &["trackId"][..]
                    } else {
                        &["trackId", "url"]
                    },
                )?;
                if p.get("url").is_some() {
                    return Err(Failure("UNSUPPORTED_CAPABILITY"));
                }
                let requested = p.get("trackId").map(|v| text(v, 128)).transpose()?;
                let current = self
                    .app
                    .playback()
                    .snapshot()
                    .window
                    .and_then(|w| w.current);
                if let Some(entry) = current {
                    let wire = self.remote_protocol_track(&entry)?;
                    let token = wire["id"].as_str().unwrap();
                    if requested.is_none_or(|r| r == token) {
                        let result = self
                            .resolve_remote_occurrence_lyrics(entry)
                            .await
                            .map_err(|_| Failure("FAILED"))?;
                        let projected = lyrics_value(token, result);
                        if env.name == "lyrics.fetchOnline"
                            && projected["lines"].as_array().is_none_or(Vec::is_empty)
                        {
                            return Err(Failure("NOT_FOUND"));
                        }
                        return Ok(projected);
                    }
                }
                if env.name == "lyrics.fetchOnline" {
                    return Err(Failure("NOT_FOUND"));
                }
                if let Some(token) = requested
                    && let Ok((id, provider)) = self.remote_protocol_reference(token)
                    && provider == "local"
                {
                    let track = self.remote_protocol_source(&id)?;
                    return self.remote_protocol_lyrics(&track, token).await;
                }
                Ok(
                    json!({"trackId":requested.unwrap_or(""),"source":"none","synced":false,"lines":[]}),
                )
            }
            _ => Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
    }
    fn remote_protocol_library_id(&self) -> Result<String> {
        self.app.db().write(|tx|{
            use rusqlite::OptionalExtension;
            let existing:Option<String>=tx.query_row("SELECT payload_json FROM app_kv_domains WHERE domain='remote:library-id'",[],|r|r.get(0)).optional()?;
            if let Some(s)=existing{return Ok(serde_json::from_str::<String>(&s)?);}
            let id=uuid::Uuid::new_v4().to_string();tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES('remote:library-id',1,?1,?2)",rusqlite::params![json!(id).to_string(),now_epoch_ms()])?;Ok(id)
        }).map_err(Into::into)
    }
    fn remote_protocol_source(&self, id: &str) -> Result<Value> {
        let revision = library::get_browse_revision(self.app.db(), "catalog")?;
        if let Some(track) = catalog::resolve_source(self.app.db(), id, revision)? {
            return Ok(track);
        }
        let track = library::get_track_by_id(self.app.db(), id)?.ok_or(Failure("NOT_FOUND"))?;
        Ok(self
            .app
            .db()
            .read(|c| twilight_db::music_search::track_data(c, &track))?)
    }
    async fn remote_protocol_lyrics(&self, track: &Value, token: &str) -> Result<Value> {
        let id = track["id"].as_str().ok_or(Failure("NOT_FOUND"))?;
        let entry = QueueEntryView {
            entry_id: "remote-lyrics".into(),
            position: 0,
            original_position: 0,
            track_id: id.into(),
            snapshot_json: Some(track.to_string()),
            track: if track["source"] == "local" {
                library::get_track_by_id(self.app.db(), id)?
            } else {
                None
            },
        };
        let lyrics = self
            .resolve_remote_occurrence_lyrics(entry)
            .await
            .map_err(|_| Failure("FAILED"))?;
        Ok(lyrics_value(token, lyrics))
    }
}
fn stream_content_type(ext: &str) -> &'static str {
    match ext {
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" | "alac" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" | "wave" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "aiff" | "aif" => "audio/aiff",
        "ape" => "audio/x-ape",
        "wv" => "audio/x-wavpack",
        _ => "application/octet-stream",
    }
}
fn lyrics_value(id: &str, lyrics: crate::analytics::ResolvedTrackLyricsSession) -> Value {
    let lines: Vec<_> = lyrics
        .lines
        .iter()
        .filter(|l| {
            !l.text.trim().is_empty()
                || l.translation.as_ref().is_some_and(|s| !s.trim().is_empty())
        })
        .enumerate()
        .map(|(i, l)| {
            let time = if lyrics.timed {
                l.time
                    .map(|t| {
                        ((t + lyrics.effective_offset_seconds) * 1000.)
                            .round()
                            .max(0.)
                    })
                    .unwrap_or(i as f64 * 4000.)
            } else {
                i as f64 * 4000.
            };
            let mut v = json!({"timeMs":time as u64,"text":l.text});
            if let Some(t) = l.translation.as_ref().filter(|s| !s.trim().is_empty()) {
                v["translation"] = t.trim().into();
            }
            v
        })
        .collect();
    let source = if lines.is_empty() {
        json!("none")
    } else {
        match lyrics.original_source.or(lyrics.translation_source) {
            Some(twilight_media::lyrics::LyricSource::Manual) => json!("imported"),
            Some(s) => json!(s),
            None => json!("embedded"),
        }
    };
    json!({"trackId":id,"source":source,"synced":lyrics.timed&&!lines.is_empty(),"lines":lines})
}
