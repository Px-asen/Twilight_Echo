//! Native network-source and zone actions. The desktop displays service results, never
//! connection success inferred from a saved profile or a pressed button.
use std::collections::BTreeMap;
use std::path::PathBuf;

use super::*;
use twilight_core::hub::{
    NetworkPageTransport, GroupAutoMixMode, SyncGroupCreateMember, SyncGroupCreateRequest, ZoneDspConfig, ZoneDspPatch,
    ZoneHandoffRequest, ZoneQueueEntry, ZoneSignalPathSnapshot, ZoneSignalTone,
    ZoneTransportCommand,
};
use twilight_core::{ActiveAudioZone, twilight_bridge, twilight_network as net};
use twilight_shell::hub_pages::{
    CastDeviceModel, NetworkAuthKind as Auth, NetworkDirEntryItem, NetworkEntryKind as UiKind,
    NetworkConfirmation, NetworkProfileForm, NetworkProtocolKind as Protocol, PodcastEpisodeItem, RadioPodcastTab,
    PodcastSubscriptionItem, RemoteControlStatusModel, RemotePairingRequestItem,
    RemoteTrustedDeviceItem, SyncGroupCard, SyncGroupDetailModel, SyncGroupMemberModel,
    SyncPhaseKind, ZONE_GROUP_MAX_MEMBERS, ZONE_MAX_LIMIT, ZoneBridgeHostSettings, ZoneDetailModel,
    ZoneDialogOpen, ZoneDialogState, ZoneDspModel, ZoneOutputTelemetry, ZoneQueueItemModel,
    ZoneSignalNodeModel, ZoneSignalPathModel, ZoneSignalToneKind, ZonesDialogOverlayView,
    clamp_downstream_delay_ms, handoff_resume_issue, parse_bridge_invitation_preview,
    validate_group_composer_draft, validate_handoff_draft, validate_zone_name,
    zone_connect_blocked_reason, zone_create_blocked_reason,
};

#[derive(Default, Clone, Debug)]
pub(super) struct NetworkSession {
    dir: Arc<Vec<net::NetworkEntry>>,
    library: Arc<Vec<net::NetworkEntry>>,
    visible_library_count: usize,
    last_zone_read: Option<Instant>,
    last_remote_push: Option<Instant>,
    zone_revision: u64,
    last_zone_action_was_poll: bool,
}
#[derive(Clone, Debug)]
pub struct NetworkResultView {
    view: NetworkSourcesPageModel,
    session: NetworkSession,
    saved: bool,
}

fn profile_input(form: &NetworkProfileForm) -> anyhow::Result<net::NetworkSourceProfileInput> {
    let text = form.port_input.trim();
    let port = if text.is_empty() { None } else {
        let port = text.parse::<f64>().map_err(|_| anyhow::anyhow!("端口必须是 1–65535 的整数"))?;
        anyhow::ensure!(port.fract() == 0. && (1. ..=65535.).contains(&port), "端口必须是 1–65535 的整数");
        Some(port as u16)
    };
    let protocol = form.protocol.label().parse::<net::NetworkProtocol>()?;
    Ok(net::NetworkSourceProfileInput {
        id: None,
        name: form.name.trim().to_string(),
        protocol,
        host: form.host.trim().to_string(),
        port,
        base_path: Some(form.root_path.trim().to_owned()),
        share_name: None,
        export_path: None,
        device_url: None,
        webdav_scheme: None,
        options: None,
        bookmarks: None,
        credential_kind: match form.auth_kind {
            Auth::Anonymous => net::NetworkCredentialKind::Anonymous,
            Auth::Password => net::NetworkCredentialKind::Password,
            Auth::PrivateKey => net::NetworkCredentialKind::PrivateKey,
        },
        username: (form.auth_kind != Auth::Anonymous).then(|| form.username.trim().to_owned()),
        password: (form.auth_kind == Auth::Password).then(|| form.password.clone()),
        private_key_path: (form.auth_kind == Auth::PrivateKey)
            .then(|| form.key_path.trim().to_owned()),
        passphrase: (form.auth_kind == Auth::PrivateKey && !form.passphrase.is_empty())
            .then(|| form.passphrase.clone()),
    }
    .normalize_desktop_endpoint()?)
}
fn profile_row(
    p: net::NetworkSourceProfileSummary,
    previous: &[NetworkProfileItem],
) -> NetworkProfileItem {
    let prev = previous.iter().find(|x| x.id == p.id);
    NetworkProfileItem {
        id: p.id,
        name: p.name,
        host: p.host,
        port: p.port.or_else(|| p.protocol.default_port(p.webdav_scheme)),
        root_path: p.base_path,
        bookmarks: p.bookmarks,
        protocol: match p.protocol {
            net::NetworkProtocol::Webdav => Protocol::WebDav,
            net::NetworkProtocol::Ftp => Protocol::Ftp,
            net::NetworkProtocol::Ftps => Protocol::Ftps,
            net::NetworkProtocol::Sftp => Protocol::Sftp,
            net::NetworkProtocol::Scp => Protocol::Scp,
            net::NetworkProtocol::Smb => Protocol::Smb,
            net::NetworkProtocol::Nfs => Protocol::Nfs,
            net::NetworkProtocol::Dlna => Protocol::Dlna,
        },
        credential_kind: match p.credential.kind {
            net::NetworkCredentialKind::Anonymous => Auth::Anonymous,
            net::NetworkCredentialKind::Password => Auth::Password,
            net::NetworkCredentialKind::PrivateKey => Auth::PrivateKey,
        },
        connected: prev.is_some_and(|p| p.connected),
        latency_ms: prev.and_then(|p| p.latency_ms),
        last_error: prev.and_then(|p| p.last_error.clone()),
    }
}
fn entry_row(e: &net::NetworkEntry, profiles: &[NetworkProfileItem]) -> NetworkDirEntryItem {
    let m = e.metadata.as_ref();
    NetworkDirEntryItem {
        id: e.id.clone(),
        profile_id: e.profile_id.clone(),
        profile_name: profiles
            .iter()
            .find(|p| p.id == e.profile_id)
            .map(|p| p.name.clone())
            .unwrap_or_default(),
        name: e.name.clone(),
        path: e.remote_path.clone(),
        kind: match e.kind {
            net::NetworkEntryKind::Audio => UiKind::Audio,
            net::NetworkEntryKind::Folder => UiKind::Directory,
            net::NetworkEntryKind::Other => UiKind::File,
        },
        size_bytes: e.size_bytes.unwrap_or(0),
        title: m.and_then(|m| m.title.clone()),
        artist: m.and_then(|m| m.artist.clone()),
        duration_sec: m.and_then(|m| m.duration_secs),
        cover_url: m.and_then(|m| m.cover_path.clone()),
    }
}
const NETWORK_PAGE_SIZE:usize=200;
fn visible_library(view: &mut NetworkSourcesPageModel, session: &NetworkSession) {
    let query = view.library_query.trim().to_lowercase();
    let limit = session.visible_library_count.max(NETWORK_PAGE_SIZE);
    view.library_entries = session
        .library
        .iter()
        .filter(|e| {
            query.is_empty()
                || [
                    Some(e.name.as_str()),
                    e.metadata.as_ref().and_then(|m| m.title.as_deref()),
                    e.metadata.as_ref().and_then(|m| m.artist.as_deref()),
                    e.metadata.as_ref().and_then(|m| m.album.as_deref()),
                ]
                .into_iter()
                .flatten()
                .any(|s| s.to_lowercase().contains(&query))
        })
        .map(|e| entry_row(e, &view.profiles))
        .collect();
    view.library_total = view.library_entries.len();
    view.library_has_more = view.library_total > limit;
    view.library_entries.truncate(limit);
}
fn show_directory(view: &mut NetworkSourcesPageModel, session: &NetworkSession, limit: usize) {
    view.total_entries = session.dir.len();
    view.entries = session
        .dir
        .iter()
        .take(limit)
        .map(|e| entry_row(e, &view.profiles))
        .collect();
    view.has_more_entries = view.entries.len() < view.total_entries;
}
async fn refresh(rt: &TwilightRuntime, state: &mut NetworkResultView) -> anyhow::Result<()> {
    let manager = rt.network_sources();
    let v = &mut state.view;
    v.profiles = manager
        .list_profiles()
        .await?
        .into_iter()
        .map(|p| profile_row(p, &v.profiles))
        .collect();
    let (bytes, count) = manager.cache().usage().await?;
    v.cache_status.total_bytes = bytes;
    v.cache_status.entry_count = count;
    v.cache_status.max_bytes = 2 * 1024 * 1024 * 1024;
    // Keep the full indexed inventory for client-side filtering, not just the first search page.
    state.session.library = Arc::new(manager.indexed_audio().await?);
    visible_library(v, &state.session);
    if v.browsing_profile_id
        .as_ref()
        .is_some_and(|id| !v.profiles.iter().any(|p| &p.id == id))
    {
        v.browsing_profile_id = None;
        v.current_path="/".into();
        state.session.dir = Default::default();
        show_directory(v, &state.session, NETWORK_PAGE_SIZE);
    }
    Ok(())
}
async fn network_operation(
    rt: Arc<TwilightRuntime>,
    s: &mut NetworkResultView,
    action: NetworkSourcesAction,
    save: Option<net::NetworkSourceProfileInput>,
) -> anyhow::Result<()> {
    use NetworkSourcesAction::*;
    let v = &mut s.view;
    let manager = rt.network_sources();
    match action {
        RefreshProfiles => {}
        SaveProfile => {
            manager
                .create_profile(save.ok_or_else(|| anyhow::anyhow!("缺少网络源配置"))?)
                .await?;
            s.saved = true;
            v.notice = Some("网络源已添加".into());
        }
        TestProfile(id) => {
            let start = Instant::now();
            let result = manager.test_connection(&id).await;
            if let Some(p) = v.profiles.iter_mut().find(|p| p.id == id) {
                p.connected = result.is_ok();
                p.latency_ms = result
                    .as_ref()
                    .ok()
                    .map(|_| start.elapsed().as_millis().min(u32::MAX as u128) as u32);
                p.last_error = result.as_ref().err().map(|e| e.to_string());
            }
            result?;
            v.notice = Some("连接测试成功".into());
        }
        DeleteProfile(id) => {
            anyhow::ensure!(manager.delete_profile(&id).await?, "网络源不存在");
            v.notice = Some("已删除网络源配置".into());
        }
        EnterBrowse(_) | NavigatePath(_) => {
            let (id, path) = match action {
                EnterBrowse(id) => (id, None),
                NavigatePath(path) => (
                    v.browsing_profile_id
                        .clone()
                        .ok_or_else(|| anyhow::anyhow!("未选择网络源"))?,
                    Some(path),
                ),
                _ => unreachable!(),
            };
            let rows = manager.list_directory(&id, path.as_deref()).await?;
            v.current_path = path
                .or_else(|| {
                    v.profiles
                        .iter()
                        .find(|p| p.id == id)
                        .map(|p| p.root_path.clone())
                })
                .unwrap_or_else(|| "/".into());
            v.browsing_profile_id = Some(id);
            s.session.dir = Arc::new(rows);
            show_directory(v, &s.session, NETWORK_PAGE_SIZE);
            return Ok(());
        }
        ToggleBookmark(_) | RemoveBookmark(_) => {
            let id = v
                .browsing_profile_id
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("未选择网络源"))?;
            let remove = matches!(action, RemoveBookmark(_));
            let path = match action {
                ToggleBookmark(p) | RemoveBookmark(p) => p,
                _ => unreachable!(),
            };
            manager.toggle_bookmark(id, &path, remove).await?;
        }
        ImportDirectoryToLibrary => {
            let id = v
                .browsing_profile_id
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("未选择网络源"))?;
            let report = rt.scan_network_directory(id, Some(&v.current_path)).await?;
            v.notice = Some(format!(
                "入库完成：新增 {} 首，当前共 {} 首{}",
                report.audio_entries,report.profile_audio_total,
                if report.truncated {
                    "（已达扫描上限）"
                } else {
                    ""
                }
            ));
        }
        EnrichLibraryMetadata => {
            let mut ok = 0;
            let mut failed = 0;
            for p in &v.profiles {
                let report = manager.enrich_library(&p.id, false).await?;
                ok += report.enriched;
                failed += report.failed;
            }
            v.notice = Some(format!("已更新 {ok} 首，失败 {failed} 首"));
        }
        RemoveLibraryEntry(id) => {
            let e = s
                .session
                .library
                .iter()
                .find(|e| e.id == id)
                .ok_or_else(|| anyhow::anyhow!("索引条目已不存在"))?;
            anyhow::ensure!(
                manager.remove_library_entry(&e.profile_id, &id).await?,
                "索引条目已不存在"
            );
            v.notice = Some("已从网络媒体库移除".into());
        }
        PlayEntry(_) | EnqueueEntry(_) => {
            let play = matches!(action, PlayEntry(_));
            let id = match action {
                PlayEntry(i) | EnqueueEntry(i) => i,
                _ => unreachable!(),
            };
            let list = if v.browsing_profile_id.is_some() {
                &s.session.dir
            } else {
                &s.session.library
            };
            let entry = list
                .iter()
                .find(|e| e.id == id && e.kind == net::NetworkEntryKind::Audio)
                .ok_or_else(|| anyhow::anyhow!("未找到可播放的网络歌曲"))?;
            let source_name=v.profiles.iter().find(|p|p.id==entry.profile_id).map(|p|p.name.as_str()).unwrap_or("网络源");
            rt.queue_network_selection(std::slice::from_ref(entry),Some(source_name),if play{NetworkPageTransport::PlayEntry}else{NetworkPageTransport::EnqueueEntry})?;
            v.notice = Some(
                if play {
                    "已开始播放"
                } else {
                    "已加入队列"
                }
                .into(),
            );
            return Ok(());
        }
        PlayAllDirectory => {
            let entries = s
                .session
                .dir
                .iter()
                .filter(|e| e.kind == net::NetworkEntryKind::Audio)
                .cloned()
                .collect::<Vec<_>>();
            anyhow::ensure!(!entries.is_empty(), "此目录没有可播放的歌曲");
            let source_name=v.browsing_profile_id.as_ref().and_then(|id|v.profiles.iter().find(|p|&p.id==id)).map(|p|p.name.as_str()).unwrap_or("网络源");
            rt.queue_network_selection(&entries,Some(source_name),NetworkPageTransport::PlayDirectory)?;
            v.notice = Some(format!("已播放此目录的 {} 首歌曲", entries.len()));
            return Ok(());
        }
        ClearCache => {
            let freed = rt.clear_network_playback_cache().await?;
            v.notice = Some(format!("已释放 {freed} 字节"));
        }
        ConfirmPending | CancelPending | SwitchView(_) | LeaveBrowse | ToggleCreateForm | SelectProtocol(_) | SelectAuthKind(_)
        | UpdateFormField { .. } | UpdateLibraryQuery(_) | LoadMoreLibrary | LoadMoreEntries => {
            unreachable!("sync-only action handled before spawn")
        }
    }
    refresh(&rt, s).await
}

impl TwilightDesktopApp {
    pub(super) fn network_back_action(&self)->Option<NetworkSourcesAction>{
        let s=self.shared.lock().ok()?;
        if s.active_page_id!="network"{return None}
        let v=&s.network_sources;
        if v.confirmation.is_some(){return Some(NetworkSourcesAction::CancelPending)}
        let id=v.browsing_profile_id.as_ref()?;
        let root=v.profiles.iter().find(|p|&p.id==id)?.root_path.trim_end_matches('/');
        let path=v.current_path.trim_end_matches('/');
        if path==root{return Some(NetworkSourcesAction::LeaveBrowse)}
        let parent=path.rsplit_once('/').map_or("",|(p,_)|p);
        let target=if root.is_empty() || parent==root || parent.strip_prefix(root).is_some_and(|p|p.starts_with('/')){parent}else{root};
        Some(NetworkSourcesAction::NavigatePath(if target.is_empty(){"/"}else{target}.to_owned()))
    }

    pub(super) fn handle_network_action(
        &mut self,
        action: NetworkSourcesAction,
        cx: &mut Context<Self>,
    ) {
        use NetworkSourcesAction::*;
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let view = &mut state.network_sources;
        let action=match action {
            DeleteProfile(id) if !view.loading && view.confirmation.is_none() => {
                if let Some(profile)=view.profiles.iter().find(|p|p.id==id) {
                    view.confirmation=Some(NetworkConfirmation::DeleteProfile{id,name:profile.name.clone()});
                }
                cx.notify();return
            }
            ClearCache if !view.loading && view.confirmation.is_none()=>{
                view.confirmation=Some(NetworkConfirmation::ClearCache);cx.notify();return
            }
            CancelPending=>{view.confirmation=None;cx.notify();return}
            ConfirmPending=>match view.confirmation.take(){
                Some(NetworkConfirmation::DeleteProfile{id,..})=>DeleteProfile(id),
                Some(NetworkConfirmation::ClearCache)=>ClearCache,
                None=>return
            },
            // Re-entering the page does not resume a previous unapplied decision.
            RefreshProfiles=>{view.confirmation=None;RefreshProfiles}
            _ if view.confirmation.is_some()=>return,
            op=>op
        };
        if let UpdateLibraryQuery(q) = action {
            view.library_query = q;
            self.network_session.visible_library_count = NETWORK_PAGE_SIZE;
            visible_library(view, &self.network_session);
            cx.notify();
            return;
        }
        if view.loading {
            return;
        }
        let mut save = None;
        match action {
            SwitchView(mode) => {
                view.view_mode = mode;
                view.browsing_profile_id = None;
                self.network_session.visible_library_count = NETWORK_PAGE_SIZE;
                visible_library(view, &self.network_session);
            }
            LeaveBrowse => {view.browsing_profile_id=None;view.current_path="/".into();self.network_session.dir=Default::default();show_directory(view,&self.network_session,NETWORK_PAGE_SIZE);},
            ToggleCreateForm => {
                view.form.show_create_form = !view.form.show_create_form;
            }
            SelectProtocol(p) => view.form.protocol = p,
            SelectAuthKind(kind) => {
                view.form.auth_kind = kind;
            }
            UpdateFormField { field, value } => {
                let f = &mut view.form;
                match field {
                    "name" => f.name = value,
                    "host" => f.host = value,
                    "port" => f.port_input = value,
                    "rootPath" => f.root_path = value,
                    "username" => f.username = value,
                    "password" => f.password = value,
                    "keyPath" => f.key_path = value,
                    "passphrase" => f.passphrase = value,
                    _ => {}
                }
            }
            LoadMoreLibrary => {
                self.network_session.visible_library_count =
                    self.network_session.visible_library_count.max(NETWORK_PAGE_SIZE) + NETWORK_PAGE_SIZE;
                visible_library(view, &self.network_session);
            }
            LoadMoreEntries => {
                show_directory(view, &self.network_session, view.entries.len() + NETWORK_PAGE_SIZE)
            }
            _ => {
                let Some(rt) = self.runtime.clone() else {
                    view.error = Some("网络源服务不可用".into());
                    cx.notify();
                    return;
                };
                view.error = None;
                view.notice = None;
                if matches!(action, SaveProfile) {
                    match profile_input(&view.form) {
                        Ok(input) => save = Some(input),
                        Err(e) => {
                            view.error = Some(e.to_string());
                            cx.notify();
                            return;
                        }
                    }
                }
                let is_browsing = matches!(action, EnterBrowse(_) | NavigatePath(_));
                let is_scanning = matches!(action, ImportDirectoryToLibrary);
                let is_enriching = matches!(action, EnrichLibraryMetadata);
                view.loading = true;
                view.browsing_busy = is_browsing;
                view.scanning_busy = is_scanning;
                view.enriching_busy = is_enriching;
                let mut snap = view.clone();
                snap.form = Default::default();
                let events = self.event_queue.clone();
                let mut result = NetworkResultView {
                    view: snap,
                    session: self.network_session.clone(),
                    saved: false,
                };
                gpui_tokio::Tokio::spawn(cx, async move {
                    if let Err(e) = network_operation(rt, &mut result, action, save).await {
                        result.view.error = Some(e.to_string());
                    }
                    push_event(&events, AppEvent::NetworkResult(Box::new(result)));
                })
                .detach();
            }
        }
        drop(state);
        self.sync_shell_chrome(cx);
        cx.notify();
    }
    pub(super) fn finish_network(&mut self, mut result: NetworkResultView, cx: &mut Context<Self>) {
        if let Ok(mut state) = self.shared.lock() {
            let prev = &mut state.network_sources;
            result.view.form = if result.saved {
                Default::default()
            } else {
                std::mem::take(&mut prev.form)
            };
            result.view.library_query = std::mem::take(&mut prev.library_query);
            result.view.loading = false;
            result.view.browsing_busy = false;
            result.view.scanning_busy = false;
            result.view.enriching_busy = false;
            visible_library(&mut result.view, &result.session);
            state.network_sources = result.view;
            self.network_session.dir = result.session.dir;
            self.network_session.library = result.session.library;
        }
        self.sync_shell_chrome(cx);
        cx.notify();
    }
}

fn map_signal_tone(tone: ZoneSignalTone) -> ZoneSignalToneKind {
    match tone {
        ZoneSignalTone::Exact => ZoneSignalToneKind::Exact,
        ZoneSignalTone::Adapted => ZoneSignalToneKind::Adapted,
        ZoneSignalTone::Enhanced => ZoneSignalToneKind::Enhanced,
        ZoneSignalTone::Fault => ZoneSignalToneKind::Fault,
        ZoneSignalTone::Idle => ZoneSignalToneKind::Idle,
    }
}

fn map_signal_path(path: ZoneSignalPathSnapshot) -> ZoneSignalPathModel {
    ZoneSignalPathModel {
        zone_id: path.zone_id,
        owner_name: path.owner_name,
        verdict_label: path.verdict_label,
        verdict_tone: map_signal_tone(path.verdict_tone),
        nodes: path
            .nodes
            .into_iter()
            .map(|n| ZoneSignalNodeModel {
                id: n.id,
                stage_id: n.stage_id,
                stage_label: n.stage_label,
                label: n.label,
                value: n.value,
                tone: map_signal_tone(n.tone),
                detail: n.detail,
            })
            .collect(),
    }
}

fn map_sync_phase(phase: twilight_bridge::SyncGroupPhase) -> SyncPhaseKind {
    match phase {
        twilight_bridge::SyncGroupPhase::Paused => SyncPhaseKind::Idle,
        twilight_bridge::SyncGroupPhase::Preparing => SyncPhaseKind::Preparing,
        twilight_bridge::SyncGroupPhase::Armed => SyncPhaseKind::Armed,
        twilight_bridge::SyncGroupPhase::Playing => SyncPhaseKind::Playing,
        twilight_bridge::SyncGroupPhase::Rebuffering => SyncPhaseKind::Rebuffering,
        twilight_bridge::SyncGroupPhase::Completed => SyncPhaseKind::Completed,
        twilight_bridge::SyncGroupPhase::Failed => SyncPhaseKind::Failed,
    }
}

fn map_queue_items(items: &[ZoneQueueEntry], covers: &crate::library_projection::CoverResolver) -> Vec<ZoneQueueItemModel> {
    items
        .iter()
        .map(|q| ZoneQueueItemModel {
            track_id: q.track_id.clone(),
            title: q.title.clone(),
            artist: q.artist.clone(),
            album: q.album.clone(),
            duration: q.duration,
            cover_url: covers.resolve(q.cover_ref.as_deref()),
        })
        .collect()
}

fn map_dsp_config(dsp: &ZoneDspConfig) -> ZoneDspModel {
    ZoneDspModel {
        dsp_enabled: dsp.dsp_enabled,
        direct_mode: dsp.direct_mode,
        eq_enabled: dsp.eq_enabled,
        eq_preamp_db: dsp.eq_preamp_db,
        loudnorm_enabled: dsp.loudnorm_enabled,
        crossfeed_enabled: dsp.crossfeed_enabled,
        limiter_enabled: dsp.limiter_enabled,
        eq_mode: dsp.processing.as_ref().map(|p|p.eq_mode.clone()).unwrap_or_else(||"graphic".into()),
        eq_band_count: dsp.processing.as_ref().map(|p|p.eq_bands.iter().filter(|b|b.enabled).count()).unwrap_or(0),
        scenes: dsp.scenes.iter().map(|s|twilight_shell::hub_pages::ZoneDspSceneModel{id:s.id.clone(),name:s.name.clone(),enabled:s.is_enabled()}).collect(),
        active_scene_id: dsp.active_scene_id.clone(), pinned_scene_id:dsp.pinned_scene_id.clone(),
    }
}

fn map_cast_device(
    dev: &twilight_bridge::CastDeviceInfo,
    active_usn: Option<&str>,
) -> CastDeviceModel {
    let protocol = match dev.protocol {
        twilight_bridge::CastProtocol::Dlna => "dlna",
        twilight_bridge::CastProtocol::Chromecast => "chromecast",
    };
    CastDeviceModel {
        usn: dev.usn.clone(),
        friendly_name: dev.friendly_name.clone(),
        protocol: protocol.to_string(),
        location: dev.location.clone(),
        manufacturer: dev.manufacturer.clone(),
        model_name: dev.model_name.clone(),
        host: dev.host.clone(),
        port: dev.port,
        active: active_usn == Some(dev.usn.as_str()),
    }
}

fn write_zones_audit_snapshot(view: &ZonesPageModel) {
    let Some(base) = std::env::var_os("TWILIGHT_GPUI_AUDIT_STATE")
        .filter(|_| std::env::var_os("TWILIGHT_GPUI_PROFILE").is_some())
    else {
        return;
    };
    let path = PathBuf::from(base).with_extension("zones.json");
    let tmp = path.with_extension("zones.json.tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(view)
        && std::fs::write(&tmp, bytes).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn clean_zone_error_message(raw: &str) -> String {
    if raw.contains("clock-probe timed out"){return "输出桥未响应时钟采样，同步已停止。".into();}
    if raw.contains("bridge sender closed"){return "输出桥连接已关闭，同步已停止。".into();}
    let mut msg = raw.trim().to_string();
    loop {
        let mut stripped = false;
        for prefix in [
            "sync fault:", "audio bridge error:",
            "state conflict:",
            "invalid argument:",
            "not found:",
            "bridge error:",
            "I/O error:",
            "io error:",
        ] {
            if let Some(rest) = msg.strip_prefix(prefix) {
                msg = rest.trim().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    for (needle, repl) in [
        ("：io error: ", "："),
        (": io error: ", "："),
        ("：I/O error: ", "："),
        (": I/O error: ", "："),
        ("：tls error: ", "："),
        (": tls error: ", "："),
        ("：protocol error: ", "："),
        (": protocol error: ", "："),
        ("：timeout: ", "："),
        (": timeout: ", "："),
    ] {
        if msg.contains(needle) {
            msg = msg.replace(needle, repl);
        }
    }
    if let Some(idx) = msg.rfind(" (os error ")
        && msg.ends_with(')')
        && idx > 0
    {
        msg.truncate(idx);
        msg = msg.trim_end().to_string();
    }
    if msg.is_empty() {
        "操作失败，请稍后重试".to_string()
    } else {
        msg
    }
}

fn build_open_zone_dialog(view: &ZonesPageModel, open: ZoneDialogOpen) -> ZoneDialogState {
    match open {
        ZoneDialogOpen::Create => ZoneDialogState::Create {
            name_input: String::new(),
            invitation_input: String::new(),
            attempted: false,
            error: None,
        },
        ZoneDialogOpen::Connect(zone_id) => ZoneDialogState::Connect {
            zone_id,
            invitation_input: String::new(),
            attempted: false,
            error: None,
        },
        ZoneDialogOpen::Remove(zone_id) => ZoneDialogState::Remove {
            zone_id,
            error: None,
        },
        ZoneDialogOpen::Handoff(source_id) => {
            let eligible: Vec<&ZoneDeviceCard> = view
                .zones
                .iter()
                .filter(|z| z.id != source_id && z.group_id.is_none())
                .collect();
            let target_id = if eligible.len() == 1 {
                Some(eligible[0].id.clone())
            } else {
                None
            };
            let resume_playback = target_id
                .as_deref()
                .and_then(|tid| view.zones.iter().find(|z| z.id == tid))
                .is_some_and(|t| {
                    let peer_cfg = view
                        .zone_details
                        .get(&t.id)
                        .is_some_and(|d| d.peer_uri_configured);
                    handoff_resume_issue(&t.id, t.connected, peer_cfg).is_none()
                });
            ZoneDialogState::Handoff {
                source_id,
                target_id,
                replace_confirmed: false,
                resume_playback,
                error: None,
            }
        }
        ZoneDialogOpen::ComposeGroup => {
            let is_sync_ready = |z: &ZoneDeviceCard| -> bool {
                let detail = view.zone_details.get(&z.id);
                let peer_cfg = detail.is_some_and(|d| d.peer_uri_configured);
                let adaptive = detail.is_some_and(|d| d.adaptive_supported);
                z.connected && peer_cfg && adaptive
            };
            let mut selected_member_ids = Vec::new();
            // 1. Keep the currently selected ungrouped zone (matching Electron `openCompose()`).
            if let Some(sel) = view.selected_zone_id.as_deref()
                && view
                    .zones
                    .iter()
                    .any(|z| z.id == sel && z.group_id.is_none())
            {
                selected_member_ids.push(sel.to_string());
            }
            // 2. Prioritize genuinely sync-ready bridged zones; never treat unbridged `local` as sync-ready.
            for z in &view.zones {
                if selected_member_ids.len() >= 2 {
                    break;
                }
                if z.group_id.is_none()
                    && !selected_member_ids.contains(&z.id)
                    && is_sync_ready(z)
                {
                    selected_member_ids.push(z.id.clone());
                }
            }
            let source_zone_id = selected_member_ids
                .iter()
                .find(|id| {
                    view.zone_details
                        .get(*id)
                        .is_some_and(|d| d.queue_total > 0)
                })
                .cloned()
                .or_else(|| selected_member_ids.first().cloned());
            ZoneDialogState::ComposeGroup {
                name_input: String::new(),
                selected_member_ids,
                delays_ms: BTreeMap::new(),
                source_zone_id,
                error: None,
            }
        }
        ZoneDialogOpen::DissolveGroup(group_id) => ZoneDialogState::DissolveGroup {
            group_id,
            error: None,
        },
    }
}

// Refresh details while this page is visible; pairing tickets, zones, sync groups, and transport
// can change from another surface (e.g., LAN Remote). Polls never reset an action's error message.
async fn zone_observations(rt: &TwilightRuntime, view: &mut ZonesPageModel) {
    view.ready = true;
    view.busy = false;
    view.cast_scanning = false;
    let configured = rt.configured_desktop_remote();
    let has_native = rt.app().playback().native().is_some();

    let prev_group_inspected: BTreeMap<String, Option<String>> = view
        .group_details
        .iter()
        .map(|(gid, det)| (gid.clone(), det.inspected_member_id.clone()))
        .collect();

    let covers=crate::library_projection::CoverResolver::new(rt);
    let reg = rt.list_zones_for_wall().await;
    let mut zones = Vec::with_capacity(reg.zones.len());
    let mut zone_details = BTreeMap::new();
    for z in reg.zones {
        let selected = reg.selected_group_id.is_none()
            && reg.selected_zone_id.as_deref() == Some(z.id.as_str());
        let kind = if z.is_local {
            ZoneKind::Local
        } else {
            ZoneKind::Bridge
        };
        let transport_clock = (z.duration_secs > 0.0
            || z.playing
            || z.position_secs > 0.0
            || (z.is_local && has_native))
            .then_some((z.position_secs, z.duration_secs));
        let telemetry = z.telemetry.map(|t| ZoneOutputTelemetry {
            clock_offset_ms: t.clock_offset_ms,
            rtt_ms: t.rtt_ms,
            drift_ppm: t.drift_ppm,
            pi_rate_correction_ppm: t.pi_rate_correction_ppm,
            buffer_fill_ms: t.buffer_fill_ms,
            dsp_delay_ms: t.dsp_delay_ms,
            wire_format: t.wire_format,
            sample_rate_hz: t.sample_rate_hz,
            channels: t.channels,
        });
        zone_details.insert(
            z.id.clone(),
            ZoneDetailModel {
                peer_uri_configured: z.peer_uri_configured,
                adaptive_supported: z.adaptive_supported,
                queue_total: z.queue_total,
                queue_index: z.queue_index,
                queue_items: map_queue_items(&z.queue_items, &covers),
                signal_path: Some(map_signal_path(z.signal_path)),
                dsp: map_dsp_config(&z.dsp),
            },
        );
        zones.push(ZoneDeviceCard {
            id: z.id,
            name: z.name,
            kind,
            selected,
            connected: z.connected,
            playing: z.playing,
            transport_clock,
            transport_error:z.transport_error.as_deref().map(clean_zone_error_message),
            group_id: z.group_id,
            track_title: z.track_title,
            track_artist: z.track_artist,
            cover_url:covers.resolve(z.cover_ref.as_deref()),
            volume: z.volume,
            volume_trim_db: z.volume_trim_db,
            peer_name: z.peer_name,
            telemetry,
        });
    }
    view.zones = zones;
    view.zone_details = zone_details;
    view.selected_zone_id = reg.selected_zone_id;
    view.selected_group_id = reg.selected_group_id;

    let groups_snap = rt.list_sync_groups_for_wall().await;
    let mut sync_groups = Vec::with_capacity(groups_snap.len());
    let mut group_details = BTreeMap::new();
    for g in groups_snap {
        let inspected_member_id = prev_group_inspected
            .get(&g.id)
            .and_then(|opt| opt.as_ref())
            .filter(|mid| g.members.iter().any(|m| &m.zone_id == *mid))
            .cloned()
            .or_else(|| g.members.first().map(|m| m.zone_id.clone()));
        let signal_path = rt
            .group_signal_path(&g.id, inspected_member_id.as_deref())
            .await
            .ok()
            .map(map_signal_path);
        group_details.insert(
            g.id.clone(),
            SyncGroupDetailModel {
                automix_mode: g.automix_mode.as_wire().to_string(),
                automix_available: g.automix_available,
                inspected_member_id,
                queue_total: g.queue_total,
                queue_index: g.queue_index,
                queue_items: map_queue_items(&g.queue_items, &covers),
                signal_path,
            },
        );
        sync_groups.push(SyncGroupCard {
            id: g.id,
            name: g.name,
            revision: g.revision,
            mix_state:g.mix_state,mix_reason:g.mix_reason,
            phase: map_sync_phase(g.phase),
            skew_ms: g.skew_ms,
            range_ms: g.observation_range_ms,
            tolerance_ms: g.tolerance_ms,
            playing: g.playing,
            volume: g.volume,
            cover_url:g.current_track.as_ref().and_then(|t|covers.resolve(t.cover_ref.as_deref())),
            format_line:g.current_track.as_ref().and_then(|t|{
                let mut parts=Vec::new();if let Some(codec)=&t.codec{parts.push(codec.to_uppercase());}
                if let Some(rate)=t.sample_rate{let mut format=format!("{} kHz",f64::from(rate)/1000.);if let Some(bits)=t.bit_depth{format.push_str(&format!(" / {bits} bit"));}parts.push(format);}
                (!parts.is_empty()).then(||format!("{} → {} 个输出桥同步",parts.join(" · "),g.members.len()))
            }),
            transport_clock:g.current_track.as_ref().map(|t|(g.position_secs,t.duration)),
            track_title: g.track_title,
            track_artist: g.track_artist,
            automix_enabled: g.automix_mode != GroupAutoMixMode::Off,
            members: g
                .members
                .into_iter()
                .map(|m| SyncGroupMemberModel {
                    zone_id: m.zone_id,
                    name: m.name,
                    output_label: m.output_label,
                    connected: m.connected,
                    adaptive_supported: m.adaptive_supported,
                    volume_trim: m.volume_trim_db,
                    downstream_delay_ms: m.downstream_delay_ms,
                    dsp_delay_ms: m.dsp_delay_ms,
                })
                .collect(),
            error: g.error.as_deref().map(clean_zone_error_message),
        });
    }
    view.sync_groups = sync_groups;
    view.group_details = group_details;

    let host = rt.bridge_host_snapshot().await;
    let revealed = view.bridge_host.invitation_revealed && host.hosting;
    view.bridge_host = ZoneBridgeHostSettings {
        supported: host.supported,
        hosting: host.hosting,
        receiving: host.receiving,
        wire_format: host.wire_format,
        sample_rate_hz: host.sample_rate_hz,
        channels: host.channels,
        invitation_uri: host.invitation_uri,
        invitation_revealed: revealed,
    };
    view.bridge_main_output = host.main_output_id;
    view.bridge_paired_peer = host.paired_peer_name;

    let cached_cast = rt.cached_cast_devices();
    let active_cast_usn = match rt.zones().active_zone() {
        ActiveAudioZone::Dlna { device } => Some(device.usn),
        ActiveAudioZone::Chromecast { host, port, .. } => cached_cast
            .iter()
            .find(|d| d.host.as_deref() == Some(host.as_str()) && d.port == Some(port))
            .map(|d| d.usn.clone())
            .or_else(|| Some(format!("chromecast:{host}:{port}"))),
        _ => None,
    };
    view.active_cast_usn = active_cast_usn.clone();
    view.cast_devices = cached_cast
        .iter()
        .map(|d| map_cast_device(d, active_cast_usn.as_deref()))
        .collect();

    view.remote = if let Some(s) = rt.remote_listener_snapshot().await {
        RemoteControlStatusModel {
            enabled: configured || s.full_control,
            running: s.full_control,
            server_name: s.name,
            port: Some(s.address.port()),
            pin: s.full_control.then_some(s.pin),
            discovery_status: s.discovery_status,
            paired: s.paired,
            client_count: s.clients,
            urls: s.urls,
            qr_data_uri: s.qr_data_uri,
            pairing_requests: s
                .pending
                .into_iter()
                .map(|p| RemotePairingRequestItem {
                    id: p.id,
                    device_name: p.device_name,
                    address: p.address,
                    verification_code: p.verification_code,
                })
                .collect(),
            trusted_devices: s
                .trusted
                .into_iter()
                .map(|p| RemoteTrustedDeviceItem {
                    id: p.id,
                    name: p.name,
                })
                .collect(),
            last_error: s.discovery_error,
        }
    } else {
        RemoteControlStatusModel {
            enabled: configured,
            last_error: rt.desktop_remote_error(),
            discovery_status: "未启动".into(),
            ..Default::default()
        }
    };
}

async fn submit_zone_dialog(
    rt: &Arc<TwilightRuntime>,
    view: &mut ZonesPageModel,
) -> anyhow::Result<()> {
    let Some(dialog) = view.active_dialog.clone() else {
        return Ok(());
    };
    match dialog {
        ZoneDialogState::Create {
            name_input,
            invitation_input,
            ..
        } => {
            let taken: Vec<String> = view.zones.iter().map(|z| z.name.clone()).collect();
            let err = zone_create_blocked_reason(view.zones.len(), ZONE_MAX_LIMIT)
                .or_else(|| validate_zone_name(&name_input, &taken))
                .or_else(|| {
                    if invitation_input.trim().is_empty() {
                        None
                    } else {
                        parse_bridge_invitation_preview(&invitation_input).error
                    }
                });
            if let Some(msg) = err {
                view.active_dialog = Some(ZoneDialogState::Create {
                    name_input,
                    invitation_input,
                    attempted: true,
                    error: Some(msg),
                });
                return Ok(());
            }
            let opt_inv = (!invitation_input.trim().is_empty()).then_some(invitation_input.trim());
            match rt.create_zone(name_input.trim(), opt_inv).await {
                Ok(outcome) => {
                    if let Some(connect_err) = outcome.connect_error {
                        view.active_dialog = Some(ZoneDialogState::Connect {
                            zone_id: outcome.zone_id,
                            invitation_input,
                            attempted: true,
                            error: Some(clean_zone_error_message(&connect_err)),
                        });
                        view.notice = Some("声区已创建，请重新连接输出桥".into());
                    } else {
                        view.active_dialog = None;
                        view.notice = Some(format!("已创建声区「{}」", name_input.trim()));
                    }
                }
                Err(e) => {
                    view.active_dialog = Some(ZoneDialogState::Create {
                        name_input,
                        invitation_input,
                        attempted: true,
                        error: Some(clean_zone_error_message(&e.to_string())),
                    });
                }
            }
        }
        ZoneDialogState::Connect {
            zone_id,
            invitation_input,
            ..
        } => {
            let preview = parse_bridge_invitation_preview(&invitation_input);
            let err = zone_connect_blocked_reason(&zone_id).or_else(|| {
                if invitation_input.trim().is_empty() {
                    Some("请粘贴输出桥邀请链接".to_string())
                } else {
                    preview.error
                }
            });
            if let Some(msg) = err {
                view.active_dialog = Some(ZoneDialogState::Connect {
                    zone_id,
                    invitation_input,
                    attempted: true,
                    error: Some(msg),
                });
                return Ok(());
            }
            match rt.connect_zone(&zone_id, invitation_input.trim()).await {
                Ok(_) => {
                    view.active_dialog = None;
                    view.notice = Some("已连接声区输出桥".into());
                }
                Err(e) => {
                    view.active_dialog = Some(ZoneDialogState::Connect {
                        zone_id,
                        invitation_input,
                        attempted: true,
                        error: Some(clean_zone_error_message(&e.to_string())),
                    });
                }
            }
        }
        ZoneDialogState::Remove { zone_id, .. } => match rt.remove_zone(&zone_id).await {
            Ok(()) => {
                view.active_dialog = None;
                view.notice = Some("已移除声区".into());
            }
            Err(e) => {
                view.active_dialog = Some(ZoneDialogState::Remove {
                    zone_id,
                    error: Some(clean_zone_error_message(&e.to_string())),
                });
            }
        },
        ZoneDialogState::Handoff {
            source_id,
            target_id,
            replace_confirmed,
            resume_playback,
            ..
        } => {
            if let Err(msg) =
                validate_handoff_draft(view, &source_id, target_id.as_deref(), replace_confirmed)
            {
                view.active_dialog = Some(ZoneDialogState::Handoff {
                    source_id,
                    target_id,
                    replace_confirmed,
                    resume_playback,
                    error: Some(msg),
                });
                return Ok(());
            }
            let tid = target_id.clone().unwrap_or_default();
            match rt
                .handoff_zone(ZoneHandoffRequest {
                    source_zone_id: source_id.clone(),
                    target_zone_id: tid,
                    replace_existing: replace_confirmed,
                    resume_playback,
                })
                .await
            {
                Ok(()) => {
                    view.active_dialog = None;
                    view.notice = Some("播放接力已完成".into());
                }
                Err(e) => {
                    view.active_dialog = Some(ZoneDialogState::Handoff {
                        source_id,
                        target_id,
                        replace_confirmed,
                        resume_playback,
                        error: Some(clean_zone_error_message(&e.to_string())),
                    });
                }
            }
        }
        ZoneDialogState::ComposeGroup {
            name_input,
            selected_member_ids,
            delays_ms,
            source_zone_id,
            ..
        } => {
            match validate_group_composer_draft(
                view,
                &name_input,
                &selected_member_ids,
                &delays_ms,
                source_zone_id.as_deref(),
            ) {
                Err(msg) => {
                    view.active_dialog = Some(ZoneDialogState::ComposeGroup {
                        name_input,
                        selected_member_ids,
                        delays_ms,
                        source_zone_id,
                        error: Some(msg),
                    });
                    return Ok(());
                }
                Ok((final_name, src_id)) => {
                    let members = selected_member_ids
                        .iter()
                        .map(|zid| SyncGroupCreateMember {
                            zone_id: zid.clone(),
                            downstream_delay_ms: f64::from(
                                delays_ms.get(zid).copied().unwrap_or(0),
                            ),
                        })
                        .collect();
                    match rt
                        .create_sync_group(SyncGroupCreateRequest {
                            name: final_name,
                            members,
                            source_zone_id: src_id,
                        })
                        .await
                    {
                        Ok(created) => {
                            view.active_dialog = None;
                            view.notice = Some(format!("已创建同步组「{}」", created.name));
                        }
                        Err(e) => {
                            view.active_dialog = Some(ZoneDialogState::ComposeGroup {
                                name_input,
                                selected_member_ids,
                                delays_ms,
                                source_zone_id,
                                error: Some(clean_zone_error_message(&e.to_string())),
                            });
                        }
                    }
                }
            }
        }
        ZoneDialogState::DissolveGroup { group_id, .. } => {
            match rt.dissolve_sync_group(&group_id).await {
                Ok(()) => {
                    view.active_dialog = None;
                    view.notice = Some("已解除同步组".into());
                }
                Err(e) => {
                    view.active_dialog = Some(ZoneDialogState::DissolveGroup {
                        group_id,
                        error: Some(clean_zone_error_message(&e.to_string())),
                    });
                }
            }
        }
    }
    Ok(())
}

async fn zone_operation(
    rt: &Arc<TwilightRuntime>,
    action: &ZonesAction,
    view: &mut ZonesPageModel,
) -> anyhow::Result<()> {
    use ZonesAction::*;
    match action {
        RefreshRemoteStatus | InspectGroupMember { .. } => {}
        ToggleRemoteEnabled(enabled) => {
            rt.set_desktop_remote_enabled(*enabled).await?;
        }
        DecidePairing { request_id, allow } => {
            anyhow::ensure!(
                rt.decide_remote_pairing(request_id, *allow).await,
                "配对请求已失效"
            );
            view.notice = Some(if *allow {
                "已允许局域网设备控制".into()
            } else {
                "已拒绝配对请求".into()
            });
        }
        RevokeRemoteDevice(device_id) => {
            rt.revoke_remote_device(device_id).await?;
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            view.notice = Some("已撤销设备授权".into());
        }
        RotateRemotePin => {
            rt.rotate_remote_pin().await?;
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            view.notice = Some("已刷新局域网控制 PIN".into());
        }
        SelectZone(id) => {
            rt.select_zone(id).await?;
        }
        SelectGroup(id) => {
            rt.select_sync_group(id).await?;
        }
        ToggleZonePlayPause(id) => {
            rt.zone_transport(id, ZoneTransportCommand::PlayPause).await?;
        }
        ZonePrevious(id) => {
            rt.zone_transport(id, ZoneTransportCommand::Previous).await?;
        }
        SeekZone{zone_id,position}=>{rt.zone_transport(zone_id,ZoneTransportCommand::Seek(*position)).await?;}
        ZoneNext(id) => {
            rt.zone_transport(id, ZoneTransportCommand::Next).await?;
        }
        SetZoneVolume { zone_id, volume } => {
            rt.zone_transport(zone_id, ZoneTransportCommand::SetVolume(*volume))
                .await?;
        }
        SetZoneVolumeTrim { zone_id, trim } => {
            rt.set_zone_volume_trim(zone_id, *trim).await?;
        }
        ToggleGroupPlayPause(id) => {
            rt.group_transport(id, ZoneTransportCommand::PlayPause).await?;
        }
        GroupPrevious(id) => {
            rt.group_transport(id, ZoneTransportCommand::Previous).await?;
        }
        SeekGroup{group_id,position}=>{rt.group_transport(group_id,ZoneTransportCommand::Seek(*position)).await?;}
        GroupNext(id) => {
            rt.group_transport(id, ZoneTransportCommand::Next).await?;
        }
        SetGroupVolume { group_id, volume } => {
            rt.group_transport(group_id, ZoneTransportCommand::SetVolume(*volume))
                .await?;
        }
        ToggleGroupAutoMix(id) => {
            let current = view
                .group_details
                .get(id)
                .map(|d| d.automix_mode.as_str())
                .unwrap_or("off");
            let next = match current {
                "off" => GroupAutoMixMode::Natural,
                "natural" => GroupAutoMixMode::Dj,
                _ => GroupAutoMixMode::Off,
            };
            rt.set_group_automix(id, next).await?;
        }
        SetGroupAutoMixMode { group_id, mode } => {
            let parsed = GroupAutoMixMode::parse_wire(mode)?;
            rt.set_group_automix(group_id, parsed).await?;
        }
        DissolveGroup(id) => {
            rt.dissolve_sync_group(id).await?;
            view.notice = Some("已解除同步组".into());
        }
        SubmitComposeGroup => {
            let member_ids: Vec<String> = view.composer.selected_member_ids.iter().cloned().collect();
            let delays = BTreeMap::new();
            let (final_name, src_id) = validate_group_composer_draft(
                view,
                &view.composer.name_input,
                &member_ids,
                &delays,
                None,
            )
            .map_err(anyhow::Error::msg)?;
            let members = member_ids
                .into_iter()
                .map(|zone_id| SyncGroupCreateMember {
                    zone_id,
                    downstream_delay_ms: 0.0,
                })
                .collect();
            let created = rt
                .create_sync_group(SyncGroupCreateRequest {
                    name: final_name,
                    members,
                    source_zone_id: src_id,
                })
                .await?;
            view.composer.open = false;
            view.notice = Some(format!("已创建同步组「{}」", created.name));
        }
        ConnectBridge => {
            let raw = view.bridge_connect_input.trim().to_string();
            anyhow::ensure!(!raw.is_empty(), "请粘贴输出桥邀请链接");
            if let Some(sel) = view
                .selected_zone_id
                .as_deref()
                .filter(|id| *id != "local")
                && view.selected_group_id.is_none()
            {
                rt.connect_zone(sel, &raw).await?;
            } else {
                rt.connect_main_session_bridge(&raw).await?;
            }
            view.bridge_connect_input.clear();
            view.notice = Some("已连接输出桥".into());
        }
        ToggleBridgeHost(enabled) => {
            rt.toggle_bridge_host(*enabled).await?;
            view.notice = Some(if *enabled {
                "本机输出桥已开启".into()
            } else {
                "本机输出桥已停止".into()
            });
        }
        SetBridgeFormat(fmt) => {
            rt.set_bridge_host_format(fmt).await?;
        }
        SetBridgeRate(rate) => {
            rt.set_bridge_host_rate(*rate).await?;
        }
        SetBridgeChannels(channels) => {
            rt.set_bridge_host_channels(*channels).await?;
        }
        SelectMainOutput(use_bridge) => {
            rt.select_main_session_output(*use_bridge).await?;
            view.notice = Some(if *use_bridge {
                "主会话已切换至输出桥".into()
            } else {
                "主会话已切回本机输出".into()
            });
        }
        ScanCastDevices => {
            let found = rt.scan_cast_devices().await?;
            view.notice = Some(format!("已扫描投送设备：发现 {} 台", found.len()));
        }
        CastToDevice(usn) | CastToOccurrence{usn,..} => {
            let dev = rt
                .cached_cast_devices()
                .into_iter()
                .find(|d| d.usn == *usn)
                .ok_or_else(|| anyhow::anyhow!("未找到目标投送设备，请重新扫描"))?;
            let dev_name = dev.friendly_name.clone();
            if let CastToOccurrence{occurrence,..}=action{rt.cast_occurrence_to_device(dev,occurrence).await?;}else{rt.cast_active_track_to_device(dev).await?;}
            view.notice = Some(format!("已投送到「{dev_name}」"));
        }
        DisconnectCast => {
            rt.disconnect_cast().await?;
            view.notice = Some("已断开外部投送".into());
        }
        RemoveZone(zone_id) => {
            rt.remove_zone(zone_id).await?;
            view.notice = Some("已移除声区".into());
        }
        LoadZoneQueue { zone_id, query } => {
            let count = rt.zone_load_queue_from_query(zone_id, query).await?;
            view.notice = Some(format!("已载入 {count} 首曲目到声区队列"));
        }
        LoadGroupQueue { group_id, query } => {
            let count = rt.group_load_queue_from_query(group_id, query).await?;
            view.notice = Some(format!("已载入 {count} 首曲目到同步组队列"));
        }
        ApplyZoneDspScene { zone_id, scene_id } => {rt.zone_dsp_apply_scene(zone_id,scene_id.clone()).await?;}
        UpdateZoneDsp {
            zone_id,
            dsp_enabled,
            direct_mode,
            eq_enabled,
            eq_preamp_db,
            loudnorm_enabled,
            crossfeed_enabled,
            limiter_enabled,
        } => {
            rt.zone_dsp_update(
                zone_id,
                ZoneDspPatch {
                    dsp_enabled: *dsp_enabled,
                    direct_mode: *direct_mode,
                    eq_enabled: *eq_enabled,
                    eq_preamp_db: *eq_preamp_db,
                    loudnorm_enabled: *loudnorm_enabled,
                    crossfeed_enabled: *crossfeed_enabled,
                    limiter_enabled: *limiter_enabled,
                },
            )
            .await?;
        }
        SubmitZoneDialog => {
            submit_zone_dialog(rt, view).await?;
        }
        UpdateBridgeConnectUri(_)
        | ToggleRevealInvitation
        | CopyInvitation
        | CopyRemoteUrl(_)
        | SelectSignalPathNode(_)
        | UpdateQueueSearch(_)
        | OpenQueueLoader(_)
        | CloseQueueLoader
        | OpenComposer
        | CloseComposer
        | UpdateComposerName(_)
        | ToggleComposerMember(_)
        | CreateZone
        | OpenZoneDialog(_)
        | CloseZoneDialog
        | DialogUpdateName(_)
        | DialogPickSuggestion(_)
        | DialogUpdateInvitation(_)
        | DialogSelectHandoffTarget(_)
        | DialogToggleHandoffReplace(_)
        | DialogToggleHandoffResume(_)
        | DialogToggleComposerMember(_)
        | DialogSetComposerDelay { .. }
        | DialogSelectComposerSource(_) => {
            unreachable!("sync-only zone action handled before Tokio::spawn")
        }
    }
    Ok(())
}

impl TwilightDesktopApp {
    pub(super) fn handle_zones_action(&mut self, action: ZonesAction, cx: &mut Context<Self>) {
        use ZonesAction::*;
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let v = &mut state.zones;

        // Handle synchronous UI/clipboard/dialog edits immediately without spawning async work.
        let mut handled_sync = true;
        match action {
            UpdateBridgeConnectUri(ref uri) => {
                v.bridge_connect_input = uri.clone();
            }
            ToggleRevealInvitation => {
                v.bridge_host.invitation_revealed = !v.bridge_host.invitation_revealed;
            }
            CopyInvitation => {
                if let Some(uri) = v.bridge_host.invitation_uri.clone() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(uri));
                    v.notice = Some("已复制输出桥邀请链接".into());
                } else {
                    v.error = Some("请先开启本机输出桥以生成邀请链接".into());
                }
            }
            CopyRemoteUrl(ref url) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url.clone()));
                v.notice = Some("已复制远程控制地址".into());
            }
            SelectSignalPathNode(ref node_id) => { v.selected_signal_node_id = Some(node_id.clone()); }
            UpdateQueueSearch(ref q) => {
                v.queue_search_input = q.clone();
            }
            OpenQueueLoader(ref target) => {
                v.queue_loader_target = Some(target.clone());
            }
            CloseQueueLoader => {
                if !v.queue_loading { v.queue_loader_target = None; }
            }
            OpenComposer => {
                v.error = None;
                v.composer.open = false;
                v.active_dialog = Some(build_open_zone_dialog(v, ZoneDialogOpen::ComposeGroup));
            }
            CloseComposer => {
                v.composer.open = false;
                if matches!(v.active_dialog, Some(ZoneDialogState::ComposeGroup { .. })) {
                    v.active_dialog = None;
                }
            }
            UpdateComposerName(ref name) => {
                v.composer.name_input = name.clone();
                if let Some(ZoneDialogState::ComposeGroup {
                    name_input, error, ..
                }) = v.active_dialog.as_mut()
                {
                    *name_input = name.clone();
                    *error = None;
                }
            }
            ToggleComposerMember(ref id) => {
                if !v.composer.selected_member_ids.remove(id) {
                    v.composer.selected_member_ids.insert(id.clone());
                }
            }
            CreateZone => {
                v.error = None;
                v.active_dialog = Some(build_open_zone_dialog(v, ZoneDialogOpen::Create));
            }
            OpenZoneDialog(ref open) => {
                v.error = None;
                v.active_dialog = Some(build_open_zone_dialog(v, open.clone()));
            }
            CloseZoneDialog => {
                v.active_dialog = None;
            }
            DialogUpdateName(ref name) => match v.active_dialog.as_mut() {
                Some(ZoneDialogState::Create {
                    name_input, error, ..
                })
                | Some(ZoneDialogState::ComposeGroup {
                    name_input, error, ..
                }) => {
                    *name_input = name.clone();
                    *error = None;
                }
                _ => {}
            },
            DialogPickSuggestion(ref name) => {
                if let Some(ZoneDialogState::Create {
                    name_input, error, ..
                }) = v.active_dialog.as_mut()
                {
                    *name_input = name.clone();
                    *error = None;
                }
            }
            DialogUpdateInvitation(ref inv) => match v.active_dialog.as_mut() {
                Some(ZoneDialogState::Create {
                    invitation_input,
                    error,
                    ..
                })
                | Some(ZoneDialogState::Connect {
                    invitation_input,
                    error,
                    ..
                }) => {
                    *invitation_input = inv.clone();
                    *error = None;
                }
                _ => {}
            },
            DialogSelectHandoffTarget(ref tid) => {
                let target_ready = v.zones.iter().find(|z| &z.id == tid).is_some_and(|t| {
                    let peer_cfg = v
                        .zone_details
                        .get(&t.id)
                        .is_some_and(|d| d.peer_uri_configured);
                    handoff_resume_issue(&t.id, t.connected, peer_cfg).is_none()
                });
                if let Some(ZoneDialogState::Handoff {
                    target_id,
                    replace_confirmed,
                    resume_playback,
                    error,
                    ..
                }) = v.active_dialog.as_mut()
                {
                    *target_id = Some(tid.clone());
                    *replace_confirmed = false;
                    *resume_playback = target_ready;
                    *error = None;
                }
            }
            DialogToggleHandoffReplace(flag) => {
                if let Some(ZoneDialogState::Handoff {
                    replace_confirmed,
                    error,
                    ..
                }) = v.active_dialog.as_mut()
                {
                    *replace_confirmed = flag;
                    *error = None;
                }
            }
            DialogToggleHandoffResume(flag) => {
                if let Some(ZoneDialogState::Handoff {
                    resume_playback,
                    error,
                    ..
                }) = v.active_dialog.as_mut()
                {
                    *resume_playback = flag;
                    *error = None;
                }
            }
            DialogToggleComposerMember(ref zid) => {
                let details_snapshot = v.zone_details.clone();
                if let Some(ZoneDialogState::ComposeGroup {
                    selected_member_ids,
                    delays_ms,
                    source_zone_id,
                    error,
                    ..
                }) = v.active_dialog.as_mut()
                {
                    if let Some(pos) = selected_member_ids.iter().position(|id| id == zid) {
                        selected_member_ids.remove(pos);
                        delays_ms.remove(zid);
                    } else if selected_member_ids.len() < ZONE_GROUP_MAX_MEMBERS {
                        selected_member_ids.push(zid.clone());
                    }
                    let src_valid = source_zone_id.as_ref().is_some_and(|sid| {
                        selected_member_ids.contains(sid)
                            && details_snapshot
                                .get(sid)
                                .is_some_and(|d| d.queue_total > 0)
                    });
                    if !src_valid {
                        *source_zone_id = selected_member_ids
                            .iter()
                            .find(|id| {
                                details_snapshot
                                    .get(*id)
                                    .is_some_and(|d| d.queue_total > 0)
                            })
                            .cloned()
                            .or_else(|| selected_member_ids.first().cloned());
                    }
                    *error = None;
                }
            }
            DialogSetComposerDelay {
                ref zone_id,
                delay_ms,
            } => {
                let clamped = clamp_downstream_delay_ms(i32::from(delay_ms));
                if let Some(ZoneDialogState::ComposeGroup {
                    delays_ms, error, ..
                }) = v.active_dialog.as_mut()
                {
                    if clamped == 0 {
                        delays_ms.remove(zone_id);
                    } else {
                        delays_ms.insert(zone_id.clone(), clamped);
                    }
                    *error = None;
                }
            }
            DialogSelectComposerSource(ref zid) => {
                if let Some(ZoneDialogState::ComposeGroup {
                    source_zone_id,
                    error,
                    ..
                }) = v.active_dialog.as_mut()
                {
                    *source_zone_id = Some(zid.clone());
                    *error = None;
                }
            }
            _ => {
                handled_sync = false;
            }
        }
        if handled_sync {
            write_zones_audit_snapshot(v);
            cx.notify();
            return;
        }

        if let InspectGroupMember {
            ref group_id,
            ref member_id,
        } = action
        {
            v.group_details
                .entry(group_id.clone())
                .or_default()
                .inspected_member_id = Some(member_id.clone());
        }

        let is_poll = matches!(action, RefreshRemoteStatus);
        if v.busy {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            v.error = Some("分区服务不可用".into());
            write_zones_audit_snapshot(v);
            cx.notify();
            return;
        };
        if !is_poll {
            v.error = None;
            v.notice = None;
        }
        v.busy = !is_poll;
        v.queue_loading = matches!(action, LoadZoneQueue { .. } | LoadGroupQueue { .. });
        if matches!(action, ScanCastDevices) {
            v.cast_scanning = true;
        }
        self.network_session.last_zone_read = Some(Instant::now());
        self.network_session.zone_revision += 1;
        self.network_session.last_zone_action_was_poll = is_poll;
        let generation = self.network_session.zone_revision;
        let events = self.event_queue.clone();
        let mut view = v.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = zone_operation(&rt, &action, &mut view).await;
            zone_observations(&rt, &mut view).await;
            if let Err(e) = result
                && !(matches!(action, ToggleRemoteEnabled(_)) && view.remote.last_error.is_some())
            {
                view.error = Some(clean_zone_error_message(&e.to_string()));
            }
            push_event(&events, AppEvent::ZoneResult(generation, Box::new(view)));
        })
        .detach();
        cx.notify();
    }

    pub(super) fn poll_zones(&mut self, cx: &mut Context<Self>) {
        // Keep LAN Remote SSE clients updated with live playback state even when Zones page is hidden.
        if let Some(rt) = self.runtime.clone()
            && self
                .network_session
                .last_remote_push
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(750))
        {
            self.network_session.last_remote_push = Some(Instant::now());
            gpui_tokio::Tokio::spawn(cx, async move {
                if rt.remote_listener_snapshot().await.is_some() {
                    rt.refresh_remote_snapshot().await;
                }
            })
            .detach();
        }

        let visible = self.shared.lock().is_ok_and(|s| {
            s.active_tool == Some(TitleBarTool::Zones)
                || (s.active_tool.is_none() && s.active_page_id == "zones")
        });
        if visible
            && self
                .network_session
                .last_zone_read
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            self.handle_zones_action(ZonesAction::RefreshRemoteStatus, cx);
        }
    }

    pub(super) fn finish_zones(
        &mut self,
        generation: u64,
        mut view: ZonesPageModel,
        cx: &mut Context<Self>,
    ) {
        if generation == self.network_session.zone_revision
            && let Ok(mut s) = self.shared.lock()
        {
            let prev = &mut s.zones;
            view.bridge_host.invitation_revealed =
                prev.bridge_host.invitation_revealed && view.bridge_host.hosting;
            if self.network_session.last_zone_action_was_poll {
                // Background poll: preserve all active user inputs, open dialogs, notices & errors.
                view.active_dialog = prev.active_dialog.take();
                view.bridge_connect_input = std::mem::take(&mut prev.bridge_connect_input);
                view.queue_search_input = std::mem::take(&mut prev.queue_search_input);
                view.queue_loader_target = prev.queue_loader_target.take();
                view.selected_signal_node_id = prev.selected_signal_node_id.take();
                view.composer = std::mem::take(&mut prev.composer);
                view.notice = prev.notice.take();
                view.error = prev.error.take();
            } else if prev.queue_loading {
                view.queue_loader_target = None;
                view.queue_search_input.clear();
            } else {
                view.queue_loader_target = prev.queue_loader_target.take();
                view.queue_search_input = std::mem::take(&mut prev.queue_search_input);
            }
            view.queue_loading = false;
            view.busy = false;
            view.cast_scanning = false;
            write_zones_audit_snapshot(&view);
            s.zones = view;
            cx.notify();
        }
    }
}

#[derive(Debug, Clone)]
pub enum PodcastNoticeEvent {
    Removed { subscription: String, title: String, token: String },
    Restored { token: String, title: String },
    Rejected { token: String, reason: String, expired: bool },
}

fn map_podcast_subscriptions(
    subs: Vec<twilight_core::twilight_network::PodcastSubscription>,
    rate: f32,
) -> Vec<PodcastSubscriptionItem> {
    subs.into_iter()
        .map(|s| {
            let episode_count = s.episodes.len();
            let episodes = s
                .episodes
                .into_iter()
                .take(200)
                .map(|ep| PodcastEpisodeItem {
                    guid: ep.guid,
                    title: ep.title,
                    duration_sec: ep.portable_duration_seconds.unwrap_or(ep.duration_secs.unwrap_or(0) as f64),
                    progress_sec: ep.progress_secs,
                    playback_rate: rate,
                    published_at: ep.published_at,
                    completed: ep.completed,
                    summary: ep.description,
                    audio_url: ep.audio_url,
                })
                .collect();
            PodcastSubscriptionItem {
                id: s.id,
                title: s.title,
                author: s.author,
                feed_url: s.feed_url,
                cover_url: s.image_url,
                episode_count,
                last_error: s.last_error,
                episodes,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
pub(super) enum RadioDraft {
    Add(String, String, bool),
    Import(String),
}

impl TwilightDesktopApp {
    pub(super) fn finish_radio_directory(
        &mut self,
        generation: u64,
        rows: Result<Vec<twilight_shell::hub_pages::RadioBrowserResult>, String>,
        cx: &mut Context<Self>,
    ) {
        let mut state = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if state.active_page_id != "radio" {
            return;
        }
        let page = &mut state.radio_podcast;
        if page.directory_generation != generation || page.tab != RadioPodcastTab::Radio {
            return;
        }
        page.directory_busy = false;
        match rows {
            Ok(rows) => {
                page.directory_error = rows.is_empty().then(|| "未找到匹配电台".into());
                page.directory_results = rows;
            }
            Err(msg) => {
                page.directory_error = Some(msg);
                page.directory_results.clear();
            }
        }
        cx.notify();
    }
}
impl TwilightDesktopApp {
    pub(super) fn handle_radio_action(
        &mut self,
        action: RadioPodcastAction,
        cx: &mut Context<Self>,
    ) {
        use RadioPodcastAction::*;
        let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let v = &mut shared.radio_podcast;
        match &action {
            SearchDirectory if v.directory_busy => return,
            AddStation | ImportM3uOrPls | AddDirectoryStation(_) | PlayStation(_) | RemoveStation(_) if v.form_busy => return,
            SubscribeFeed | RefreshAllFeeds | RefreshFeed(_) if v.podcast_busy => return,
            _ => {}
        }
        match action {
            SelectTab(t) => {if v.tab!=t {v.tab=t;v.error=None;v.directory_generation+=1;v.directory_busy=false;}} ,
            UpdateStationName(s) => v.station_name_input = s,
            UpdateStationUrl(s) => v.station_url_input = s,
            UpdateDirectoryQuery(s) => { if s!=v.directory_query {
                v.directory_generation+=1; v.directory_busy=false; v.directory_results.clear(); v.directory_error=None; v.directory_query=s;
            } },
            SearchDirectory => {
                v.directory_generation+=1;
                let generation=v.directory_generation;
                let query=v.directory_query.trim().to_owned();
                v.directory_error=None;
                if query.is_empty() || v.tab!=RadioPodcastTab::Radio {v.directory_results.clear();v.directory_busy=false;}
                else if let Some(rt)=self.runtime.clone() {
                    let events=self.event_queue.clone();
                    v.directory_busy=true;
                    gpui_tokio::Tokio::spawn(cx,async move {
                        let rows=rt.radio_browser().search(&query,20,0).await.map(|hits| hits.into_iter().map(|hit| twilight_shell::hub_pages::RadioBrowserResult {
                            station_uuid:hit.station_uuid,name:hit.name,stream_url:hit.stream_url,homepage:hit.homepage_url,
                            country_code:hit.country_code,codec:hit.codec,bitrate_kbps:hit.bitrate,tags:hit.tags,votes:hit.votes
                        }).collect()).map_err(|e|e.to_string());
                        push_event(&events,AppEvent::RadioDirectory(generation,rows));
                    }).detach();
                }
            },
            ToggleAllowHttp(b) => v.allow_insecure_http = b,
            UpdatePlaylistImport(s) => v.m3u_pls_input = s,
            UpdateFeedUrl(s) => v.podcast_feed_input = s,
            SelectPodcast(s) => v.selected_podcast_id = Some(s),
            _ => {
                let Some(rt) = self.runtime.clone() else {
                    v.error = Some("电台服务不可用".into());
                    cx.notify();
                    return;
                };
                let events = self.event_queue.clone();
                v.error = None;
                v.notice = None;
                v.undo_token = None;

                let is_form = matches!(action, AddStation | ImportM3uOrPls | AddDirectoryStation(_) | PlayStation(_) | RemoveStation(_));
                let is_pod = matches!(
                    action,
                    SubscribeFeed
                        | RefreshAllFeeds
                        | RefreshFeed(_)
                        | UnsubscribeFeed(_)
                        | RestoreUnsubscribe(_)
                        | PlayEpisode { .. }
                        | ToggleEpisodeCompleted { .. }
                        | SeekEpisodeProgress { .. }
                        | SetPlaybackRate(_)
                );

                v.form_busy = is_form;
                v.podcast_busy = is_pod;
                let mut view = v.clone();
                let radio_draft=match &action {
                    AddStation=>Some(RadioDraft::Add(view.station_name_input.clone(),view.station_url_input.clone(),view.allow_insecure_http)),
                    ImportM3uOrPls=>Some(RadioDraft::Import(view.m3u_pls_input.clone())), _=>None
                };
                let clear_feed_input = matches!(action, SubscribeFeed);
                let submitted_feed=clear_feed_input.then(||view.podcast_feed_input.clone());
                let mut podcast_notice=None;
                gpui_tokio::Tokio::spawn(cx, async move {
                    let r: anyhow::Result<()> = async {
                        match action {
                            RefreshStations => {}
                            AddStation => {
                                anyhow::ensure!(!view.station_name_input.trim().is_empty() && !view.station_url_input.trim().is_empty(),"请填写电台名称和流地址");
                                anyhow::ensure!(view.allow_insecure_http || !view.station_url_input.trim().to_ascii_lowercase().starts_with("http:"),"该电台使用 HTTP 明文流，请勾选“允许 HTTP”后再添加");
                                let input = serde_json::from_value(serde_json::json!({
                                    "name": view.station_name_input.trim(),
                                    "url": view.station_url_input.trim(),
                                    "allowInsecureHttp": view.allow_insecure_http
                                }))?;
                                rt.radio().add_station(input).await?;
                                view.station_name_input.clear();
                                view.station_url_input.clear();
                            }
                            ImportM3uOrPls => {
                                let added = rt
                                    .radio()
                                    .import_playlist(
                                        &view.m3u_pls_input,
                                        None,
                                        view.allow_insecure_http,
                                    )
                                    .await?;
                                view.m3u_pls_input.clear();
                                if added.is_empty(){view.notice=Some("没有新增电台：条目可能已收藏、地址无效或未允许 HTTP".into());}
                            }
                            RemoveStation(id) => {
                                anyhow::ensure!(rt.radio().remove_station(&id).await?, "电台已不存在");
                            }
                            PlayStation(id) => {
                                let played=rt.play_saved_radio_station(&id).await;
                                if played.is_err() && rt.app().playback().snapshot().window.as_ref().and_then(|w|w.current.as_ref()).is_some_and(|e|e.track_id==format!("radio:{id}")) {
                                    view.active_station_id=Some(id.clone());
                                }
                                played?;
                                view.active_station_id = Some(id);
                                view.active_episode_guid = None;
                            }
                            SearchDirectory => unreachable!("dedicated directory path"),
                            AddDirectoryStation(id) => {
                                let hit = view
                                    .directory_results
                                    .iter()
                                    .find(|h| h.station_uuid == id)
                                    .ok_or_else(|| anyhow::anyhow!("目录结果已变化"))?;
                                anyhow::ensure!(view.allow_insecure_http || !hit.stream_url.to_ascii_lowercase().starts_with("http:"),"该目录电台使用 HTTP 明文流，请勾选“允许 HTTP”后再添加");
                                let input = serde_json::from_value(serde_json::json!({
                                    "homepageUrl":hit.homepage,
                                    "name": hit.name,
                                    "url": hit.stream_url,
                                    "sourceStationUuid": id,
                                    "country": hit.country_code,
                                    "codec": hit.codec,
                                    "bitrate": hit.bitrate_kbps,
                                    "tags": hit.tags,
                                    "allowInsecureHttp": view.allow_insecure_http
                                }))?;
                                rt.radio().add_station(input).await?;
                            }
                            SubscribeFeed => {
                                let feed_url = view.podcast_feed_input.trim().to_string();
                                anyhow::ensure!(!feed_url.is_empty(), "请输入 RSS / Atom 订阅链接");
                                let sub = rt
                                    .podcasts()
                                    // The explicit RSS/Atom address accepts HTTP(S), like the
                                    // source subscription form. The station checkbox belongs to radio.
                                    .subscribe(&feed_url, true)
                                    .await?;
                                view.podcast_feed_input.clear();
                                view.selected_podcast_id = Some(sub.id);
                                view.notice = Some(format!("已订阅「{}」", sub.title));
                            }
                            RefreshAllFeeds => {
                                let report = rt.podcasts().refresh_all().await?;
                                view.notice = Some(format!(
                                    "播客刷新完成：更新 {} 个，未变更 {} 个{}",
                                    report.refreshed,
                                    report.not_modified,
                                    if report.failed > 0 {
                                        format!("，失败 {} 个", report.failed)
                                    } else {
                                        String::new()
                                    }
                                ));
                            }
                            RefreshFeed(id) => {
                                let sub = rt.podcasts().refresh_subscription(&id).await?;
                                view.notice = Some(format!("已刷新「{}」", sub.title));
                            }
                            UnsubscribeFeed(id) => {
                                let title=view.subscriptions.iter().find(|s|s.id==id).map(|s|s.title.as_str()).unwrap_or("播客");
                                let token = rt.podcasts().unsubscribe_with_undo(&id).await?;
                                anyhow::ensure!(token.is_some(), "播客订阅已不存在");
                                if view.selected_podcast_id.as_deref() == Some(id.as_str()) {
                                    view.selected_podcast_id = None;
                                }
                                let token=token.unwrap();
                                podcast_notice=Some(PodcastNoticeEvent::Removed{subscription:id,title:title.to_string(),token:token.clone()});
                                view.undo_token=Some(token);
                                view.notice = Some(format!("已取消订阅「{title}」，可撤销并恢复收听进度。"));
                            }
                            RestoreUnsubscribe(token) => {
                                match rt.podcasts().restore_subscription(&token).await {
                                    Ok(sub) => {
                                        view.undo_token=None;
                                        view.notice=Some(format!("已恢复订阅「{}」及收听进度",sub.title));
                                        podcast_notice=Some(PodcastNoticeEvent::Restored{token,title:sub.title});
                                    }
                                    Err(e) => {
                                        let expired=e.source_code()==twilight_core::twilight_network::NetworkSourceErrorCode::NotFound;
                                        podcast_notice=Some(PodcastNoticeEvent::Rejected{token,reason:e.to_string(),expired});
                                        return Err(e.into());
                                    }
                                }
                            }
                            PlayEpisode { podcast_id, guid } => {
                                anyhow::ensure!(
                                    view.selected_podcast_id.as_deref() == Some(podcast_id.as_str()),
                                    "请选择当前订阅中的剧集"
                                );
                                let sub = view.subscriptions.iter().find(|s| s.id == podcast_id)
                                    .ok_or_else(|| anyhow::anyhow!("播客订阅不存在"))?;
                                let shown: Vec<_> = sub.episodes.iter().map(|e| e.guid.clone()).collect();
                                let title = sub.episodes.iter().find(|e| e.guid == guid)
                                    .map(|e| e.title.clone())
                                    .ok_or_else(|| anyhow::anyhow!("所选剧集不在当前页面"))?;
                                rt.play_podcast_page(&podcast_id, &shown, &guid).await?;
                                view.active_episode_guid = Some(guid);
                                view.active_station_id = None;
                                view.notice = Some(format!("正在播放：{title}"));
                            }
                            ToggleEpisodeCompleted { podcast_id, guid } => {
                                let subs = rt.podcasts().list_subscriptions().await?;
                                let sub = subs
                                    .into_iter()
                                    .find(|s| s.id == podcast_id)
                                    .ok_or_else(|| anyhow::anyhow!("播客订阅不存在"))?;
                                let ep = sub
                                    .episodes
                                    .iter()
                                    .find(|e| e.guid == guid)
                                    .ok_or_else(|| anyhow::anyhow!("播客剧集不存在"))?;
                                let next_done = !ep.completed;
                                rt.podcasts()
                                    .set_episode_progress(
                                        &podcast_id,
                                        &guid,
                                        ep.progress_secs,
                                        next_done,
                                    )
                                    .await?;
                                view.notice = Some(
                                    if next_done { "已标记为听完" } else { "已标记为未听" }.into(),
                                );
                            }
                            SeekEpisodeProgress {
                                podcast_id,
                                guid,
                                position_sec,
                            } => {
                                let pos = position_sec.max(0.0);
                                rt.podcasts()
                                    .set_episode_progress(&podcast_id, &guid, pos, false)
                                    .await?;
                                let expected=net::build_podcast_track_id(&podcast_id,&guid);
                                if rt.app().playback().try_snapshot().is_some_and(|s|s.clock.track_id==expected){
                                    rt.app().playback().seek(pos)?;
                                }
                            }
                            SetPlaybackRate(rate) => {
                                let saved = rt.podcasts().set_default_playback_rate(rate).await?;
                                view.playback_rate = saved;
                                if let Some(native) = rt.app().playback().native() {
                                    let _ = native.dsp.request_playback_rate(f64::from(saved));
                                }
                                view.notice = Some(format!("播客倍速已设为 {saved}x"));
                            }
                            SelectTab(_)
                            | UpdateStationName(_)
                            | UpdateStationUrl(_)
                            | UpdateDirectoryQuery(_)
                            | ToggleAllowHttp(_)
                            | UpdatePlaylistImport(_)
                            | UpdateFeedUrl(_)
                            | SelectPodcast(_) => unreachable!("sync-only action handled before spawn"),
                        }
                        view.stations = rt
                            .radio()
                            .list_stations()
                            .await?
                            .into_iter()
                            .map(|s| RadioStationItem {
                                id: s.id,
                                name: s.name,
                                stream_url: s.url,
                                homepage: s.homepage_url,
                                country_code: s.country,
                                codec: s.codec,
                                bitrate_kbps: s.bitrate,
                                tags: s.tags,
                                allow_insecure_http: s.allow_insecure_http,
                                favicon_url: s.favicon_url,
                            })
                            .collect();
                        let rate = rt.podcasts().get_default_playback_rate().await.unwrap_or(1.0);
                        view.playback_rate = rate;
                        let subs = rt.podcasts().list_subscriptions().await?;
                        view.subscriptions = map_podcast_subscriptions(subs, rate);
                        if view.selected_podcast_id.as_ref().is_some_and(|id|!view.subscriptions.iter().any(|s|&s.id==id)){
                            view.selected_podcast_id=None;
                        }
                        Ok(())
                    }
                    .await;

                    view.error = r.err().map(|e| e.to_string());

                    if is_form {
                        view.form_busy = false;
                    }
                    if is_pod {
                        view.podcast_busy = false;
                    }
                    let final_view = view;
                    push_event(&events, AppEvent::RadioResult(Box::new(final_view),submitted_feed,podcast_notice,radio_draft));
                })
                .detach();
            }
        }
        cx.notify();
    }
    /// Only committed progress is projected; never advance a badge on a speculative seek.
    pub(super) fn project_podcast_progress(&self, rt:&TwilightRuntime) {
        let Ok(mut state)=self.shared.try_lock() else{return;};
        if state.active_page_id!="radio"||state.radio_podcast.tab!=RadioPodcastTab::Podcast {return;}
        let Some(save)=rt.podcasts().saved_episode_progress() else{return;};
        if let Some(ep)=state.radio_podcast.subscriptions.iter_mut().find(|s|s.id==save.subscription)
            .and_then(|s|s.episodes.iter_mut().find(|e|e.guid==save.guid)){
            ep.progress_sec=save.seconds;
            ep.completed=save.completed;
        }
    }

    pub(super) fn finish_radio(&mut self, mut view: RadioPodcastPageModel, submitted_feed:Option<String>, podcast_notice:Option<PodcastNoticeEvent>, draft:Option<RadioDraft>, cx: &mut Context<Self>) {
        if let Ok(mut s) = self.shared.lock() {
            let prev = &mut s.radio_podcast;
            if view.tab!=prev.tab { view.error=prev.error.clone(); }
            view.tab = prev.tab;
            let accepted=view.error.is_none();
            let consume_add=accepted && matches!(&draft,Some(RadioDraft::Add(n,u,b)) if n==&prev.station_name_input && u==&prev.station_url_input && *b==prev.allow_insecure_http);
            let consume_import=accepted && matches!(&draft,Some(RadioDraft::Import(text)) if text==&prev.m3u_pls_input);
            view.station_name_input=if consume_add {String::new()} else {std::mem::take(&mut prev.station_name_input)};
            view.station_url_input=if consume_add {String::new()} else {std::mem::take(&mut prev.station_url_input)};
            view.allow_insecure_http=!consume_add && prev.allow_insecure_http;
            view.m3u_pls_input=if consume_import {String::new()} else {std::mem::take(&mut prev.m3u_pls_input)};
            view.directory_query=std::mem::take(&mut prev.directory_query);
            view.directory_results=std::mem::take(&mut prev.directory_results);
            view.directory_error=prev.directory_error.take();
            view.directory_generation=prev.directory_generation;
            view.directory_busy=prev.directory_busy;
            if submitted_feed.is_none() {
                // A refresh or undo does not replace a later explicit selection.
                view.selected_podcast_id=prev.selected_podcast_id.clone().filter(|id|view.subscriptions.iter().any(|sub|&sub.id==id));
            }
            if view.active_station_id.is_none() {
                view.active_station_id = prev.active_station_id.take();
            }
            if view.active_episode_guid.is_none() {
                view.active_episode_guid = prev.active_episode_guid.take();
            }
            view.form_busy = false;
            view.podcast_busy = false;
            // A refresh that started before typing must not clear a new address.
            // Only an accepted subscription consumes the exact submitted draft.
            view.podcast_feed_input=if view.error.is_none() && submitted_feed.as_deref()==Some(&prev.podcast_feed_input){String::new()}else{std::mem::take(&mut prev.podcast_feed_input)};
            s.radio_podcast = view;
        }
        if let Some(notice)=podcast_notice { self.publish_podcast_notice(notice,cx); }
        cx.notify();
    }
}

impl TwilightDesktopApp {
    pub(super) fn confirm_zones_modal(&mut self, cx: &mut Context<Self>) {
        let name = self
            .dialogs_host
            .read(cx)
            .model
            .selected_zone_name
            .trim()
            .to_string();
        self.dialogs_host
            .update(cx, |dh, _| dh.model.active_dialog = None);
        if name.is_empty() {
            self.handle_zones_action(ZonesAction::OpenZoneDialog(ZoneDialogOpen::Create), cx);
            return;
        }
        if let Ok(mut g) = self.shared.lock() {
            g.zones.active_dialog = Some(ZoneDialogState::Create {
                name_input: name,
                invitation_input: String::new(),
                attempted: false,
                error: None,
            });
        }
        self.handle_zones_action(ZonesAction::SubmitZoneDialog, cx);
    }
}

pub(super) fn render_radio_view(
    model: &RadioPodcastPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let view = RadioPodcastPageView::new(
        model.clone(),
        RadioPodcastActions::with_handler(move |a| {
            push_event(&eq, AppEvent::RadioPodcast(a.clone()))
        }),
    );
    let _=geom;
    view.into_any_element()
}

pub(super) fn render_network_view(
    model: &NetworkSourcesPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let mut view = NetworkSourcesPageView::new(
        model.clone(),
        NetworkSourcesActions::with_handler(move |a| push_event(&eq, AppEvent::Network(a.clone()))),
    );
    if geom.frame.scroll_caption_top_padding > 0. {
        view.caption_padding = geom.frame.scroll_caption_top_padding;
    }
    view.into_any_element()
}

pub(super) fn render_zones_view(
    model: &ZonesPageModel,
    eq: SharedEventQueue,
    geom: &ResolvedShellGeometry,
) -> AnyElement {
    let actions = ZonesActions::with_handler(move |a| push_event(&eq, AppEvent::Zones(a.clone())));
    let mut view = ZonesPageView::new(model.clone(), actions.clone());
    if geom.frame.scroll_caption_top_padding > 0. {
        view.caption_padding = geom.frame.scroll_caption_top_padding;
    }
    div()
        .relative()
        .size_full()
        .child(view)
        .child(ZonesDialogOverlayView::new(model.clone(), actions))
        .into_any_element()
}

#[cfg(test)]
mod zone_controller_tests {
    use super::*;

    fn test_zone(id: &str, name: &str, connected: bool) -> ZoneDeviceCard {
        ZoneDeviceCard {
            id: id.into(),
            name: name.into(),
            kind: if id == "local" {
                ZoneKind::Local
            } else {
                ZoneKind::Bridge
            },
            selected: false,
            connected,
            playing: false,
            transport_error: None,
            transport_clock: None,
            group_id: None,
            track_title: None,
            track_artist: None,
            cover_url: None,
            volume: 0.75,
            volume_trim_db: 0.0,
            peer_name: None,
            telemetry: None,
        }
    }

    #[test]
    fn clean_zone_error_message_strips_technical_prefixes_and_os_error() {
        assert_eq!(
            clean_zone_error_message(
                "state conflict: 输出桥连接失败：io error: 由于目标计算机积极拒绝，无法连接。 (os error 10061)"
            ),
            "输出桥连接失败：由于目标计算机积极拒绝，无法连接。"
        );
        assert_eq!(
            clean_zone_error_message("invalid argument: 输出桥邀请无效，请复制完整邀请"),
            "输出桥邀请无效，请复制完整邀请"
        );
    }

    #[test]
    fn compose_group_preselection_prioritizes_sync_ready_bridged_zones_over_unbridged_local() {
        let mut view = ZonesPageModel::default();
        view.selected_zone_id = Some("zone-study".into());
        view.zones = vec![
            test_zone("local", "此电脑主会话", true),
            test_zone("zone-study", "书房", true),
            test_zone("zone-living", "客厅", true),
        ];
        view.zone_details.insert(
            "local".into(),
            ZoneDetailModel {
                peer_uri_configured: false,
                adaptive_supported: false,
                ..Default::default()
            },
        );
        view.zone_details.insert(
            "zone-study".into(),
            ZoneDetailModel {
                peer_uri_configured: true,
                adaptive_supported: true,
                queue_total: 2,
                ..Default::default()
            },
        );
        view.zone_details.insert(
            "zone-living".into(),
            ZoneDetailModel {
                peer_uri_configured: true,
                adaptive_supported: true,
                queue_total: 2,
                ..Default::default()
            },
        );

        let dlg = build_open_zone_dialog(&view, ZoneDialogOpen::ComposeGroup);
        match dlg {
            ZoneDialogState::ComposeGroup {
                selected_member_ids,
                ..
            } => {
                assert_eq!(selected_member_ids, vec!["zone-study", "zone-living"]);
            }
            other => panic!("unexpected dialog state: {other:?}"),
        }

        // When no bridged zones are sync-ready, unbridged local must NOT be auto-selected
        let mut unready_view = ZonesPageModel::default();
        unready_view.selected_zone_id = Some("zone-study".into());
        unready_view.zones = vec![
            test_zone("local", "此电脑主会话", true),
            test_zone("zone-study", "书房", false),
        ];
        unready_view
            .zone_details
            .insert("local".into(), ZoneDetailModel::default());
        unready_view
            .zone_details
            .insert("zone-study".into(), ZoneDetailModel::default());
        let dlg2 = build_open_zone_dialog(&unready_view, ZoneDialogOpen::ComposeGroup);
        match dlg2 {
            ZoneDialogState::ComposeGroup {
                selected_member_ids,
                ..
            } => {
                assert_eq!(selected_member_ids, vec!["zone-study"]);
            }
            other => panic!("unexpected dialog state: {other:?}"),
        }
    }
}
