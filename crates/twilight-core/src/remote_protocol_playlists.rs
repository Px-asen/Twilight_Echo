use super::*;
pub(super) struct Member {
    principal: String,
    playlist: String,
    revision: i64,
    id: String,
    imported: bool,
}
impl TwilightRuntime {
    pub(super) async fn remote_library_playlist(
        &self,
        env: &Envelope,
        principal: &str,
    ) -> Result<Value> {
        let mut p = env.payload.clone();
        let name = env.name.as_str();
        if name == "playlists.members"
            && let Some(anchor) = p["anchorId"].as_str()
        {
            let rpc = self.remote_rpc.lock();
            let r = rpc
                .library
                .members
                .get(anchor)
                .ok_or(Failure("STALE_REVISION"))?;
            check(r, principal, &p["id"], &p["revision"])?;
            p["anchorId"] = r.id.clone().into();
        }
        if name == "playlists.edit" {
            let edit = &mut p["edit"];
            let kind = edit["kind"]
                .as_str()
                .ok_or(Failure("INVALID_REQUEST"))?
                .to_owned();
            if ![
                "create",
                "rename",
                "copy",
                "delete",
                "pin",
                "cover",
                "remove",
                "reorder",
                "move",
                "importRemove",
            ]
            .contains(&kind.as_str())
            {
                return Err(Failure("INVALID_REQUEST"));
            }
            if ["remove", "reorder", "move", "importRemove"].contains(&kind.as_str()) {
                let field = if kind == "importRemove" {
                    "entryIds"
                } else {
                    "ids"
                };
                let ids = edit[field].as_array().ok_or(Failure("INVALID_REQUEST"))?;
                let rpc = self.remote_rpc.lock();
                let mut resolved = vec![];
                for id in ids {
                    let member = rpc
                        .library
                        .members
                        .get(text(id, 128)?)
                        .ok_or(Failure("STALE_REVISION"))?;
                    check(member, principal, &edit["id"], &env.payload["revision"])?;
                    if member.imported != (kind == "importRemove") {
                        return Err(Failure("INVALID_REQUEST"));
                    }
                    resolved.push(json!(member.id));
                }
                edit[field] = resolved.into();
            }
        }
        let db = self.app.db().clone();
        let method = env.name.clone();
        let mut out = tokio::task::spawn_blocking(move || match method.as_str() {
            "playlists.catalog" => twilight_db::remote_library::playlist_catalog(&db, &p),
            "playlists.members" => twilight_db::remote_library::playlist_members(&db, &p),
            "playlists.edit" => twilight_db::remote_library::playlist_edit(&db, &p),
            _ => twilight_db::remote_library::playlist_add_sources(&db, &p),
        })
        .await
        .map_err(|_| Failure("FAILED"))??;
        if name == "playlists.catalog" {
            for row in out["items"].as_array_mut().ok_or(Failure("FAILED"))? {
                row["cover"] = self
                    .remote_protocol_artwork(row["cover"].as_str())
                    .await
                    .map_or(Value::Null, Value::String);
            }
        }
        if name == "playlists.members" {
            let revision = out["revision"].as_i64().ok_or(Failure("FAILED"))?;
            for row in out["items"].as_array_mut().ok_or(Failure("FAILED"))? {
                if !row["track"].is_null() {
                    row["track"] = self.remote_protocol_track_dto(&row["track"], None)
                }
                let token = format!("remote-member:{}", uuid::Uuid::new_v4());
                let mut rpc = self.remote_rpc.lock();
                let state = &mut rpc.library;
                state.members.insert(
                    token.clone(),
                    Member {
                        principal: principal.into(),
                        playlist: env.payload["id"].as_str().unwrap().into(),
                        revision,
                        id: row["id"].as_str().ok_or(Failure("FAILED"))?.into(),
                        imported: row["imported"] == true,
                    },
                );
                state.order.push_back(token.clone());
                if state.order.len() > 8192 {
                    let old = state.order.pop_front().unwrap();
                    state.members.remove(&old);
                }
                row["id"] = token.into();
            }
        }
        Ok(out)
    }
}
fn check(m: &Member, principal: &str, playlist: &Value, revision: &Value) -> Result<()> {
    if m.principal != principal
        || playlist.as_str() != Some(&m.playlist)
        || revision.as_i64() != Some(m.revision)
    {
        Err(Failure("STALE_REVISION"))
    } else {
        Ok(())
    }
}
