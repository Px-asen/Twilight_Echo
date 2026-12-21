use super::*;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(all(windows,feature="visual-tests"))]
static METADATA_POLICY_PROBE:std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>=std::sync::Mutex::new(None);
#[cfg(all(windows,feature="visual-tests"))]
pub(super) fn hold_metadata_policy_for_probe()->tokio::sync::oneshot::Sender<()>{let (tx,rx)=tokio::sync::oneshot::channel();*METADATA_POLICY_PROBE.lock().unwrap()=Some(rx);tx}

pub(crate) const MANAGED_MUSIC_CACHE_DIRS: [&str; 5] = [
    "renderer-cache",
    "audio-engine-cache",
    "ncm-cache",
    "network-cache",
    "cover-cache",
];

#[derive(Debug, Clone)]
pub enum Event {
    OpenAppearancePart(AppearancePartId),
    ToggleQuickSetup(bool),
    DesktopLyrics(twilight_ui::workspaces::settings_workspace::DesktopLyricsCommand),
    PlayingLyrics(twilight_ui::workspaces::settings_workspace::PlayingLyricsCommand),
    Playback(twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand),
    PlaybackReady(Result<twilight_ui::workspaces::settings_workspace::PlaybackSettingsModel,String>),
    AudioDiagnosticsSaved(Result<String,String>),
    Relaunch,
    Hotkeys(twilight_ui::workspaces::settings_workspace::HotkeysSettingsCommand),
    Storage(twilight_ui::workspaces::settings_workspace::StorageSettingsCommand),
    Updates(twilight_ui::workspaces::settings_workspace::UpdatesSettingsCommand),
    Connections(twilight_ui::workspaces::settings_workspace::ConnectionsSettingsCommand),
    ConnectionsPollReady {
        generation: u64,
        operation_finished: bool,
        ncm: twilight_core::hub::ListeningSyncLiveStatus,
        remote: Option<twilight_core::hub::RemoteListenerSnapshot>,
        remote_err: Option<String>,
        bridge: twilight_core::hub::BridgeHostSnapshot,
    },
    BridgeSelectOutput(String),
    BridgePeerInput(String),
    BridgeConnectPeer(String),
    BridgeSetRate(u32),
    BridgeToggleRateOpen(bool),
    BridgeToggleHost,
    BridgeCopyInvitation(String),
    BridgeResult(Result<twilight_core::hub::BridgeHostSnapshot, String>),
    System(twilight_ui::workspaces::settings_workspace::SystemSettingsCommand),
    DiagnosticsFinished {
        log_bytes: Option<u64>,
        notice: String,
        error: String,
        clear_note: bool,
    },
    FinishDebugFromNotice,
    StartDebugConfirmed {
        capture_crashes: bool,
    },
    FinishDebugConfirmed {
        include_crashes: bool,
    },
    DebugExportPicked {
        session_id: String,
        destination: Option<PathBuf>,
        stop_debug: bool,
        include_crashes: bool,
    },
    DebugExportFinished {
        notice: String,
        error: String,
        pending_retry: bool,
        relaunch: bool,
    },
    BackupFinished {
        notice: String,
        error: String,
        preview_summary: Option<String>,
        preview_rows: Option<Vec<(String, usize)>>,
        personal_notice: Option<String>,
    },
    PluginCommandDone(String,Result<serde_json::Value,String>),
    PluginFormsReady(Vec<twilight_ui::workspaces::settings_workspace::PluginSettingsFormModel>),
    PluginFieldChanged(String, String, String),
    PluginColorPicked{owner:String,key:String,seed:String,result:Result<Option<String>,String>},
    PluginButtonInvoked(String, String, String),
    PluginToggleSelect(Option<String>),
    ResetGroup(String),
    DownloadFolderPicked(Option<String>),
    CacheFolderPicked(Option<String>),
    CacheBytesReady {
        gen_id: u64,
        cache_bytes: u64,
        loudness_bytes: u64,
    },
    ClearCacheConfirmed,
    ClearCacheFinished(Result<(u64, u64), String>),
    ClearLoudnessConfirmed,
    ClearLoudnessFinished(Result<u64, String>),
    SearchFallbackNotice(String),
}

const RELAUNCH_HELPER_SCRIPT: &str = "try { Wait-Process -Id ([int]$env:TWILIGHT_RELAUNCH_PID) -Timeout 15 -ErrorAction SilentlyContinue } catch {}; Start-Sleep -Milliseconds 150; Start-Process -FilePath $env:TWILIGHT_RELAUNCH_EXE";

#[cfg(target_os = "windows")]
pub(crate) fn build_relaunch_command(exe: &Path, pid: u32) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-Command",
        RELAUNCH_HELPER_SCRIPT,
    ])
    .env("TWILIGHT_RELAUNCH_PID", pid.to_string())
    .env("TWILIGHT_RELAUNCH_EXE", exe)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .creation_flags(0x0800_0000);
    cmd
}

#[derive(Default)]
pub(crate) struct DomainState {
    pub(super) personal:super::personal_backup_controller::State,
    pub(super) file:super::settings_file_controller::State,
    pub(crate) lyrics: crate::lyrics_settings::Draft,
    output_key:String,
    output_probe_at:Option<Instant>,
    pub(super) pending_numbers:std::collections::BTreeMap<String,f64>,
    pub(super) pending_playback: VecDeque<twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand>,
    pub(crate) launch_snapshot: OnceLock<twilight_core::AppSettings>,
    cache_scan_gen: u64,
    cache_dirty: bool,
    cache_scanned_once: bool,
    cache_bytes: AtomicU64,
    loudness_cache_bytes: AtomicU64,
    last_hotkey_statuses: Vec<twilight_win32::hotkeys::ShortcutRegistrationStatus>,
    search_fallback_notice_active: bool,
    connections_poll_at: Option<Instant>,
    connections_poll_pending: bool,
    connections_generation: u64,
    connections_ext_init_done: bool,
    plugin_forms_loaded: bool,
    plugin_forms_pending: bool,
    last_plugin_section:Option<SettingsSectionKey>,
    plugin_pending_live:std::collections::BTreeMap<String,std::collections::BTreeMap<String,String>>,
    plugin_draft_secrets:std::collections::BTreeMap<(String,String),String>,
}

impl DomainState {
    pub(super) fn enqueue_pending_playback(
        &mut self,
        command: twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand,
    ) {
        use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;
        match &command {
            C::Number(key, _) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::Number(k, _) if k == key));
            }
            C::Volume(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::Volume(_)));
            }
            C::Select(key, _) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::Select(k, _) if k == key));
            }
            C::Exclusive(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::Exclusive(_)));
            }
            C::AutoRelease(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::AutoRelease(_)));
            }
            C::ClipGuard(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::ClipGuard(_)));
            }
            C::Gapless(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::Gapless(_)));
            }
            C::CrossfadeSeconds(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::CrossfadeSeconds(_)));
            }
            C::DsdRouteEnabled(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::DsdRouteEnabled(_)));
            }
            C::DsdRouteUpsampling(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::DsdRouteUpsampling(_)));
            }
            C::DsdRouteStrict(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::DsdRouteStrict(_)));
            }
            C::WasapiPushMode(_) => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::WasapiPushMode(_)));
            }
            C::Refresh => {
                self.pending_playback
                    .retain(|existing| !matches!(existing, C::Refresh));
            }
            _ => {}
        }
        self.pending_playback.push_back(command);
    }
}

impl DomainState {
    pub(crate) fn begin_cache_scan(&mut self) -> u64 {
        self.cache_dirty = false;
        self.cache_scanned_once = true;
        self.cache_scan_gen = self.cache_scan_gen.wrapping_add(1);
        self.cache_scan_gen
    }

    pub(crate) fn invalidate_cache_scan(&mut self) -> u64 {
        self.cache_scan_gen = self.cache_scan_gen.wrapping_add(1);
        self.cache_scan_gen
    }

    pub(crate) fn apply_cache_scan_bytes(
        &self,
        gen_id: u64,
        cache_bytes: u64,
        loudness_bytes: u64,
    ) -> bool {
        if gen_id != self.cache_scan_gen {
            return false;
        }
        self.cache_bytes.store(cache_bytes, Ordering::Relaxed);
        self.loudness_cache_bytes
            .store(loudness_bytes, Ordering::Relaxed);
        true
    }
}

impl TwilightDesktopApp {
    fn playback_setting(&mut self,command:twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand,cx:&mut Context<Self>) {
        use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;
        match command {
            C::Menu(key,open)=>{if let Ok(mut s)=self.shared.lock(){s.settings_workspace.playback.menu=open.then_some(key);}cx.notify();return;}
            C::Advanced(open)=>{if let Ok(mut s)=self.shared.lock(){s.settings_workspace.playback.advanced=open;if !open{s.settings_workspace.active_anchor=None;}}cx.notify();return;}
            C::Devices(open)=>{if let Ok(mut s)=self.shared.lock(){s.settings_workspace.playback.devices_open=open;}cx.notify();return;}
            _=>{}
        }
        use twilight_ui::workspaces::settings_workspace::DspSetting as D;
        if matches!(&command,C::Dsp(D::ChooseIr|D::ChooseVstRoot)) {
            let root=matches!(&command,C::Dsp(D::ChooseVstRoot));
            let picker=cx.prompt_for_paths(gpui::PathPromptOptions{files:!root,directories:root,multiple:false,prompt:Some(if root{"选择 VST3 插件扫描目录"}else{"选择脉冲响应文件（WAV / FLAC / AIFF）"}.into())});
            let q=self.event_queue.clone();
            cx.spawn(async move|_,_|if let Ok(Ok(Some(paths)))=picker.await && let Some(path)=paths.into_iter().next(){push_event(&q,AppEvent::SettingsDomainEvent(Event::Playback(C::Dsp(if root{D::AddVstRoot(path)}else{D::SetIr(path)}))))}).detach();
            return;
        }
        let Some(runtime)=self.runtime.clone() else{return};
        let simple=matches!(&command,C::Volume(_))||matches!(&command,C::Select(k,_) if matches!(k.as_str(),"playbackResumeMode"|"previousButtonAction"|"ncmPlaybackQuality"));
        if simple {
            let result=crate::playback_settings::apply(runtime.app(),&command);
            if let Ok(mut s)=self.shared.lock(){s.settings_workspace.playback.menu=None;s.settings_workspace.playback.error=result.err().map(|e|e.to_string()).unwrap_or_default();}
            self.refresh_settings_projection();cx.notify();return;
        }
        if self.shared.lock().is_ok_and(|s|s.settings_workspace.playback.pending){
            self.settings_domain.enqueue_pending_playback(command);
            return;
        }
        if let Ok(mut state)=self.shared.lock(){
            let m=&mut state.settings_workspace.playback;if m.pending{return;}m.pending=true;m.dsp.vst_scanning=matches!(command,C::Dsp(D::RescanVst));m.menu=None;m.error.clear();
        }
        let q=self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx,async move{
            let result=tokio::task::spawn_blocking(move||{
                crate::playback_settings::apply(runtime.app(),&command)?;
                crate::playback_settings::read(runtime.app())
            }).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
            push_event(&q,AppEvent::SettingsDomainEvent(Event::PlaybackReady(result)));
        }).detach();cx.notify();
    }

    fn drain_pending_playback_batch(
        &mut self,
        batch: Vec<twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand>,
        cx: &mut Context<Self>,
    ) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if let Ok(mut state) = self.shared.lock() {
            let m = &mut state.settings_workspace.playback;
            m.pending = true;
            m.menu = None;
            m.error.clear();
        }
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = tokio::task::spawn_blocking(move || {
                for command in &batch {
                    crate::playback_settings::apply(runtime.app(), command)?;
                }
                crate::playback_settings::read(runtime.app())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
            push_event(&q, AppEvent::SettingsDomainEvent(Event::PlaybackReady(result)));
        })
        .detach();
        cx.notify();
    }
    pub(super) fn tick_settings_domain(&mut self, cx: &mut Context<Self>) {
        if self.settings_domain.lyrics.due(std::time::Instant::now()) {
            let _ = self.flush_lyrics_settings(cx);
        }
        if let Some(rt) = &self.runtime {
            let _ = self
                .settings_domain
                .launch_snapshot
                .get_or_init(|| rt.app().settings().snapshot());
        }
        let (settings_open, active_section) = self
            .shared
            .lock()
            .map(|s| {
                (
                    s.active_tool == Some(TitleBarTool::Settings),
                    s.settings_workspace.active_section,
                )
            })
            .unwrap_or((false, SettingsSectionKey::Overview));
        let plugin_section=settings_open.then_some(active_section).filter(|s|matches!(s,SettingsSectionKey::Appearance|SettingsSectionKey::System));
        if self.settings_domain.last_plugin_section!=plugin_section {self.settings_domain.last_plugin_section=plugin_section;if plugin_section.is_some(){self.settings_domain.plugin_forms_loaded=false;}}
        if settings_open {
            if matches!(
                active_section,
                SettingsSectionKey::Hotkeys | SettingsSectionKey::Overview
            ) {
                self.sync_hotkey_statuses(cx);
            }
            if matches!(
                active_section,
                SettingsSectionKey::Storage | SettingsSectionKey::Overview
            ) && (!self.settings_domain.cache_scanned_once || self.settings_domain.cache_dirty)
            {
                self.schedule_cache_size_scan(cx);
            }
            if matches!(
                active_section,
                SettingsSectionKey::Updates | SettingsSectionKey::Overview
            ) {
                self.sync_updates_from_session(cx);
            }
            if matches!(
                active_section,
                SettingsSectionKey::Connections | SettingsSectionKey::Overview
            ) {
                if !self.settings_domain.connections_ext_init_done {
                    self.settings_domain.connections_ext_init_done = true;
                    if let Ok(mut s) = self.shared.lock()
                        && (s.settings_workspace.connections.discord_rpc_enabled
                            || s.settings_workspace.connections.remote_control_enabled)
                    {
                        s.settings_workspace.connections.external_connections_open = true;
                    }
                }
                self.sync_discord_from_session(cx);
                self.schedule_connections_poll(cx);
            }
            if matches!(
                active_section,
                SettingsSectionKey::System | SettingsSectionKey::Overview
            ) {
                self.sync_system_log_bytes();
            }
            if matches!(active_section,SettingsSectionKey::Appearance|SettingsSectionKey::System|SettingsSectionKey::Overview){
                if !self.settings_domain.plugin_forms_loaded
                    && !self.settings_domain.plugin_forms_pending
                {
                    self.schedule_plugin_forms_load(cx);
                }
            }
        }
        let visible = settings_open
            && matches!(
                active_section,
                SettingsSectionKey::Playback | SettingsSectionKey::Overview
            );
        if !visible || self.settings_domain.output_probe_at.is_some_and(|at|at.elapsed()<Duration::from_millis(500)){return;}
        self.settings_domain.output_probe_at=Some(Instant::now());
        if let Some(rt)=&self.runtime && rt.app().playback().audio_recovery_state().busy(){
            self.refresh_settings_projection();cx.notify();return;
        }
        let key=self.runtime.as_ref().map(|r|{let s=r.app().settings().snapshot();format!("{:?}|{}|{}|{}",s.audio_output,s.audio_device,s.audio_exclusive_mode,r.app().playback().native().is_some())}).unwrap_or_default();
        let load=self.shared.lock().is_ok_and(|s|s.active_tool==Some(TitleBarTool::Settings)&&matches!(s.settings_workspace.active_section,SettingsSectionKey::Playback|SettingsSectionKey::Overview)&&(!s.settings_workspace.playback.loaded||self.settings_domain.output_key!=key)&&!s.settings_workspace.playback.pending);
        if load { self.settings_domain.output_key=key;self.playback_setting(twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::Refresh,cx); }
    }

    fn sync_hotkey_statuses(&mut self, cx: &mut Context<Self>) {
        let statuses = crate::desktop_session::hotkey_statuses(cx);
        if statuses == self.settings_domain.last_hotkey_statuses {
            return;
        }
        self.settings_domain.last_hotkey_statuses = statuses.clone();
        let mapped: Vec<twilight_ui::workspaces::settings_workspace::ShortcutStatusViewModel> =
            statuses
                .into_iter()
                .map(|s| {
                    let action = match s.action {
                        twilight_win32::hotkeys::PlayerShortcutAction::VolumeUp => "volumeUp",
                        twilight_win32::hotkeys::PlayerShortcutAction::VolumeDown => "volumeDown",
                        twilight_win32::hotkeys::PlayerShortcutAction::Previous => "previous",
                        twilight_win32::hotkeys::PlayerShortcutAction::Next => "next",
                        twilight_win32::hotkeys::PlayerShortcutAction::PlayPause => "playPause",
                        twilight_win32::hotkeys::PlayerShortcutAction::ToggleDesktopLyrics => {
                            "toggleDesktopLyrics"
                        }
                        twilight_win32::hotkeys::PlayerShortcutAction::ToggleDesktopLyricsLock => {
                            "toggleDesktopLyricsLock"
                        }
                        twilight_win32::hotkeys::PlayerShortcutAction::Pause => "pause",
                        twilight_win32::hotkeys::PlayerShortcutAction::RestoreAfterglow => {
                            "restoreAfterglow"
                        }
                        twilight_win32::hotkeys::PlayerShortcutAction::Custom(_) => "custom",
                    }
                    .to_string();
                    twilight_ui::workspaces::settings_workspace::ShortcutStatusViewModel {
                        id: s.id,
                        accelerator: s.accelerator,
                        action,
                        label: s.label,
                        enabled: s.enabled,
                        registered: s.registered,
                        error: s.error,
                    }
                })
                .collect();
        if let Ok(mut state) = self.shared.lock() {
            state.settings_workspace.shortcut_statuses = mapped;
        }
        cx.notify();
    }

    fn schedule_cache_size_scan(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let gen_id = self.settings_domain.begin_cache_scan();
        let settings = rt.app().settings().snapshot();
        let roots = dedup_cache_roots(&settings.cache_path, &rt.app().paths().cache_dir);
        let data_dir = rt.app().paths().data_dir.clone();
        let queue = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let (cache_bytes, loudness_bytes) = tokio::task::spawn_blocking(move || {
                (
                    measure_managed_cache_bytes(&roots),
                    measure_loudness_cache_bytes(&data_dir),
                )
            })
            .await
            .unwrap_or((0, 0));
            push_event(
                &queue,
                AppEvent::SettingsDomainEvent(Event::CacheBytesReady {
                    gen_id,
                    cache_bytes,
                    loudness_bytes,
                }),
            );
        })
        .detach();
    }

    fn project_lyrics_draft(&mut self, appearance: twilight_pages::playing_music::LyricsAppearanceSettings, cx: &mut Context<Self>) {
        if let Ok(mut state) = self.shared.lock() {
            state.settings_workspace.playing_lyrics = serde_json::to_value(&appearance).unwrap_or_default();
            state.settings_workspace.playing_lyrics_pending = self.settings_domain.lyrics.dirty();
            state.settings_workspace.playing_lyrics_error = self.settings_domain.lyrics.error.clone();
        }
        self.playing_music.update(cx, |page, cx| { page.set_lyric_appearance(appearance); cx.notify(); });
        cx.notify();
    }

    pub(crate) fn flush_lyrics_settings(&mut self, cx: &mut Context<Self>) -> twilight_core::CoreResult<()> {
        if !self.settings_domain.lyrics.dirty() { return Ok(()); }
        let Some(runtime) = self.runtime.clone() else { return Ok(()); };
        match self.settings_domain.lyrics.save(runtime.app()) {
            Ok(appearance) => { self.project_lyrics_draft(appearance, cx); Ok(()) }
            Err(error) => {
                if let Some(preview) = self.settings_domain.lyrics.preview.clone() { self.project_lyrics_draft(preview, cx); }
                Err(error)
            }
        }
    }

    fn change_lyrics_setting(&mut self, key: String, value: serde_json::Value, committed: bool, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else { return; };
        match self.settings_domain.lyrics.stage(runtime.app(), key, value, std::time::Instant::now()) {
            Ok(appearance) => {
                self.project_lyrics_draft(appearance, cx);
                if committed { let _ = self.flush_lyrics_settings(cx); }
            }
            Err(e) => self.report_error(e.to_string(), cx),
        }
    }

    pub(super) fn handle_settings_domain_event(
        &mut self,
        event: Event,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            Event::OpenAppearancePart(part) => {
                self.set_active_tool(Some(TitleBarTool::Appearance), cx);
                if part == AppearancePartId::Controls {
                    let studio = {
                        let Ok(mut g) = self.shared.lock() else { return };
                        g.appearance_classic = false;
                        g.nova_studio.clone()
                    };
                    if let Some(studio) = studio {
                        studio.update(cx, |s, cx| s.select(crate::nova_studio::Section::LiquidGlass, cx));
                        cx.refresh_windows();
                        return;
                    }
                }
                let studio = {
                    let Ok(g) = self.shared.lock() else { return };
                    if g.active_tool != Some(TitleBarTool::Appearance) { return; }
                    g.nova_studio.clone().filter(|_| g.nova_studio_shown())
                };
                // The part inspectors belong to the workshop, not Nova's preset gallery.
                if let Some(studio) = studio {
                    studio.update(cx, |s, cx| s.open_classic(false, cx));
                }
                self.dispatch_appearance_event(AppEvent::AppearanceTab(AppearanceWorkspaceTab::Adjust), cx);
                if self.shared.lock().is_ok_and(|g| g.appearance_workspace.active_tab == AppearanceWorkspaceTab::Adjust) {
                    self.dispatch_appearance_event(AppEvent::AppearancePart(part), cx);
                }
            }
            Event::Playback(command)=>{
                if self.audio_recovery_command(command.clone(),_window,cx){
                    if matches!(
                        command,
                        twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::RestartAudio
                            | twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::ConfirmWindowsAudio(true)
                    ) {
                        self.settings_domain.pending_playback.clear();
                    }
                } else {
                    self.playback_setting(command,cx);
                }
            },
            Event::AudioDiagnosticsSaved(result)=>{
                if let Ok(mut state)=self.shared.lock(){
                    let m=&mut state.settings_workspace.playback.recovery;
                    (m.export_path,m.export_error)=match result{Ok(path)=>(path,String::new()),Err(e)=>(String::new(),e)};
                    m.export_revision=m.export_revision.wrapping_add(1);
                    let rev=m.export_revision;let q=self.event_queue.clone();
                    cx.spawn(async move|_,cx|{
                        cx.background_executor().timer(Duration::from_secs(12)).await;
                        push_event(&q,AppEvent::SettingsDomainEvent(Event::Playback(twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::DismissAudioDiagnostics(rev))));
                    }).detach();
                }
                cx.notify();
            },
            Event::PlaybackReady(result)=>{
                let succeeded=result.is_ok();
                if let Ok(mut state)=self.shared.lock(){
                    let m=&mut state.settings_workspace.playback;
                    match result {
                        Ok(mut next)=>{next.menu=m.menu.take();next.advanced=m.advanced;next.devices_open=m.devices_open;next.recovery.export_path=m.recovery.export_path.clone();next.recovery.export_error=m.recovery.export_error.clone();next.recovery.export_revision=m.recovery.export_revision;*m=next;}
                        Err(e)=>{m.error=e;m.pending=false;m.dsp.vst_scanning=false;m.loaded=true;}
                    }
                }
                self.refresh_settings_projection();self.last_telemetry_poll=Instant::now()-Duration::from_millis(501);cx.notify();
                if succeeded {
                    let mut batch: Vec<twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand> =
                        self.settings_domain.pending_playback.drain(..).collect();
                    while let Some((key, value)) = self.settings_domain.pending_numbers.pop_first() {
                        batch.push(
                            twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::Number(key, value),
                        );
                    }
                    if !batch.is_empty() {
                        self.drain_pending_playback_batch(batch, cx);
                    }
                } else {
                    self.settings_domain.pending_numbers.clear();
                    self.settings_domain.pending_playback.clear();
                }
            }
            Event::Updates(cmd) => self.handle_updates_command(cmd, _window, cx),
            Event::Connections(cmd) => self.handle_connections_command(cmd, cx),
            Event::ConnectionsPollReady {
                generation,
                operation_finished,
                ncm,
                remote,
                remote_err,
                bridge,
            } => {
                if generation != self.settings_domain.connections_generation {
                    return;
                }
                if !operation_finished {
                    self.settings_domain.connections_poll_pending = false;
                }
                if let Ok(mut state) = self.shared.lock() {
                    if operation_finished {
                        state.settings_workspace.connections.remote_busy = false;
                    }
                    apply_connections_poll(
                        &mut state.settings_workspace,
                        ncm,
                        remote,
                        remote_err,
                        bridge,
                    );
                }
                cx.notify();
            }
            Event::BridgeSelectOutput(id) => self.handle_bridge_select_output(id, cx),
            Event::BridgePeerInput(val) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.bridge.peer_input = val;
                    state.settings_workspace.bridge.error.clear();
                }
                cx.notify();
            }
            Event::BridgeConnectPeer(inv) => self.handle_bridge_connect_peer(inv, cx),
            Event::BridgeSetRate(hz) => self.handle_bridge_set_rate(hz, cx),
            Event::BridgeToggleRateOpen(open) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.bridge.sample_rate_open = open;
                }
                cx.notify();
            }
            Event::BridgeToggleHost => self.handle_bridge_toggle_host(cx),
            Event::BridgeCopyInvitation(inv) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(inv));
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.bridge.notice = "已复制音频桥邀请口令".into();
                }
                cx.notify();
            }
            Event::BridgeResult(res) => {
                if let Ok(mut state) = self.shared.lock() {
                    let b = &mut state.settings_workspace.bridge;
                    b.busy = false;
                    match res {
                        Ok(snap) => {
                            apply_bridge_snapshot(b, snap);
                            b.error.clear();
                        }
                        Err(e) => {
                            b.error = e;
                        }
                    }
                }
                cx.notify();
            }
            Event::System(cmd) => self.handle_system_command(cmd, _window, cx),
            Event::FinishDebugFromNotice => {
                self.prompt_finish_debug_session(_window, cx);
            }
            Event::StartDebugConfirmed { capture_crashes } => {
                self.execute_start_debug_session(capture_crashes, cx);
            }
            Event::FinishDebugConfirmed { include_crashes } => {
                self.open_debug_export_picker(true, None, include_crashes, cx);
            }
            Event::DebugExportPicked {
                session_id,
                destination,
                stop_debug,
                include_crashes,
            } => {
                self.execute_debug_export(session_id, destination, stop_debug, include_crashes, cx);
            }
            Event::DebugExportFinished {
                notice,
                error,
                pending_retry,
                relaunch,
            } => {
                if let Some(ctx) = cx.try_global::<SessionContext>() {
                    if pending_retry {
                        if error.is_empty() {
                            ctx.debug_session.export_result(None);
                            ctx.debug_session.set_notice_error(String::new());
                        } else {
                            ctx.debug_session.export_result(Some(error.clone()));
                            ctx.debug_session.set_notice_error(error.clone());
                        }
                    } else if !error.is_empty() {
                        ctx.debug_session.set_notice_error(error.clone());
                    } else {
                        ctx.debug_session.set_notice_error(String::new());
                    }
                    ctx.debug_session.set_busy(false, "");
                }
                if let Ok(mut state) = self.shared.lock() {
                    let sys = &mut state.settings_workspace.system;
                    sys.diagnostics_busy = false;
                    sys.diagnostics_notice = notice.clone();
                    sys.diagnostics_error = error.clone();
                }
                if !notice.is_empty() {
                    push_event(
                        &self.event_queue,
                        AppEvent::ShellNotices(crate::app_controller::shell_notices::Event::PushNotice(
                            twilight_ui::overlays::GlobalNoticeRequest {
                                kind: twilight_ui::overlays::ToastKind::Success,
                                title: None,
                                message: notice.into(),
                                dedupe_key: Some("debug-session-export".into()),
                                fresh: true,
                                sticky: None,
                                duration_ms: None,
                                action: None,
                            },
                        )),
                    );
                } else if !error.is_empty() {
                    push_event(
                        &self.event_queue,
                        AppEvent::ShellNotices(crate::app_controller::shell_notices::Event::PushNotice(
                            twilight_ui::overlays::GlobalNoticeRequest {
                                kind: twilight_ui::overlays::ToastKind::Error,
                                title: None,
                                message: format!("调试包导出失败：{error}").into(),
                                dedupe_key: Some("debug-session-export".into()),
                                fresh: true,
                                sticky: Some(true),
                                duration_ms: None,
                                action: None,
                            },
                        )),
                    );
                }
                cx.notify();
                if relaunch {
                    push_event(&self.event_queue, AppEvent::SettingsDomainEvent(Event::Relaunch));
                }
            }
            Event::DiagnosticsFinished {
                log_bytes,
                notice,
                error,
                clear_note,
            } => {
                if let Ok(mut state) = self.shared.lock() {
                    let sys = &mut state.settings_workspace.system;
                    sys.diagnostics_busy = false;
                    if let Some(bytes) = log_bytes {
                        sys.log_bytes = bytes;
                    }
                    sys.diagnostics_notice = notice;
                    sys.diagnostics_error = error;
                    if clear_note {
                        sys.problem_note.clear();
                        sys.problem_note_revision = sys.problem_note_revision.wrapping_add(1);
                    }
                }
                cx.notify();
            }
            Event::BackupFinished {
                notice,
                error,
                preview_summary,
                preview_rows,
                personal_notice,
            } => {
                if let Ok(mut state) = self.shared.lock() {
                    let sys = &mut state.settings_workspace.system;
                    sys.backup_busy = false;
                    sys.backup_notice = notice;
                    sys.backup_error = error;
                    if let Some(summary) = preview_summary {
                        sys.personal_backup_preview_summary = summary;
                    }
                    if let Some(rows) = preview_rows {
                        sys.personal_backup_preview_rows = rows;
                    }
                    if let Some(pn) = personal_notice {
                        sys.personal_backup_notice = pn;
                    }
                }
                cx.notify();
            }
            Event::PluginCommandDone(owner,result)=>{
                let mut again=None;
                if let Ok(mut g)=self.shared.lock() && let Some(f)=g.settings_workspace.plugin_forms.iter_mut().find(|f|f.owner()==owner){
                    f.busy=false;f.resetting=false;
                    match result {
                        Ok(v)=>{self.settings_domain.plugin_draft_secrets.retain(|(o,_),_|o!=&owner);
                            if !f.load_command_form(&v){f.feedback=v["message"].as_str().or_else(||v.as_str()).unwrap_or("设置已保存").to_owned();}
                        }
                        Err(e)=>{f.feedback=twilight_core::twilight_plugins::redact_sensitive_text(&e);}
                    }
                    if let Some(edits)=self.settings_domain.plugin_pending_live.remove(&owner){
                        let last_key=edits.keys().find(|k|f.live_action(k).is_some()).cloned().unwrap_or_default();for (k,v) in edits{if let Some(field)=f.fields.iter_mut().find(|p|p.key==k){if field.kind==twilight_ui::workspaces::settings_workspace::PluginFieldKind::Password{self.settings_domain.plugin_draft_secrets.insert((owner.clone(),k),v);}else{field.value=v;}}}
                        again=f.live_action(&last_key);
                    }
                }
                if let Some((key,cmd))=again{self.handle_plugin_button_invoked(owner,key,cmd,cx);}
                cx.notify();
            }
            Event::PluginFormsReady(forms) => {
                self.settings_domain.plugin_forms_pending = false;
                self.settings_domain.plugin_forms_loaded = true;
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.plugin_forms = forms;
                }
                cx.notify();
            }
            Event::PluginColorPicked{owner,key,seed,result}=>{
                let matches=self.shared.lock().is_ok_and(|s|s.settings_workspace.plugin_forms.iter().any(|f|f.owner()==owner&&!f.resetting&&f.fields.iter().any(|field|field.key==key&&field.kind==twilight_ui::workspaces::settings_workspace::PluginFieldKind::Color&&field.value.eq_ignore_ascii_case(&seed))));
                if !matches{return}
                match result {
                    Ok(Some(next)) if !next.eq_ignore_ascii_case(&seed)=>self.handle_plugin_field_changed(owner,key,next.to_ascii_lowercase(),cx),
                    Err(err)=>{if let Ok(mut s)=self.shared.lock() && let Some(f)=s.settings_workspace.plugin_forms.iter_mut().find(|f|f.owner()==owner){f.feedback=err;}cx.notify();},
                    _=>{}
                }
            }
            Event::PluginFieldChanged(plugin_id, key, val) => {
                self.handle_plugin_field_changed(plugin_id, key, val, cx);
            }
            Event::PluginButtonInvoked(plugin_id, key, cmd) => {
                self.handle_plugin_button_invoked(plugin_id, key, cmd, cx);
            }
            Event::PluginToggleSelect(key) => {
                if let Ok(mut state) = self.shared.lock() {
                    for form in &mut state.settings_workspace.plugin_forms {
                        form.open_select_key = key.clone();
                    }
                }
                cx.notify();
            }
            Event::ResetGroup(group) => self.stage_reset_group(&group,cx),
            Event::PlayingLyrics(command) => {
                use twilight_ui::workspaces::settings_workspace::PlayingLyricsCommand as C;
                match command {
                    C::Set(key, value, committed) => {
                        if let Ok(mut state) = self.shared.lock() { state.settings_workspace.playing_lyrics_menu = false; }
                        self.change_lyrics_setting(key, value, committed, cx);
                    }
                    C::Menu(open) => { if let Ok(mut state) = self.shared.lock() { state.settings_workspace.playing_lyrics_menu = open; } }
                    C::Details(open) => { if let Ok(mut state) = self.shared.lock() {
                        state.settings_workspace.playing_lyrics_details = open;
                        if !open && state.settings_workspace.active_anchor.as_deref().is_some_and(|id| matches!(id,
                            "lyrics-style-details"|"lyrics-weight"|"lyrics-line-gap"|"lyrics-dim"|"lyrics-focus"|"lyrics-color")) {
                            state.settings_workspace.active_anchor = None;
                        }
                    } }
                    C::RetrySave => { let _ = self.flush_lyrics_settings(cx); }
                    C::OpenEditor => { if self.lyric_editor.is_none() { self.handle_playing_action(PlayingMusicAction::ToggleCustomizer, cx); } }
                    C::Color(key) => {
                        let current = serde_json::to_value(&self.playing_music.read(cx).model.appearance).unwrap_or_default();
                        let initial = current[&key].as_str().unwrap_or("#ffffff").to_owned();
                        let task = cx.background_executor().spawn(async move { twilight_windows::desktop_lyrics::choose_lyric_color(&initial) });
                        cx.spawn(async move |weak, cx| {
                            let result = task.await;
                            let _ = weak.update(cx, |s, cx| match result {
                                Ok(Some(color)) => s.change_lyrics_setting(key, serde_json::Value::String(color), true, cx),
                                Ok(None) => {},
                                Err(e) => s.report_error(e, cx),
                            });
                        }).detach();
                    }
                }
                cx.notify();
            }
            Event::DesktopLyrics(command) => {
                use twilight_ui::workspaces::settings_workspace::DesktopLyricsCommand as C;
                match command {
                    C::Menu(key, open) => { if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.desktop_lyrics_menu = open.then_some(key);
                    } }
                    C::Advanced(open) => { if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.desktop_lyrics_advanced = open;
                        if !open && s.settings_workspace.active_anchor.as_deref().is_some_and(|id|matches!(id,
                            "desktop-line-gap"|"desktop-background-opacity"|"desktop-shadow"|"desktop-lyrics-advanced")) {
                            s.settings_workspace.active_anchor=None;
                        }
                    } }
                    C::Color(key) => {
                        let Some(rt) = self.runtime.clone() else { return; };
                        let current = match crate::desktop_lyrics_preferences::parsed(&rt.app().settings().snapshot()) {
                            Ok(s) => s, Err(e) => { self.report_error(e.to_string(),cx); return; }
                        };
                        let colors = current.palette_colors();
                        let active = key == "customActiveColor";
                        let initial = if active { colors.0.clone() } else { colors.1.clone() };
                        let task = cx.background_executor().spawn(async move {
                            twilight_windows::desktop_lyrics::choose_lyric_color(&initial)
                        });
                        cx.spawn(async move |weak,cx| {
                            let result = task.await;
                            let _ = weak.update(cx,|s,cx| {
                                match result {
                                    Ok(Some(color)) => {
                                        let mut next = current.clone();
                                        next.palette = twilight_windows::desktop_lyrics::DesktopLyricsPalette::Custom;
                                        next.custom_active_color = if active { color.clone() } else { colors.0 };
                                        next.custom_inactive_color = if active { colors.1 } else { color };
                                        let receipt = crate::desktop_lyrics_preferences::commit(rt.app(),&current,&next);
                                        if let Ok(mut state)=s.shared.lock() {state.settings_workspace.desktop_lyrics_error=receipt.error.unwrap_or_default();}
                                        s.sync_desktop_lyrics_preferences(cx);
                                    }
                                    Ok(None) => {},
                                    Err(e) => s.report_error(e,cx),
                                }
                            });
                        }).detach();
                    }
                    C::Patch(patch) => {
                        if let Some(rt) = &self.runtime {
                            let result = crate::desktop_lyrics_preferences::patch(rt.app(), patch);
                            if let Ok(mut s) = self.shared.lock() {
                                s.settings_workspace.desktop_lyrics_menu = None;
                                s.settings_workspace.desktop_lyrics_error = result.err().map(|e| e.to_string()).unwrap_or_default();
                            }
                            self.sync_desktop_lyrics_preferences(cx);
                        }
                    }
                }
                cx.notify();
            }
            Event::ToggleQuickSetup(open) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.quick_setup.open = open;
                }
            }
            Event::Relaunch => {
                if self.is_tour_mode {
                    return;
                }
                if let Some(rt) = &self.runtime {
                    let _ = rt.app().prepare_shutdown();
                }
                if let Ok(exe) = std::env::current_exe() {
                    #[cfg(target_os = "windows")]
                    {
                        let _ = build_relaunch_command(&exe, std::process::id()).spawn();
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = std::process::Command::new(exe).spawn();
                    }
                }
                crate::desktop_session::request(cx, SessionCommand::Quit);
            }
            Event::Hotkeys(cmd) => {
                self.handle_hotkeys_command(cmd, cx);
                cx.notify();
            }
            Event::Storage(cmd) => {
                self.handle_storage_command(cmd, _window, cx);
                cx.notify();
            }
            Event::DownloadFolderPicked(path) => {
                if let (Some(folder), Some(rt)) = (path, self.runtime.clone()) {
                    if let Err(err) = rt
                        .app()
                        .update_settings(|s| s.download_folder = folder)
                    {
                        if let Ok(mut st) = self.shared.lock() {
                            st.settings_workspace.storage_error = format!("保存下载目录失败：{err}");
                        }
                    } else if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.storage_error.clear();
                    }
                    self.refresh_settings_projection();
                    cx.notify();
                }
            }
            Event::CacheFolderPicked(path) => {
                if let (Some(folder), Some(rt)) = (path, self.runtime.clone()) {
                    for sub in MANAGED_MUSIC_CACHE_DIRS {
                        let _ = std::fs::create_dir_all(Path::new(&folder).join(sub));
                    }
                    if let Err(err) = rt.app().update_settings(|s| {
                        s.cache_path = folder.clone();
                        s.music_cache_path = folder;
                    }) {
                        if let Ok(mut st) = self.shared.lock() {
                            st.settings_workspace.storage_error = format!("保存缓存目录失败：{err}");
                        }
                    } else if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.storage_error.clear();
                    }
                    self.settings_domain.cache_dirty = true;
                    self.refresh_settings_projection();
                    self.schedule_cache_size_scan(cx);
                    cx.notify();
                }
            }
            Event::CacheBytesReady {
                gen_id,
                cache_bytes,
                loudness_bytes,
            } => {
                if self
                    .settings_domain
                    .apply_cache_scan_bytes(gen_id, cache_bytes, loudness_bytes)
                {
                    let bpm_bytes = self
                        .runtime
                        .as_ref()
                        .and_then(|rt| rt.app().playback().bpm_cache_size().ok());
                    if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.cache_bytes = cache_bytes;
                        st.settings_workspace.loudness_cache_bytes = loudness_bytes;
                        if let Some(bpm) = bpm_bytes {
                            st.settings_workspace.bpm_cache_bytes = bpm;
                        }
                    }
                    cx.notify();
                }
            }
            Event::ClearCacheConfirmed => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.settings_workspace.cache_clear_pending)
                {
                    return;
                }
                self.settings_domain.invalidate_cache_scan();
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.cache_clear_pending = true;
                    s.settings_workspace.storage_error.clear();
                }
                let settings = rt.app().settings().snapshot();
                let roots = dedup_cache_roots(&settings.cache_path, &rt.app().paths().cache_dir);
                let data_dir = rt.app().paths().data_dir.clone();
                let q = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let _ = rt.clear_network_playback_cache().await;
                    let result = tokio::task::spawn_blocking(move || {
                        clear_managed_cache_dirs(&roots)?;
                        twilight_gpu_fx::clear_fluid_cover_cache();
                        Ok::<(u64, u64), std::io::Error>((
                            measure_managed_cache_bytes(&roots),
                            measure_loudness_cache_bytes(&data_dir),
                        ))
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                    rt.artwork().retry_failed();
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::ClearCacheFinished(result)),
                    );
                })
                .detach();
                cx.notify();
            }
            Event::ClearCacheFinished(result) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.cache_clear_pending = false;
                    match &result {
                        Ok((cache_bytes, loudness_bytes)) => {
                            self.settings_domain
                                .cache_bytes
                                .store(*cache_bytes, Ordering::Relaxed);
                            self.settings_domain
                                .loudness_cache_bytes
                                .store(*loudness_bytes, Ordering::Relaxed);
                            s.settings_workspace.cache_bytes = *cache_bytes;
                            s.settings_workspace.loudness_cache_bytes = *loudness_bytes;
                            s.settings_workspace.storage_error.clear();
                        }
                        Err(err) => {
                            s.settings_workspace.storage_error = format!("清理缓存失败：{err}");
                        }
                    }
                }
                self.refresh_settings_projection();
                cx.notify();
            }
            Event::ClearLoudnessConfirmed => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.settings_workspace.loudness_clear_pending)
                {
                    return;
                }
                self.settings_domain.invalidate_cache_scan();
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.loudness_clear_pending = true;
                    s.settings_workspace.storage_error.clear();
                }
                let data_dir = rt.app().paths().data_dir.clone();
                let q = self.event_queue.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let result = tokio::task::spawn_blocking(move || {
                        clear_loudness_cache_files(&data_dir);
                        let _ = twilight_core::maintenance::clear_loudness_cache(rt.app(), None);
                        Ok::<u64, String>(measure_loudness_cache_bytes(&data_dir))
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::ClearLoudnessFinished(result)),
                    );
                })
                .detach();
                cx.notify();
            }
            Event::ClearLoudnessFinished(result) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.loudness_clear_pending = false;
                    match result {
                        Ok(loudness_bytes) => {
                            self.settings_domain
                                .loudness_cache_bytes
                                .store(loudness_bytes, Ordering::Relaxed);
                            s.settings_workspace.loudness_cache_bytes = loudness_bytes;
                            s.settings_workspace.storage_error.clear();
                        }
                        Err(err) => {
                            s.settings_workspace.storage_error =
                                format!("清理响度分析缓存失败：{err}");
                        }
                    }
                }
                self.refresh_settings_projection();
                cx.notify();
            }
            Event::SearchFallbackNotice(reason) => {
                self.settings_domain.search_fallback_notice_active = !reason.is_empty();
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.settings_notice = reason;
                }
                cx.notify();
            }
        }
    }

    fn handle_hotkeys_command(
        &mut self,
        cmd: twilight_ui::workspaces::settings_workspace::HotkeysSettingsCommand,
        cx: &mut Context<Self>,
    ) {
        use twilight_ui::workspaces::settings_workspace::HotkeysSettingsCommand as C;
        match cmd {
            C::ToggleGlobal(enabled) => self.change_boolean_setting("globalShortcuts", enabled, cx),
            C::ToggleDetails(open) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.settings_workspace.shortcut_details_open = open;
                    if !open
                        && st.settings_workspace.active_anchor.as_deref().is_some_and(|id| {
                            matches!(
                                id,
                                "shortcut-details"
                                    | "shortcut-bindings"
                                    | "media-keys"
                                    | "shortcut-status"
                            )
                        })
                    {
                        st.settings_workspace.active_anchor = None;
                    }
                }
            }
            C::ToggleShortcut(id, enabled) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Err(err) = rt.app().update_settings(|s| {
                    if enabled {
                        s.shortcut_enabled.remove(&id);
                    } else {
                        s.shortcut_enabled.insert(id, false);
                    }
                }) {
                    self.report_error(format!("保存快捷键开关失败：{err}"), cx);
                    return;
                }
                self.refresh_settings_projection();
            }
            C::SetBinding(key, accelerator) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let trimmed = accelerator.trim().to_string();
                if let Err(err) = twilight_win32::hotkeys::parse_accelerator(&trimmed) {
                    self.report_error(format!("无效的快捷键组合：{err}"), cx);
                    return;
                }
                if twilight_win32::hotkeys::is_command_palette_accelerator(&trimmed) {
                    self.report_error("Ctrl+K / ⌘K 已保留给应用内命令面板，已保留原值".into(), cx);
                    return;
                }
                if twilight_win32::hotkeys::is_close_window_accelerator(&trimmed) {
                    self.report_error("Ctrl+W / ⌘W 已保留给应用内关闭窗口，已保留原值".into(), cx);
                    return;
                }
                let snap = rt.app().settings().snapshot();
                let current_model = bindings_to_model(&snap.global_shortcut_bindings);
                if let Err(msg) =
                    twilight_ui::workspaces::settings_workspace::hotkeys_validate_binding(
                        &key,
                        &trimmed,
                        &current_model,
                    )
                {
                    self.report_error(msg, cx);
                    return;
                }
                if let Err(err) = rt.app().update_settings(|s| {
                    let mut m = bindings_to_model(&s.global_shortcut_bindings);
                    if m.set(&key, trimmed) {
                        apply_model_to_bindings(&m, &mut s.global_shortcut_bindings);
                    }
                }) {
                    self.report_error(format!("保存快捷键绑定失败：{err}"), cx);
                    return;
                }
                self.refresh_settings_projection();
            }
            C::ResetBinding(key) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let defaults = twilight_core::GlobalShortcutSettings::default();
                let def_model = bindings_to_model(&defaults);
                let Some(def_val) = def_model.get(&key).map(str::to_string) else {
                    return;
                };
                let current = bindings_to_model(&rt.app().settings().snapshot().global_shortcut_bindings);
                if let Err(msg) =
                    twilight_ui::workspaces::settings_workspace::hotkeys_validate_binding(
                        &key,
                        &def_val,
                        &current,
                    )
                {
                    self.report_error(msg, cx);
                    return;
                }
                if let Err(err) = rt.app().update_settings(|s| {
                    let mut m = bindings_to_model(&s.global_shortcut_bindings);
                    if m.set(&key, def_val) {
                        apply_model_to_bindings(&m, &mut s.global_shortcut_bindings);
                    }
                }) {
                    self.report_error(format!("恢复默认快捷键失败：{err}"), cx);
                    return;
                }
                self.refresh_settings_projection();
            }
            C::ResetAllBindings => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Err(err) = rt.app().update_settings(|s| {
                    s.global_shortcut_bindings = twilight_core::GlobalShortcutSettings::default();
                }) {
                    self.report_error(format!("恢复全部默认快捷键失败：{err}"), cx);
                    return;
                }
                self.refresh_settings_projection();
            }
        }
    }

    fn handle_storage_command(
        &mut self,
        cmd: twilight_ui::workspaces::settings_workspace::StorageSettingsCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use twilight_ui::workspaces::settings_workspace::StorageSettingsCommand as C;
        match cmd {
            C::NamingMenu(open) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.settings_workspace.download_naming_menu_open = open;
                }
            }
            C::AudioCacheMenu(open) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.settings_workspace.cache_audio_menu_open = open;
                }
            }
            C::ToggleDetails(open) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.settings_workspace.cache_details_open = open;
                    if !open
                        && st.settings_workspace.active_anchor.as_deref().is_some_and(|id| {
                            matches!(
                                id,
                                "cache-details"
                                    | "cache-cover"
                                    | "cache-lyrics"
                                    | "cache-metadata"
                                    | "cache-audio"
                                    | "cache-bpm"
                                    | "cache-loudness"
                            )
                        })
                    {
                        st.settings_workspace.active_anchor = None;
                    }
                }
            }
            C::ChooseDownloadFolder => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("选择下载目录".into()),
                });
                let queue = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await {
                        let picked = paths
                            .into_iter()
                            .next()
                            .map(|p| p.to_string_lossy().into_owned());
                        push_event(
                            &queue,
                            AppEvent::SettingsDomainEvent(Event::DownloadFolderPicked(picked)),
                        );
                    }
                })
                .detach();
            }
            C::ClearDownloadFolder => {
                if let Some(rt) = self.runtime.clone() {
                    if let Err(err) = rt.app().update_settings(|s| s.download_folder.clear()) {
                        if let Ok(mut st) = self.shared.lock() {
                            st.settings_workspace.storage_error = format!("清除下载目录失败：{err}");
                        }
                    } else if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.storage_error.clear();
                    }
                    self.refresh_settings_projection();
                }
            }
            C::SetDownloadNaming(naming) => {
                if let Some(rt) = self.runtime.clone() {
                    let mode = twilight_core::settings::DownloadNamingMode::from_str_id(&naming);
                    if let Err(err) = rt
                        .app()
                        .update_settings(|s| s.download_preferences.naming = mode)
                    {
                        self.report_error(format!("保存命名偏好失败：{err}"), cx);
                    }
                    if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.download_naming_menu_open = false;
                    }
                    self.refresh_settings_projection();
                }
            }
            C::ToggleEmbedMetadata(enabled) => {
                if let Some(rt) = self.runtime.clone() {
                    if let Err(err) = rt
                        .app()
                        .update_settings(|s| s.download_preferences.embed_metadata = enabled)
                    {
                        self.report_error(format!("保存下载设置失败：{err}"), cx);
                    }
                    self.refresh_settings_projection();
                }
            }
            C::ToggleSaveLyrics(enabled) => {
                if let Some(rt) = self.runtime.clone() {
                    if let Err(err) = rt
                        .app()
                        .update_settings(|s| s.download_preferences.save_lyrics = enabled)
                    {
                        self.report_error(format!("保存下载设置失败：{err}"), cx);
                    }
                    self.refresh_settings_projection();
                }
            }
            C::ChooseCacheFolder => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("选择缓存目录".into()),
                });
                let queue = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if let Ok(Ok(Some(paths))) = picker.await {
                        let picked = paths
                            .into_iter()
                            .next()
                            .map(|p| p.to_string_lossy().into_owned());
                        push_event(
                            &queue,
                            AppEvent::SettingsDomainEvent(Event::CacheFolderPicked(picked)),
                        );
                    }
                })
                .detach();
            }
            C::ResetCacheFolder => {
                if let Some(rt) = self.runtime.clone() {
                    if let Err(err) = rt.app().update_settings(|s| {
                        s.cache_path.clear();
                        s.music_cache_path.clear();
                    }) {
                        if let Ok(mut st) = self.shared.lock() {
                            st.settings_workspace.storage_error =
                                format!("恢复默认缓存目录失败：{err}");
                        }
                    } else if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.storage_error.clear();
                    }
                    self.settings_domain.cache_dirty = true;
                    self.refresh_settings_projection();
                    self.schedule_cache_size_scan(cx);
                }
            }
            C::ToggleCacheArtifact(kind, enabled) => {
                if let Some(rt) = self.runtime.clone() {
                    if let Err(err) = rt.app().update_settings(|s| match kind {
                        "cover" => s.cache_policy.cover = enabled,
                        "lyrics" => s.cache_policy.lyrics = enabled,
                        "metadata" => s.cache_policy.metadata = enabled,
                        _ => {}
                    }) {
                        self.report_error(format!("保存缓存策略失败：{err}"), cx);
                    }
                    self.refresh_settings_projection();
                }
            }
            C::SetStreamingAudioCachePolicy(val) => {
                if let Some(rt) = self.runtime.clone() {
                    let policy = if val == "off" {
                        twilight_core::StreamingAudioCachePolicy::Off
                    } else {
                        twilight_core::StreamingAudioCachePolicy::Provider
                    };
                    if let Err(err) = rt
                        .app()
                        .update_settings(|s| s.cache_policy.streaming_audio = policy)
                    {
                        self.report_error(format!("保存流媒体缓存策略失败：{err}"), cx);
                    }
                    if let Ok(mut st) = self.shared.lock() {
                        st.settings_workspace.cache_audio_menu_open = false;
                    }
                    self.refresh_settings_projection();
                }
            }
            C::RequestClearCache => {
                if self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.settings_workspace.cache_clear_pending)
                {
                    return;
                }
                let size = self.settings_domain.cache_bytes.load(Ordering::Relaxed);
                let msg = format!(
                    "当前估算：{}\n将删除封面、歌词、元数据和可复用流媒体缓存。用户固定的离线下载不会被删除。此操作不可恢复。",
                    twilight_ui::workspaces::settings_workspace::bpm_cache_size_label(size)
                );
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    "确认清理缓存？",
                    Some(&msg),
                    &[
                        gpui::PromptButton::Cancel("取消".into()),
                        gpui::PromptButton::Ok("清理".into()),
                    ],
                    cx,
                );
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if answer.await == Ok(1) {
                        push_event(&q, AppEvent::SettingsDomainEvent(Event::ClearCacheConfirmed));
                    }
                })
                .detach();
            }
            C::RequestClearLoudnessCache => {
                if self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.settings_workspace.loudness_clear_pending)
                {
                    return;
                }
                let size = self
                    .settings_domain
                    .loudness_cache_bytes
                    .load(Ordering::Relaxed);
                let msg = format!(
                    "当前估算：{}\n已测量的响度下次播放时会重新后台分析。此操作不可恢复。",
                    twilight_ui::workspaces::settings_workspace::bpm_cache_size_label(size)
                );
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    "确认清理 Loudnorm / 响度分析缓存？",
                    Some(&msg),
                    &[
                        gpui::PromptButton::Cancel("取消".into()),
                        gpui::PromptButton::Ok("清理".into()),
                    ],
                    cx,
                );
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if answer.await == Ok(1) {
                        push_event(
                            &q,
                            AppEvent::SettingsDomainEvent(Event::ClearLoudnessConfirmed),
                        );
                    }
                })
                .detach();
            }
        }
    }

    pub(super) fn change_boolean_setting(&mut self, key: &str, value: bool, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        if key == "ncmListeningSyncEnabled" {
            match runtime.set_ncm_listening_sync_enabled(value) {
                Ok(status) => {
                    if let Ok(mut state) = self.shared.lock() {
                        apply_ncm_sync_status(&mut state.settings_workspace.connections, status);
                    }
                    self.refresh_settings_projection();
                    cx.notify();
                }
                Err(error) => {
                    if let Ok(mut state) = self.shared.lock() {
                        state.settings_workspace.connections.ncm_sync_error = error.to_string();
                    }
                    self.report_error(error.to_string(), cx);
                }
            }
            return;
        }
        let previous = runtime.app().settings().snapshot();
        let mut next = previous.clone();
        match key {
            "globalShortcuts" | "global_shortcuts" => next.global_shortcuts = value,
            "taskbarThumbarButtonsEnabled" => next.taskbar_thumbar_buttons_enabled = value,
            "autoCheckLogin" => next.auto_check_login = value,
            "discordRpcEnabled" => next.discord_rpc_enabled = value,
            "remotePluginManagement" => next.remote_plugin_management = value,
            "telemetryEnabled" | "telemetry_enabled" => next.telemetry_enabled = value,
            "proxyAllowDirectFallback" => next.proxy_allow_direct_fallback = value,
            "developerMode" => next.developer_mode = value,
            _ => {
                if let Err(error) = twilight_core::settings_commands::set_boolean(&mut next, key, value) {
                    self.report_error(error.to_string(), cx);
                    return;
                }
            }
        }
        if matches!(key,"wasapiExclusive"|"wasapi_exclusive"){
            if self.wizard.route_pending{return}self.wizard.route_pending=true;
            let rt=runtime.clone(); let q=self.event_queue.clone();gpui_tokio::Tokio::spawn(cx,async move{
                let r=tokio::task::spawn_blocking(move||rt.app().playback().edit_output(rt.app().settings(),None,Some(value))).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));push_event(&q,AppEvent::AudioRouteSaved(r));
            }).detach();return;
        }
        let launch_setting = matches!(key, "launchAtLogin" | "launch_at_login");
        if key == "dspEnabled" {
            let Some(native) = runtime.app().playback().native() else {
                self.report_error("音频引擎不可用，DSP 设置未更改".into(), cx);
                return;
            };
            let base = native.dsp.rack_state();
            let mut draft = base.clone();
            draft.processing.dsp_enabled = value;
            draft.processing.direct_mode = !value;
            draft.graph.enabled = value;
            draft.graph.bypass_all = !value;
            match runtime.app().save_dsp_rack(&base, draft) {
                Ok((state, ack)) => {
                    if self.dsp_draft.as_ref().is_none_or(|d| !d.dirty()) {
                        self.load_confirmed_rack(state, ack);
                    }
                    self.refresh_settings_projection();
                }
                Err(e) => self.report_error(e.to_string(), cx),
            }
            return;
        }
        if launch_setting {
            if let Err(error) = twilight_win32::hotkeys::apply_auto_launch(value, None) {
                self.report_error(format!("设置自动启动失败：{error}"), cx);
                return;
            }
        }
        if let Err(error) = runtime.app().update_settings(|settings| *settings = next) {
            if launch_setting {
                let _ = twilight_win32::hotkeys::apply_auto_launch(previous.launch_at_login, None);
            }
            self.report_error(crate::localization::settings_save_error(runtime.app().resolved_locale(), error), cx);
            return;
        }
        self.refresh_settings_projection();
        if matches!(key, "useCoverTheme" | "use_cover_theme") {
            if let Ok(mut g) = self.shared.lock() {
                g.appearance_workspace.cover_accent_enabled = value;
            }
            ActiveThemeState::update_global(cx, |theme| {
                if !value {
                    theme.cover_accent_color = None;
                }
            });
            self.sync_shell_chrome(cx);
        }
        if matches!(key, "windowTransparency" | "window_transparency") {
            ActiveThemeState::update_global(cx, |theme| {
                theme.window_transparency.enabled = value;
            });
            self.sync_shell_chrome(cx);
        }
        if key == "metadataNcmFallback" {
            self.read_metadata_policy(cx);
        }
        if matches!(key, "desktopLyrics" | "desktop_lyrics_enabled") {
            if value {
                self.open_or_focus_desktop_lyrics(cx);
            } else {
                self.close_desktop_lyrics(cx);
            }
        }
        if key == "discordRpcEnabled" {
            crate::desktop_session::request(cx, SessionCommand::SetDiscordRpcEnabled(value));
        }
        if matches!(key, "telemetryEnabled" | "telemetry_enabled") {
            crate::desktop_session::request(cx, SessionCommand::SetTelemetryEnabled(value));
            if let Some(ctx) = cx.try_global::<SessionContext>() {
                ctx.debug_session.set_telemetry_enabled(value);
            }
        }
        if key == "proxyAllowDirectFallback" {
            let rt = runtime.clone();
            gpui_tokio::Tokio::spawn(cx, async move {
                rt.refresh_proxy_preferences().await;
            })
            .detach();
        }
        if key == "developerMode" {
            self.settings_domain.plugin_forms_loaded = false;
            self.schedule_plugin_forms_load(cx);
        }
    }

    pub(super) fn read_metadata_policy(&self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let g = {
            let Ok(mut state) = self.shared.lock() else {
                return;
            };
            let m = &mut state.settings_workspace.music_metadata;
            m.policy_read += 1;
            if !m.open {
                m.policy_loading = false;
                return;
            }
            m.policy_loading = true;
            m.policy_read
        };
        let queue = self.event_queue.clone();
        #[cfg(all(windows,feature="visual-tests"))]
        let probe=METADATA_POLICY_PROBE.lock().unwrap().take();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result=rt.requested_metadata_policy().await.map_err(|e|e.to_string());
            #[cfg(all(windows,feature="visual-tests"))]
            if let Some(release)=probe{let _=release.await;}
            push_event(&queue,AppEvent::MetadataPolicy(g,result));
        })
        .detach();
    }
    pub(super) fn refresh_settings_projection(&self) {
        if let (Some(runtime), Ok(mut state)) = (&self.runtime, self.shared.lock()) {
            let launch = self
                .settings_domain
                .launch_snapshot
                .get_or_init(|| runtime.app().settings().snapshot());
            project_settings(runtime, &mut state.settings_workspace);
            let live = runtime.app().settings().snapshot();
            state.settings_workspace.restart_reasons = compute_restart_reasons_for(&live, launch, runtime.app().resolved_locale());
            state.settings_workspace.cache_bytes =
                self.settings_domain.cache_bytes.load(Ordering::Relaxed);
            state.settings_workspace.loudness_cache_bytes = self
                .settings_domain
                .loudness_cache_bytes
                .load(Ordering::Relaxed);
        }
    }

    pub(super) fn start_library_scan(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        match runtime.app().scan_service().scan_configured(ScanMode::Full) {
            Ok(_) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.library_diagnostics_open = true;
                    state.settings_workspace.library_reset_message.clear();
                    project_scan(
                        &runtime.app().scan_service().snapshot(),
                        &mut state.settings_workspace,
                    );
                }
            }
            Err(error) => self.report_error(error.to_string(), cx),
        }
    }

    pub(super) fn dispatch_settings_event(
        &mut self,
        event: AppEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AppEvent::AudioRouteSaved(r)=>{self.wizard.route_pending=false;if let Err(e)=r{self.report_error(e,cx)}self.refresh_settings_projection();},
            AppEvent::OnboardingOpen | AppEvent::GeneralSettings(GeneralSettingsCommand::ReplayWelcome) => {
                self.open_welcome(twilight_pages::welcome::WelcomeReason::Replay, window, cx);
            }
            AppEvent::OnboardingResult(reply)=>self.onboarding_result(reply,window,cx),
            AppEvent::SettingsTarget(section, anchor) => {
                let clear_fallback_notice =
                    std::mem::take(&mut self.settings_domain.search_fallback_notice_active);
                if let Ok(mut state) = self.shared.lock() {
                    if clear_fallback_notice {
                        state.settings_workspace.settings_notice.clear();
                    }
                    if section==SettingsSectionKey::Interface && state.settings_workspace.active_section!=section{
                        state.live_bar.update(cx,|v,cx|{v.begin();cx.notify()});
                        state.inline_mini.update(cx,|v,cx|{v.begin_session();cx.notify()});
                    }
                    if section==SettingsSectionKey::Interface&&let Some(id)=&anchor{
                        let bar_anchor = match id.as_str() {
                            "player-bar-behavior-details" => "player-page-mode",
                            "player-bar-layout-details" => "player-bar-layout",
                            other => other,
                        };
                        state.live_bar.update(cx,|v,cx|{v.reveal(bar_anchor);cx.notify()});
                        state.inline_mini.update(cx,|v,cx|{v.reveal(id);cx.notify()});
                    }
                    let settings = &mut state.settings_workspace;
                    settings.active_section = section;
                    let from_search = anchor.is_some() && !settings.search_query.trim().is_empty();
                    settings.search_query.clear();
                    settings.anchor_revision += 1;
                    settings.search_anchor_revision = from_search.then_some(settings.anchor_revision);
                    settings.active_anchor = anchor.clone();
                    if let Some(anchor) = anchor {
                        if anchor == "shortcut-details" {
                            settings.shortcut_details_open = true;
                        }
                        if anchor == "cache-details" {
                            settings.cache_details_open = true;
                        }
                        let items =
                            twilight_ui::workspaces::settings_workspace::DEFAULT_SETTINGS_SEARCH_ITEMS;
                        if let Some(item) = items.iter().find(|item| item.id == anchor) {
                            let fb_disclosures = item
                                .fallback_id
                                .and_then(|fb_id| items.iter().find(|it| it.id == fb_id))
                                .map(|fb_item| fb_item.disclosure_ids);
                            for disclosure_ids in
                                [Some(item.disclosure_ids), fb_disclosures].into_iter().flatten()
                            {
                                if disclosure_ids.contains(&"scan-diagnostics") {
                                    state.settings_workspace.library_diagnostics_open = true;
                                }
                                if disclosure_ids.contains(&"music-metadata") {
                                    state.settings_workspace.music_metadata.open = true;
                                }
                                if disclosure_ids.contains(&"shortcut-details") {
                                    state.settings_workspace.shortcut_details_open = true;
                                }
                                if disclosure_ids.contains(&"cache-details") {
                                    state.settings_workspace.cache_details_open = true;
                                }
                                if disclosure_ids.contains(&"mini-player") {
                                    state.inline_mini.update(cx, |v, cx| {
                                        v.expand();
                                        cx.notify();
                                    });
                                }
                                if disclosure_ids.contains(&"player-bar-behavior-details") {
                                    state.live_bar.update(cx, |v, cx| {
                                        v.reveal("player-page-mode");
                                        cx.notify();
                                    });
                                }
                                if disclosure_ids.contains(&"player-bar-layout-details") {
                                    state.live_bar.update(cx, |v, cx| {
                                        v.reveal("player-bar-layout");
                                        cx.notify();
                                    });
                                }
                                if disclosure_ids.contains(&"external-connections") {
                                    state.settings_workspace.connections.external_connections_open = true;
                                }
                                if disclosure_ids.contains(&"network-proxy") {
                                    state.settings_workspace.connections.network_proxy_open = true;
                                }
                                if disclosure_ids.contains(&"plugin-settings") {
                                    state.settings_workspace.system.plugin_settings_open = true;
                                }
                                if disclosure_ids.contains(&"developer-options") {
                                    state.settings_workspace.system.developer_options_open = true;
                                }
                                if disclosure_ids.contains(&"theme-customization") {
                                    state.settings_workspace.appearance.accent_disclosure_open = true;
                                }
                                if disclosure_ids.contains(&"window-transparency-details") {
                                    state.settings_workspace.appearance.transparency_disclosure_open = true;
                                }
                            }
                        }
                    }
                }
                if section == SettingsSectionKey::Storage {
                    self.refresh_settings_projection();
                }
                if matches!(section, SettingsSectionKey::Hotkeys | SettingsSectionKey::Overview) {
                    self.sync_hotkey_statuses(cx);
                }
                if matches!(section, SettingsSectionKey::Storage | SettingsSectionKey::Overview) {
                    self.schedule_cache_size_scan(cx);
                }
            }
            AppEvent::SettingsSearchKey(key) => {
                let target = if let Ok(mut state) = self.shared.lock() {
                    let settings = &mut state.settings_workspace;
                    let matches =
                        twilight_ui::workspaces::search_settings_items(&settings.search_query);
                    if matches.is_empty() {
                        None
                    } else if key == "enter" {
                        let item = matches[settings.search_selected.min(matches.len() - 1)];
                        Some((
                            item.section,
                            Some(if item.id.is_empty() { "@settings-section" } else { item.id }.to_owned()),
                        ))
                    } else {
                        let delta = if key == "up" { -1 } else { 1 };
                        settings.search_selected = (settings.search_selected as isize + delta)
                            .rem_euclid(matches.len() as isize)
                            as usize;
                        settings.search_scroll_revision += 1;
                        None
                    }
                } else {
                    None
                };
                if let Some((section, anchor)) = target {
                    push_event(&self.event_queue, AppEvent::SettingsTarget(section, anchor));
                }
            }
            AppEvent::SettingsSearchHover(index) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.search_selected = index;
                }
            }
            AppEvent::SettingsSection(sec) => {
                let clear_fallback_notice =
                    std::mem::take(&mut self.settings_domain.search_fallback_notice_active);
                if let Ok(mut g) = self.shared.lock() {
                    if clear_fallback_notice {
                        g.settings_workspace.settings_notice.clear();
                    }
                    if sec == SettingsSectionKey::Interface
                        && g.settings_workspace.active_section != sec
                    {
                        g.live_bar.update(cx,|v,cx|{v.begin();cx.notify()});
                        g.inline_mini.update(cx, |v, cx| {
                            v.begin_session();
                            cx.notify()
                        });
                    }
                    g.settings_workspace.active_section = sec;
                }
                if sec == SettingsSectionKey::Storage {
                    self.refresh_settings_projection();
                }
                if matches!(sec, SettingsSectionKey::Hotkeys | SettingsSectionKey::Overview) {
                    self.sync_hotkey_statuses(cx);
                }
                if matches!(sec, SettingsSectionKey::Storage | SettingsSectionKey::Overview) {
                    self.schedule_cache_size_scan(cx);
                }
            }
            AppEvent::SettingsSearch(q) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.settings_workspace.search_query = q;
                    g.settings_workspace.search_selected = 0;
                }
            }
            AppEvent::AddLibraryFolder => {
                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: true,
                    prompt: Some("添加音乐文件夹".into()),
                });
                let queue = self.event_queue.clone();
                cx.spawn(async move |_, _| match picker.await {
                    Ok(Ok(Some(paths))) => push_event(
                        &queue,
                        AppEvent::SetLibraryFolders(
                            paths
                                .into_iter()
                                .map(|path| path.to_string_lossy().into_owned())
                                .collect(),
                        ),
                    ),
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => push_event(&queue, AppEvent::RuntimeError(error.to_string())),
                    Err(error) => push_event(&queue, AppEvent::RuntimeError(error.to_string())),
                })
                .detach();
            }
            AppEvent::SetLibraryFolders(folders) => {
                if let Some(runtime) = self.runtime.clone() {
                    match runtime.app().update_settings(|settings| {
                        for folder in folders {
                            if !settings.library_folders.contains(&folder) {
                                settings.library_folders.push(folder);
                            }
                        }
                    }) {
                        Ok(_) => {
                            self.refresh_settings_projection();
                            self.start_library_scan(cx);
                        }
                        Err(error) => self.report_error(error.to_string(), cx),
                    }
                }
            }
            AppEvent::RemoveLibraryFolder(folder) => {
                if let Some(runtime) = self.runtime.clone() {
                    match runtime.app().update_settings(|settings| {
                        settings.library_folders.retain(|path| path != &folder)
                    }) {
                        Ok(_) => self.refresh_settings_projection(),
                        Err(error) => self.report_error(error.to_string(), cx),
                    }
                }
            }
            AppEvent::ScanLibrary => self.start_library_scan(cx),
            AppEvent::SetSleepDefault(index, raw) => {
                if let Some(runtime) = &self.runtime {
                    let value = if raw.trim().is_empty() {
                        Some(0.)
                    } else {
                        raw.trim().parse::<f64>().ok().filter(|v| v.is_finite())
                    };
                    if let Some(value) = value {
                        let result = runtime.app().update_settings(|s| {
                            if index == 0 {
                                s.sleep_timer.default_minutes =
                                    value.trunc().clamp(1., 720.) as u32;
                            } else {
                                s.sleep_timer.fade_seconds = value.trunc().clamp(0., 120.) as u32;
                            }
                        });
                        if let Err(e) = result {
                            if let Ok(mut state) = self.shared.lock() {
                                state.settings_workspace.sleep_input_revisions[index] += 1;
                            }
                            self.report_error(format!("睡眠定时器设置保存失败：{e}"), cx);
                        }
                    }
                    self.refresh_settings_projection();
                }
            }
            AppEvent::SetGenreSeparators(value) => {
                if let Some(runtime) = &self.runtime {
                    let result = runtime
                        .app()
                        .update_settings(|settings| settings.genre_separators = value);
                    if let Ok(mut state) = self.shared.lock() {
                        state.settings_workspace.genre_input_revision += 1;
                    }
                    self.refresh_settings_projection();
                    match result {
                        Ok(_) => self.refresh_library(cx),
                        Err(error) => self.report_error(format!("流派分隔符保存失败：{error}"), cx),
                    }
                }
            }
            AppEvent::RequestBpmClear => {
                let Some(rt)=&self.runtime else{return};
                if self.shared.lock().is_ok_and(|s|s.settings_workspace.bpm_clear_pending){return}
                let size=match rt.app().playback().bpm_cache_size(){Ok(s)=>s,Err(e)=>{self.report_error(e.to_string(),cx);return}};
                let msg=format!("当前估算：{}\n已分析的歌曲下次播放时会重新后台分析。此操作不可恢复。",twilight_ui::workspaces::settings_workspace::bpm_cache_size_label(size));
                let answer=window.prompt(gpui::PromptLevel::Warning,"确认清理 BPM 分析缓存？",Some(&msg),&[gpui::PromptButton::Cancel("取消".into()),gpui::PromptButton::Ok("清理".into())],cx);
                let q=self.event_queue.clone();cx.spawn(async move |_,_|{if answer.await==Ok(1){push_event(&q,AppEvent::ConfirmBpmClear);}}).detach();
            }
            AppEvent::ConfirmBpmClear=>{
                let Some(rt)=self.runtime.clone() else{return};
                if let Ok(mut s)=self.shared.lock(){if s.settings_workspace.bpm_clear_pending{return}s.settings_workspace.bpm_clear_pending=true;}
                let q=self.event_queue.clone();gpui_tokio::Tokio::spawn(cx,async move{
                    let result=tokio::task::spawn_blocking(move||rt.app().playback().clear_bpm_cache()).await.map_err(|e|e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));push_event(&q,AppEvent::BpmClearFinished(result));
                }).detach();cx.notify();
            }
            AppEvent::BpmClearFinished(result)=>{
                if let Ok(mut s)=self.shared.lock(){s.settings_workspace.bpm_clear_pending=false;}
                match result{Ok(())=>{
                    let tag=self.runtime.as_ref().and_then(|rt|{let snap=rt.app().playback().snapshot();let entry=snap.window.as_ref()?.current.as_ref()?;if let Some(t)=entry.track.as_ref(){return rt.app().db().read(|c|twilight_core::twilight_db::music_search::track_data(c,t)).ok()?["bpm"].as_f64()}
                      serde_json::from_str::<serde_json::Value>(entry.snapshot_json.as_deref()?).ok()?["bpm"].as_f64()});
                    self.playing_music.update(cx,|p,cx|{let mut m=p.instrument_metadata().clone();m.metadata_bpm=tag;p.set_instrument_metadata(m);cx.notify();});
                },Err(e)=>self.report_error(format!("清理 BPM 分析缓存失败：{e}"),cx)}
                self.refresh_settings_projection();cx.notify();
            }
            AppEvent::RequestLibraryReset(revision) => {
                if self
                    .shared
                    .lock()
                    .is_ok_and(|s| s.settings_workspace.library_reset_pending)
                {
                    return;
                }
                let prompt = window.prompt(
                    gpui::PromptLevel::Warning,
                    "确定重置媒体库吗？",
                    Some("将清空本地媒体库索引和当前界面中的全部本地曲目。\n\n不会删除磁盘上的音乐文件，也不会删除播放列表；之后可通过“完整重扫”重新建立媒体库。"),
                    &[gpui::PromptButton::Cancel("取消".into()), gpui::PromptButton::Ok("重置库".into())], cx,
                );
                let queue = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if prompt.await == Ok(1) {
                        push_event(&queue, AppEvent::ConfirmLibraryReset(revision));
                    }
                })
                .detach();
            }
            AppEvent::ConfirmLibraryReset(revision) => {
                if let Some(runtime) = self.runtime.clone() {
                    if let Ok(mut state) = self.shared.lock() {
                        if state.settings_workspace.library_reset_pending {
                            return;
                        }
                        state.settings_workspace.library_reset_pending = true;
                        state.settings_workspace.library_reset_message.clear();
                    }
                    let queue = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let result = tokio::task::spawn_blocking(move || {
                            runtime.app().scan_service().reset_library(revision)
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| {
                            r.map_err(|e| match e {
                                twilight_core::CoreError::Db(
                                    twilight_core::twilight_db::DbError::StaleRevision { .. },
                                ) => "媒体库已发生变化，请检查最新内容后重新确认重置".into(),
                                _ => e.to_string(),
                            })
                        });
                        push_event(&queue, AppEvent::LibraryResetFinished(result));
                    })
                    .detach();
                }
            }
            AppEvent::LibraryResetFinished(result) => {
                if result.is_ok() {self.local_pages.update(cx,|v,_|v.model.catalog_notice.clear());}
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.library_reset_pending = false;
                    if let Ok(result) = &result {
                        state.settings_workspace.library_reset_message = format!(
                            "媒体库已重置，已从索引移除 {} 首曲目；磁盘文件未删除。",
                            result.removed_tracks
                        );
                    }
                }
                match result {
                    Ok(_) => self.refresh_library(cx),
                    Err(error) => self.report_error(format!("重置媒体库失败：{error}"), cx),
                }
            }
            AppEvent::MetadataLegacyRead(result) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.music_metadata.rereading_legacy = false;
                }
                if let Err(e) = result {
                    self.report_error(e, cx);
                }
                self.consent.invalidate();
                self.read_metadata_policy(cx);
            }
            AppEvent::MetadataLegacyCompleted(result) => {
                if let Ok(mut state) = self.shared.lock() {
                    let m = &mut state.settings_workspace.music_metadata;
                    m.rereading_legacy = false;
                    m.offline_message = match &result {
                        Ok(r) => format!("离线迁移完成：{} 个录音，已取消 {} 个未提交的平台批次。当前资料已独立使用。", r.recordings, r.cancelled_imports),
                        Err(e) => format!("离线迁移失败：{e}"),
                    };
                }
                self.consent.invalidate();
                self.read_metadata_policy(cx);
                if result.is_ok() { self.refresh_library(cx); }
            }
            AppEvent::MetadataConsent(event) => self.finish_metadata_consent(event, cx),
            AppEvent::MetadataPolicy(g, result) => {
                if let Ok(mut state) = self.shared.lock() {
                    let m = &mut state.settings_workspace.music_metadata;
                    if g == m.policy_read {
                        m.policy_loading = false;
                        match result.and_then(|v| {
                            serde_json::from_value(v["options"].clone())
                                .map(|options| {
                                    (
                                        options,
                                        v["message"].as_str().unwrap_or("").to_owned(),
                                        v["blocker"].as_str().unwrap_or("").to_owned(),
                                    )
                                })
                                .map_err(|e| e.to_string())
                        }) {
                            Ok((options, message, blocker)) => {
                                m.source_options = options;
                                m.policy_message = message;
                                m.source_blocker=match blocker.as_str(){
                                    "unverified_snapshot"=>"自动资料任务正在等待核对旧版曲库的历史范围。",
                                    "platform_staging"=>"旧版平台曲库尚未完成导入。请在原版完成或取消导入后，重新读取曲库。",
                                    "multiple_histories"=>"多个旧版曲库保存了不同的回填范围，自动任务已暂缓。请分别迁移各自的资料。",
                                    "pending_projection"=>"旧版曲库还有未发布的目录条目。请在原版完成索引后，重新读取曲库。",
                                    _=>""
                                }.into();
                                m.can_reread_legacy = !m.source_blocker.is_empty()
                                    && blocker != "multiple_histories"
                                    && self.runtime.as_ref().is_some_and(|rt| {
                                        rt.app().paths().legacy_userdata_dir.is_some()
                                    });
                                m.can_complete_legacy = m.can_reread_legacy
                                    && matches!(blocker.as_str(), "pending_projection" | "platform_staging" | "unverified_snapshot");
                                m.policy_error.clear();
                            }
                            Err(e) => {
                                m.source_options.clear();
                                m.policy_message.clear();
                                m.policy_error = format!("资料源读取失败：{e}");
                            }
                        }
                    }
                }
            }
            AppEvent::MusicMetadata(command) => match command {
                MusicMetadataCommand::Availability => self.read_metadata_policy(cx),
                MusicMetadataCommand::Configuration => {
                    if let Ok(mut state) = self.shared.lock() {
                        let m = &mut state.settings_workspace.music_metadata;
                        m.configuration_open = !m.configuration_open;
                    }
                }
                MusicMetadataCommand::ToggleOpen => {
                    if let Ok(mut state) = self.shared.lock() {
                        state.settings_workspace.music_metadata.open =
                            !state.settings_workspace.music_metadata.open;
                    }
                    self.read_metadata_policy(cx);
                }
                MusicMetadataCommand::ReconcileLegacy => {
                    let Some(rt) = self.runtime.clone() else {
                        return;
                    };
                    let Some(path) = rt.app().paths().legacy_userdata_dir.clone() else {
                        return;
                    };
                    if let Ok(mut state) = self.shared.lock() {
                        let m = &mut state.settings_workspace.music_metadata;
                        if !m.can_reread_legacy || m.rereading_legacy {
                            return;
                        }
                        m.rereading_legacy = true;
                    }
                    let q = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let r = tokio::task::spawn_blocking(move || {
                            rt.app().sync_legacy_userdata_now(&path)
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| e.to_string()))
                        .and_then(|r| {
                            if r.found {
                                Ok(())
                            } else {
                                Err("未找到配置的旧版曲库，请检查来源目录。".into())
                            }
                        });
                        push_event(&q, AppEvent::MetadataLegacyRead(r));
                    })
                    .detach()
                }
                MusicMetadataCommand::CompleteLegacyOffline => {
                    if let Ok(mut s)=self.shared.lock() {
                        let m=&mut s.settings_workspace.music_metadata;
                        if m.can_complete_legacy && !m.rereading_legacy {m.offline_confirmation=true;}
                    }
                }
                MusicMetadataCommand::CancelLegacyOffline => {
                    if let Ok(mut s)=self.shared.lock() {s.settings_workspace.music_metadata.offline_confirmation=false;}
                }
                MusicMetadataCommand::ConfirmLegacyOffline => {
                    let Some(rt) = self.runtime.clone() else { return; };
                    if let Ok(mut s) = self.shared.lock() {
                        let m = &mut s.settings_workspace.music_metadata;
                        if !m.can_complete_legacy || m.rereading_legacy || !m.offline_confirmation { return; }
                        m.offline_confirmation = false;
                        m.rereading_legacy = true;
                        m.offline_message = "正在私有副本中完成索引…".into();
                    }
                    let q = self.event_queue.clone();
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let r = tokio::task::spawn_blocking(move || rt.app().complete_legacy_catalog_offline())
                            .await.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
                        push_event(&q, AppEvent::MetadataLegacyCompleted(r));
                    }).detach();
                }
                MusicMetadataCommand::LanguageMenu(open) => {
                    if let Ok(mut state) = self.shared.lock() {
                        state.settings_workspace.music_metadata.language_menu_open = open;
                    }
                }
                MusicMetadataCommand::AcoustidLink => {
                    let Some(rt) = self.runtime.clone() else { return; };
                    if let Ok(mut s) = self.shared.lock() {
                        let m = &mut s.settings_workspace.music_metadata;
                        if m.acoustid_busy { return; }
                        m.acoustid_busy = true;
                        m.acoustid_error.clear();
                    }
                    let (q, shared) = (self.event_queue.clone(), self.shared.clone());
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let linked = rt.acoustid_link().await;
                        let ok = linked.is_ok();
                        if let Ok(mut s) = shared.lock() {
                            let m = &mut s.settings_workspace.music_metadata;
                            m.acoustid_busy = false;
                            if let Err(error) = &linked { m.acoustid_error = error.to_string(); }
                        }
                        push_event(&q, AppEvent::MusicMetadata(if ok { MusicMetadataCommand::AcoustidOpen } else { MusicMetadataCommand::AcoustidRefresh }));
                        // The runtime watches for the approval; show it when it lands.
                        let mut last = rt.acoustid_account();
                        while ok && last.pending() {
                            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                            let now = rt.acoustid_account();
                            if now != last { push_event(&q, AppEvent::MusicMetadata(MusicMetadataCommand::AcoustidRefresh)); }
                            last = now;
                        }
                    }).detach();
                }
                MusicMetadataCommand::AcoustidOpen => {
                    self.refresh_settings_projection();
                    let url = self.shared.lock().map(|s| s.settings_workspace.music_metadata.acoustid_url.clone()).unwrap_or_default();
                    // Only AcoustID's own approval page, whatever the service answered.
                    if url.starts_with("https://acoustid.org/") { cx.open_url(&url); }
                }
                MusicMetadataCommand::AcoustidUnlink => {
                    let Some(rt) = self.runtime.clone() else { return; };
                    if let Err(error) = rt.acoustid_unlink() { self.report_error(error.to_string(), cx); }
                    if let Ok(mut s) = self.shared.lock() { s.settings_workspace.music_metadata.acoustid_error.clear(); }
                    self.refresh_settings_projection();
                }
                MusicMetadataCommand::AcoustidRefresh => self.refresh_settings_projection(),
                MusicMetadataCommand::FanartOpen => cx.open_url("https://fanart.tv/"),
                change => {
                    if let Some(runtime) = &self.runtime {
                        let options = self
                            .shared
                            .lock()
                            .map(|s| s.settings_workspace.music_metadata.source_options.clone())
                            .unwrap_or_default();
                        if let MusicMetadataCommand::AddSource(id) = &change {
                            if !options.iter().any(|o| o.provider == *id && o.available) {
                                return;
                            }
                            let prefs = runtime.app().settings().snapshot().music_identification;
                            if !prefs.sources.contains(id) && prefs.sources.len() >= 16 {
                                self.report_error(
                                    "最多选择 16 个资料源，请先取消一个。".into(),
                                    cx,
                                );
                                return;
                            }
                        }
                        let result = runtime.app().update_settings(|settings| {
                            let prefs = &mut settings.music_identification;
                            match change {
                                MusicMetadataCommand::EnableAll => {
                                    prefs.enable_all();
                                    prefs
                                        .sources
                                        .extend(options.iter().map(|o| o.provider.clone()));
                                    prefs.normalize();
                                }
                                MusicMetadataCommand::AddSource(id) => {
                                    if !prefs.sources.contains(&id) {
                                        prefs.sources.push(id);
                                    }
                                }
                                MusicMetadataCommand::Language(language) => {
                                    prefs.language = (!language.is_empty()).then_some(language)
                                }
                                MusicMetadataCommand::RemoveSource(source) => {
                                    prefs.sources.retain(|id| id != &source)
                                }
                                _ => unreachable!(),
                            }
                        });
                        match result {
                            Ok(_) => self.refresh_settings_projection(),
                            Err(error) => self.report_error(error.to_string(), cx),
                        }
                        if let Ok(mut state) = self.shared.lock() {
                            state.settings_workspace.music_metadata.language_menu_open = false;
                        }
                        self.read_metadata_policy(cx);
                    }
                }
            },
            AppEvent::ToggleLibraryDiagnostics => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.library_diagnostics_open =
                        !state.settings_workspace.library_diagnostics_open;
                }
            }
            AppEvent::ControlLibraryScan(command) => {
                if let Some(runtime) = &self.runtime {
                    let service = runtime.app().scan_service();
                    let result = match command {
                        LibraryScanCommand::Pause(id) => service.pause(id),
                        LibraryScanCommand::Resume(id) => service.resume(id),
                        LibraryScanCommand::Cancel(id) => service.cancel(id),
                    };
                    if let Err(error) = result {
                        self.report_error(error.to_string(), cx);
                    }
                }
            }
            AppEvent::GeneralSettings(GeneralSettingsCommand::LanguageMenu(open)) => {
                if let Ok(mut state) = self.shared.lock() {
                    state.settings_workspace.language_ui.open = open;
                }
            }
            AppEvent::GeneralSettings(command) => {
                if let Some(runtime) = self.runtime.clone() {
                    let chrome_changed = matches!(&command, GeneralSettingsCommand::Language(_) | GeneralSettingsCommand::FrontendEdition(_));
                    let result: anyhow::Result<_> = (|| match command {
                        GeneralSettingsCommand::Language(value) => {
                            Ok(crate::localization::save_preference(runtime.app(), &value)?)
                        }
                        GeneralSettingsCommand::LanguageMenu(_) => unreachable!("handled above"),
                        GeneralSettingsCommand::ReplayWelcome => unreachable!("handled above"),
                        GeneralSettingsCommand::FrontendEdition(value) => {
                            let edition = serde_json::from_value(serde_json::Value::String(value))?;
                            Ok(runtime
                                .app()
                                .update_settings(|settings| settings.frontend_edition = edition)?)
                        }
                        GeneralSettingsCommand::TrackActivation(value) => {
                            let mode = serde_json::from_value(serde_json::Value::String(value))?;
                            Ok(runtime.app().update_settings(|settings| {
                                settings.track_activation_mode = mode
                            })?)
                        }
                        GeneralSettingsCommand::HomeMode(value) => {
                            let mode = serde_json::from_value(serde_json::Value::String(value))?;
                            Ok(runtime
                                .app()
                                .update_settings(|settings| settings.home_page_mode = mode)?)
                        }
                    })();
                    match result {
                        Ok(settings) => {
                            if self
                                .runtime_error
                                .as_deref()
                                .is_some_and(crate::localization::is_settings_save_error)
                            {
                                self.runtime_error = None;
                            }
                            self.local_pages.update(cx, |view, cx| {
                                view.model.home_page_mode = settings.home_page_mode;
                                cx.notify();
                            });
                            self.apply_frontend_edition(settings.frontend_edition, cx);
                            self.refresh_settings_projection();
                            if chrome_changed {
                                self.sync_shell_chrome(cx);
                            }
                        }
                        Err(error) => self.report_error(crate::localization::settings_save_error(runtime.app().resolved_locale(), error), cx),
                    }
                }
            }
            AppEvent::WindowLifecycle(command) => {
                let close = matches!(&command, WindowLifecycleCommand::CloseBehavior(_));
                match command {
                    WindowLifecycleCommand::CloseMenu(open) => {
                        if let Ok(mut state) = self.shared.lock() {
                            state.settings_workspace.window_lifecycle.close_menu = open;
                        }
                    }
                    WindowLifecycleCommand::AutoMenu(open) => {
                        if let Ok(mut state) = self.shared.lock() {
                            state.settings_workspace.window_lifecycle.auto_menu = open;
                        }
                    }
                    WindowLifecycleCommand::EnterAfterglow => crate::desktop_session::request(
                        cx,
                        SessionCommand::EnterAfterglow(
                            twilight_win32::afterglow::AfterglowEntryMode::Manual,
                        ),
                    ),
                    WindowLifecycleCommand::CloseBehavior(value)
                    | WindowLifecycleCommand::AutoEntry(value) => {
                        if let Some(runtime) = self.runtime.clone() {
                            let result: anyhow::Result<()> = (|| {
                                if close {
                                    let value =
                                        serde_json::from_value(serde_json::Value::String(value))?;
                                    runtime
                                        .app()
                                        .update_settings(|s| s.close_window_behavior = value)?;
                                } else {
                                    let value =
                                        serde_json::from_value(serde_json::Value::String(value))?;
                                    runtime
                                        .app()
                                        .update_settings(|s| s.afterglow_auto_entry = value)?;
                                }
                                Ok(())
                            })();
                            if let Err(error) = result {
                                self.report_error(format!("保存窗口设置失败：{error}"), cx);
                            }
                            if let Ok(mut state) = self.shared.lock() {
                                state.settings_workspace.window_lifecycle.close_menu = false;
                                state.settings_workspace.window_lifecycle.auto_menu = false;
                            }
                            self.refresh_settings_projection();
                        }
                    }
                }
            }
            AppEvent::SettingsToggleBool(key, val) => match key {
                "debugCaptureCrashes" => {
                    if let Some(ctx) = cx.try_global::<SessionContext>() {
                        ctx.debug_session.set_capture_crashes(val);
                    }
                    cx.notify();
                }
                "debugIncludeCrashes" => {
                    if let Some(ctx) = cx.try_global::<SessionContext>() {
                        ctx.debug_session.set_include_crashes(val);
                    }
                    cx.notify();
                }
                "debugStartSession" => self.prompt_start_debug_session(window, cx),
                "debugFinishSession" => self.prompt_finish_debug_session(window, cx),
                "debugRetryExport" => self.prompt_reexport_debug_session(true, cx),
                "debugReexportLast" => self.prompt_reexport_debug_session(false, cx),
                _ => self.change_boolean_setting(key, val, cx),
            },
            _ => {}
        }
    }
}

/// Run the same owned, locale-aware RGB picker as the appearance editor. Only
/// its accepted result belongs to the settings draft; dismissing it sends none.
pub(super) fn pick_plugin_rgb(seed:String,w:&Window,cx:&mut App,receive:impl FnOnce(Result<Option<String>,String>,&mut App)+'static){
    #[cfg(windows)]{
        let Some(owner)=twilight_windows::common::extract_win32_hwnd(w) else{receive(Err("找不到颜色选择器的所属窗口".into()),cx);return};
        let hwnd=owner.0 as isize;let locale=twilight_win32::locale::active_locale();
        cx.spawn(async move|cx|{let value=cx.background_executor().spawn(async move{twilight_windows::common::choose_rgb_color_for_locale(hwnd,&seed,locale)}).await;
            cx.update(|cx|receive(value,cx));}).detach();
    }
    #[cfg(not(windows))] {let _=(seed,w);receive(Err("当前平台没有可用的颜色选择器".into()),cx);}
}

pub(super) fn plugin_form_actions(eq:&SharedEventQueue)->twilight_ui::workspaces::settings_workspace::PluginSettingsFormActions {
    let (pf_color_q,pf_chg_q,pf_btn_q,pf_tog_q)=(eq.clone(),eq.clone(),eq.clone(),eq.clone());
    twilight_ui::workspaces::settings_workspace::PluginSettingsFormActions {
            on_pick_color:Some(std::rc::Rc::new(move|owner,key,seed,w,cx|{
                let queue=pf_color_q.clone();
                pick_plugin_rgb(seed.clone(),w,cx,move|result,_|push_event(&queue,AppEvent::SettingsDomainEvent(Event::PluginColorPicked{owner,key,seed,result})));
            })),

            on_change_field: Some(std::rc::Rc::new(move |pid, key, val, _, _| {
                push_event(&pf_chg_q, AppEvent::SettingsDomainEvent(Event::PluginFieldChanged(pid, key, val)));
            })),
            on_button_action: Some(std::rc::Rc::new(move |pid, key, cmd, _, _| {
                push_event(&pf_btn_q, AppEvent::SettingsDomainEvent(Event::PluginButtonInvoked(pid, key, cmd)));
            })),
            on_toggle_select: Some(std::rc::Rc::new(move |key, _, _| {
                push_event(&pf_tog_q, AppEvent::SettingsDomainEvent(Event::PluginToggleSelect(key)));
            })),
        }
}
pub(super) fn render_settings_workspace(
    model: &SettingsPageModel,
    eq: SharedEventQueue,
    width: f32,
    mini: gpui::AnyView,
    bar: Entity<bar_editor::BarEditor>,
    audio_panels:Option<[gpui::AnyView;2]>,
) -> AnyElement {
    render_settings_view(model, eq, width, mini, bar, audio_panels, false)
}

pub(super) fn render_settings_console(
    model: &SettingsPageModel, eq: SharedEventQueue, width: f32, mini: gpui::AnyView,
    bar: Entity<bar_editor::BarEditor>, audio_panels: Option<[gpui::AnyView; 2]>,
) -> AnyElement {
    render_settings_view(model, eq, width, mini, bar, audio_panels, true)
}

fn render_settings_view(
    model: &SettingsPageModel, eq: SharedEventQueue, width: f32, mini: gpui::AnyView,
    bar: Entity<bar_editor::BarEditor>, audio_panels: Option<[gpui::AnyView; 2]>, embedded: bool,
) -> AnyElement {
    let q_general = eq.clone();
    let q_lifecycle = eq.clone();
    let q_sec = eq.clone();
    let q_search = eq.clone();
    let q_search_fallback = eq.clone();
    let q_search_key = eq.clone();
    let q_search_hover = eq.clone();
    let q_bool = eq.clone();
    let q_dsp = eq.clone();
    let q_add = eq.clone();
    let q_remove = eq.clone();
    let q_scan = eq.clone();
    let q_scan_control = eq.clone();
    let q_metadata = eq.clone();
    let q_diagnostics = eq.clone();
    let q_genre = eq.clone();
    let q_sleep = eq.clone();
    let q_reset = eq.clone();
    let bpm_queue=eq.clone();
    let onb_queue=eq.clone();
    let q_app = eq.clone();
    let q_qs_tog = eq.clone();
    let q_qs_nav = eq.clone();
    let lyrics_queue = eq.clone();
    let playing_lyrics_queue = eq.clone();
    let playback_queue=eq.clone();
    let hotkeys_queue = eq.clone();
    let storage_queue = eq.clone();
    let relaunch_queue = eq.clone();
    let updates_queue = eq.clone();
    let connections_queue = eq.clone();
    let system_queue = eq.clone();
    let reset_group_queue = eq.clone();
    let bridge_sel_q = eq.clone();
    let bridge_peer_q = eq.clone();
    let bridge_conn_q = eq.clone();
    let bridge_rate_q = eq.clone();
    let bridge_rate_open_q = eq.clone();
    let bridge_host_q = eq.clone();
    let bridge_copy_q = eq.clone();
    let part_queue = eq.clone();
    let actions = SettingsPageActions {
        on_open_appearance_part: Some(std::rc::Rc::new(move |part, _, _| {
            push_event(&part_queue, AppEvent::SettingsDomainEvent(Event::OpenAppearancePart(part)));
        })),
        on_playback:Some(std::rc::Rc::new(move|command,_,_|push_event(&playback_queue,AppEvent::SettingsDomainEvent(Event::Playback(command))))),
        on_playing_lyrics: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&playing_lyrics_queue, AppEvent::SettingsDomainEvent(Event::PlayingLyrics(command)));
        })),
        on_desktop_lyrics: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&lyrics_queue, AppEvent::SettingsDomainEvent(Event::DesktopLyrics(command)));
        })),
        on_hotkeys: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&hotkeys_queue, AppEvent::SettingsDomainEvent(Event::Hotkeys(command)));
        })),
        on_storage: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&storage_queue, AppEvent::SettingsDomainEvent(Event::Storage(command)));
        })),
        on_relaunch: Some(std::rc::Rc::new(move |_, _| {
            push_event(&relaunch_queue, AppEvent::SettingsDomainEvent(Event::Relaunch));
        })),
        on_request_bpm_clear:Some(std::rc::Rc::new(move|_,_|push_event(&bpm_queue,AppEvent::RequestBpmClear))),
        on_reopen_onboarding:Some(std::rc::Rc::new(move|_,_|push_event(&onb_queue,AppEvent::OnboardingOpen))),
        on_appearance: Some(std::rc::Rc::new(move |cmd, _, _| {
            push_event(
                &q_app,
                AppEvent::AppearanceDomainEvent(
                    crate::app_controller::appearance_controller::Event::SettingsCommand(cmd),
                ),
            );
        })),
        quick_setup: twilight_ui::workspaces::SettingsQuickSetupActions {
            on_toggle_open: Some(std::rc::Rc::new(move |open, _, _| {
                push_event(
                    &q_qs_tog,
                    AppEvent::SettingsDomainEvent(Event::ToggleQuickSetup(open)),
                );
            })),
            on_navigate: Some(std::rc::Rc::new(move |target, _, _| match target {
                "library-folders" => push_event(
                    &q_qs_nav,
                    AppEvent::SettingsTarget(
                        SettingsSectionKey::Library,
                        Some("library-folders".into()),
                    ),
                ),
                "audio-device" => push_event(
                    &q_qs_nav,
                    AppEvent::SettingsTarget(
                        SettingsSectionKey::Playback,
                        Some("audio-device".into()),
                    ),
                ),
                "color-mode" => push_event(
                    &q_qs_nav,
                    AppEvent::SettingsTarget(
                        SettingsSectionKey::Appearance,
                        Some("color-mode".into()),
                    ),
                ),
                "appearance" => {
                    push_event(&q_qs_nav, AppEvent::SettingsSection(SettingsSectionKey::Appearance))
                }
                "appearance-open-studio" => push_event(
                    &q_qs_nav,
                    AppEvent::AppearanceDomainEvent(
                        crate::app_controller::appearance_controller::Event::SettingsCommand(
                            twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::OpenThemeStudio,
                        ),
                    ),
                ),
                "appearance-open-background" => push_event(
                    &q_qs_nav,
                    AppEvent::AppearanceDomainEvent(
                        crate::app_controller::appearance_controller::Event::SettingsCommand(
                            twilight_ui::workspaces::settings_workspace::AppearanceSettingsCommand::OpenBackgroundCustomizer,
                        ),
                    ),
                ),
                _ => push_event(&q_qs_nav, AppEvent::SettingsSection(SettingsSectionKey::Appearance)),
            })),
        },
        on_search_hover: Some(std::rc::Rc::new(move |index, _, _| {
            push_event(&q_search_hover, AppEvent::SettingsSearchHover(index))
        })),
        on_search_key: Some(std::rc::Rc::new(move |key, _, _| {
            push_event(&q_search_key, AppEvent::SettingsSearchKey(key))
        })),
        on_general: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&q_general, AppEvent::GeneralSettings(command))
        })),
        on_window_lifecycle: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&q_lifecycle, AppEvent::WindowLifecycle(command))
        })),
        on_sleep_default: Some(std::rc::Rc::new(move |idx, v, _, _| {
            push_event(&q_sleep, AppEvent::SetSleepDefault(idx, v))
        })),
        on_genre_separators: Some(std::rc::Rc::new(move |value, _, _| {
            push_event(&q_genre, AppEvent::SetGenreSeparators(value))
        })),
        on_reset_library: Some(std::rc::Rc::new(move |revision, _, _| {
            push_event(&q_reset, AppEvent::RequestLibraryReset(revision))
        })),
        on_music_metadata: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&q_metadata, AppEvent::MusicMetadata(command))
        })),
        on_add_library_folder: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_add, AppEvent::AddLibraryFolder)
        })),
        on_remove_library_folder: Some(std::rc::Rc::new(move |path, _, _| {
            push_event(&q_remove, AppEvent::RemoveLibraryFolder(path))
        })),
        on_scan_library: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_scan, AppEvent::ScanLibrary)
        })),
        on_control_library_scan: Some(std::rc::Rc::new(move |command, _, _| {
            push_event(&q_scan_control, AppEvent::ControlLibraryScan(command))
        })),
        on_toggle_library_diagnostics: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_diagnostics, AppEvent::ToggleLibraryDiagnostics)
        })),
        on_select_section: Some(std::rc::Rc::new(move |sec, anchor, _, _| {
            push_event(&q_sec, AppEvent::SettingsTarget(sec, anchor));
        })),
        on_search_change: Some(std::rc::Rc::new(move |s, _, _| {
            push_event(&q_search, AppEvent::SettingsSearch(s));
        })),
        on_search_fallback: Some(std::rc::Rc::new(move |reason, _, _| {
            push_event(
                &q_search_fallback,
                AppEvent::SettingsDomainEvent(Event::SearchFallbackNotice(reason)),
            );
        })),
        on_toggle_bool: Some(std::rc::Rc::new(move |k, v, _, _| {
            push_event(&q_bool, AppEvent::SettingsToggleBool(k, v));
        })),
        on_open_dsp_rack: Some(std::rc::Rc::new(move |_, _| {
            push_event(&q_dsp, AppEvent::Shell(ShellAction::OpenEqualizer));
        })),
        on_updates: Some(std::rc::Rc::new(move |cmd, _, _| {
            push_event(&updates_queue, AppEvent::SettingsDomainEvent(Event::Updates(cmd)));
        })),
        on_connections: Some(std::rc::Rc::new(move |cmd, _, _| {
            push_event(&connections_queue, AppEvent::SettingsDomainEvent(Event::Connections(cmd)));
        })),
        on_system: Some(std::rc::Rc::new(move |cmd, _, _| {
            push_event(&system_queue, AppEvent::SettingsDomainEvent(Event::System(cmd)));
        })),
        on_reset_group: Some(std::rc::Rc::new(move |group, _, _| {
            push_event(
                &reset_group_queue,
                AppEvent::SettingsDomainEvent(Event::ResetGroup(group.to_string())),
            );
        })),
        bridge: twilight_ui::workspaces::settings_workspace::BridgeOutputActions {
            on_select_output: Some(std::rc::Rc::new(move |id, _, _| {
                push_event(&bridge_sel_q, AppEvent::SettingsDomainEvent(Event::BridgeSelectOutput(id)));
            })),
            on_peer_input: Some(std::rc::Rc::new(move |val, _, _| {
                push_event(&bridge_peer_q, AppEvent::SettingsDomainEvent(Event::BridgePeerInput(val)));
            })),
            on_connect_peer: Some(std::rc::Rc::new(move |inv, _, _| {
                push_event(&bridge_conn_q, AppEvent::SettingsDomainEvent(Event::BridgeConnectPeer(inv)));
            })),
            on_set_host_sample_rate: Some(std::rc::Rc::new(move |hz, _, _| {
                push_event(&bridge_rate_q, AppEvent::SettingsDomainEvent(Event::BridgeSetRate(hz)));
            })),
            on_toggle_rate_open: Some(std::rc::Rc::new(move |open, _, _| {
                push_event(&bridge_rate_open_q, AppEvent::SettingsDomainEvent(Event::BridgeToggleRateOpen(open)));
            })),
            on_toggle_host: Some(std::rc::Rc::new(move |_, _| {
                push_event(&bridge_host_q, AppEvent::SettingsDomainEvent(Event::BridgeToggleHost));
            })),
            on_copy_invitation: Some(std::rc::Rc::new(move |inv, _, _| {
                push_event(&bridge_copy_q, AppEvent::SettingsDomainEvent(Event::BridgeCopyInvitation(inv)));
            })),
        },
        plugin_forms: plugin_form_actions(&eq),
        ..Default::default()
    };
    let page = match mini.downcast::<InlineMiniEditor>() {
        Ok(entity) => {
            let view: gpui::AnyView = entity.clone().into();
            SettingsPageView::new("settings-workspace", model.clone()).mini_editor_with_anchors(
                view,
                move |anchors, cx| entity.update(cx, |m, _| m.set_anchors(anchors)),
            )
        }
        Err(mini) => SettingsPageView::new("settings-workspace", model.clone()).mini_editor(mini),
    };
    page.audio_panels(audio_panels)
        .embedded_console(embedded)
        .bar_editor(bar.clone().into(), move |anchors, cx| {
            bar.update(cx, |b, _| b.anchors = Some(anchors))
        })
        .available_width(width)
        .actions(actions)
        .size_full()
        .into_any_element()
}

pub(super) fn project_settings(runtime: &TwilightRuntime, model: &mut SettingsPageModel) {
    use twilight_core::pick;
    let locale = runtime.app().resolved_locale();
    let language_changed = model.language_ui.locale != locale.tag();
    crate::localization::project(runtime.app(), model);
    if language_changed {
        project_scan(&runtime.app().scan_service().snapshot(), model);
    }
    let settings = runtime.app().settings().snapshot();
    crate::playback_settings::project(runtime.app(),&mut model.playback);
    model.online_lyrics_fallback = settings.online_lyrics_fallback;
    if !model.playing_lyrics_pending {
        model.playing_lyrics = serde_json::to_value(twilight_pages::playing_music::LyricsAppearanceSettings::from_stored(settings.lyrics_appearance.as_ref())).unwrap_or_default();
    }
    match crate::desktop_lyrics_preferences::value(&settings) {
        Ok(value) => model.desktop_lyrics = value,
        Err(e) => model.desktop_lyrics_error = e.to_string(),
    }
    model.system_reduced_motion=super::reduced_motion();
    model.quick_setup.folder_count = settings.library_folders.len();
    model.library_folders = settings.library_folders.clone();
    model.watch_library = settings.watch_library;
    model.auto_analyze_bpm=settings.auto_analyze_bpm;
    if model.active_section==SettingsSectionKey::Storage && let Ok(size)=runtime.app().playback().bpm_cache_size(){model.bpm_cache_bytes=size;}
    model.sleep_values = [
        settings.sleep_timer.default_minutes,
        settings.sleep_timer.fade_seconds,
    ];
    model.genre_separators = settings.genre_separators.clone();
    if let Ok(revision) =
        twilight_core::twilight_db::library::get_browse_revision(runtime.app().db(), "library")
    {
        model.library_revision = revision;
    }
    model.music_metadata.new_imports = settings.music_identification.new_imports;
    model.music_metadata.history = settings.music_identification.history;
    model.music_metadata.ncm_fallback =
        settings.music_identification.ncm_local_fallback != Some(false);
    model.music_metadata.acoustid = settings.music_identification.acoustid != Some(false);
    model.music_metadata.fanart = settings.music_identification.fanart != Some(false);
    let acoustid = runtime.acoustid_account();
    model.music_metadata.acoustid_state = acoustid.state;
    model.music_metadata.acoustid_code = acoustid.link_code;
    model.music_metadata.acoustid_url = acoustid.link_url;
    model.music_metadata.language = settings
        .music_identification
        .language
        .clone()
        .unwrap_or_default();
    model.music_metadata.sources = settings.music_identification.sources.clone();
    model.music_metadata.pending_setup =
        settings.music_identification.setup.as_deref() == Some("pending");
    crate::scan_projection::project_watchers(runtime.app(), model);
    model.dsp_enabled =
        settings.audio_processing.dsp_enabled && !settings.audio_processing.direct_mode;
    model.launch_at_login = settings.launch_at_login;
    model.close_to_tray = settings.close_to_tray;
    model.track_activation_mode = serde_json::to_value(settings.track_activation_mode)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    model.home_page_mode = serde_json::to_value(settings.home_page_mode)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    model.frontend_edition = serde_json::to_value(settings.frontend_edition)
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    model.window_lifecycle.close_behavior = serde_json::to_value(settings.close_window_behavior)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    model.window_lifecycle.auto_entry = serde_json::to_value(settings.afterglow_auto_entry)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    model.window_lifecycle.unload_hidden = settings.unload_hidden_main_window;
    model.use_cover_theme = settings.use_cover_theme;
    model.window_transparency = settings.window_transparency;
    model.compact_density = settings.ui_density == twilight_core::UiDensity::Compact;
    model.onboarding_completed = settings.onboarding_completed;
    model.ui_density_label = match settings.ui_density {
        twilight_core::UiDensity::Compact => pick(locale, "紧凑密度", "Compact"),
        twilight_core::UiDensity::Standard => pick(locale, "标准密度", "Standard"),
        twilight_core::UiDensity::Comfortable => pick(locale, "宽松密度", "Comfortable"),
    }
    .into();
    model.global_shortcuts = settings.global_shortcuts;
    model.shortcut_enabled = settings.shortcut_enabled.clone();
    model.global_shortcut_bindings = bindings_to_model(&settings.global_shortcut_bindings);
    model.download_folder = settings.download_folder.clone();
    model.download_naming = settings.download_preferences.naming.as_str().into();
    model.download_embed_metadata = settings.download_preferences.embed_metadata;
    model.download_save_lyrics = settings.download_preferences.save_lyrics;
    model.cache_path = settings.cache_path.clone();
    model.cache_policy_cover = settings.cache_policy.cover;
    model.cache_policy_lyrics = settings.cache_policy.lyrics;
    model.cache_policy_metadata = settings.cache_policy.metadata;
    model.cache_policy_streaming_audio = match settings.cache_policy.streaming_audio {
        twilight_core::StreamingAudioCachePolicy::Off => "off".into(),
        twilight_core::StreamingAudioCachePolicy::Provider => "provider".into(),
    };
    model.library_scan_progress_text = if model.library_scan_busy {
        model.library_scan_status.clone()
    } else {
        String::new()
    };
    model.quick_setup.device_name = resolve_device_display_name(&model.playback, locale);
    let theme_base_name = match &settings.active_theme {
        twilight_theme::ThemeSelection::Builtin { id } => {
            twilight_theme::get_built_in_theme_preset(id.as_str())
                .map(|p| p.name.clone())
                .unwrap_or_else(|| id.as_str().to_string())
        }
        twilight_theme::ThemeSelection::User { id } => format!("{} ({id})", pick(locale, "自定义主题", "Custom theme")),
        twilight_theme::ThemeSelection::Plugin { theme_id, .. } => {
            format!("{} ({theme_id})", pick(locale, "插件主题", "Plugin theme"))
        }
    };
    let mode_label = match settings.theme {
        twilight_theme::ThemeMode::Light => pick(locale, "浅色", "Light"),
        twilight_theme::ThemeMode::Dark => pick(locale, "深色", "Dark"),
        twilight_theme::ThemeMode::System => pick(locale, "跟随系统", "Follow system"),
    };
    model.quick_setup.theme_name = format!("{theme_base_name} · {mode_label}");
    {
        let app = &mut model.appearance;
        app.theme_mode = match settings.theme {
            twilight_theme::ThemeMode::Light => "pureWhite".into(),
            twilight_theme::ThemeMode::Dark => "dark".into(),
            twilight_theme::ThemeMode::System => "system".into(),
        };
        app.motion_preference = match settings.motion_preference {
            twilight_core::MotionPreference::System => "system".into(),
            twilight_core::MotionPreference::Full => "full".into(),
            twilight_core::MotionPreference::Reduced => "reduced".into(),
            twilight_core::MotionPreference::Off => "off".into(),
        };
        app.light_accent_color = settings.light_accent_color.clone();
        app.dark_accent_color = settings.dark_accent_color.clone();
        app.surface_material = settings.surface_material.as_str().into();
        app.font_family = settings.font_family.clone();
        app.font_rendering = match settings.font_rendering {
            twilight_theme::AppFontRendering::Auto => "auto".into(),
            twilight_theme::AppFontRendering::Crisp => "crisp".into(),
            twilight_theme::AppFontRendering::Smooth => "smooth".into(),
        };
        app.ui_density = match settings.ui_density {
            twilight_core::UiDensity::Compact => "compact".into(),
            twilight_core::UiDensity::Standard => "standard".into(),
            twilight_core::UiDensity::Comfortable => "comfortable".into(),
        };
        let bg_tone = if settings.theme == twilight_theme::ThemeMode::Light {
            twilight_theme::AppearanceLayerTone::Light
        } else {
            twilight_theme::AppearanceLayerTone::Dark
        };
        let resolved_bg = twilight_theme::resolve_background_appearance(
            &settings.app_background,
            None,
            bg_tone,
        );
        if resolved_bg.has_image {
            app.background_summary = pick(locale, "自定义背景图片", "Custom background image").into();
            app.background_subtitle = settings.app_background.global.image.clone();
        } else if resolved_bg.color_override {
            app.background_summary = pick(locale, "自定义纯色背景", "Custom solid color").into();
            app.background_subtitle = format!(
                "{} {} · {} {}",
                pick(locale, "浅色", "Light"), settings.app_background.global.light,
                pick(locale, "深色", "Dark"), settings.app_background.global.dark
            );
        } else {
            app.background_summary = pick(locale, "跟随主题预设", "Use theme preset").into();
            app.background_subtitle = pick(locale, "使用当前主题的背景与表面材质", "Use the current theme’s background and surfaces").into();
        }
        app.startup_experience_id = settings
            .startup_experience
            .as_ref()
            .map(|se| format!("{}:{}", se.plugin_id, se.experience_id))
            .unwrap_or_default();
        app.startup_experience_label = if app.startup_experience_id.is_empty() {
            pick(locale, "默认启动体验", "Default startup experience").into()
        } else {
            app.startup_experience_id.clone()
        };
        let mut experiences: Vec<(String, String)> = runtime
            .experience_host()
            .list_schemas()
            .into_iter()
            .map(|entry| {
                let key = format!("{}:{}", entry.plugin_id, entry.experience_id);
                let label = entry
                    .schema
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|title| format!("{title} ({})", entry.plugin_id))
                    .unwrap_or_else(|| format!("{} · {}", entry.plugin_id, entry.experience_id));
                (key, label)
            })
            .collect();
        if !app.startup_experience_id.is_empty()
            && !experiences.iter().any(|(k, _)| k == &app.startup_experience_id)
        {
            experiences.push((
                app.startup_experience_id.clone(),
                app.startup_experience_id.clone(),
            ));
        }
        app.startup_experiences = experiences;
        app.window_transparency_supported = cfg!(target_os = "windows");
        app.window_surface_opacity = settings.window_transparency_effect.surface_opacity as f64;
        app.window_surface_blur = settings.window_transparency_effect.surface_blur as f64;
        app.window_card_opacity = settings.window_transparency_effect.card_opacity as f64;
        app.window_card_blur = settings.window_transparency_effect.card_blur as f64;
    }
    model.desktop_lyrics_enabled = settings
        .desktop_lyrics
        .as_ref()
        .and_then(|value| value.get("enabled"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    model.wasapi_exclusive = settings.audio_exclusive_mode;
    model.smtc_enabled = settings.smtc_enabled;
    model.hardware_acceleration = settings.hardware_acceleration;
    model.app_version = env!("CARGO_PKG_VERSION").into();
    project_connections_settings(runtime, &settings, &mut model.connections);
    project_system_settings(runtime, &settings, &mut model.system);
}

fn bindings_to_model(
    b: &twilight_core::GlobalShortcutSettings,
) -> twilight_ui::workspaces::settings_workspace::GlobalShortcutBindingsModel {
    twilight_ui::workspaces::settings_workspace::GlobalShortcutBindingsModel {
        volume_up: b.volume_up.clone(),
        volume_down: b.volume_down.clone(),
        previous: b.previous.clone(),
        next: b.next.clone(),
        play_pause: b.play_pause.clone(),
        toggle_desktop_lyrics: b.toggle_desktop_lyrics.clone(),
        toggle_desktop_lyrics_lock: b.toggle_desktop_lyrics_lock.clone(),
    }
}

fn apply_model_to_bindings(
    m: &twilight_ui::workspaces::settings_workspace::GlobalShortcutBindingsModel,
    b: &mut twilight_core::GlobalShortcutSettings,
) {
    b.volume_up = m.volume_up.clone();
    b.volume_down = m.volume_down.clone();
    b.previous = m.previous.clone();
    b.next = m.next.clone();
    b.play_pause = m.play_pause.clone();
    b.toggle_desktop_lyrics = m.toggle_desktop_lyrics.clone();
    b.toggle_desktop_lyrics_lock = m.toggle_desktop_lyrics_lock.clone();
}

fn resolve_device_display_name(
    playback: &twilight_ui::workspaces::settings_workspace::PlaybackSettingsModel,
    locale: twilight_core::AppLocale,
) -> String {
    let dev = playback.device.trim();
    if dev.is_empty() || dev == "auto" {
        return twilight_core::pick(locale, "跟随系统默认设备", "System default device").into();
    }
    for d in &playback.devices {
        if d["id"].as_str() == Some(dev)
            && let Some(label) = d["label"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| d["name"].as_str().filter(|s| !s.trim().is_empty()))
        {
            return label.to_string();
        }
    }
    dev.to_string()
}

pub(crate) fn norm_cache_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let p = Path::new(trimmed);
    if let Ok(canon) = std::fs::canonicalize(p) {
        let s = canon.to_string_lossy();
        let stripped = if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{unc}")
        } else {
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        };
        #[cfg(target_os = "windows")]
        return stripped.to_ascii_lowercase();
        #[cfg(not(target_os = "windows"))]
        return stripped;
    }

    #[cfg(target_os = "windows")]
    let normalized_input = trimmed.replace('/', "\\");
    #[cfg(not(target_os = "windows"))]
    let normalized_input = trimmed.to_string();

    let joined = {
        let candidate = Path::new(&normalized_input);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(candidate)
        } else {
            candidate.to_path_buf()
        }
    };

    let mut stack: Vec<std::ffi::OsString> = Vec::new();
    let mut prefix_or_root = String::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::Prefix(pref) => {
                prefix_or_root.push_str(&pref.as_os_str().to_string_lossy());
            }
            std::path::Component::RootDir => {
                #[cfg(target_os = "windows")]
                prefix_or_root.push('\\');
                #[cfg(not(target_os = "windows"))]
                prefix_or_root.push('/');
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                stack.pop();
            }
            std::path::Component::Normal(seg) => {
                stack.push(seg.to_os_string());
            }
        }
    }

    let sep = if cfg!(target_os = "windows") { "\\" } else { "/" };
    let mut out = prefix_or_root;
    for (i, seg) in stack.iter().enumerate() {
        if i > 0 && !out.ends_with(sep) {
            out.push_str(sep);
        }
        out.push_str(&seg.to_string_lossy());
    }
    #[cfg(target_os = "windows")]
    {
        while out.len() > 3 && out.ends_with('\\') {
            out.pop();
        }
        out.replace('/', "\\").to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        while out.len() > 1 && out.ends_with('/') {
            out.pop();
        }
        out
    }
}

#[cfg(test)]
pub(crate) fn compute_restart_reasons(
    settings: &twilight_core::AppSettings,
    launch: &twilight_core::AppSettings,
) -> Vec<String> {
    compute_restart_reasons_for(settings, launch, twilight_core::AppLocale::ZhCn)
}

fn compute_restart_reasons_for(
    settings: &twilight_core::AppSettings,
    launch: &twilight_core::AppSettings,
    locale: twilight_core::AppLocale,
) -> Vec<String> {
    use twilight_core::pick;
    let mut reasons = Vec::new();
    if settings.startup_experience != launch.startup_experience {
        reasons.push(pick(locale, "完整界面", "Full interface").into());
    }
    if settings.hardware_acceleration != launch.hardware_acceleration {
        reasons.push(pick(locale, "GPU 加速", "GPU acceleration").into());
    }
    if settings.window_transparency != launch.window_transparency {
        reasons.push(pick(locale, "窗口透明", "Window transparency").into());
    }
    if !settings.cache_path.trim().is_empty()
        && !launch.cache_path.trim().is_empty()
        && norm_cache_path(&settings.cache_path) != norm_cache_path(&launch.cache_path)
    {
        reasons.push(pick(locale, "缓存位置", "Cache location").into());
    }
    if settings.proxy_mode != launch.proxy_mode
        || settings.proxy_host != launch.proxy_host
        || settings.proxy_port != launch.proxy_port
        || settings.proxy_allow_direct_fallback != launch.proxy_allow_direct_fallback
    {
        reasons.push(pick(locale, "插件代理", "Plugin proxy").into());
    }
    reasons
}

pub(crate) fn dedup_cache_roots(settings_cache_path: &str, runtime_cache_dir: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if path.as_os_str().is_empty() {
            return;
        }
        let canon = norm_cache_path(&path.to_string_lossy());
        if !roots
            .iter()
            .any(|existing: &PathBuf| norm_cache_path(&existing.to_string_lossy()) == canon)
        {
            roots.push(path);
        }
    };
    let trimmed = settings_cache_path.trim();
    if !trimmed.is_empty() {
        push_unique(PathBuf::from(trimmed));
    }
    push_unique(runtime_cache_dir.to_path_buf());
    roots
}

fn dir_size_no_symlinks(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        total = total.saturating_add(dir_size_no_symlinks(&entry.path()));
    }
    total
}

pub(crate) fn measure_managed_cache_bytes(roots: &[PathBuf]) -> u64 {
    let mut total = 0u64;
    for root in roots {
        for sub in MANAGED_MUSIC_CACHE_DIRS {
            total = total.saturating_add(dir_size_no_symlinks(&root.join(sub)));
        }
    }
    total
}

pub(crate) fn clear_managed_cache_dirs(roots: &[PathBuf]) -> std::io::Result<()> {
    let mut errors: Vec<String> = Vec::new();
    for root in roots {
        for sub in MANAGED_MUSIC_CACHE_DIRS {
            let dir = root.join(sub);
            let step_res: std::io::Result<()> = (|| {
                match std::fs::symlink_metadata(&dir) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            // Remove symlink / junction itself without traversing external target.
                            if let Err(dir_err) = std::fs::remove_dir(&dir)
                                && std::fs::remove_file(&dir).is_err()
                            {
                                return Err(dir_err);
                            }
                        } else if meta.is_dir() {
                            std::fs::remove_dir_all(&dir)?;
                        } else {
                            std::fs::remove_file(&dir)?;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
                std::fs::create_dir_all(&dir)?;
                Ok(())
            })();
            if let Err(err) = step_res {
                errors.push(format!("{}: {err}", dir.display()));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(std::io::Error::other(errors.join("; ")))
    }
}

pub(crate) fn measure_loudness_cache_bytes(data_dir: &Path) -> u64 {
    std::fs::metadata(data_dir.join("loudness-analysis-cache.json"))
        .map(|m| m.len())
        .unwrap_or(0)
}

pub(crate) fn clear_loudness_cache_files(data_dir: &Path) {
    for name in [
        "loudness-analysis-cache.json",
        "loudness-analysis-cache.json.tmp",
        "loudness-analysis-cache.json.bak",
    ] {
        let p = data_dir.join(name);
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn format_update_phase(phase: twilight_win32::updater::AppUpdateProgressPhase) -> String {
    use twilight_win32::updater::AppUpdateProgressPhase as P;
    match phase {
        P::Idle => "idle",
        P::Resolving => "resolving",
        P::Downloading => "downloading",
        P::Retrying => "retrying",
        P::Cancelling => "cancelling",
        P::Cancelled => "cancelled",
        P::Paused => "paused",
        P::Verifying => "verifying",
        P::Ready => "ready",
        P::Installing => "installing",
        P::Error => "error",
    }
    .to_string()
}

fn format_update_error_code(code: twilight_win32::updater::AppUpdateErrorCode) -> &'static str {
    use twilight_win32::updater::AppUpdateErrorCode as C;
    match code {
        C::Network => "network",
        C::Timeout => "timeout",
        C::RateLimit => "rate-limit",
        C::Http => "http",
        C::Disk => "disk",
        C::Checksum => "checksum",
        C::InvalidRelease => "invalid-release",
        C::NoAsset => "no-asset",
        C::NoChecksum => "no-checksum",
        C::UnsupportedPlatform => "unsupported-platform",
        C::Busy => "busy",
        C::Persistence => "persistence",
        C::Install => "install",
    }
}

pub(super) fn project_update_snapshot(
    snap: &twilight_win32::updater::AppUpdateSnapshot,
    dst: &mut twilight_ui::workspaces::settings_workspace::UpdatesSettingsModel,
) {
    dst.manual_update_instructions=snap.manual_update_instructions.clone();
    dst.checking = snap.checking;
    dst.checked_at = snap.checked_at;
    if let Some(check) = &snap.check {
        dst.has_check = true;
        dst.has_update = check.has_update;
        dst.latest_version = check.latest_version.clone().unwrap_or_default();
        dst.release_url = check.release_url.clone().unwrap_or_default();
        dst.release_notes = check.release_notes.clone().unwrap_or_default();
        dst.published_at = check.published_at.clone().unwrap_or_default();
        dst.asset_name = check.asset_name.clone().unwrap_or_default();
        dst.asset_size = check.asset_size.unwrap_or(0);
        dst.has_checksum = check.has_checksum.unwrap_or(false);
        dst.check_error = check
            .message
            .clone()
            .or_else(|| check.error.map(|c| format!("错误代码: {}", format_update_error_code(c))))
            .unwrap_or_default();
    } else {
        dst.has_check = false;
        dst.has_update = false;
        dst.latest_version.clear();
        dst.release_url.clear();
        dst.release_notes.clear();
        dst.published_at.clear();
        dst.asset_name.clear();
        dst.asset_size = 0;
        dst.has_checksum = false;
        dst.check_error.clear();
    }
    dst.progress_phase = format_update_phase(snap.progress.phase);
    dst.progress_percent = snap.progress.percent;
    dst.received_bytes = snap.progress.received_bytes;
    dst.total_bytes = snap.progress.total_bytes;
    dst.installer_path = snap.progress.installer_path.clone().unwrap_or_default();
    dst.bytes_per_second = snap.progress.bytes_per_second;
    dst.remaining_seconds = snap.progress.remaining_seconds;
    dst.progress_message = snap.progress.message.clone().unwrap_or_default();
    dst.progress_error = snap
        .progress
        .error
        .clone()
        .or_else(|| {
            snap.progress
                .error_code
                .map(|c| format!("错误代码: {}", format_update_error_code(c)))
        })
        .unwrap_or_default();
    dst.auto_check = snap.preferences.auto_check;
    dst.channel = match snap.preferences.channel {
        twilight_win32::updater::AppUpdateChannel::Stable => "stable".into(),
        twilight_win32::updater::AppUpdateChannel::Preview => "preview".into(),
    };
    dst.check_interval_hours = snap.preferences.check_interval_hours;
    dst.skipped_version = snap.preferences.skipped_version.clone();
    dst.remind_after = snap.preferences.remind_after;
    dst.ready_version = snap.ready_version.clone().unwrap_or_default();
    dst.pending_install_version = snap.pending_install_version.clone().unwrap_or_default();
    dst.completed_version = snap.completed_version.clone().unwrap_or_default();
}

fn apply_ncm_sync_status(
    dst: &mut twilight_ui::workspaces::settings_workspace::ConnectionsSettingsModel,
    status: twilight_core::hub::ListeningSyncLiveStatus,
) {
    dst.ncm_sync_loaded = true;
    dst.ncm_sync_enabled = status.enabled;
    dst.ncm_sync_available = status.available;
    dst.ncm_sync_last_title = status.last_submitted_title.unwrap_or_default();
    dst.ncm_sync_last_seconds = status.last_submitted_seconds.unwrap_or(0);
    dst.ncm_sync_error = status.last_error.unwrap_or_default();
}

fn apply_bridge_snapshot(
    dst: &mut twilight_ui::workspaces::settings_workspace::BridgeOutputModel,
    snap: twilight_core::hub::BridgeHostSnapshot,
) {
    dst.supported = snap.supported;
    dst.hosting = snap.hosting;
    dst.receiving = snap.receiving;
    dst.selected_output_id = snap.main_output_id;
    dst.bridge_available = snap.paired_peer_name.is_some() || snap.main_output_connected;
    dst.bridge_connected = snap.main_output_connected;
    dst.bridge_name = snap
        .paired_peer_name
        .unwrap_or_else(|| "远程输出桥 (Bridge)".into());
    dst.invitation = snap.invitation_uri.unwrap_or_default();
    dst.host_sample_rate_hz = snap.sample_rate_hz;
    dst.signal_chain_summary = if snap.main_output_connected {
        "Core → 远程输出桥".into()
    } else {
        "Core → 本机输出".into()
    };
    if let Some(err) = snap.error {
        dst.error = err;
    }
}

fn apply_connections_poll(
    ws: &mut twilight_ui::workspaces::settings_workspace::SettingsPageModel,
    ncm: twilight_core::hub::ListeningSyncLiveStatus,
    remote: Option<twilight_core::hub::RemoteListenerSnapshot>,
    remote_err: Option<String>,
    bridge: twilight_core::hub::BridgeHostSnapshot,
) {
    apply_ncm_sync_status(&mut ws.connections, ncm);
    apply_bridge_snapshot(&mut ws.bridge, bridge);
    if let Some(s) = remote {
        ws.connections.remote_server_name = s.name;
        ws.connections.remote_running = s.full_control;
        ws.connections.remote_port = Some(s.address.port());
        ws.connections.remote_client_count = s.clients;
        ws.connections.remote_paired = s.paired;
        ws.connections.remote_discovery_status = s.discovery_status;
        ws.connections.remote_discovery_error = s.discovery_error.unwrap_or_default();
        ws.connections.remote_pin = if s.full_control { s.pin } else { String::new() };
        ws.connections.remote_urls = s.urls;
        ws.connections.remote_qr_data_uri = s.qr_data_uri.unwrap_or_default();
        ws.connections.remote_pairing_requests = s
            .pending
            .into_iter()
            .map(|p| twilight_ui::workspaces::settings_workspace::RemotePairingRequestView {
                id: p.id,
                device_name: p.device_name,
                address: p.address,
                verification_code: p.verification_code.unwrap_or_default(),
            })
            .collect();
        ws.connections.remote_trusted_devices = s
            .trusted
            .into_iter()
            .map(|d| twilight_ui::workspaces::settings_workspace::RemoteTrustedDeviceView {
                id: d.id,
                name: d.name,
            })
            .collect();
        ws.connections.remote_error = remote_err.unwrap_or_default();
    } else {
        ws.connections.remote_running = false;
        ws.connections.remote_port = None;
        ws.connections.remote_client_count = 0;
        ws.connections.remote_discovery_status = "未启动".into();
        ws.connections.remote_pin.clear();
        ws.connections.remote_urls.clear();
        ws.connections.remote_qr_data_uri.clear();
        ws.connections.remote_pairing_requests.clear();
        ws.connections.remote_error = remote_err.unwrap_or_default();
    }
}

pub(crate) fn project_connections_settings(
    runtime: &TwilightRuntime,
    settings: &twilight_core::AppSettings,
    dst: &mut twilight_ui::workspaces::settings_workspace::ConnectionsSettingsModel,
) {
    dst.taskbar_thumbar_buttons_enabled = settings.taskbar_thumbar_buttons_enabled;
    dst.auto_check_login = settings.auto_check_login;
    dst.discord_rpc_enabled = settings.discord_rpc_enabled;
    dst.remote_control_enabled =
        settings.remote_control_enabled && settings.remote_control_native_opt_in;
    dst.remote_plugin_management = settings.remote_plugin_management;
    dst.proxy_mode = match settings.proxy_mode {
        twilight_core::ProxyMode::Auto => "auto".into(),
        twilight_core::ProxyMode::Custom => "custom".into(),
        twilight_core::ProxyMode::Off => "off".into(),
    };
    dst.proxy_host = settings.proxy_host.clone();
    dst.proxy_port = settings.proxy_port;
    dst.proxy_allow_direct_fallback = settings.proxy_allow_direct_fallback;
    apply_ncm_sync_status(dst, runtime.ncm_listening_sync_status());
}

pub(crate) fn project_system_settings(
    runtime: &TwilightRuntime,
    settings: &twilight_core::AppSettings,
    dst: &mut twilight_ui::workspaces::settings_workspace::SystemSettingsModel,
) {
    let paths = runtime.app().paths();
    dst.data_dir = paths.data_dir.display().to_string();
    dst.personal.review=twilight_core::personal_backup::has_review(&paths.data_dir);
    dst.personal.staged=twilight_core::personal_backup::has_pending(&paths.data_dir);
    dst.logs_dir = paths.data_dir.join("logs").display().to_string();
    dst.plugins_dir = paths.data_dir.join("plugins").display().to_string();
    dst.developer_mode = settings.developer_mode;
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn clear_history_logs_in_dir(logs_dir: &Path) -> Result<u64, String> {
    if !logs_dir.exists() {
        return Ok(0);
    }
    let entries = std::fs::read_dir(logs_dir).map_err(|e| format!("读取日志目录失败：{e}"))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
    }
    Ok(dir_size_bytes(logs_dir))
}

fn map_core_plugin_setting_field(
    field: &twilight_core::twilight_plugins::PluginSettingField,
    values: &serde_json::Map<String, serde_json::Value>,
) -> twilight_ui::workspaces::settings_workspace::PluginSettingsField {
    use twilight_core::twilight_plugins::PluginSettingFieldType as K;
    use twilight_ui::workspaces::settings_workspace::{
        PluginFieldKind, PluginSettingsField, PluginSettingsOption,
    };
    let kind = match field.field_type {
        K::Boolean => PluginFieldKind::Toggle,
        K::Number => PluginFieldKind::Range,
        K::String => PluginFieldKind::Text,
        K::Select => PluginFieldKind::Select,
        K::Secret => PluginFieldKind::Password,
    };
    let raw = values.get(&field.key).or(field.default_value.as_ref());
    let value = match kind {
        PluginFieldKind::Password => String::new(),
        PluginFieldKind::Toggle => raw
            .and_then(|v| v.as_bool())
            .map(|b| if b { "true" } else { "false" }.to_string())
            .unwrap_or_else(|| "false".into()),
        PluginFieldKind::Range => raw
            .and_then(|v| v.as_f64())
            .map(|n| n.to_string())
            .unwrap_or_else(|| field.min.unwrap_or(0.0).to_string()),
        _ => raw
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_default(),
    };
    PluginSettingsField {
        key: field.key.clone(),
        label: field.title.clone(),
        kind,
        section: "常规".into(),
        description: field.description.clone().unwrap_or_default(),
        placeholder: field.placeholder.clone().unwrap_or_default(),
        value,
        options: field
            .options
            .iter()
            .map(|o| PluginSettingsOption {
                label: o.label.clone(),
                value: o.value.clone(),
            })
            .collect(),
        min: field.min.unwrap_or(0.0),
        max: field.max.unwrap_or(100.0),
        step: field.step.unwrap_or(1.0),
        unit: String::new(),
        command: String::new(),
        required: false,
    }
}

impl TwilightDesktopApp {
    fn sync_updates_from_session(&mut self, cx: &mut Context<Self>) {
        let snap = crate::desktop_session::update_snapshot(cx);
        if let Ok(mut state) = self.shared.lock() {
            project_update_snapshot(&snap, &mut state.settings_workspace.updates);
        }
    }

    fn sync_discord_from_session(&mut self, cx: &mut Context<Self>) {
        let status = crate::desktop_session::discord_status(cx);
        if let Ok(mut state) = self.shared.lock() {
            let c = &mut state.settings_workspace.connections;
            c.discord_connected = status.connected;
            c.discord_error = status.last_error.unwrap_or_default();
        }
    }

    fn schedule_connections_poll(&mut self, cx: &mut Context<Self>) {
        if self.settings_domain.connections_poll_pending
            || self.shared.lock().is_ok_and(|s| s.settings_workspace.connections.remote_busy)
            || self
                .settings_domain
                .connections_poll_at
                .is_some_and(|at| at.elapsed() < Duration::from_millis(750))
        {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.settings_domain.connections_poll_pending = true;
        self.settings_domain.connections_poll_at = Some(Instant::now());
        let q = self.event_queue.clone();
        let generation = self.settings_domain.connections_generation;
        gpui_tokio::Tokio::spawn(cx, async move {
            let ncm = rt.ncm_listening_sync_status();
            let remote = rt.remote_listener_snapshot().await;
            let remote_err = rt.desktop_remote_error();
            let bridge = rt.bridge_host_snapshot().await;
            push_event(
                &q,
                AppEvent::SettingsDomainEvent(Event::ConnectionsPollReady {
                    generation,
                    operation_finished: false,
                    ncm,
                    remote,
                    remote_err,
                    bridge,
                }),
            );
        })
        .detach();
    }

    fn sync_system_log_bytes(&mut self) {
        let Some(rt) = &self.runtime else {
            return;
        };
        let logs_dir = rt.app().paths().data_dir.join("logs");
        let bytes = dir_size_bytes(&logs_dir);
        if let Ok(mut state) = self.shared.lock() {
            state.settings_workspace.system.log_bytes = bytes;
        }
    }

    fn schedule_plugin_forms_load(&mut self, cx: &mut Context<Self>) {
        if self.settings_domain.plugin_forms_pending {
            return;
        }
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        self.settings_domain.plugin_forms_pending = true;
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            use twilight_core::twilight_plugins::TwilightUiContributionKind;
            use twilight_ui::workspaces::settings_workspace::{
                PluginSettingsFormModel, normalize_plugin_settings_form,
            };
            let mut forms = Vec::new();
            let descriptors = rt.plugin_manager().list_descriptors().await;
            for desc in descriptors.into_iter().filter(|d| d.enabled) {
                if let Ok((schema, values)) =
                    rt.get_plugin_settings_schema_and_values(&desc.manifest.id).await
                    && !schema.is_empty()
                {
                    let fields = schema
                        .iter()
                        .map(|f| map_core_plugin_setting_field(f, &values))
                        .collect();
                    forms.push(PluginSettingsFormModel {
                        plugin_id: desc.manifest.id.clone(),
                        plugin_name: desc.manifest.name.clone(),
                        panel_id: "manifest-settings".into(),
                        title: format!("{} 设置", desc.manifest.name),
                        description:String::new(),reload:None,
                        fields,
                        open_select_key: None,submit:None,reset:None,notice:String::new(),feedback:String::new(),live:false,busy:false,resetting:false,
                    });
                }
            }
            for contrib in rt.list_plugin_ui_contributions().await {
                if contrib.kind != TwilightUiContributionKind::SettingsPanel {
                    continue;
                }
                if contrib.plugin_id==twilight_core::twilight_plugins::runtime::wallpaper::ID && contrib.id=="we-settings"
                    && let Ok(v)=rt.invoke_plugin_command(&contrib.plugin_id,"we.appearance.open",&[]).await{
                    let mut f=PluginSettingsFormModel{plugin_id:contrib.plugin_id.clone(),plugin_name:contrib.title.clone(),panel_id:"we-appearance".into(),title:"动态壁纸".into(),description:String::new(),reload:None,fields:vec![],open_select_key:None,submit:None,reset:None,notice:String::new(),feedback:String::new(),live:false,busy:false,resetting:false};
                    if f.load_command_form(&v){forms.push(f)}
                }
                if let Some(cmd)=contrib.command.as_deref() && let Ok(v)=rt.invoke_plugin_command(&contrib.plugin_id,cmd,&[serde_json::json!({"source":"settingsPanel"})]).await {
                    let mut f=PluginSettingsFormModel{plugin_id:contrib.plugin_id.clone(),plugin_name:contrib.title.clone(),panel_id:contrib.id,title:contrib.title,description:contrib.description.clone().unwrap_or_default(),reload:Some(cmd.to_owned()),fields:vec![],open_select_key:None,submit:None,reset:None,notice:String::new(),feedback:String::new(),live:false,busy:false,resetting:false};
                    if f.load_command_form(&v){forms.push(f)}
                    else {let fields=normalize_plugin_settings_form(&v);if !fields.is_empty(){f.fields=fields;forms.push(f)}}
                }
            }
            push_event(
                &q,
                AppEvent::SettingsDomainEvent(Event::PluginFormsReady(forms)),
            );
        })
        .detach();
    }

    fn handle_updates_command(
        &mut self,
        cmd: twilight_ui::workspaces::settings_workspace::UpdatesSettingsCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use twilight_ui::workspaces::settings_workspace::UpdatesSettingsCommand as C;
        use twilight_win32::updater::AppUpdateChannel;
        match cmd {
            C::Check => {
                crate::desktop_session::request(cx, SessionCommand::CheckAppUpdate { manual: true });
            }
            C::Download => {
                crate::desktop_session::request(cx, SessionCommand::DownloadAppUpdate);
            }
            C::Pause => {
                crate::desktop_session::request(cx, SessionCommand::PauseAppUpdateDownload);
            }
            C::Cancel => {
                crate::desktop_session::request(cx, SessionCommand::CancelAppUpdateDownload);
            }
            C::Install => {
                let prompt = window.prompt(
                    gpui::PromptLevel::Warning,
                    "立即安装更新并退出",
                    Some("将启动安装程序并关闭当前运行的 Twilight Echo，是否继续？"),
                    &[
                        gpui::PromptButton::Cancel("取消".into()),
                        gpui::PromptButton::Ok("立即安装".into()),
                    ],
                    cx,
                );
                cx.spawn(async move |weak, cx| {
                    if prompt.await == Ok(1) {
                        let _ = weak.update(cx, |_, cx| {
                            crate::desktop_session::request(cx, SessionCommand::InstallAppUpdate);
                        });
                    }
                })
                .detach();
            }
            C::SetAutoCheck(v) => {
                crate::desktop_session::request(
                    cx,
                    SessionCommand::SetAppUpdatePreferences {
                        auto_check: Some(v),
                        channel: None,
                        check_interval_hours: None,
                    },
                );
            }
            C::ChannelMenu(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.updates.channel_menu_open = open;
                }
            }
            C::SetChannel(ch) => {
                let channel = if ch == "preview" {
                    AppUpdateChannel::Preview
                } else {
                    AppUpdateChannel::Stable
                };
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.updates.channel_menu_open = false;
                }
                crate::desktop_session::request(
                    cx,
                    SessionCommand::SetAppUpdatePreferences {
                        auto_check: None,
                        channel: Some(channel),
                        check_interval_hours: None,
                    },
                );
            }
            C::IntervalMenu(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.updates.interval_menu_open = open;
                }
            }
            C::SetIntervalHours(hours) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.updates.interval_menu_open = false;
                }
                crate::desktop_session::request(
                    cx,
                    SessionCommand::SetAppUpdatePreferences {
                        auto_check: None,
                        channel: None,
                        check_interval_hours: Some(hours),
                    },
                );
            }
            C::DismissLater => {
                crate::desktop_session::request(cx, SessionCommand::DismissAppUpdate { skip: false });
            }
            C::SkipVersion => {
                crate::desktop_session::request(cx, SessionCommand::DismissAppUpdate { skip: true });
            }
            C::ToggleNotes(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.updates.notes_open = open;
                }
            }
            C::OpenReleasePage => {
                let url = self
                    .shared
                    .lock()
                    .ok()
                    .map(|s| s.settings_workspace.updates.release_url.clone())
                    .filter(|u| !u.is_empty())
                    .unwrap_or_else(|| {
                        "https://github.com/Px-asen/Twilight_Echo/releases".into()
                    });
                if let Err(err) = twilight_win32::window_ops::open_external_url(&url) {
                    if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.updates.action_error = err.to_string();
                    }
                }
            }
            C::OpenInstallerFolder => {
                let path = self
                    .shared
                    .lock()
                    .ok()
                    .map(|s| s.settings_workspace.updates.installer_path.clone())
                    .unwrap_or_default();
                if path.is_empty() {
                    if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.updates.action_error = "安装包路径尚不可用".into();
                    }
                } else if let Err(err) =
                    twilight_win32::window_ops::reveal_file_in_explorer(Path::new(&path))
                {
                    if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.updates.action_error = err.to_string();
                    }
                }
            }
            C::ExportAudioDiagnostics => {
                let _ = self.audio_recovery_command(
                    twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand::ExportAudioDiagnostics,
                    window,
                    cx,
                );
            }
            C::OpenUrl(url) => {
                if let Err(err) = twilight_win32::window_ops::open_external_url(&url) {
                    if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.updates.action_error = err.to_string();
                    }
                }
            }
        }
        self.sync_updates_from_session(cx);
        cx.notify();
    }

    fn handle_connections_command(
        &mut self,
        cmd: twilight_ui::workspaces::settings_workspace::ConnectionsSettingsCommand,
        cx: &mut Context<Self>,
    ) {
        use twilight_ui::workspaces::settings_workspace::ConnectionsSettingsCommand as C;
        let mutating_remote = matches!(&cmd, C::ToggleRemoteControl(_) | C::RotateRemotePin | C::DecideRemotePairing { .. } | C::RevokeRemoteDevice(_));
        if mutating_remote && self.shared.lock().is_ok_and(|s| s.settings_workspace.connections.remote_busy) {
            return;
        }
        match cmd {
            C::ToggleExternalConnections(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.external_connections_open = open;
                    if !open && matches!(s.settings_workspace.active_anchor.as_deref(),Some("external-connections"|"discord"|"remote-control"|"remote-pairing")) {
                        s.settings_workspace.active_anchor = None;
                    }
                }
                if open {
                    self.settings_domain.connections_poll_at = None;
                    self.schedule_connections_poll(cx);
                }
                cx.notify();
            }
            C::ToggleNetworkProxy(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.network_proxy_open = open;
                }
                cx.notify();
            }
            C::ToggleRemoteManual(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.remote_manual_open = open;
                }
                cx.notify();
            }
            C::RefreshRemoteStatus => {
                self.settings_domain.connections_poll_at = None;
                self.schedule_connections_poll(cx);
            }
            C::CopyRemoteUrl(url) => {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.remote_notice = "已复制遥控地址".into();
                }
                cx.notify();
            }
            C::ToggleRemoteControl(enabled) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                if let Err(err) = rt.app().update_settings(|s| {
                    s.remote_control_enabled = enabled;
                    s.remote_control_native_opt_in = enabled;
                }) {
                    self.report_error(err.to_string(), cx);
                    return;
                }
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.remote_busy = true;
                    s.settings_workspace.connections.remote_error.clear();
                    s.settings_workspace.connections.remote_control_enabled = enabled;
                }
                let q = self.event_queue.clone();
                let generation = self.begin_remote_operation(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = rt.set_desktop_remote_enabled(enabled).await;
                    let ncm = rt.ncm_listening_sync_status();
                    let remote = rt.remote_listener_snapshot().await;
                    let remote_err = res
                        .err()
                        .map(|e| e.to_string())
                        .or_else(|| rt.desktop_remote_error());
                    let bridge = rt.bridge_host_snapshot().await;
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::ConnectionsPollReady {
                            generation,
                            operation_finished: true,
                            ncm,
                            remote,
                            remote_err,
                            bridge,
                        }),
                    );
                })
                .detach();
                self.refresh_settings_projection();
                cx.notify();
            }
            C::RotateRemotePin => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let q = self.event_queue.clone();
                let generation = self.begin_remote_operation(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let err = rt.rotate_remote_pin().await.err().map(|e| e.to_string());
                    let ncm = rt.ncm_listening_sync_status();
                    let remote = rt.remote_listener_snapshot().await;
                    let bridge = rt.bridge_host_snapshot().await;
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::ConnectionsPollReady {
                            generation,
                            operation_finished: true,
                            ncm,
                            remote,
                            remote_err: err,
                            bridge,
                        }),
                    );
                })
                .detach();
            }
            C::DecideRemotePairing { request_id, allow } => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let q = self.event_queue.clone();
                let generation = self.begin_remote_operation(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let accepted = rt.decide_remote_pairing(&request_id, allow).await;
                    let ncm = rt.ncm_listening_sync_status();
                    let remote = rt.remote_listener_snapshot().await;
                    let bridge = rt.bridge_host_snapshot().await;
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::ConnectionsPollReady {
                            generation,
                            operation_finished: true,
                            ncm,
                            remote,
                            remote_err: (!accepted).then(|| "配对请求已失效，请在设备上重新发起连接。".into()).or_else(|| rt.desktop_remote_error()),
                            bridge,
                        }),
                    );
                })
                .detach();
            }
            C::RevokeRemoteDevice(device_id) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let q = self.event_queue.clone();
                let generation = self.begin_remote_operation(cx);
                gpui_tokio::Tokio::spawn(cx, async move {
                    let err = rt.revoke_remote_device(&device_id).await.err().map(|e| e.to_string());
                    let ncm = rt.ncm_listening_sync_status();
                    let remote = rt.remote_listener_snapshot().await;
                    let bridge = rt.bridge_host_snapshot().await;
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::ConnectionsPollReady {
                            generation,
                            operation_finished: true,
                            ncm,
                            remote,
                            remote_err: err,
                            bridge,
                        }),
                    );
                })
                .detach();
            }
            C::ProxyModeMenu(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.proxy_mode_menu_open = open;
                }
                cx.notify();
            }
            C::SetProxyMode(raw) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let mode = match raw.as_str() {
                    "custom" => twilight_core::ProxyMode::Custom,
                    "off" => twilight_core::ProxyMode::Off,
                    _ => twilight_core::ProxyMode::Auto,
                };
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.proxy_mode_menu_open = false;
                }
                if let Err(err) = rt.app().update_settings(|s| s.proxy_mode = mode) {
                    self.report_error(err.to_string(), cx);
                    return;
                }
                self.refresh_settings_projection();
                gpui_tokio::Tokio::spawn(cx, async move {
                    rt.refresh_proxy_preferences().await;
                })
                .detach();
                cx.notify();
            }
            C::SetProxyHost(raw) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let trimmed = raw.trim().to_string();
                if let Err(err) = rt.app().update_settings(|s| s.proxy_host = trimmed) {
                    self.report_error(err.to_string(), cx);
                    return;
                }
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.proxy_input_revision = s
                        .settings_workspace
                        .connections
                        .proxy_input_revision
                        .wrapping_add(1);
                }
                self.refresh_settings_projection();
                gpui_tokio::Tokio::spawn(cx, async move {
                    rt.refresh_proxy_preferences().await;
                })
                .detach();
                cx.notify();
            }
            C::SetProxyPort(raw) => {
                let Some(rt) = self.runtime.clone() else {
                    return;
                };
                let trimmed = raw.trim();
                let port: u16 = if trimmed.is_empty() {
                    0
                } else if let Ok(p) = trimmed.parse::<u16>() {
                    p
                } else {
                    self.report_error("代理端口须为 0–65535 之间的整数".into(), cx);
                    return;
                };
                if let Err(err) = rt.app().update_settings(|s| s.proxy_port = port) {
                    self.report_error(err.to_string(), cx);
                    return;
                }
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.connections.proxy_input_revision = s
                        .settings_workspace
                        .connections
                        .proxy_input_revision
                        .wrapping_add(1);
                }
                self.refresh_settings_projection();
                gpui_tokio::Tokio::spawn(cx, async move {
                    rt.refresh_proxy_preferences().await;
                })
                .detach();
                cx.notify();
            }
        }
    }

    fn begin_remote_operation(&mut self, cx: &mut Context<Self>) -> u64 {
        self.settings_domain.connections_generation = self.settings_domain.connections_generation.wrapping_add(1);
        self.settings_domain.connections_poll_pending = false;
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.connections.remote_busy = true;
            s.settings_workspace.connections.remote_error.clear();
        }
        cx.notify();
        self.settings_domain.connections_generation
    }

    fn handle_bridge_select_output(&mut self, output_id: String, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let use_bridge = output_id == "bridge";
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.bridge.busy = true;
            s.settings_workspace.bridge.error.clear();
        }
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = rt
                .select_main_session_output(use_bridge)
                .await
                .map_err(|e| e.to_string());
            push_event(&q, AppEvent::SettingsDomainEvent(Event::BridgeResult(res)));
        })
        .detach();
        cx.notify();
    }

    fn handle_bridge_connect_peer(&mut self, invitation: String, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let inv = invitation.trim().to_string();
        if inv.is_empty() {
            if let Ok(mut s) = self.shared.lock() {
                s.settings_workspace.bridge.error = "请先粘贴输出桥邀请口令".into();
            }
            cx.notify();
            return;
        }
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.bridge.busy = true;
            s.settings_workspace.bridge.error.clear();
        }
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = rt
                .connect_main_session_bridge(&inv)
                .await
                .map_err(|e| e.to_string());
            push_event(&q, AppEvent::SettingsDomainEvent(Event::BridgeResult(res)));
        })
        .detach();
        cx.notify();
    }

    fn handle_bridge_set_rate(&mut self, hz: u32, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.bridge.sample_rate_open = false;
            s.settings_workspace.bridge.busy = true;
            s.settings_workspace.bridge.error.clear();
        }
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = rt
                .set_bridge_host_rate(hz)
                .await
                .map_err(|e| e.to_string());
            push_event(&q, AppEvent::SettingsDomainEvent(Event::BridgeResult(res)));
        })
        .detach();
        cx.notify();
    }

    fn handle_bridge_toggle_host(&mut self, cx: &mut Context<Self>) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let next = !self
            .shared
            .lock()
            .map(|s| s.settings_workspace.bridge.hosting)
            .unwrap_or(false);
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.bridge.busy = true;
            s.settings_workspace.bridge.error.clear();
        }
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let res = rt
                .toggle_bridge_host(next)
                .await
                .map_err(|e| e.to_string());
            push_event(&q, AppEvent::SettingsDomainEvent(Event::BridgeResult(res)));
        })
        .detach();
        cx.notify();
    }

    fn handle_system_command(
        &mut self,
        cmd: twilight_ui::workspaces::settings_workspace::SystemSettingsCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use twilight_ui::workspaces::settings_workspace::SystemSettingsCommand as C;
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let data_dir = rt.app().paths().data_dir.clone();
        let logs_dir = data_dir.join("logs");
        let plugins_dir = data_dir.join("plugins");
        match cmd {
            C::TogglePluginSettings(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.system.plugin_settings_open = open;
                }
                if open && !self.settings_domain.plugin_forms_loaded {
                    self.schedule_plugin_forms_load(cx);
                }
                cx.notify();
            }
            C::ToggleDeveloperOptions(open) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.system.developer_options_open = open;
                }
                cx.notify();
            }
            C::OpenLogsDir => {
                let _ = std::fs::create_dir_all(&logs_dir);
                if let Err(err) = twilight_win32::window_ops::open_directory_in_explorer(&logs_dir) {
                    if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.system.diagnostics_error = err.to_string();
                    }
                    cx.notify();
                }
            }
            C::OpenPluginsDir => {
                let _ = std::fs::create_dir_all(&plugins_dir);
                if let Err(err) = twilight_win32::window_ops::open_directory_in_explorer(&plugins_dir)
                {
                    if let Ok(mut s) = self.shared.lock() {
                        s.settings_workspace.system.diagnostics_error = err.to_string();
                    }
                    cx.notify();
                }
            }
            C::SetProblemNote(note) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.system.problem_note = note;
                    s.settings_workspace.system.diagnostics_error.clear();
                }
            }
            C::MarkProblem => {
                let note = self
                    .shared
                    .lock()
                    .map(|s| s.settings_workspace.system.problem_note.clone())
                    .unwrap_or_default();
                if let Some(ctx) = cx.try_global::<SessionContext>() {
                    ctx.debug_session.mark_problem(&note);
                }
                let q=self.event_queue.clone();
                if let Ok(mut s)=self.shared.lock(){s.settings_workspace.system.diagnostics_busy=true;s.settings_workspace.system.diagnostics_error.clear();}
                gpui_tokio::Tokio::spawn(cx,async move {
                    let result=twilight_core::diagnostics_bundle::mark_problem(rt.clone(),note).await;
                    let (notice,error,clear_note)=match result {
                        Ok(marker)=>(format!("已记录问题标记 {}；30 秒后补充上下文。",marker["markerId"].as_str().unwrap_or_default()),String::new(),true),
                        Err(e)=>(String::new(),e.to_string(),false),
                    };
                    let log_bytes=twilight_core::diagnostics_bundle::status(&rt.app().paths().data_dir)["bytes"].as_u64();
                    push_event(&q,AppEvent::SettingsDomainEvent(Event::DiagnosticsFinished{log_bytes,notice,error,clear_note}));
                }).detach();
                cx.notify();
            }
            C::ExportDiagnostics => {
                let has_active_debug = cx
                    .try_global::<SessionContext>()
                    .and_then(|ctx| ctx.debug_session.current())
                    .is_some_and(|s| {
                        matches!(
                            s.state,
                            twilight_core::debug_session::DebugSessionState::Active
                                | twilight_core::debug_session::DebugSessionState::Stopping
                        )
                    });
                if has_active_debug {
                    self.prompt_finish_debug_session(window, cx);
                    return;
                }
                let suggested = format!(
                    "TwilightEcho-diagnostics-{}.zip",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                );
                let picker = cx.prompt_for_new_path(&data_dir, Some(&suggested));
                let q = self.event_queue.clone();
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.system.diagnostics_busy = true;
                    s.settings_workspace.system.diagnostics_error.clear();
                }
                cx.spawn(async move |_, cx| {
                    let res = match picker.await {
                        Ok(Ok(Some(path))) => {
                            let job = cx.update(|cx| {
                                gpui_tokio::Tokio::spawn(cx, async move {
                                    twilight_core::diagnostics_bundle::export(rt,path).await.map_err(|e|e.to_string())
                                })
                            });
                            match job.await.map_err(|e| e.to_string()).and_then(|r| r) {
                                Ok(p) => Ok(format!("已导出诊断包：{}", p.display())),
                                Err(e) => Err(e),
                            }
                        }
                        _ => Ok(String::new()),
                    };
                    let (notice, error) = match res {
                        Ok(n) => (n, String::new()),
                        Err(e) => (String::new(), e),
                    };
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::DiagnosticsFinished {
                            log_bytes: None,
                            notice,
                            error,
                            clear_note: false,
                        }),
                    );
                })
                .detach();
                cx.notify();
            }
            C::ClearHistoryLogs => {
                let prompt = window.prompt(
                    gpui::PromptLevel::Warning,
                    "清理历史日志",
                    Some("将删除 logs 目录下的历史日志与问题标记文件，确定继续？"),
                    &[
                        gpui::PromptButton::Cancel("取消".into()),
                        gpui::PromptButton::Ok("清理".into()),
                    ],
                    cx,
                );
                let q = self.event_queue.clone();
                cx.spawn(async move |_, _| {
                    if prompt.await != Ok(1) {
                        return;
                    }
                    let (log_bytes, notice, error) = match clear_history_logs_in_dir(&logs_dir) {
                        Ok(bytes) => (Some(bytes), "已清理历史日志文件。".into(), String::new()),
                        Err(err) => (None, String::new(), err),
                    };
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::DiagnosticsFinished {
                            log_bytes,
                            notice,
                            error,
                            clear_note: false,
                        }),
                    );
                })
                .detach();
            }
            C::ExportSettingsBackup=>self.start_settings_file(true,cx),
            C::ImportSettingsBackup=>self.start_settings_file(false,cx),
            C::PreviewPersonalBackup => self.handle_backup_command(twilight_ui::workspaces::settings_workspace::personal_backup_view::Command::Select,window,cx),
            C::PersonalBackup(cmd)=>self.handle_backup_command(cmd,window,cx),
        }
    }

    pub(super) fn settings_restored_in_ui(&mut self, snap:&twilight_core::AppSettings,cx:&mut Context<Self>){
        self.hydrate_appearance_from_runtime(cx);self.sync_desktop_lyrics_preferences(cx);
        self.project_lyrics_draft(twilight_pages::playing_music::LyricsAppearanceSettings::from_stored(snap.lyrics_appearance.as_ref()),cx);
        crate::desktop_session::request(cx,SessionCommand::SetDiscordRpcEnabled(snap.discord_rpc_enabled));
        crate::desktop_session::request(cx,SessionCommand::SetTelemetryEnabled(snap.telemetry_enabled));
        if let Some(rt)=self.runtime.clone(){gpui_tokio::Tokio::spawn(cx,async move{rt.refresh_proxy_preferences().await}).detach();}
        self.refresh_settings_projection();self.sync_shell_chrome(cx);
    }

    fn prompt_start_debug_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ctx) = cx.try_global::<SessionContext>().cloned() else {
            return;
        };
        let capture_crashes = ctx.debug_session.capture_crashes_pref();
        if !capture_crashes {
            self.execute_start_debug_session(false, cx);
            return;
        }
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            "重启并开始崩溃取证",
            Some("包含原生崩溃转储需要重启 Twilight Echo。调试会话开启前不会采集登录凭证与音频流，确认立即重启并开始？"),
            &[
                gpui::PromptButton::Cancel("取消".into()),
                gpui::PromptButton::Ok("重启并开始".into()),
            ],
            cx,
        );
        let q = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            if prompt.await == Ok(1) {
                push_event(
                    &q,
                    AppEvent::SettingsDomainEvent(Event::StartDebugConfirmed {
                        capture_crashes: true,
                    }),
                );
            }
        })
        .detach();
    }

    fn execute_start_debug_session(&mut self, capture_crashes: bool, cx: &mut Context<Self>) {
        let Some(ctx) = cx.try_global::<SessionContext>().cloned() else {
            return;
        };
        match ctx
            .debug_session
            .start_session(capture_crashes, self.runtime.as_ref())
        {
            Ok(session) => {
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.system.diagnostics_error.clear();
                    s.settings_workspace.system.diagnostics_notice = if capture_crashes {
                        "已建立崩溃取证会话，正在重启…".into()
                    } else {
                        format!(
                            "已开始限时调试会话 {}，请复现问题后结束并导出。",
                            &session.id[..8.min(session.id.len())]
                        )
                    };
                }
                cx.notify();
                if session.state
                    == twilight_core::debug_session::DebugSessionState::RestartRequired
                {
                    push_event(
                        &self.event_queue,
                        AppEvent::SettingsDomainEvent(Event::Relaunch),
                    );
                }
            }
            Err(err) => {
                ctx.debug_session.set_notice_error(err.clone());
                if let Ok(mut s) = self.shared.lock() {
                    s.settings_workspace.system.diagnostics_error = err;
                }
                cx.notify();
            }
        }
    }

    fn prompt_finish_debug_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use twilight_core::debug_session::DebugSessionState;
        let Some(ctx) = cx.try_global::<SessionContext>().cloned() else {
            return;
        };
        let Some(session) = ctx.debug_session.current() else {
            return;
        };
        if session.state == DebugSessionState::Ended {
            return;
        }
        if session.state == DebugSessionState::RestartRequired {
            ctx.debug_session.stop_session();
            if let Ok(mut s) = self.shared.lock() {
                s.settings_workspace.system.diagnostics_notice =
                    "已取消待重启的调试取证会话。".into();
                s.settings_workspace.system.diagnostics_error.clear();
            }
            cx.notify();
            return;
        }
        let include_crashes = session.capture_crashes && ctx.debug_session.include_crashes_pref();
        if session.capture_crashes {
            let prompt = window.prompt(
                gpui::PromptLevel::Warning,
                "结束取证并重启导出",
                Some("当前调试会话启用了崩溃转储采集。选择导出保存位置后将重启 Twilight Echo 以安全完成收尾与打包，确定继续？"),
                &[
                    gpui::PromptButton::Cancel("取消".into()),
                    gpui::PromptButton::Ok("选择位置并重启".into()),
                ],
                cx,
            );
            let q = self.event_queue.clone();
            cx.spawn(async move |_, _| {
                if prompt.await == Ok(1) {
                    push_event(
                        &q,
                        AppEvent::SettingsDomainEvent(Event::FinishDebugConfirmed {
                            include_crashes,
                        }),
                    );
                }
            })
            .detach();
        } else {
            self.open_debug_export_picker(true, Some(session.id), false, cx);
        }
    }

    fn prompt_reexport_debug_session(&mut self, is_retry: bool, cx: &mut Context<Self>) {
        let Some(ctx) = cx.try_global::<SessionContext>().cloned() else {
            return;
        };
        let Some(session) = ctx.debug_session.current() else {
            return;
        };
        if is_retry
            && let Some(ref pe) = session.pending_export
            && !pe.destination.is_empty()
        {
            self.execute_debug_export(
                session.id.clone(),
                Some(PathBuf::from(&pe.destination)),
                false,
                pe.include_crashes,
                cx,
            );
            return;
        }
        let include_crashes = session
            .pending_export
            .as_ref()
            .map(|p| p.include_crashes)
            .unwrap_or_else(|| ctx.debug_session.include_crashes_pref());
        self.open_debug_export_picker(false, Some(session.id), include_crashes, cx);
    }

    fn open_debug_export_picker(
        &mut self,
        stop_debug: bool,
        session_id: Option<String>,
        include_crashes: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(ctx) = cx.try_global::<SessionContext>().cloned() else {
            return;
        };
        let Some(sid) = session_id.or_else(|| ctx.debug_session.current().map(|s| s.id)) else {
            return;
        };
        let data_dir = rt.app().paths().data_dir.clone();
        let suggested = format!(
            "TwilightEcho-debug-{}.zip",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let picker = cx.prompt_for_new_path(&data_dir, Some(&suggested));
        let q = self.event_queue.clone();
        cx.spawn(async move |_, _| {
            let dest = match picker.await {
                Ok(Ok(Some(path))) => Some(path),
                _ => None,
            };
            if dest.is_some() {
                push_event(
                    &q,
                    AppEvent::SettingsDomainEvent(Event::DebugExportPicked {
                        session_id: sid,
                        destination: dest,
                        stop_debug,
                        include_crashes,
                    }),
                );
            }
        })
        .detach();
    }

    fn execute_debug_export(
        &mut self,
        session_id: String,
        destination: Option<PathBuf>,
        stop_debug: bool,
        include_crashes: bool,
        cx: &mut Context<Self>,
    ) {
        use twilight_core::debug_session::DebugSessionState;
        let Some(destination) = destination else {
            return;
        };
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let Some(ctx) = cx.try_global::<SessionContext>().cloned() else {
            return;
        };
        ctx.debug_session
            .set_busy(true, if stop_debug { "stop-export" } else { "export" });
        if let Ok(mut s) = self.shared.lock() {
            s.settings_workspace.system.diagnostics_busy = true;
            s.settings_workspace.system.diagnostics_error.clear();
        }
        cx.notify();

        let session = if stop_debug {
            ctx.debug_session.stop_session()
        } else {
            ctx.debug_session.get(&session_id).ok()
        };
        let Some(session) = session else {
            ctx.debug_session.set_busy(false, "");
            if let Ok(mut s) = self.shared.lock() {
                s.settings_workspace.system.diagnostics_busy = false;
                s.settings_workspace.system.diagnostics_error = "未找到调试会话。".into();
            }
            cx.notify();
            return;
        };

        if session.state == DebugSessionState::Stopping {
            match ctx.debug_session.queue_export(&destination, include_crashes) {
                Ok(()) => {
                    push_event(
                        &self.event_queue,
                        AppEvent::SettingsDomainEvent(Event::DebugExportFinished {
                            notice: "正在重启以完成取证收尾与调试包导出…".into(),
                            error: String::new(),
                            pending_retry: false,
                            relaunch: true,
                        }),
                    );
                }
                Err(err) => {
                    push_event(
                        &self.event_queue,
                        AppEvent::SettingsDomainEvent(Event::DebugExportFinished {
                            notice: String::new(),
                            error: err,
                            pending_retry: false,
                            relaunch: false,
                        }),
                    );
                }
            }
            return;
        }

        let pending_retry = session.pending_export.is_some();
        let host = ctx.debug_session.clone();
        let q = self.event_queue.clone();
        gpui_tokio::Tokio::spawn(cx, async move {
            let result = match host.attachments_for(&session.id, include_crashes) {
                Ok(attachments) => {
                    let status_val = host.status_value();
                    twilight_core::debug_session::export_debug_bundle(
                        rt,
                        session,
                        attachments,
                        status_val,
                        destination,
                    )
                    .await
                    .map_err(|e| e.to_string())
                }
                Err(e) => Err(e),
            };
            let (notice, error) = match result {
                Ok(p) => (format!("已导出调试包：{}", p.display()), String::new()),
                Err(e) => (String::new(), e),
            };
            push_event(
                &q,
                AppEvent::SettingsDomainEvent(Event::DebugExportFinished {
                    notice,
                    error,
                    pending_retry,
                    relaunch: false,
                }),
            );
        })
        .detach();
    }

    fn handle_plugin_field_changed(
        &mut self,
        plugin_id: String,
        key: String,
        val: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        let mut parsed_value = serde_json::Value::String(val.clone());
        let mut command_form=false;let mut live=None;
        if let Ok(mut state) = self.shared.lock() {
            for form in &mut state.settings_workspace.plugin_forms {
                // Keyboard selection updates a native select while its popup stays open;
                // clicking an option closes it through the separate on_toggle callback.
                let selecting_open_field = form.owner() == plugin_id
                    && form.open_select_key.as_deref() == Some(format!("{plugin_id}:{key}").as_str())
                    && form.fields.iter().any(|field| field.key == key && field.kind == twilight_ui::workspaces::settings_workspace::PluginFieldKind::Select);
                if !selecting_open_field && !(form.is_wallpaper_picker()&&form.owner()==plugin_id&&key.starts_with("wep.")&&form.open_select_key.as_ref().is_some_and(|k|k.contains(":color:"))){form.open_select_key = None;}
                let auto=form.live_action(&key);let we_picker=form.is_wallpaper_picker();
                if form.owner() == plugin_id
                    && let Some(field) = form.fields.iter_mut().find(|f| f.key == key)
                {
                    if form.busy{
                        if form.resetting{return}
                        if matches!(field.kind,twilight_ui::workspaces::settings_workspace::PluginFieldKind::Color|twilight_ui::workspaces::settings_workspace::PluginFieldKind::Range){
                            field.value=val.clone();self.settings_domain.plugin_pending_live.entry(plugin_id.clone()).or_default().insert(key.clone(),val);cx.notify();return
                        }
                        if form.live||we_picker{self.settings_domain.plugin_pending_live.entry(plugin_id.clone()).or_default().insert(key.clone(),val.clone());}
                        return
                    }
                    if form.submit.is_some(){command_form=true;form.feedback.clear();live=auto;}
                    use twilight_ui::workspaces::settings_workspace::PluginFieldKind as K;
                    match field.kind {
                        K::Toggle => {
                            let b = val == "true";
                            parsed_value = serde_json::Value::Bool(b);
                            field.value = if b { "true" } else { "false" }.into();
                        }
                        K::Range => {
                            if let Ok(n) = val.parse::<f64>() {
                                parsed_value = serde_json::json!(n);
                            }
                            field.value = val.clone();
                        }
                        K::Password => {
                            field.value.clear();if command_form{self.settings_domain.plugin_draft_secrets.insert((plugin_id.clone(),key.clone()),val.clone());}
                        }
                        _ => {
                            field.value = val.clone();
                        }
                    }
                }
            }
        }
        cx.notify();
        if command_form{
            if let Some((key,cmd))=live{self.handle_plugin_button_invoked(plugin_id,key,cmd,cx)}
            return
        }
        gpui_tokio::Tokio::spawn(cx, async move {
            let mut map = serde_json::Map::new();
            map.insert(key, parsed_value);
            let _ = rt.save_plugin_settings_values(&plugin_id, map).await;
        })
        .detach();
    }

    fn handle_plugin_button_invoked(
        &mut self,
        plugin_id: String,
        key: String,
        cmd: String,
        cx: &mut Context<Self>,
    ) {
        let Some(rt) = self.runtime.clone() else {
            return;
        };
        if cmd.trim().is_empty() {
            return;
        }
        if plugin_id.contains(':') {
            let (actual,args)={
                let Ok(mut g)=self.shared.lock()else{return};
                let Some(f)=g.settings_workspace.plugin_forms.iter_mut().find(|f|f.owner()==plugin_id)else{return};
                if f.busy{return}
                let values=f.fields.iter().filter(|p|p.kind!=twilight_ui::workspaces::settings_workspace::PluginFieldKind::Button).map(|p|{
                    let v=self.settings_domain.plugin_draft_secrets.get(&(plugin_id.clone(),p.key.clone())).unwrap_or(&p.value);
                    (p.key.clone(),serde_json::Value::String(v.clone()))
                }).collect::<serde_json::Map<_,_>>();
                let Some(args)=f.command_arguments(&key,&cmd,values)else{return};
                f.busy=true;f.resetting=key=="$reset";f.feedback.clear();(f.plugin_id.clone(),args)
            };
            let queue=self.event_queue.clone();gpui_tokio::Tokio::spawn(cx,async move{
                let result=rt.invoke_plugin_command(&actual,&cmd,&args).await.map_err(|e|e.to_string());
                push_event(&queue,AppEvent::SettingsDomainEvent(Event::PluginCommandDone(plugin_id,result)));
            }).detach();cx.notify();return
        }
        gpui_tokio::Tokio::spawn(cx, async move {
            let _ = rt.invoke_plugin_command(&plugin_id, &cmd, &[]).await;
        })
        .detach();
    }
}

#[cfg(test)]
mod settings_controller_m14_tests {
    use super::*;

    #[test]
    fn restart_reasons_detects_cache_path_gpu_transparency_experience_and_proxy() {
        let launch = twilight_core::AppSettings {
            cache_path: "C:\\CacheA".into(),
            ..Default::default()
        };
        assert!(compute_restart_reasons(&launch, &launch).is_empty());

        let mut modified = launch.clone();
        modified.hardware_acceleration = !launch.hardware_acceleration;
        modified.window_transparency = !launch.window_transparency;
        modified.cache_path = "C:\\CacheB".into();
        modified.proxy_mode = twilight_core::ProxyMode::Custom;
        modified.startup_experience = Some(twilight_core::settings::StartupExperienceSelection {
            plugin_id: "com.twilight.rhine".into(),
            experience_id: "rhine-lab".into(),
        });
        let reasons = compute_restart_reasons(&modified, &launch);
        assert_eq!(
            reasons,
            vec!["完整界面", "GPU 加速", "窗口透明", "缓存位置", "插件代理"]
        );
    }

    #[test]
    fn managed_cache_size_and_clear_preserve_user_downloads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let cover_dir = root.join("cover-cache");
        let downloads_dir = root.join("downloads");
        std::fs::create_dir_all(&cover_dir).unwrap();
        std::fs::create_dir_all(&downloads_dir).unwrap();
        std::fs::write(cover_dir.join("a.jpg"), vec![1u8; 2048]).unwrap();
        std::fs::write(downloads_dir.join("song.flac"), vec![2u8; 4096]).unwrap();

        let roots = dedup_cache_roots(&root.to_string_lossy(), &root);
        assert_eq!(roots.len(), 1);
        assert_eq!(measure_managed_cache_bytes(&roots), 2048);

        clear_managed_cache_dirs(&roots).expect("clear managed dirs");
        assert_eq!(measure_managed_cache_bytes(&roots), 0);
        assert!(cover_dir.exists());
        assert!(downloads_dir.join("song.flac").exists());
    }

    #[test]
    fn loudness_cache_file_measurement_and_cleanup() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(measure_loudness_cache_bytes(dir.path()), 0);
        std::fs::write(dir.path().join("loudness-analysis-cache.json"), b"{}\n").unwrap();
        std::fs::write(dir.path().join("loudness-analysis-cache.json.bak"), b"{}").unwrap();
        assert_eq!(measure_loudness_cache_bytes(dir.path()), 3);
        clear_loudness_cache_files(dir.path());
        assert_eq!(measure_loudness_cache_bytes(dir.path()), 0);
        assert!(!dir.path().join("loudness-analysis-cache.json.bak").exists());
    }

    #[test]
    fn restart_reasons_normalizes_nonexistent_case_relative_and_dot_paths() {
        let cwd = std::env::current_dir().expect("cwd");
        let abs_nonexistent = cwd
            .join("nonexistent_m14_cache_root")
            .join("sub")
            .join("..")
            .join("leaf/");
        let launch = twilight_core::AppSettings {
            cache_path: abs_nonexistent.to_string_lossy().into_owned(),
            ..Default::default()
        };

        let mut same_rel_and_case = launch.clone();
        same_rel_and_case.cache_path = "NONEXISTENT_M14_CACHE_ROOT/leaf".into();
        assert!(
            compute_restart_reasons(&same_rel_and_case, &launch).is_empty(),
            "nonexistent relative/case-folded path must not trigger false-positive restart reason"
        );

        let mut same_slashes = launch.clone();
        same_slashes.cache_path = abs_nonexistent
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_uppercase();
        assert!(compute_restart_reasons(&same_slashes, &launch).is_empty());

        let mut different = launch.clone();
        different.cache_path = "NONEXISTENT_M14_CACHE_ROOT/other_leaf".into();
        assert_eq!(
            compute_restart_reasons(&different, &launch),
            vec!["缓存位置"]
        );
    }

    #[test]
    fn cache_scan_gen_invalidation_rejects_stale_scan_results() {
        let mut domain = DomainState::default();
        let gen1 = domain.begin_cache_scan();
        assert!(domain.apply_cache_scan_bytes(gen1, 4096, 512));
        assert_eq!(domain.cache_bytes.load(Ordering::Relaxed), 4096);
        assert_eq!(domain.loudness_cache_bytes.load(Ordering::Relaxed), 512);

        // Simulate ClearCacheConfirmed / ClearLoudnessConfirmed bumping cache_scan_gen
        // while an earlier scan is still in flight.
        let stale_gen = domain.begin_cache_scan();
        let post_clear_gen = domain.invalidate_cache_scan();
        assert_ne!(stale_gen, post_clear_gen);
        assert!(!domain.apply_cache_scan_bytes(stale_gen, 999_999, 888_888));
        assert_eq!(domain.cache_bytes.load(Ordering::Relaxed), 4096);
        assert_eq!(domain.loudness_cache_bytes.load(Ordering::Relaxed), 512);
    }

    #[test]
    fn clear_managed_cache_dirs_handles_broken_junctions_files_and_partial_failures() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("cache_root");
        std::fs::create_dir_all(&root).unwrap();

        // Populate normal cache dir that should be cleaned even if another slot fails or is weird.
        let ncm_dir = root.join("ncm-cache");
        std::fs::create_dir_all(&ncm_dir).unwrap();
        std::fs::write(ncm_dir.join("track.bin"), b"123456").unwrap();

        // Regular file occupying a managed cache directory slot.
        let network_slot = root.join("network-cache");
        std::fs::write(&network_slot, b"not-a-dir").unwrap();

        // External target that must NEVER be deleted when cover-cache is a junction.
        let external_secret = dir.path().join("external_secret");
        std::fs::create_dir_all(&external_secret).unwrap();
        std::fs::write(external_secret.join("precious.txt"), b"keep-me").unwrap();

        #[cfg(target_os = "windows")]
        {
            let cover_junction = root.join("cover-cache");
            let broken_target = dir.path().join("deleted_target");
            std::fs::create_dir_all(&broken_target).unwrap();
            let audio_junction = root.join("audio-engine-cache");

            // Live junction in cover-cache, broken junction in audio-engine-cache.
            let mk1 = std::process::Command::new("cmd.exe")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &cover_junction.to_string_lossy(),
                    &external_secret.to_string_lossy(),
                ])
                .output()
                .expect("mklink live junction");
            assert!(mk1.status.success(), "mk1 failed: {mk1:?}");

            let mk2 = std::process::Command::new("cmd.exe")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &audio_junction.to_string_lossy(),
                    &broken_target.to_string_lossy(),
                ])
                .output()
                .expect("mklink broken junction");
            assert!(mk2.status.success(), "mk2 failed: {mk2:?}");
            std::fs::remove_dir_all(&broken_target).unwrap();
        }

        clear_managed_cache_dirs(std::slice::from_ref(&root))
            .expect("clear_managed_cache_dirs should handle junctions & file slots");

        for sub in MANAGED_MUSIC_CACHE_DIRS {
            assert!(
                root.join(sub).is_dir(),
                "expected {sub} to be recreated as a real directory"
            );
        }
        assert!(!ncm_dir.join("track.bin").exists());
        assert_eq!(
            std::fs::read(external_secret.join("precious.txt")).unwrap(),
            b"keep-me"
        );

        // Partial failure test: hold an open exclusive file handle inside renderer-cache on Windows
        // (or verify all sibling dirs are still processed when one slot errors).
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let locked_dir = root.join("renderer-cache");
            std::fs::write(ncm_dir.join("stale.bin"), b"stale").unwrap();
            let locked_file_path = locked_dir.join("locked.dat");
            let _locked = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .share_mode(0)
                .open(&locked_file_path)
                .expect("open exclusive file");

            let res = clear_managed_cache_dirs(std::slice::from_ref(&root));
            assert!(res.is_err(), "locked directory should report error");
            // Sibling ncm-cache must still have been cleared despite renderer-cache error!
            assert!(!ncm_dir.join("stale.bin").exists());
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn relaunch_command_uses_env_pid_wait_and_runs_target_in_space_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let space_dir = dir.path().join("Program Files With Spaces");
        std::fs::create_dir_all(&space_dir).unwrap();
        let marker = space_dir.join("launched marker.txt");
        let target_cmd = space_dir.join("relaunch target.cmd");
        std::fs::write(
            &target_cmd,
            format!("@echo launched>\"{}\"\r\n", marker.display()),
        )
        .unwrap();

        let cmd = build_relaunch_command(&target_cmd, 4242);
        assert_eq!(cmd.get_program().to_string_lossy(), "powershell.exe");
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                RELAUNCH_HELPER_SCRIPT,
            ]
        );
        // Path is passed exclusively via environment variable, never interpolated into command args.
        assert!(!args.iter().any(|a| a.contains("Program Files With Spaces")));
        let envs: std::collections::BTreeMap<String, String> = cmd
            .get_envs()
            .filter_map(|(k, v)| {
                v.map(|val| (
                    k.to_string_lossy().into_owned(),
                    val.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(envs.get("TWILIGHT_RELAUNCH_PID").map(String::as_str), Some("4242"));
        assert_eq!(
            envs.get("TWILIGHT_RELAUNCH_EXE").map(String::as_str),
            Some(target_cmd.to_string_lossy().as_ref())
        );

        // End-to-end process-exit wait probe: spawn a short-lived dummy parent process,
        // launch build_relaunch_command against its PID, and verify marker is written only after exit.
        let mut parent = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "Start-Sleep -Milliseconds 350"])
            .spawn()
            .expect("spawn dummy parent");
        let parent_pid = parent.id();
        let mut relaunch_child = build_relaunch_command(&target_cmd, parent_pid)
            .spawn()
            .expect("spawn relaunch helper");

        let parent_status = parent.wait().expect("wait dummy parent");
        assert!(parent_status.success());
        let helper_status = relaunch_child.wait().expect("wait relaunch helper");
        assert!(helper_status.success());

        // Start-Process launches target_cmd asynchronously; poll briefly for file write.
        let mut found = false;
        for _ in 0..40 {
            if marker.exists() {
                found = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(found, "target command in path with spaces did not execute");
    }

    #[test]
    fn bug5_enqueue_pending_playback_coalesces_duplicates_and_preserves_distinct_order() {
        use twilight_ui::workspaces::settings_workspace::PlaybackSettingsCommand as C;
        let mut dom = DomainState::default();
        dom.enqueue_pending_playback(C::Exclusive(true));
        dom.enqueue_pending_playback(C::Number("crossfade".into(), 1.5));
        dom.enqueue_pending_playback(C::Select("output".into(), "wasapi".into()));
        dom.enqueue_pending_playback(C::Number("crossfade".into(), 4.0));
        dom.enqueue_pending_playback(C::Exclusive(false));
        dom.enqueue_pending_playback(C::Number("buffer".into(), 512.0));

        assert_eq!(dom.pending_playback.len(), 4);
        assert!(matches!(&dom.pending_playback[0], C::Select(k, v) if k == "output" && v == "wasapi"));
        assert!(matches!(&dom.pending_playback[1], C::Number(k, v) if k == "crossfade" && (*v - 4.0).abs() < 1e-6));
        assert!(matches!(&dom.pending_playback[2], C::Exclusive(false)));
        assert!(matches!(&dom.pending_playback[3], C::Number(k, v) if k == "buffer" && (*v - 512.0).abs() < 1e-6));

        dom.pending_playback.clear();
        assert!(dom.pending_playback.is_empty());
    }

    #[test]
    fn clear_history_logs_manages_files_honestly() {
        let dir = std::env::temp_dir().join(format!("te-m15-logs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("problem-markers.log"),b"fixture retained marker\n").unwrap();

        let after_clear = clear_history_logs_in_dir(&dir).expect("clear logs");
        assert_eq!(after_clear, 0);
        assert!(!dir.join("problem-markers.log").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
