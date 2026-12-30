use super::*;

pub(super) struct EntityOrigin {
    detail: Option<Detail>,
    error: String,
    songs: Option<NcmSongs>,
    frames: usize,
}
#[derive(Clone)]
pub(super) enum EntitySource {
    Discovery(super::super::discovery_adapter::Source),
    Library(Arc<ProviderLibrary>),
}
impl EntitySource {
    pub fn public(&self) -> bool {
        matches!(self, Self::Discovery(_))
    }
    pub async fn read(
        &self,
        rt: &TwilightRuntime,
        shelf: Shelf,
        entity: &Value,
        cancel: &AtomicBool,
    ) -> twilight_core::CoreResult<Value> {
        match self {
            Self::Discovery(source) => source.read_entity(rt, shelf, entity, cancel).await,
            Self::Library(source) => source.ncm_read(rt, shelf, entity, cancel).await,
        }
    }
    pub async fn follow(
        &self,
        rt: &TwilightRuntime,
        artist: bool,
        id: &Value,
        next: bool,
        cancel: Flag,
    ) -> twilight_core::CoreResult<Self> {
        match self {
            Self::Discovery(source) if artist => Ok(Self::Discovery(
                source.follow_artist(rt, id, next, cancel).await?,
            )),
            Self::Discovery(_) => Err(twilight_core::CoreError::invalid_arg(
                "公开详情仅支持艺人关注",
            )),
            Self::Library(source) => Ok(Self::Library(Arc::new(
                source
                    .ncm_follow(
                        rt,
                        artist,
                        id,
                        next,
                        &uuid::Uuid::new_v4().to_string(),
                        cancel,
                    )
                    .await?,
            ))),
        }
    }
}

/// Prefer individual credits. Old local snapshots use the file-tag rules;
/// unstructured provider labels split only on a slash surrounded by whitespace.
pub(crate) fn track_artists(track: &Value) -> Vec<Value> {
    let has_id = |v:&Value| v.is_number() || v.as_str().is_some_and(|s|!s.trim().is_empty());
    if let Some(artists) = track["artists"].as_array().filter(|v| !v.is_empty()) {
        if let [artist] = artists.as_slice()
            && artist.is_object() && !has_id(&artist["id"]) && has_id(&track["artistId"])
        {
            let mut credit = artist.clone();
            credit["id"] = track["artistId"].clone();
            return vec![credit];
        }
        return artists.clone();
    }
    let display = track["artist"].as_str().unwrap_or_default();
    if track["source"] == "local" {
        return twilight_core::twilight_db::identity::local_file_artist_credits(display)
            .into_iter().map(|name| json!({"name":name})).collect();
    }
    let mut start = 0;
    let mut names = Vec::new();
    for (at, ch) in display.char_indices() {
        if ch == '/'
            && display[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            && display[at + 1..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
        {
            let name = display[start..at].trim();
            if !name.is_empty() {
                names.push(json!({"name":name}));
            }
            start = at + 1;
        }
    }
    let name = display[start..].trim();
    if !name.is_empty() {
        names.push(json!({"name":name}));
    }
    if names.len() == 1 && has_id(&track["artistId"]) {
        names[0]["id"] = track["artistId"].clone();
    }
    names
}
fn label(id: &Value) -> String {
    id.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| id.to_string())
}
fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}
fn resolve_artist(artist: &Value, rows: &[Value]) -> Result<(Value, bool), String> {
    let name = artist["name"].as_str().unwrap_or_default().trim();
    if !artist["id"].is_null() {
        return Ok((
            rows.iter()
                .find(|r| label(&r["id"]) == label(&artist["id"]))
                .cloned()
                .unwrap_or_else(|| json!({"id":artist["id"],"name":name,"picUrl":null})),
            false,
        ));
    }
    let candidates = rows
        .iter()
        .filter(|r| normalize(r["name"].as_str().unwrap_or_default()) == normalize(name))
        .collect::<Vec<_>>();
    candidates
        .first()
        .map(|v| ((*v).clone(), candidates.len() > 1))
        .ok_or_else(|| format!("未找到歌手「{name}」"))
}
async fn resolve_request(source:&EntitySource,rt:&TwilightRuntime,artist:&Value,can_search:bool,cancel:&AtomicBool)->Result<(Value,bool),String> {
    let rows=if can_search{match source.read(rt,Shelf::ArtistLookup,artist,cancel).await {
        Ok(v)=>v["items"].as_array().cloned().unwrap_or_default(),
        Err(e) if artist["id"].is_null()=>return Err(e.to_string()), Err(_)=>vec![],
    }}else{vec![]}; resolve_artist(artist,&rows)
}
pub(in crate::provider_library) async fn lookup_discovery_credit(source:crate::provider_library::discovery_adapter::Source,rt:&TwilightRuntime,artist:&Value,cancel:&AtomicBool)->Result<(Value,bool),String> {
    let search=source.supports("searchArtists");let provider=source.active().map(|p|p.name.as_str()).unwrap_or("当前音源");
    if !source.supports("fetchArtistTopSongs") || (artist["id"].is_null()&&!search){return Err(format!("{provider} 暂不支持歌手详情"));}
    resolve_request(&EntitySource::Discovery(source),rt,artist,search,cancel).await
}
impl Library {
    pub(super) fn entity_source(&self) -> Option<EntitySource> {
        self.external
            .clone()
            .map(EntitySource::Discovery)
            .or_else(|| self.home.clone().map(EntitySource::Library))
    }
    pub(in crate::provider_library) fn remember_entity_origin(&mut self) {
        if let Some(d) = &mut self.detail {
            d.reset_requests();
        }
        self.sections.history.push(EntityOrigin {
            detail: self.detail.take(),
            error: std::mem::take(&mut self.error),
            songs: self.sections.songs.clone(),
            frames: self.sections.frames.len(),
        });
    }
    pub(super) fn restore_entity_origin(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(origin) = self.sections.history.pop() else {
            return false;
        };
        self.sections_clear_detail();
        for frame in self.sections.frames.drain(origin.frames..) {
            frame.load.store(true, Ordering::Release);
        }
        self.sections.songs = origin.songs;
        self.detail = origin.detail;
        self.error = origin.error;
        // Opening a cover cancels the artist's in-flight browse and page requests.
        // An already loaded scope can be reused; missing rows fetch again on demand.
        if let Some(d) = self.detail.as_mut() {
            if d.scope.is_none() && self.error.is_empty() {
                let card = d.card.clone();
                self.open_with(card, false, cx);
                return true;
            }
            if let (Some(src), Some(lease)) = (&self.external, &d.scope) {
                src.mark_opened(&lease.scope);
            }
            if d.scope.is_some() && d.total == 0 {
                if d.parts.enabled { self.fetch_parts(0, cx); } else { self.fetch(0, false, cx); }
            }
        }
        (self.signal)(Signal::Chrome);
        cx.notify();
        true
    }
    pub(super) fn apply_entity_source(&mut self, source: EntitySource) {
        match source {
            EntitySource::Discovery(source) => self.external = Some(source),
            EntitySource::Library(source) => self.home = Some(source),
        }
    }
    pub(in crate::provider_library) fn has_entity_origin(&self) -> bool {
        !self.sections.history.is_empty()
    }
    pub(in crate::provider_library) fn open_track_artist(
        &mut self,
        track: &Value,
        cx: &mut Context<Self>,
    ) {
        if let Some(artist) = track_artists(track).into_iter().next() {
            self.open_track_artist_ref(artist, cx)
        }
    }
    pub(in crate::provider_library) fn open_track_artist_ref(
        &mut self,
        artist: Value,
        cx: &mut Context<Self>,
    ) {
        let name = artist["name"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if name.is_empty() {
            return;
        }
        let can_search = self.active_supports("searchArtists");
        if !self.active_supports("fetchArtistTopSongs") || (artist["id"].is_null() && !can_search) {
            self.notice("当前音源暂不支持歌手详情".into(), true, cx);
            return;
        }
        let (Some(source), Some(rt)) = (self.entity_source(), self.rt.clone()) else {
            return;
        };
        invalidate(&mut self.nav);
        let flag = self.nav.clone();
        let cancel = flag.clone();
        let job = gpui_tokio::Tokio::spawn(cx, async move {
            resolve_request(&source,&rt,&artist,can_search,&cancel).await
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                match result {
                    Ok(Ok((entity, ambiguous))) => {
                        s.remember_entity_origin();
                        s.stage(Stage::Artist, entity, cx);
                        if ambiguous {
                            s.notice(
                                format!("有多位歌手叫「{name}」，已打开搜索结果中排最前的一位"),
                                false,
                                cx,
                            );
                        }
                    }
                    Ok(Err(e)) => s.notice(e, true, cx),
                    Err(e) => s.notice(e.to_string(), true, cx),
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_artist_identity_wins_over_same_name_and_missing_id_uses_order() {
        let rows = vec![
            json!({"id":1,"name":"同名","picUrl":"wrong"}),
            json!({"id":"2","name":"同名","picUrl":"right"}),
        ];
        let (found, multiple) = resolve_artist(&json!({"id":2,"name":"同名"}), &rows).unwrap();
        assert_eq!(found["picUrl"], "right");
        assert!(!multiple);
        let (found, multiple) = resolve_artist(&json!({"name":" 同 名 "}), &rows).unwrap();
        assert_eq!(found["id"], 1);
        assert!(multiple);
        assert!(resolve_artist(&json!({"name":"missing"}), &rows).is_err());
        assert_eq!(
            track_artists(&json!({"artist":"AC/DC / Artist\t/\tThird"})),
            vec![
                json!({"name":"AC/DC"}),
                json!({"name":"Artist"}),
                json!({"name":"Third"})
            ]
        );
        assert_eq!(
            track_artists(&json!({"artist":"ignored","artists":[{"name":"Same","id":2}]}))[0]["id"],
            2
        );
        assert_eq!(track_artists(&json!({"artist":"Solo","artistId":12}))[0]["id"], 12);
        assert_eq!(track_artists(&json!({"artist":"Solo","artistId":"x","artists":[{"name":"Solo"}]}))[0]["id"], "x");
        assert!(track_artists(&json!({"artist":"A / B","artistId":12})).iter().all(|a|a["id"].is_null()));
    }
}
