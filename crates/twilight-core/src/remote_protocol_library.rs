use super::*;
use std::sync::{Arc, atomic::AtomicBool};
use twilight_db::genre_store::browse::Reader;
#[path = "remote_protocol_playlists.rs"]
mod playlists;
#[path = "native_focus.rs"]
mod native;
#[cfg(test)]
#[path = "remote_protocol_library_tests.rs"]
mod tests;

pub(super) const QUERIES: &[&str] = &[
    "focus.query",
    "focus.facets",
    "focus.saved.list",
    "focus.play.status",
    "tags.list",
    "tags.entity",
    "tags.members",
    "tags.recordings",
    "ratings.detail",
    "ratings.targets",
    "ratings.history",
    "preferences.detail",
    "preferences.targets",
    "preferences.history",
    "playlists.catalog",
    "playlists.members",
];
pub(super) const COMMANDS: &[&str] = &[
    "focus.saved.create",
    "focus.saved.rename",
    "focus.saved.update",
    "focus.saved.delete",
    "focus.play",
    "tags.create",
    "tags.rename",
    "tags.delete",
    "tags.member.set",
    "tags.play",
    "ratings.set",
    "preferences.set",
    "metadata.entity.override",
    "metadata.entity.sourcePreference",
    "metadata.entity.artworkOverride",
    "playlists.edit",
    "playlists.addSources",
];
pub(super) fn supports(name: &str) -> bool {
    QUERIES.contains(&name) || COMMANDS.contains(&name)
}
#[derive(Default)]
pub(super) struct LibraryState {
    reader: Option<Reader>,
    members: HashMap<String, playlists::Member>,
    order: VecDeque<String>,
    receipts: HashMap<(String, String, String), Value>,
    receipt_order: VecDeque<(String, String, String)>,
}
impl TwilightRuntime {
    /// Runs the full saved Core query, including clauses beyond the legacy native draft editor.
    pub async fn original_focus_query(&self, query: Value, offset: usize) -> CoreResult<Value> {
        self.remote_library_read(
            "focus.query",
            json!({"query":query,"offset":offset,"limit":50}),
        )
        .await
        .map_err(|e| CoreError::Conflict(message(e.0).into()))
    }
    pub async fn original_focus_play(
        &self,
        query: Value,
        token: Value,
        source: Option<String>,
    ) -> CoreResult<PlaybackCoordinatorState> {
        let mut payload = json!({"query":query,"token":token});
        if let Some(id) = source {
            payload["sourceId"] = id.into()
        }
        let env = Envelope {
            request: uuid::Uuid::new_v4().to_string(),
            command_id: None,
            epoch: self.remote_rpc.lock().epoch.clone(),
            command: true,
            name: "focus.play".into(),
            payload,
            expected: None,
        };
        self.remote_focus_play(&env, "desktop")
            .await
            .map_err(|e| CoreError::Conflict(message(e.0).into()))?;
        Ok(self.app.playback().snapshot())
    }
    async fn remote_library_reader(&self) -> Result<Reader> {
        if let Some(reader) = self.remote_rpc.lock().library.reader.clone() {
            return Ok(reader);
        }
        let path = self.app.paths().db_path.clone();
        let reader = tokio::task::spawn_blocking(move || Reader::open(&path))
            .await
            .map_err(|_| Failure("FAILED"))??;
        self.remote_rpc.lock().library.reader = Some(reader.clone());
        Ok(reader)
    }
    pub(super) async fn remote_library_read(&self, op: &'static str, p: Value) -> Result<Value> {
        let reader = self.remote_library_reader().await?;
        let context = self.effective_album_contexts().await?;
        let previous = context.clone();
        let sep = self.app.settings().snapshot().genre_separators;
        let value = tokio::task::spawn_blocking(move || reader.read(op, p, context, &sep))
            .await
            .map_err(|_| Failure("FAILED"))?
            .map_err(library_failure)?;
        if previous != self.effective_album_contexts().await? {
            return Err(Failure("STALE_REVISION"));
        }
        Ok(value)
    }
    pub(super) async fn remote_protocol_library(
        &self,
        env: &Envelope,
        principal: &str,
    ) -> Result<Value> {
        let p = &env.payload;
        if self
            .remote_library_read("remote.validate", json!({"name":env.name,"payload":p}))
            .await?
            != true
        {
            return Err(Failure("INVALID_REQUEST"));
        }
        if matches!(env.name.as_str(), "ratings.targets" | "preferences.targets")
            && p.get("trackContext").is_some()
        {
            return Err(Failure("INVALID_REQUEST"));
        }
        let db = self.app.db().clone();
        let name = env.name.clone();
        let args = p.clone();
        match env.name.as_str() {
            "focus.query" => self.remote_library_read("focus.query", p.clone()).await,
            "focus.facets" => self.remote_library_read("focus.facets", p.clone()).await,
            "focus.saved.list" => {
                self.remote_library_read("focus.saved.list", p.clone())
                    .await
            }
            "focus.saved.create" | "focus.saved.rename" | "focus.saved.update"
            | "focus.saved.delete" => Ok(tokio::task::spawn_blocking(move || {
                twilight_db::remote_library::saved_focus(&db, &name, &args)
            })
            .await
            .map_err(|_| Failure("FAILED"))??),
            "ratings.detail"
            | "ratings.targets"
            | "ratings.history"
            | "ratings.set"
            | "preferences.detail"
            | "preferences.targets"
            | "preferences.history"
            | "preferences.set" => Ok(tokio::task::spawn_blocking(move || {
                twilight_db::remote_library::personal(&db, &name, &args)
            })
            .await
            .map_err(|_| Failure("FAILED"))??),
            "tags.list" | "tags.entity" | "tags.members" | "tags.recordings" | "tags.create"
            | "tags.rename" | "tags.delete" | "tags.member.set" => {
                Ok(tokio::task::spawn_blocking(move || {
                    twilight_db::music_tags::remote_operation(&db, &name, &args)
                })
                .await
                .map_err(|_| Failure("FAILED"))??)
            }
            "tags.play" => {
                let state = self
                    .play_tag_collection(
                        self.app.playback().snapshot(),
                        text(&p["tagId"], 128)?.into(),
                        serde_json::from_value(p["token"].clone())?,
                        p["sourceId"].as_str().map(str::to_owned),
                        Arc::new(AtomicBool::new(false)),
                    )
                    .await?;
                let q = state.window.ok_or(Failure("FAILED"))?.queue;
                Ok(json!({"total":q.total,"selectedIndex":q.index}))
            }
            "focus.play.status" => Ok(self
                .remote_rpc
                .lock()
                .library
                .receipts
                .get(&(
                    text(&p["epoch"], 256)?.into(),
                    principal.into(),
                    text(&p["requestId"], 256)?.into(),
                ))
                .cloned()
                .unwrap_or_else(|| json!({"status":"unknown"}))),
            "focus.play" => Box::pin(self.remote_focus_play(env, principal)).await,
            "metadata.entity.override"
            | "metadata.entity.sourcePreference"
            | "metadata.entity.artworkOverride" => {
                let operation = match env.name.as_str() {
                    "metadata.entity.override" => "text",
                    "metadata.entity.sourcePreference" => "source",
                    _ => "artwork",
                };
                let result = self
                    .library_health(
                        "edit",
                        json!({"operation":operation,"request":p,"remote":true}),
                    )
                    .await?;
                if result["nativeFailure"] == "STALE_REVISION" {
                    return Err(Failure("STALE_REVISION"));
                }
                Ok(json!({"entityId":p["entityId"]}))
            }
            "playlists.catalog"
            | "playlists.members"
            | "playlists.edit"
            | "playlists.addSources" => self.remote_library_playlist(env, principal).await,
            _ => Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
    }
    async fn remote_focus_play(&self, env: &Envelope, principal: &str) -> Result<Value> {
        self.remote_focus_play_cancellable(env, principal, Arc::new(AtomicBool::new(false))).await
    }
    async fn remote_focus_play_cancellable(&self, env: &Envelope, principal: &str, cancel: Arc<AtomicBool>) -> Result<Value> {
        let key = (
            env.epoch.clone(),
            principal.to_owned(),
            env.command_id
                .clone()
                .unwrap_or_else(|| env.request.clone()),
        );
        {
            let mut s = self.remote_rpc.lock();
            let s = &mut s.library;
            if s.receipts.len() >= 1024 {
                let retired = s
                    .receipt_order
                    .iter()
                    .position(|k| {
                        s.receipts.get(k).is_some_and(|v| {
                            v["status"] != "pending"
                                && !(v["status"] == "committed" && v["playback"] == "pending")
                        })
                    })
                    .ok_or(Failure("BUSY"))?;
                let k = s.receipt_order.remove(retired).unwrap();
                s.receipts.remove(&k);
            }
            s.receipt_order.push_back(key.clone());
            s.receipts.insert(key.clone(), json!({"status":"pending"}));
        }
        let expected = self.app.playback().snapshot();
        let before = expected.window.as_ref().map(|w| w.queue.id.clone());
        // Keep provider preparation and receipt tracking in separate heap futures;
        // the original TLS request must fit the runtime's default polling stack.
        let outcome:Result<Value>=Box::pin(async{
            let p=&env.payload;let reader=self.remote_library_reader().await?;
            let contexts=self.effective_album_contexts().await?;let separators=self.app.settings().snapshot().genre_separators;
            let query=p["query"].clone();let token=p["token"].clone();let anchor=p["sourceId"].as_str().map(str::to_owned);
            let db=self.app.db().clone();let r=reader.clone();let ctx=contexts.clone();let sep=separators.clone();let q=query.clone();let t=token.clone();
            let cancelled=cancel.clone();
            let (plan,index)=tokio::task::spawn_blocking(move||->Result<_>{let mut offset=0;let mut plan=vec![];let mut selected=None;
                loop{if cancelled.load(std::sync::atomic::Ordering::Acquire){return Err(Failure("CANCELLED"))}let mut request=json!({"query":q,"token":t,"offset":offset,"limit":100});if let Some(a)=&anchor{request["anchorSourceId"]=a.clone().into()}
                    let page=r.read("focus.playback",request,ctx.clone(),&sep).map_err(library_failure)?;
                    let rows=page["items"].as_array().ok_or(Failure("FAILED"))?;let total=page["total"].as_u64().ok_or(Failure("FAILED"))? as usize;
                    if rows.is_empty(){if offset!=total{return Err(Failure("FAILED"))}break;}
                    for row in rows{let id=text(&row["sourceId"],128)?;if anchor.as_deref()==Some(id){selected=Some(plan.len())}
                        let tr=twilight_db::catalog::resolve_source(&db,id,t["catalogRevision"].as_i64().ok_or(Failure("INVALID_REQUEST"))?)?.ok_or(Failure("STALE_REVISION"))?;plan.push((text(&row["provider"],128)?.into(),tr));}
                    offset+=rows.len();if offset==total{break;}if offset>total{return Err(Failure("FAILED"))}
                }
                if plan.is_empty()||anchor.is_some()&&selected.is_none(){return Err(Failure("NOT_FOUND"))}Ok((plan,selected.unwrap_or(0)))
            }).await.map_err(|_|Failure("FAILED"))??;
            if contexts!=self.effective_album_contexts().await?{return Err(Failure("STALE_REVISION"))}
            if cancel.load(std::sync::atomic::Ordering::Acquire){return Err(Failure("CANCELLED"))}
            let total=plan.len();let key2=key.clone();let weak=self.weak.clone();
            Box::pin(self.play_ordered_sources(expected,plan,index,cancel,move|db,items,_|{
                let runtime=weak.upgrade().ok_or(twilight_db::DbError::GenreBrowseChanged)?;
                let current=tokio::runtime::Handle::current().block_on(runtime.effective_album_contexts()).map_err(|_|twilight_db::DbError::GenreBrowseChanged)?;
                if current!=contexts{return Err(twilight_db::DbError::GenreBrowseChanged)}
                reader.read("focus.query",json!({"query":query,"token":token,"limit":1}),contexts,&separators)?;
                let q=twilight_db::remote_library::focus_queue(db,&token,items,index)?;
                runtime.remote_rpc.lock().library.receipts.insert(key2,json!({"status":"committed","result":{"total":total,"selectedIndex":index},"playback":"pending"}));Ok(q)
            })).await?;
            Ok(json!({"total":total,"selectedIndex":index}))
        }).await;
        let mut s = self.remote_rpc.lock();
        let current = s.library.receipts.get(&key).cloned();
        let receipt = match &outcome {
            Ok(value) => json!({"status":"committed","result":value,"playback":"confirmed"}),
            Err(_) => {
                if current.as_ref().is_some_and(|v| v["status"] == "committed") {
                    let mut v = current.unwrap();
                    v["playback"] = "failed".into();
                    v
                } else if self
                    .app
                    .playback()
                    .snapshot()
                    .window
                    .as_ref()
                    .map(|w| w.queue.id.clone())
                    != before
                {
                    json!({"status":"unknown"})
                } else {
                    json!({"status":"not_committed"})
                }
            }
        };
        s.library.receipts.insert(key, receipt);
        outcome
    }
}
fn library_failure(e: twilight_db::DbError) -> Failure {
    match e {
        twilight_db::DbError::GenreBrowseChanged => Failure("STALE_REVISION"),
        other => other.into(),
    }
}
