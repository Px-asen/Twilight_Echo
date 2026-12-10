use super::*;
use twilight_db::{catalog, library, personal, queue};

pub(super) const NAMES: &[&str] = &[
    "core.getSnapshot",
    "state.snapshot",
    "playback.getQueueWindow",
    "queue.page",
    "search.songs",
    "playlists.list",
    "catalog.query",
    "catalog.detail",
    "catalog.sources",
    "metadata.entity.detail",
    "library.artwork",
    "library.info",
    "lyrics.current",
    "lyrics.fetchOnline",
    "media.resolve",
    "media.lyrics",
];

impl TwilightRuntime {
    pub(super) async fn remote_protocol_query(
        &self,
        env: &Envelope,
        principal: Option<&str>,
        _encrypted: bool,
    ) -> Result<Value> {
        let p = &env.payload;
        match env.name.as_str() {
            "core.getSnapshot" | "state.snapshot" => {
                only(p, &[])?;
                Ok(self.remote_protocol_snapshot_async().await?)
            }
            "playback.getQueueWindow" | "queue.page" => self.remote_protocol_queue_page(env),
            "search.songs" => {
                only(p, &["query", "offset", "limit"])?;
                let query = p
                    .get("query")
                    .map(|v| {
                        v.as_str()
                            .filter(|s| s.encode_utf16().count() <= 512 && !s.contains('\0'))
                            .ok_or(Failure("INVALID_REQUEST"))
                    })
                    .transpose()?
                    .unwrap_or("");
                let (offset, limit) = page(p, 100)?;
                let snapshot = library::remote_literal_window(self.app.db(), query, None)?;
                let rows = library::LibraryPagedReader::default().hydrate_window(
                    self.app.db(),
                    &snapshot,
                    offset,
                    limit,
                )?;
                let items = self.app.db().read(|c| {
                    rows.items
                        .iter()
                        .map(|t| twilight_db::music_search::track_data(c, t))
                        .collect::<twilight_db::DbResult<Vec<_>>>()
                })?;
                Ok(
                    json!({"query":query,"total":rows.total,"revision":rows.library_revision,"offset":rows.offset,"items":items.iter().map(|t|self.remote_protocol_track_dto(t,None)).collect::<Vec<_>>() }),
                )
            }
            "playlists.list" => {
                only(p, &["offset", "limit"])?;
                let (offset, limit) = page(p, 100)?;
                let rows = personal::list_playlists(self.app.db())?;
                Ok(json!(rows.into_iter().skip(offset).take(limit).map(|r|json!({"id":r.id,"name":r.name,"trackIds":[],"trackCount":r.item_count,"updatedAtMs":0})).collect::<Vec<_>>()))
            }
            "catalog.query" => {
                only(
                    p,
                    &[
                        "kind",
                        "scope",
                        "source",
                        "search",
                        "artistName",
                        "revision",
                        "offset",
                        "limit",
                        "context",
                    ],
                )?;
                if p["scope"] == "all" {
                    return Err(Failure("FORBIDDEN"));
                }
                if p.get("scope").is_some_and(|v| v != "library") {
                    return Err(Failure("INVALID_REQUEST"));
                }
                let mut q = catalog::CatalogQuery::new(serde_json::from_value(p["kind"].clone())?);
                (q.offset, q.limit) = page(p, 100)?;
                q.revision = optional_revision(p)?;
                q.source = p
                    .get("source")
                    .map(|v| text(v, 128).map(str::to_owned))
                    .transpose()?;
                q.artist_name = p
                    .get("artistName")
                    .map(|v| text(v, 32768).map(str::to_owned))
                    .transpose()?;
                q.search = p
                    .get("search")
                    .map(|v| v.as_str().ok_or(Failure("INVALID_REQUEST")))
                    .transpose()?
                    .unwrap_or("")
                    .into();
                q.context = p
                    .get("context")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()?;
                Ok(serde_json::to_value(catalog::query(self.app.db(), &q)?)?)
            }
            "catalog.detail" => {
                only(p, &["id", "revision"])?;
                Ok(serde_json::to_value(catalog::detail(
                    self.app.db(),
                    text(&p["id"], 128)?,
                    optional_revision(p)?,
                )?)?)
            }
            "catalog.sources" => {
                only(p, &["entityId", "revision", "offset", "limit"])?;
                let (offset, limit) = page(p, 100)?;
                let mut out = serde_json::to_value(catalog::sources(
                    self.app.db(),
                    text(&p["entityId"], 128)?,
                    optional_revision(p)?,
                    offset,
                    limit,
                )?)?;
                if let Some(items) = out["items"].as_array_mut() {
                    for item in items {
                        item["track"] = project_track(&item["track"]);
                    }
                }
                Ok(out)
            }
            "metadata.entity.detail" => {
                only(
                    p,
                    &[
                        "entityId",
                        "language",
                        "sourceProvider",
                        "includeAutomaticArtwork",
                    ],
                )?;
                text(&p["entityId"], 128)?;
                if let Some(v) = p.get("language") {
                    text(v, 35)?;
                }
                if let Some(v) = p.get("sourceProvider") {
                    text(v, 128)?;
                }
                if let Some(v) = p.get("includeAutomaticArtwork") {
                    boolean(v)?;
                }
                let detail = self.library_health("detail", p.clone()).await?;
                let mut out = json!({});
                for key in [
                    "entityId",
                    "targetId",
                    "revision",
                    "name",
                    "introduction",
                    "override",
                    "sourcePreference",
                    "sourceOptions",
                    "artworkOverride",
                ] {
                    if let Some(v) = detail.get(key) {
                        out[key] = v.clone();
                    }
                }
                out["facts"] = json!(
                    detail["facts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|f| {
                            let mut v = json!({});
                            for k in [
                                "field",
                                "value",
                                "language",
                                "sourceLanguage",
                                "rendering",
                                "attribution",
                                "usage",
                                "sourceProvider",
                            ] {
                                if let Some(x) = f.get(k) {
                                    v[k] = x.clone();
                                }
                            }
                            v
                        })
                        .collect::<Vec<_>>()
                );
                out["artwork"] = json!([]);
                for image in detail["artwork"].as_array().into_iter().flatten().take(8) {
                    if let Some(data) = self.remote_protocol_artwork(image["handle"].as_str()).await
                    {
                        let mut v = json!({"dataUrl":data});
                        for k in [
                            "scope",
                            "targetRef",
                            "sourceReleaseId",
                            "attribution",
                            "usage",
                        ] {
                            if let Some(x) = image.get(k) {
                                v[k] = x.clone();
                            }
                        }
                        out["artwork"].as_array_mut().unwrap().push(v);
                    }
                }
                out["manualArtwork"] = match self
                    .remote_protocol_artwork(detail["manualArtwork"]["dataUrl"].as_str())
                    .await
                {
                    Some(data) => json!({"dataUrl":data}),
                    None => Value::Null,
                };
                Ok(out)
            }
            "library.artwork" => {
                only(p, &["ids", "revision"])?;
                let ids = p["ids"]
                    .as_array()
                    .filter(|a| a.len() <= 8)
                    .ok_or(Failure("INVALID_REQUEST"))?;
                let revision = library::get_browse_revision(self.app.db(), "library")?;
                if optional_revision(p)?.is_some_and(|r| r != revision) {
                    return Err(Failure("STALE_REVISION"));
                }
                let mut items = Vec::new();
                for reference in ids {
                    let token = text(reference, 128)?;
                    let (id, provider) = self.remote_protocol_reference(token)?;
                    if provider != "local" {
                        return Err(Failure("NOT_FOUND"));
                    }
                    let track = library::get_track_by_id(self.app.db(), &id)?
                        .ok_or(Failure("NOT_FOUND"))?;
                    let cover = self
                        .remote_protocol_artwork(track.cover_ref.as_deref())
                        .await;
                    items.push(json!({"id":token,"cover":cover}));
                }
                Ok(json!({"revision":revision,"items":items}))
            }
            "library.info" | "media.resolve" | "media.lyrics" | "lyrics.current"
            | "lyrics.fetchOnline" => self.remote_protocol_media(env, principal).await,
            _ => Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
    }
    fn remote_protocol_queue_page(&self, env: &Envelope) -> Result<Value> {
        let p = &env.payload;
        only(p, &["id", "revision", "offset", "limit", "search"])?;
        let (offset, limit) = page(p, 50)?;
        let q = self.remote_protocol_queue(env, false)?;
        let Some(q) = q else {
            return Ok(
                json!({"queueId":"default","revision":0,"total":0,"offset":offset,"limit":limit,"currentIndex":-1,"currentOccurrenceId":null,"items":[]}),
            );
        };
        let search = p
            .get("search")
            .map(|v| {
                v.as_str()
                    .filter(|s| s.encode_utf16().count() <= 512)
                    .ok_or(Failure("INVALID_REQUEST"))
            })
            .transpose()?
            .unwrap_or("")
            .to_lowercase();
        let mut selected = Vec::new();
        let mut total = 0;
        let mut cursor = if search.is_empty() { offset } else { 0 };
        if search.is_empty() {
            total = q.total;
        }
        while cursor < q.total {
            let rows = queue::read_queue_page(
                self.app.db(),
                &q.id,
                cursor,
                if search.is_empty() { limit } else { 200 },
            )?;
            if rows.queue.revision != q.revision {
                return Err(Failure("STALE_REVISION"));
            }
            if rows.items.is_empty() {
                break;
            }
            cursor += rows.items.len();
            for e in rows.items {
                let track = crate::hub::playing_sources::occurrence_dto(&self.app, &e)
                    .map_err(|_| Failure("FAILED"))?;
                if !search.is_empty()
                    && !["title", "artist", "album"].iter().any(|k| {
                        track[*k]
                            .as_str()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&search)
                    })
                {
                    continue;
                }
                if (search.is_empty() || total >= offset) && selected.len() < limit {
                    let track = self.remote_protocol_track_dto(&track, Some(&e.entry_id));
                    selected
                        .push(json!({"occurrenceId":e.entry_id,"index":e.position,"track":track}));
                }
                if !search.is_empty() {
                    total += 1;
                }
            }
            if search.is_empty() {
                break;
            }
        }
        Ok(
            json!({"queueId":q.id,"revision":q.revision,"total":total,"offset":offset,"limit":limit,"currentIndex":q.index,"currentOccurrenceId":q.selected_entry_id,"items":selected}),
        )
    }
    pub(super) fn remote_protocol_reference(&self, token: &str) -> Result<(String, String)> {
        self.remote_rpc
            .lock()
            .references
            .get(token)
            .map(|(provider, id)| (id.clone(), provider.clone()))
            .ok_or(Failure("NOT_FOUND"))
    }
}
