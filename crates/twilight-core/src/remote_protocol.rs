//! The Electron Core envelope is separate from the historical flat RPC surface.
//! Issued song references and command outcomes live for one Core epoch.
use super::*;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use twilight_db::queue::{LibraryQueueSnapshot, QueueEntryView};

#[path = "remote_protocol_commands.rs"]
mod commands;
#[path = "remote_protocol_media.rs"]
mod media;
#[path = "remote_transfers.rs"]
mod transfers;
#[path = "remote_protocol_plugins.rs"]
mod plugins;
#[path = "remote_protocol_library.rs"]
mod library;
#[path = "remote_protocol_dsp.rs"]
mod dsp;
#[path="remote_protocol_zones.rs"]
mod zones;
#[path = "remote_protocol_session.rs"]
mod session;
pub(crate) use dsp::State as DspState;
pub(crate) use plugins::State as PluginState;

fn query_names() -> Vec<&'static str> { reads::NAMES.iter().chain(plugins::QUERIES).chain(library::QUERIES).chain(dsp::QUERIES).chain(zones::QUERIES).chain(session::QUERIES).copied().collect() }
fn command_names() -> Vec<&'static str> { commands::NAMES.iter().chain(plugins::COMMANDS).chain(library::COMMANDS).chain(dsp::COMMANDS).chain(zones::COMMANDS).copied().collect() }

pub(crate) fn configure_capabilities(server: &twilight_bridge::RemoteHttpServer) {
    server.set_core_capabilities(&query_names(), &command_names());
}
#[path = "remote_protocol_reads.rs"]
mod reads;
#[cfg(test)]
#[path = "remote_protocol_tests.rs"]
mod tests_wire;

pub(crate) struct State {
    destination: Option<String>,
    library: library::LibraryState,
    zones: zones::State,
    epoch: String,
    sequence: u64,
    active: usize,
    commands: HashSet<(String, String)>,
    command_order: VecDeque<(String, String)>,
    references: HashMap<String, (String, String)>,
    reference_ids: HashMap<(String, String), String>,
    reference_order: VecDeque<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            destination: None,
            library: Default::default(),
            zones: Default::default(),
            epoch: format!("core-{}", uuid::Uuid::new_v4()),
            sequence: 0,
            active: 0,
            commands: Default::default(),
            command_order: Default::default(),
            references: Default::default(),
            reference_ids: Default::default(),
            reference_order: Default::default(),
        }
    }
}
impl State {
    fn reference(&mut self, id: &str, provider: &str) -> String {
        let key = (provider.to_owned(), id.to_owned());
        if let Some(token) = self.reference_ids.get(&key) {
            return token.clone();
        }
        let token = format!("remote-track:{}", uuid::Uuid::new_v4());
        if self.reference_order.len() >= 4096
            && let Some(old) = self.reference_order.pop_front()
            && let Some(key) = self.references.remove(&old)
        {
            self.reference_ids.remove(&key);
        }
        self.reference_order.push_back(token.clone());
        self.references.insert(token.clone(), key.clone());
        self.reference_ids.insert(key, token.clone());
        token
    }
    fn admit(&mut self, env: &Envelope, principal: Option<&str>) -> Result<()> {
        if !env.bootstrap() && env.epoch != self.epoch {
            return Err(Failure("STALE_EPOCH"));
        }
        if self.active >= 8 {
            return Err(Failure("BUSY"));
        }
        if env.command {
            let key = (
                principal.unwrap_or("legacy").to_owned(),
                env.command_id
                    .clone()
                    .unwrap_or_else(|| env.request.clone()),
            );
            if !self.commands.insert(key.clone()) {
                return Err(Failure("OUTCOME_UNKNOWN"));
            }
            self.command_order.push_back(key);
            if self.command_order.len() > 1024
                && let Some(old) = self.command_order.pop_front()
            {
                self.commands.remove(&old);
            }
        }
        self.active += 1;
        Ok(())
    }
}
struct Admission<'a>(&'a Mutex<State>);
impl Drop for Admission<'_> {
    fn drop(&mut self) {
        self.0.lock().active -= 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Failure(&'static str);
type Result<T> = std::result::Result<T, Failure>;
impl From<CoreError> for Failure {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Db(e) => e.into(),
            CoreError::InvalidArgument(_) | CoreError::Json(_) => Self("INVALID_REQUEST"),
            CoreError::NotFound(_) => Self("NOT_FOUND"),
            CoreError::Conflict(_) => Self("STALE_REVISION"),
            _ => Self("FAILED"),
        }
    }
}
impl From<twilight_db::DbError> for Failure {
    fn from(e: twilight_db::DbError) -> Self {
        match e {
            twilight_db::DbError::StaleRevision { .. } => Self("STALE_REVISION"),
            twilight_db::DbError::NotFound(_) => Self("NOT_FOUND"),
            twilight_db::DbError::InvalidArgument(_) => Self("INVALID_REQUEST"),
            _ => Self("FAILED"),
        }
    }
}
impl From<serde_json::Error> for Failure {
    fn from(_: serde_json::Error) -> Self {
        Self("INVALID_REQUEST")
    }
}
fn message(code: &str) -> &'static str {
    match code {
        "STALE_EPOCH" => "桌面 Core 已重启，请重新读取状态",
        "STALE_REVISION" => "队列或曲库已变化，请刷新后重新选择",
        "FORBIDDEN" => "此远程连接没有该操作权限",
        "INVALID_REQUEST" => "远程请求参数无效",
        "BUSY" => "桌面正在处理其他请求，请稍后重试",
        "OUTCOME_UNKNOWN" => "此操作已提交，请读取最新状态，不要自动重放",
        "NOT_FOUND" => "曲目或资料已不存在，请刷新后重新选择",
        "UNSUPPORTED_CAPABILITY" => "此远程连接暂不支持该音源或操作",
        "SOURCE_CHANGED" => "电脑上的音频文件已更换，请重新选择歌曲",
        "PERMISSION_EXPIRED" => "音源访问权限已失效",
        "UNSUPPORTED_PROTOCOL" => "手机与电脑的远程协议版本不兼容，请将两端更新到最新版本",
        "WRONG_TARGET" => "此请求是发给另一台电脑的，请重新选择电脑",
        "UNKNOWN_ZONE" => "这台电脑没有所选的播放区域",
        _ => "桌面操作失败，请检查桌面状态",
    }
}
fn only(v: &Value, keys: &[&str]) -> Result<()> {
    if v.as_object()
        .is_some_and(|m| m.keys().all(|k| keys.contains(&k.as_str())))
    {
        Ok(())
    } else {
        Err(Failure("INVALID_REQUEST"))
    }
}
fn text(v: &Value, max: usize) -> Result<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.encode_utf16().count() <= max && !s.contains('\0'))
        .ok_or(Failure("INVALID_REQUEST"))
}
fn uint(v: &Value) -> Result<u64> {
    v.as_u64()
        .filter(|n| *n <= 9_007_199_254_740_991)
        .ok_or(Failure("INVALID_REQUEST"))
}
fn optional_revision(v: &Value) -> Result<Option<i64>> {
    v.get("revision")
        .map(|v| uint(v).map(|n| n as i64))
        .transpose()
}
fn page(v: &Value, default: usize) -> Result<(usize, usize)> {
    let offset = v.get("offset").map(uint).transpose()?.unwrap_or(0) as usize;
    let limit = v
        .get("limit")
        .map(uint)
        .transpose()?
        .unwrap_or(default as u64) as usize;
    if !(1..=200).contains(&limit) {
        return Err(Failure("INVALID_REQUEST"));
    }
    Ok((offset, limit))
}
fn boolean(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(Failure("INVALID_REQUEST"))
}
pub(super) fn is_envelope(v: &Value) -> bool {
    [
        "kind",
        "epoch",
        "protocolVersion",
        "targetId",
        "zoneId",
        "commandId",
        "expectedRevision",
    ]
    .iter()
    .any(|k| v.get(k).is_some())
}
struct Envelope {
    request: String,
    command_id: Option<String>,
    epoch: String,
    command: bool,
    name: String,
    payload: Value,
    expected: Option<i64>,
}
impl Envelope {
    fn parse(v: &Value, server: Option<&str>) -> Result<Self> {
        only(
            v,
            &[
                "protocolVersion",
                "targetId",
                "zoneId",
                "requestId",
                "commandId",
                "epoch",
                "expectedRevision",
                "kind",
                "name",
                "payload",
            ],
        )?;
        let request = text(&v["requestId"], 128)?.into();
        let epoch = text(&v["epoch"], 128)?.into();
        let name = text(&v["name"], 128)?.into();
        let command = match v["kind"].as_str() {
            Some("query") => false,
            Some("command") => true,
            _ => return Err(Failure("INVALID_REQUEST")),
        };
        if !v["payload"].is_object() {
            return Err(Failure("INVALID_REQUEST"));
        }
        if let Some(version) = v.get("protocolVersion")
            && uint(version)? != 1
        {
            return Err(Failure("UNSUPPORTED_PROTOCOL"));
        }
        if let Some(target) = v.get("targetId")
            && Some(text(target, 128)?) != server
        {
            return Err(Failure("WRONG_TARGET"));
        }
        if let Some(zone) = v.get("zoneId")
            && text(zone, 128)? != "local"
        {
            return Err(Failure("UNKNOWN_ZONE"));
        }
        let command_id = v
            .get("commandId")
            .filter(|v| !v.is_null())
            .map(|v| text(v, 128).map(str::to_owned))
            .transpose()?;
        let expected = v
            .get("expectedRevision")
            .filter(|v| !v.is_null())
            .map(|v| uint(v).map(|n| n as i64))
            .transpose()?;
        Ok(Self {
            request,
            command_id,
            epoch,
            command,
            name,
            payload: v["payload"].clone(),
            expected,
        })
    }
    fn bootstrap(&self) -> bool {
        !self.command && matches!(self.name.as_str(), "core.getSnapshot" | "state.snapshot")
    }
}

impl TwilightRuntime {
    /// Bind the original-client protocol to an embedding server's identity and capability surface.
    pub fn configure_remote_protocol_server(&self,server:&twilight_bridge::RemoteHttpServer){
        self.remote_rpc.lock().destination=Some(server.server_id());configure_capabilities(server);
    }
    pub(super) async fn handle_remote_protocol(
        &self,
        body: Value,
        principal: Option<&str>,
        encrypted: bool,
    ) -> Value {
        let request: String = body["requestId"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(128)
            .collect();
        let result: Result<Value> = async {
            let server = self
                .zones
                .remote_server
                .lock()
                .await
                .as_ref()
                .map(|s| s.server_id());
            let server=server.or_else(||self.remote_rpc.lock().destination.clone());
            let env = Envelope::parse(&body, server.as_deref())?;
            let supported = if env.command {
                command_names()
            } else {
                query_names()
            };
            if !declared(&env.name, env.command) {
                return Err(Failure("FORBIDDEN"));
            }
            if session::QUERIES.contains(&env.name.as_str()) {
                session::validate(&env.payload)?;
                if !encrypted || principal.is_none_or(str::is_empty) {
                    return Err(Failure("FORBIDDEN"));
                }
            }
            if restricted(&env.name) && (!encrypted || principal.is_none()) {
                return Err(Failure("FORBIDDEN"));
            }
            if !supported.contains(&env.name.as_str()) {
                return Err(Failure("UNSUPPORTED_CAPABILITY"));
            }
            self.remote_rpc.lock().admit(&env, principal)?;
            let _admission = Admission(&self.remote_rpc);
            if env.command {
                let plugin_operation = plugins::COMMANDS.contains(&env.name.as_str());
                let library_operation = library::supports(&env.name);
                let dsp_operation = dsp::COMMANDS.contains(&env.name.as_str());
                let extra = if plugin_operation { Box::pin(self.remote_protocol_plugins(&env, principal.unwrap())).await? }
                    else if library_operation { Box::pin(self.remote_protocol_library(&env, principal.unwrap())).await? }
                    else if dsp_operation { Box::pin(self.remote_protocol_dsp(&env, principal.unwrap())).await? }
                    else if zones::supports(&env.name) { Box::pin(self.remote_protocol_zones(&env)).await? }
                    else { Box::pin(self.remote_protocol_command(&env)).await? };
                self.refresh_remote_snapshot().await;
                let mut value = json!({"snapshot":self.remote_protocol_snapshot_async().await?});
                if env.name == "groups.create" {
                    value["id"] = extra["id"].clone();
                }
                if plugin_operation || library_operation || dsp::scoped(&env.name) { value["result"] = extra; }
                Ok(value)
            } else {
                if session::QUERIES.contains(&env.name.as_str()) { Box::pin(self.remote_protocol_session(&env)).await }
                else if plugins::QUERIES.contains(&env.name.as_str()) { Box::pin(self.remote_protocol_plugins(&env, principal.unwrap())).await }
                else if library::supports(&env.name) { Box::pin(self.remote_protocol_library(&env, principal.unwrap())).await }
                else if dsp::QUERIES.contains(&env.name.as_str()) { Box::pin(self.remote_protocol_dsp(&env, principal.unwrap())).await }
                else if zones::supports(&env.name) { Box::pin(self.remote_protocol_zones(&env)).await }
                else { Box::pin(self.remote_protocol_query(&env, principal, encrypted)).await }
            }
        }
        .await;
        let epoch = self.remote_rpc.lock().epoch.clone();
        match result {
            Ok(value) => {
                json!({"kind":"response","requestId":request,"epoch":epoch,"ok":true,"value":value})
            }
            Err(Failure(code)) => {
                let message = if code == "FAILED" && body["name"] == "providers.session" { "读取电脑登录态失败" } else { message(code) };
                json!({"kind":"response","requestId":request,"epoch":epoch,"ok":false,"error":{"code":code,"message":message}})
            }
        }
    }
    /// The native snapshot performs synchronous FFI reads; keep them off the
    /// HTTP/TLS reactor and its nested async polling stack.
    pub(crate) async fn remote_protocol_snapshot_async(&self)->CoreResult<Value>{
        let runtime=self.weak.upgrade().ok_or_else(||CoreError::Conflict("Core 已关闭".into()))?;
        tokio::task::spawn_blocking(move||runtime.remote_protocol_snapshot()).await.map_err(|e|CoreError::Conflict(e.to_string()))?
    }
    pub fn remote_protocol_snapshot(&self) -> CoreResult<Value> {
        let state = self.app.playback().snapshot();
        let current = state.window.as_ref().and_then(|w| w.current.as_ref());
        let track = current
            .map(|e| self.remote_protocol_track(e))
            .transpose()?
            .unwrap_or(Value::Null);
        let queue = state
            .window
            .as_ref()
            .map(|w| queue_reference(&w.queue))
            .unwrap_or(Value::Null);
        let web = super::build_player_state_json_v2(&state, &self.zones.active_zone());
        let mut playback = json!({});
        for key in [
            "state",
            "position",
            "duration",
            "volume",
            "playMode",
            "queueIndex",
            "queueRevision",
        ] {
            playback[key] = web[key].clone();
        }
        if state.play_mode == PlaybackOrderMode::Heart {
            playback["playMode"] = "heart".into();
        }
        if let Some(info) = self.app.playback().native_playback_info()? {
            let native = serde_json::to_value(info)?;
            for key in [
                "streamTitle",
                "dspActive",
                "gaplessBlockedReason",
                "queueToken",
                "upcomingQueueIndex",
                "requestedConfigRevision",
                "appliedConfigRevision",
                "nativePlaybackActive",
                "codec",
                "bitrate",
                "sourceSampleRate",
                "sourceChannels",
                "sourceBitDepth",
                "decodedSampleRate",
                "decodedBitDepth",
                "decodedChannels",
                "decodedSampleFormat",
                "outputBackend",
                "actualSampleRate",
                "actualBitDepth",
                "actualChannels",
                "outputPerfect",
                "sourceExact",
                "pcmPassthrough",
                "isDsd",
                "dsdMode",
                "dsdRate",
                "actualDsdRate",
                "dsdRatePolicy",
                "dsdConversion",
                "gaplessActive",
                "preloadReady",
                "crossfadeActive",
                "crossfadeSeconds",
                "crossfadeMixActive",
                "crossfadeEffectiveSeconds",
                "crossfadeCurve",
                "autoMixMode",
                "autoMixState",
                "autoMixDurationSeconds",
                "autoMixStemEnhanced",
                "autoMixDecodeMs",
                "autoMixPrepareMs",
                "autoMixStrategy",
                "autoMixPlanId",
                "autoMixOutputSeconds",
                "autoMixNextSourceSeconds",
                "clipCount",
            ] {
                if let Some(v) = native.get(key) {
                    playback[key] = v.clone();
                }
            }
            for key in ["gaplessBlockedReason", "crossfadeBlockedReason"] {
                if native[key].as_str().is_some_and(|s| !s.is_empty()) {
                    playback[key] = "当前播放配置不支持此功能".into();
                }
            }
        }
        playback["playbackRate"] = json!(state.clock.rate);
        playback["upcomingTrack"] = state
            .window
            .as_ref()
            .and_then(|w| w.next.as_ref())
            .map(|e| self.remote_protocol_track(e))
            .transpose()?
            .unwrap_or(Value::Null);
        let mut rpc = self.remote_rpc.lock();
        rpc.sequence += 1;
        let mut out = json!({"protocolVersion":1,"epoch":rpc.epoch,"sequence":rpc.sequence,"phase":"ready","playback":playback,"track":track,"queue":queue,"error":null,"isStreamBuffering":state.clock.state==PlaybackTransportState::Loading,"loading":false,"migrationRequired":false,"mute":state.volume<=0.0});
        drop(rpc);
        for (name, scope) in [
            ("libraryRevision", "library"),
            ("catalogRevision", "catalog"),
            ("entityMetadataRevision", "metadata"),
            ("entityMetadataContentRevision", "metadata"),
            ("ratingsRevision", "ratings"),
            ("preferencesRevision", "preferences"),
            ("tagsRevision", "tags"),
            ("playlistsRevision", "playlists"),
        ] {
            out[name] = json!(twilight_db::library::get_browse_revision(
                self.app.db(),
                scope
            )?);
        }
        Ok(out)
    }
    fn remote_protocol_track(&self, entry: &QueueEntryView) -> CoreResult<Value> {
        let dto = crate::hub::playing_sources::occurrence_dto(&self.app, entry)
            .map_err(CoreError::invalid_arg)?;
        Ok(self.remote_protocol_track_dto(&dto, Some(&entry.entry_id)))
    }
    fn remote_protocol_track_dto(&self, dto: &Value, occurrence: Option<&str>) -> Value {
        let mut wire = project_track(dto);
        let provider = dto["source"].as_str().unwrap_or("local");
        let id = self
            .remote_rpc
            .lock()
            .reference(dto["id"].as_str().unwrap_or(""), provider);
        wire["id"] = id.into();
        wire["referenceScope"] = "session".into();
        if let Some(id) = occurrence {
            wire["queueEntryId"] = id.into();
        }
        wire
    }
    fn remote_protocol_queue(
        &self,
        env: &Envelope,
        required: bool,
    ) -> Result<Option<LibraryQueueSnapshot>> {
        let queue = self.app.playback().snapshot().window.map(|w| w.queue);
        let p = &env.payload;
        let mut revisions = Vec::new();
        if let Some(rev) = env.expected {
            revisions.push(rev);
        }
        for k in ["expectedRevision", "revision"] {
            if let Some(v) = p.get(k).filter(|v| !v.is_null()) {
                revisions.push(uint(v)? as i64);
            }
        }
        if required && revisions.is_empty() || revisions.iter().any(|v| *v != revisions[0]) {
            return Err(Failure("INVALID_REQUEST"));
        }
        if let Some(id) = p.get("id") {
            let id = text(id, 128)?;
            if id != "default" && Some(id) != queue.as_ref().map(|q| q.id.as_str()) {
                return Err(Failure("STALE_REVISION"));
            }
        }
        if revisions
            .first()
            .is_some_and(|rev| *rev != queue.as_ref().map_or(0, |q| q.revision))
        {
            return Err(Failure("STALE_REVISION"));
        }
        Ok(queue)
    }
}
fn queue_reference(q: &LibraryQueueSnapshot) -> Value {
    json!({"id":q.id,"revision":q.revision,"total":q.total,"index":q.index,"occurrenceId":q.selected_entry_id,"ordering":q.ordering,"playMode":q.play_mode})
}
fn project_track(dto: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in [
        "title",
        "artist",
        "album",
        "duration",
        "source",
        "size",
        "format",
        "sampleRate",
        "bitrate",
        "bitDepth",
        "discNumber",
        "trackNumber",
        "releaseDate",
        "albumArtist",
        "addedAt",
        "bpm",
        "isrc",
        "genre",
    ] {
        if let Some(v) = dto.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    out.insert(
        "artists".into(),
        Value::Array(
            dto["artists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["name"].as_str().or_else(|| a.as_str()).map(|s| json!(s)))
                .collect(),
        ),
    );
    if let Some(v) = dto.get("ncmSongId").filter(|v| !v.is_null()) {
        out.insert(
            "ncmSongId".into(),
            json!(
                v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string())
            ),
        );
    }
    Value::Object(out)
}
fn restricted(name: &str) -> bool {
    name.starts_with("zones.")
        || name.starts_with("groups.")
        || name.starts_with("audio.")
        || name == "providers.session"
        || [
            "focus.",
            "tags.",
            "ratings.",
            "preferences.",
            "plugins.management.",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || matches!(
            name,
            "playlists.catalog"
                | "playlists.members"
                | "playlists.edit"
                | "playlists.addSources"
                | "metadata.entity.override"
                | "metadata.entity.sourcePreference"
                | "metadata.entity.artworkOverride"
        )
}
fn declared(name: &str, command: bool) -> bool {
    if command {
        commands::NAMES.contains(&name)
            || [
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
                "zones.select",
                "audio.dsp.edit",
                "zones.transport",
                "zones.dsp.edit",
                "zones.handoff",
                "groups.create",
                "groups.remove",
                "groups.transport",
                "groups.queueFromQuery",
                "groups.settings.edit",
                "zones.queue.load",
                "zones.queue.edit",
                "zones.queue.select",
                "zones.dsp.library.edit",
                "zones.dsp.upload.begin",
                "zones.dsp.upload.chunk",
                "zones.dsp.upload.commit",
                "zones.dsp.upload.cancel",
                "zones.dsp.profile.preview",
                "zones.dsp.profile.import",
                "zones.dsp.profile.export",
                "zones.dsp.profile.release",
                "plugins.management.edit",
                "plugins.management.upload.begin",
                "plugins.management.upload.chunk",
                "plugins.management.upload.cancel",
                "plugins.management.preview",
                "plugins.management.install",
                "plugins.management.cancel",
            ]
            .contains(&name)
    } else {
        reads::NAMES.contains(&name)
            || [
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
                "zones.state",
                "audio.dsp",
                "audio.dsp.status",
                "audio.signalPath",
                "zones.list",
                "zones.dsp",
                "zones.signalPath",
                "groups.list",
                "groups.signalPath",
                "zones.queue.page",
                "providers.session",
                "zones.dsp.library",
                "zones.dsp.parameters",
                "zones.dsp.profile.chunk",
                "plugins.management.list",
            ]
            .contains(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TwilightRuntimeConfig;
    pub(super) fn request(epoch: &str, kind: &str, name: &str, payload: Value, id: &str) -> Value {
        json!({"protocolVersion":1,"requestId":id,"epoch":epoch,"kind":kind,"name":name,"payload":payload})
    }
    pub(super) fn fixture() -> (tempfile::TempDir, std::sync::Arc<TwilightRuntime>) {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = TwilightRuntimeConfig::isolated(dir.path(), None);
        cfg.auto_activate_bundled_providers = false;
        cfg.bundled_plugins_dir = Some(dir.path().join("none"));
        (dir, TwilightRuntime::new(cfg).unwrap())
    }
    #[test]
    fn original_envelope_rejects_wrong_destination_and_protocol_before_admission() {
        let base = request("epoch", "query", "state.snapshot", json!({}), "request");
        assert!(Envelope::parse(&base, Some("computer")).is_ok());
        for (field, value, expected) in [
            ("protocolVersion", json!(2), "UNSUPPORTED_PROTOCOL"),
            ("targetId", json!("other"), "WRONG_TARGET"),
            ("zoneId", json!("zone-other"), "UNKNOWN_ZONE"),
            ("kind", json!("event"), "INVALID_REQUEST"),
            ("payload", json!([]), "INVALID_REQUEST"),
        ] {
            let mut wrong = base.clone();
            wrong[field] = value;
            assert_eq!(
                Envelope::parse(&wrong, Some("computer")).err(),
                Some(Failure(expected))
            );
        }
        let mut wrong = base.clone();
        wrong["params"] = json!({});
        assert_eq!(
            Envelope::parse(&wrong, None).err(),
            Some(Failure("INVALID_REQUEST"))
        );
    }
    #[tokio::test]
    async fn original_client_bootstraps_epoch_then_commands_are_fenced_and_deduplicated() {
        let (_dir, rt) = fixture();
        let bootstrap = rt
            .handle_remote_protocol(
                request(
                    "unavailable",
                    "query",
                    "core.getSnapshot",
                    json!({}),
                    "boot",
                ),
                None,
                false,
            )
            .await;
        assert_eq!(bootstrap["ok"], true, "{bootstrap}");
        assert_eq!(bootstrap["kind"], "response");
        assert!(bootstrap.get("result").is_none());
        let epoch = bootstrap["epoch"].as_str().unwrap();
        assert_eq!(bootstrap["value"]["epoch"], epoch);
        let old = rt
            .handle_remote_protocol(
                request(
                    "old",
                    "command",
                    "playback.setVolume",
                    json!({"volume":0.4}),
                    "volume",
                ),
                Some("phone-a"),
                true,
            )
            .await;
        assert_eq!(old["error"]["code"], "STALE_EPOCH");
        let command = request(
            epoch,
            "command",
            "playback.setVolume",
            json!({"volume":0.4}),
            "volume",
        );
        let applied = rt
            .handle_remote_protocol(command.clone(), Some("phone-a"), true)
            .await;
        assert_eq!(applied["ok"], true, "{applied}");
        assert_eq!(rt.app.playback().snapshot().volume, 0.4);
        assert!(
            applied["value"]["snapshot"]["sequence"].as_u64()
                > bootstrap["value"]["sequence"].as_u64()
        );
        let duplicate = rt
            .handle_remote_protocol(command.clone(), Some("phone-a"), true)
            .await;
        assert_eq!(duplicate["error"]["code"], "OUTCOME_UNKNOWN");
        let independent = rt
            .handle_remote_protocol(command, Some("phone-b"), true)
            .await;
        assert_eq!(independent["ok"], true);
        let wrong_kind = rt
            .handle_remote_protocol(
                request(
                    epoch,
                    "query",
                    "playback.setVolume",
                    json!({"volume":1}),
                    "bad-kind",
                ),
                None,
                false,
            )
            .await;
        assert_eq!(wrong_kind["error"]["code"], "FORBIDDEN");
        assert_eq!(rt.app.playback().snapshot().volume, 0.4);
        let forbidden = rt
            .handle_remote_protocol(
                request(epoch, "query", "zones.list", json!({}), "zones"),
                None,
                true,
            )
            .await;
        assert_eq!(forbidden["error"]["code"], "FORBIDDEN");
    }
    #[tokio::test]
    async fn original_queue_replacement_resolves_issued_references_preserving_duplicates() {
        let (dir, rt) = fixture();
        twilight_db::library::upsert_tracks(
            rt.app.db(),
            &[twilight_db::library::TrackInput {
                id: "private-host-track".into(),
                file_key: "private-key".into(),
                source: "local".into(),
                title: "Original title".into(),
                file_path: dir.path().join("private.wav").to_string_lossy().into(),
                ..Default::default()
            }],
        )
        .unwrap();
        let boot = rt
            .handle_remote_protocol(
                request("initial", "query", "state.snapshot", json!({}), "boot"),
                None,
                false,
            )
            .await;
        let epoch = boot["epoch"].as_str().unwrap();
        let search = rt
            .handle_remote_protocol(
                request(
                    epoch,
                    "query",
                    "search.songs",
                    json!({"query":"Original","limit":200}),
                    "search",
                ),
                None,
                false,
            )
            .await;
        assert_eq!(search["ok"], true, "{search}");
        let token = &search["value"]["items"][0]["id"];
        assert!(token.as_str().unwrap().starts_with("remote-track:"));
        assert!(
            !search.to_string().contains("private-host-track")
                && !search.to_string().contains("private.wav")
        );
        let replace=rt.handle_remote_protocol(request(epoch,"command","playback.replaceQueue",json!({"revision":0,"play":false,"tracks":[{"id":token,"filePath":"ignored","title":"forged"},{"id":token}],"startIndex":1}),"replace"),Some("phone"),true).await;
        assert_eq!(replace["ok"], true, "{replace}");
        let q = &replace["value"]["snapshot"]["queue"];
        assert_eq!(q["total"], 2);
        assert_eq!(q["index"], 1);
        let page = rt
            .handle_remote_protocol(
                request(
                    epoch,
                    "query",
                    "queue.page",
                    json!({"id":q["id"],"revision":q["revision"],"limit":200}),
                    "page",
                ),
                None,
                false,
            )
            .await;
        assert_eq!(page["ok"], true, "{page}");
        let items = page["value"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0]["occurrenceId"], items[1]["occurrenceId"]);
        assert_eq!(items[0]["track"]["title"], "Original title");
        let stale = rt
            .handle_remote_protocol(
                request(
                    epoch,
                    "command",
                    "playback.replaceQueue",
                    json!({"revision":0,"play":false,"tracks":[{"id":token}]}),
                    "stale",
                ),
                None,
                false,
            )
            .await;
        assert_eq!(stale["error"]["code"], "STALE_REVISION");
        assert_eq!(rt.app.playback().snapshot().window.unwrap().queue.total, 2);
        let forged=rt.handle_remote_protocol(request(epoch,"command","playback.replaceQueue",json!({"id":q["id"],"revision":q["revision"],"play":false,"tracks":[{"id":"private-host-track"}]}),"forged"),None,false).await;
        assert_eq!(forged["error"]["code"], "NOT_FOUND");
        let legacy = rt
            .handle_remote_core_rpc_v2(
                json!({"name":"player.getState","requestId":"legacy","args":[]}),
                None,
                false,
            )
            .await
            .unwrap();
        assert_eq!(legacy["ok"], true);
        assert_eq!(legacy["title"], "Original title");
        assert!(legacy.get("kind").is_none());
    }
}
