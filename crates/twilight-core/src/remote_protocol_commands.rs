use super::*;
use twilight_db::{library, queue::QueueInsertItem};
pub(super) const NAMES: &[&str] = &[
    "playback.play",
    "playback.pause",
    "playback.stop",
    "playback.seek",
    "playback.next",
    "playback.previous",
    "playback.setVolume",
    "playback.setPlayMode",
    "playback.selectQueueIndex",
    "playback.replaceQueue",
    "catalog.play",
];
impl TwilightRuntime {
    pub(super) async fn remote_protocol_command(&self, env: &Envelope) -> Result<Value> {
        let p = &env.payload;
        match env.name.as_str() {
            "playback.play" | "playback.pause" | "playback.stop" | "playback.next"
            | "playback.previous" => {
                only(p, &[])?;
                if env.name == "playback.stop" {
                    let playback=self.app.playback().clone();
                    tokio::task::spawn_blocking(move||playback.stop()).await.map_err(|_|Failure("FAILED"))??;
                } else {
                    self.execute_remote_command(match env.name.as_str() {
                        "playback.play" => PlayerRemoteCommand::Play,
                        "playback.pause" => PlayerRemoteCommand::Pause,
                        "playback.next" => PlayerRemoteCommand::Next,
                        _ => PlayerRemoteCommand::Previous,
                    })
                    .await?;
                }
            }
            "playback.seek" => {
                only(p, &["position"])?;
                let position = p["position"]
                    .as_f64()
                    .filter(|v| v.is_finite() && *v >= 0.)
                    .ok_or(Failure("INVALID_REQUEST"))?;
                self.execute_remote_command(PlayerRemoteCommand::Seek {
                    position_seconds: position,
                })
                .await?;
            }
            "playback.setVolume" => {
                only(p, &["volume"])?;
                let volume = p["volume"]
                    .as_f64()
                    .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    .ok_or(Failure("INVALID_REQUEST"))?;
                self.execute_remote_command(PlayerRemoteCommand::SetVolume { volume })
                    .await?;
            }
            "playback.setPlayMode" => {
                only(p, &["mode"])?;
                let mode = text(&p["mode"], 32)?;
                if ![
                    "sequence",
                    "loop",
                    "single",
                    "shuffle",
                    "heart",
                    "sequential",
                    "listLoop",
                    "repeat",
                ]
                .contains(&mode)
                {
                    return Err(Failure("INVALID_REQUEST"));
                }
                let mapped = match mode {
                    "sequential" => "sequence",
                    "listLoop" => "loop",
                    "repeat" => "single",
                    x => x,
                };
                let mode = super::super::parse_play_mode_wire_v2(mapped)?;
                let playback = self.app.playback().clone();
                // Rebinding a playback queue performs synchronous database/native work.
                // Keep its stack and blocking work off the HTTP reactor's poll chain.
                tokio::task::spawn_blocking(move || playback.set_play_mode(mode))
                    .await
                    .map_err(|_| Failure("FAILED"))??;
            }
            "playback.selectQueueIndex" => {
                only(p, &["id", "revision", "index", "occurrenceId"])?;
                let q = self
                    .remote_protocol_queue(env, true)?
                    .ok_or(Failure("NOT_FOUND"))?;
                let index = uint(&p["index"])? as usize;
                let occurrence = text(&p["occurrenceId"], 128)?.to_owned();
                let playback=self.app.playback().clone();
                tokio::task::spawn_blocking(move||playback.select_remote_occurrence(&q.id,q.revision,index,&occurrence)).await.map_err(|_|Failure("FAILED"))??;
            }
            "playback.replaceQueue" => {
                only(
                    p,
                    &[
                        "id",
                        "revision",
                        "expectedRevision",
                        "tracks",
                        "startIndex",
                        "play",
                    ],
                )?;
                let previous = self.remote_protocol_queue(env, true)?;
                let tracks = p["tracks"]
                    .as_array()
                    .filter(|v| !v.is_empty() && v.len() <= 200)
                    .ok_or(Failure("INVALID_REQUEST"))?;
                let index = p.get("startIndex").map(uint).transpose()?.unwrap_or(0) as usize;
                if index >= tracks.len() {
                    return Err(Failure("INVALID_REQUEST"));
                }
                let play = p.get("play").map(boolean).transpose()?.unwrap_or(true);
                let mut items = Vec::new();
                for t in tracks {
                    let (id, provider) = self.remote_protocol_reference(text(&t["id"], 128)?)?;
                    if provider != "local" {
                        return Err(Failure("UNSUPPORTED_CAPABILITY"));
                    }
                    let track = library::get_track_by_id(self.app.db(), &id)?
                        .ok_or(Failure("NOT_FOUND"))?;
                    if track.source != "local" {
                        return Err(Failure("UNSUPPORTED_CAPABILITY"));
                    }
                    items.push(QueueInsertItem {
                        track_id: id,
                        snapshot_json: None,
                    });
                }
                let playback=self.app.playback().clone();
                tokio::task::spawn_blocking(move||playback.replace_remote_queue(previous.as_ref(),&items,index,play)).await.map_err(|_|Failure("FAILED"))??;
            }
            "catalog.play" => {
                only(p, &["sourceId", "revision"])?;
                let revision = uint(&p["revision"])? as i64;
                self.play_remote_catalog_source(text(&p["sourceId"], 128)?, revision)
                    .await?;
            }
            _ => return Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
        Ok(Value::Null)
    }
}
