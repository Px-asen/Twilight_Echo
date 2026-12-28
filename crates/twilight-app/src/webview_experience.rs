//! Isolated WebView2 `HtmlBridge` Experience lifecycle & typed RPC bridge.
//!
//! Mounted from `wallpaper_movie.rs` (`#[path = "webview_experience.rs"] mod webview_experience;`)
//! GPUI surfaces mount isolated browser children only while their HTML UI is in use.

use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use twilight_core::MotionPreference;
use twilight_core::playback::{PlaybackCoordinatorState, PlaybackTransportState, SleepTimerMode};
use twilight_core::settings::PlaybackOrderMode;
use twilight_core::twilight_db::library::{
    CollectionKind, LibraryPagedReader, LibraryQuery, SortDirection, browse_collections,
    get_browse_revision, get_track_by_id, query_window_snapshot,
};
use twilight_core::twilight_db::personal::{
    append_tracks_to_manual_playlist, get_playlist_items, list_playlists,
    remove_tracks_from_manual_playlist, toggle_track_favorites, upsert_playlist,
};
use twilight_core::twilight_db::queue::{QueueInsertItem, read_queue_page};
use twilight_shell::hub_pages::{
    ActivePluginExperienceState, HtmlBridgeSessionStatus, PluginAction, clear_html_bridge_status,
    set_html_bridge_status, take_html_bridge_action,
};
use twilight_theme::ThemeMode;
use twilight_ui::ActiveThemeState;
use twilight_win32::webview_host::{
    ExperiencePlacement, IsolatedWebViewHandle, IsolatedWebViewSpec, WebViewHostCommand, WebViewHostEvent,
    allowed_methods_for_permissions, authorize_bridge_request, is_webview2_available,
    open_external_https_url, spawn_isolated_experience_webview, validate_external_https_url,
};

const MAX_EXPERIENCE_PREFS_BYTES: usize = 64 * 1024;

const SUPPORTED_EXPERIENCE_METHODS: &[&str] = &[
    "host.capabilities",
    "host.environment",
    "host.exit",
    "host.openLink",
    "host.panel",
    "host.fullscreen",
    "plugin.request",
    "preferences.read",
    "preferences.write",
    "player.state",
    "player.play",
    "player.pause",
    "player.toggle",
    "player.stop",
    "player.next",
    "player.previous",
    "player.seek",
    "player.volume",
    "player.mode",
    "player.rate",
    "player.sleep",
    "player.queue",
    "player.lyrics",
    "player.setQueue",
    "player.playQueue",
    "player.removeQueue",
    "player.clearQueue",
    "library.list",
    "library.search",
    "library.playlists",
    "library.favorite",
    "library.createPlaylist",
    "library.addToPlaylist",
    "library.removeFromPlaylist",
    "library.scan",
    "settings.read",
    "settings.update",
    "audio.read",
    "dsp.read",
    "radio.list",
    "radio.play",
    "podcasts.list",
    "network.profiles",
    "stats.read",
    "plugins.list",
    "online.providers",
    "music.library",
    "music.scan",
    "music.metadata.read",
    "music.metadata.write",
    "music.metadata.operate",
    "player.transition",
];

fn capabilities_methods_for_permissions(permissions: &[String]) -> Vec<&'static str> {
    allowed_methods_for_permissions(permissions)
        .into_iter()
        .filter(|m| SUPPORTED_EXPERIENCE_METHODS.contains(m)
            || super::super::rhine_host_services::METHODS.contains(m)
            || super::super::rhine_library_bridge::METHODS.contains(m))
        .collect()
}

static PREFS_LOCKS: LazyLock<StdMutex<HashMap<String, Arc<StdMutex<()>>>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static PREFS_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn plugin_prefs_lock(plugin_id: &str) -> Arc<StdMutex<()>> {
    let mut map = PREFS_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(plugin_id.to_string())
        .or_insert_with(|| Arc::new(StdMutex::new(())))
        .clone()
}

pub(in crate::app_controller) fn read_experience_preferences(
    plugin_id: &str,
    data_dir: Option<&Path>,
) -> Result<Value, String> {
    let Some(dir) = data_dir else {
        return Ok(json!({}));
    };
    let lock = plugin_prefs_lock(plugin_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join("experience-preferences.json");
    if !path.is_file() {
        return Ok(json!({}));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let val: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    Ok(val)
}

pub(in crate::app_controller) fn write_experience_preferences(
    plugin_id: &str,
    data_dir: Option<&Path>,
    val: &Value,
) -> Result<Value, String> {
    let dir = data_dir.ok_or_else(|| "Plugin data directory unavailable".to_string())?;
    if !val.is_object() {
        return Err("Invalid preferences value".into());
    }
    let serialized = serde_json::to_string_pretty(val).map_err(|e| e.to_string())?;
    if serialized.len() > MAX_EXPERIENCE_PREFS_BYTES {
        return Err("Preferences payload exceeds 64 KiB limit".into());
    }
    let lock = plugin_prefs_lock(plugin_id);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let target = dir.join("experience-preferences.json");
    let seq = PREFS_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(
        "experience-preferences.json.{}.{}.tmp",
        std::process::id(),
        seq
    ));
    if let Err(err) = std::fs::write(&tmp, serialized.as_bytes()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    const BACKOFF_MS: [u64; 3] = [1, 2, 4];
    for attempt in 0..=BACKOFF_MS.len() {
        match std::fs::rename(&tmp, &target) {
            Ok(()) => return Ok(val.clone()),
            Err(err) => {
                let retryable = err.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(err.raw_os_error(), Some(5 | 32));
                if retryable && attempt < BACKOFF_MS.len() {
                    std::thread::sleep(Duration::from_millis(BACKOFF_MS[attempt]));
                    continue;
                }
                let _ = std::fs::remove_file(&tmp);
                return Err(err.to_string());
            }
        }
    }
    unreachable!()
}

type ResolveResult = Result<(String, PathBuf, String, PathBuf, u32, Vec<String>), String>;

struct ActiveHtmlSession {
    plugin_id: String,
    experience_id: String,
    title: String,
    bridge_version: u32,
    permissions: Vec<String>,
    data_dir: Option<PathBuf>,
    handle: Option<IsolatedWebViewHandle>,
    resolve_rx: Option<mpsc::Receiver<ResolveResult>>,
    unavailable_latched: bool,
    connected: bool,
    tone: String,
    last_player_push: Instant,
    last_player_rev: u64,
    last_theme_sig: String,
    last_event_ms: i64,
    last_library_rev: i64,
    placement: Option<ExperiencePlacement>,
    collection: Arc<super::super::rhine_library_bridge::QueueState>,
    services: Arc<super::super::rhine_host_services::ServicesState>,
}

impl Drop for ActiveHtmlSession {
    fn drop(&mut self) {
        self.services.close();
        if let Some(h) = self.handle.take() {
            h.close();
        }
    }
}

use twilight_shell::html_experience::{self, Mount, Placement};
thread_local! {
    static HTML_SESSIONS: RefCell<HashMap<u64, Option<ActiveHtmlSession>>> = RefCell::new(HashMap::new());
}

#[cfg(feature="visual-tests")]
pub(in crate::app_controller) fn probe_send(id:u64,command:WebViewHostCommand)->bool {
    HTML_SESSIONS.with(|s|s.borrow().get(&id).and_then(Option::as_ref).and_then(|s|s.handle.as_ref()).is_some_and(|h|h.send(command)))
}
#[cfg(feature="visual-tests")]
pub(in crate::app_controller) fn probe_sessions()->usize {HTML_SESSIONS.with(|s|s.borrow().values().filter(|s|s.as_ref().is_some_and(|s|s.handle.is_some())).count())}

pub(in crate::app_controller) fn tick(app: &mut TwilightDesktopApp, window:&mut Window, cx: &mut Context<TwilightDesktopApp>) {
    if app.is_tour_mode { return; }
    let mounts=html_experience::mounted();
    HTML_SESSIONS.with(|sessions| {
        let mut sessions=sessions.borrow_mut();
        sessions.retain(|id,_|mounts.iter().any(|m|m.id==*id && !m.exited.get()));
        for mount in mounts {
            if mount.exited.get() && !mount.retry.get() {continue;}
            tick_mount(app,window,cx,&mount,sessions.entry(mount.id).or_default());
        }
    });
}

/// On macOS the page's own view is what takes the keyboard.
#[cfg(target_os = "macos")]
fn focus_native(mount:&Mount,window:&mut Window,cx:&mut Context<TwilightDesktopApp>) {
    use gpui::Focusable;
    if let Some(page)=mount.native.borrow().as_ref(){window.focus(&page.focus_handle(cx),cx);}
}

fn set_mount_status(mount:&Mount,plugin_id:&str,experience_id:&str,status:HtmlBridgeSessionStatus) {
    *mount.status.borrow_mut()=status.clone();
    set_html_bridge_status(plugin_id,experience_id,status);
}

fn mount_placement(app:&TwilightDesktopApp,window:&mut Window,mount:&Mount,cx:&mut Context<TwilightDesktopApp>)->Option<ExperiencePlacement> {
    let g=mount.geometry.get()?;
    if g.window.window_id()!=window.window_handle().window_id(){return None;}
    let parent=crate::capture::extract_window_hwnd(window)?.0 as isize;
    let shell=app.shell.read(cx);
    let d=&app.dialogs_host.read(cx).model;
    let modal=d.active_dialog.is_some()||d.metadata_consent.visible||d.file_tags.is_some()||d.task_center_open||app.dialogs_host.read(cx).command_palette_mounted();
    let page_open=matches!(super::plugins_controller::PLUGIN_OVERLAY_STORE.read().active_experience,Some(ActivePluginExperienceState::HtmlBridge{..}));
    let blocked=modal || match mount.placement {
        Placement::Sidebar=>shell.drawer_modal_open||shell.model.active_tool.is_some()||page_open,
        Placement::Page=>d.experience_flyout_open||shell.model.active_tool.is_some(),
        Placement::Panel=>false,
    };
    let rect=|b:Bounds<gpui::Pixels>|[(b.origin.x.as_f32()*g.scale).round() as i32,(b.origin.y.as_f32()*g.scale).round() as i32,(b.size.width.as_f32()*g.scale).round() as i32,(b.size.height.as_f32()*g.scale).round() as i32];
    Some(ExperiencePlacement{parent,bounds:rect(g.bounds),clip:rect(g.clip),visible:!blocked})
}

fn tick_mount(app:&mut TwilightDesktopApp,window:&mut Window,cx:&mut Context<TwilightDesktopApp>,mount:&Mount,session:&mut Option<ActiveHtmlSession>) {
    let Some(mut placement)=mount_placement(app,window,mount,cx) else{return;};
    let plugin_id=mount.plugin_id.clone();let experience_id=mount.experience_id.clone();let title=mount.title.clone();
    let bridge_version=0;let permissions:Vec<String>=Vec::new();
    let mut need_notify = false;
    let mut should_close_overlay = false;
    let runtime_opt = app.runtime.clone();
    let eq = app.event_queue.clone();

    (|| {
        let guard=&mut *session;
        if mount.retry.replace(false) { *guard=None; }

        if let Some(action) = take_html_bridge_action(&plugin_id, &experience_id) {
            match action.as_str() {
                "focus" => {
                    if let Some(sess) = guard.as_ref()
                        && let Some(handle) = sess.handle.as_ref()
                    {
                        handle.send(WebViewHostCommand::Focus);
                        #[cfg(target_os = "macos")]
                        focus_native(mount,window,cx);
                    }
                }
                "relaunch" => {
                    *guard = None;
                }
                _ => {}
            }
        }

        let matches_current = guard
            .as_ref()
            .is_some_and(|s| s.plugin_id == plugin_id && s.experience_id == experience_id);
        if !matches_current {
            if let Some(prev) = guard.take() {
                clear_html_bridge_status(&prev.plugin_id, &prev.experience_id);
            }
            if !is_webview2_available() {
                set_mount_status(mount,
                    &plugin_id,
                    &experience_id,
                    HtmlBridgeSessionStatus::Unavailable(
                        if cfg!(windows) {
                            "系统未安装 WebView2 运行时，无法打开隔离 HTML 体验"
                        } else if cfg!(target_os = "macos") {
                            "网页内容已通过环境变量停用，无法打开 HTML 体验"
                        } else {
                            "需要安装 WebKitGTK 4.1 才能打开 HTML 体验"
                        }
                        .into(),
                    ),
                );
                *guard = Some(ActiveHtmlSession {
                    plugin_id: plugin_id.clone(),
                    experience_id: experience_id.clone(),
                    title: title.clone(),
                    bridge_version,
                    permissions: permissions.clone(),
                    data_dir: None,
                    handle: None,
                    resolve_rx: None,
                    unavailable_latched: true,
                    connected: false,
                    tone: "day".into(),
                    last_player_push: Instant::now(),
                    last_player_rev: 0,
                    last_theme_sig: String::new(),
                    last_event_ms: 0,
                    last_library_rev: 0,
                    placement: None,
                    collection: Default::default(),
                    services: Arc::new(super::super::rhine_host_services::ServicesState::for_html(mount.id,plugin_id.clone(),permissions.clone())),
                });
                need_notify = true;
                return;
            }

            set_mount_status(mount,
                &plugin_id,
                &experience_id,
                HtmlBridgeSessionStatus::Connecting,
            );
            need_notify = true;

            let resolve_rx = runtime_opt.as_ref().map(|rt| {
                let (tx, rx) = mpsc::sync_channel(1);
                let rt_bg = rt.clone();
                let pid = plugin_id.clone();
                let eid = experience_id.clone();
                gpui_tokio::Tokio::spawn(cx, async move {
                    let res = resolve_experience_spec(&rt_bg, &pid, &eid).await;
                    let _ = tx.send(res);
                })
                .detach();
                rx
            });

            if resolve_rx.is_none() {
                set_mount_status(mount,
                    &plugin_id,
                    &experience_id,
                    HtmlBridgeSessionStatus::Error(
                        "TwilightRuntime 尚未就绪，无法启动插件体验".into(),
                    ),
                );
            }

            *guard = Some(ActiveHtmlSession {
                plugin_id: plugin_id.clone(),
                experience_id: experience_id.clone(),
                title: title.clone(),
                bridge_version,
                permissions: permissions.clone(),
                data_dir: None,
                handle: None,
                resolve_rx,
                unavailable_latched: false,
                connected: false,
                tone: "day".into(),
                last_player_push: Instant::now(),
                last_player_rev: 0,
                last_theme_sig: String::new(),
                last_event_ms: 0,
                last_library_rev: 0,
                    placement: None,
                    collection: Default::default(),
                    services: Arc::new(super::super::rhine_host_services::ServicesState::for_html(mount.id,plugin_id.clone(),permissions.clone())),
            });
        }

        let Some(sess) = guard.as_mut() else {
            return;
        };
        if sess.unavailable_latched {
            return;
        }

        if sess.handle.is_none()
            && let Some(rx) = sess.resolve_rx.as_ref()
            && let Ok(resolved) = rx.try_recv()
        {
            sess.resolve_rx = None;
            match resolved {
                Ok((version, version_root, entry_rel, data_dir, bridge, granted)) => {
                    sess.bridge_version=bridge;sess.permissions=granted;
                    sess.services=Arc::new(super::super::rhine_host_services::ServicesState::for_html(mount.id,plugin_id.clone(),sess.permissions.clone()));
                    sess.data_dir = Some(data_dir);
                    let spec = IsolatedWebViewSpec {
                        title: sess.title.clone(),
                        plugin_id: sess.plugin_id.clone(),
                        experience_id: sess.experience_id.clone(),
                        version,
                        version_root,
                        entry_rel,
                        bridge_version: sess.bridge_version,
                        permissions: sess.permissions.clone(),
                        width: 1080,
                        height: 740,
                        embedded: Some(ExperiencePlacement{visible:false,..placement}),
                        cover_roots:runtime_opt.as_ref().map(|rt|{
                            let paths=rt.app().paths();let mut roots=vec![paths.cover_cache_dir.clone()];
                            if let Some(root)=&paths.legacy_userdata_dir{roots.extend([root.join("music-cache/cover-cache"),root.join("cover-cache")]);}roots
                        }).unwrap_or_default(),
                    };
                    match spawn_isolated_experience_webview(spec) {
                        Ok(handle) => {
                            #[cfg(target_os = "linux")]
                            {
                                *mount.remote.borrow_mut() =
                                    Some(twilight_shell::remote_page::RemotePage::new(handle.view().clone()));
                            }
                            #[cfg(target_os = "macos")]
                            {
                                *mount.native.borrow_mut() = handle.page().lend().and_then(|view| {
                                    // SAFETY: A new page is in no window yet, and its host leaves it
                                    // alone from now on.
                                    unsafe { gpui::NativeView::new(view, window, cx) }
                                        .inspect_err(|error| tracing::warn!(%error, "plugin page cannot be shown"))
                                        .ok()
                                });
                            }
                            sess.handle = Some(handle);
                            set_mount_status(mount,
                                &sess.plugin_id,
                                &sess.experience_id,
                                HtmlBridgeSessionStatus::Connecting,
                            );
                            need_notify = true;
                        }
                        Err(err) => {
                            set_mount_status(mount,
                                &sess.plugin_id,
                                &sess.experience_id,
                                HtmlBridgeSessionStatus::Error(err.to_string()),
                            );
                            need_notify = true;
                        }
                    }
                }
                Err(err) => {
                    set_mount_status(mount,
                        &sess.plugin_id,
                        &sess.experience_id,
                        HtmlBridgeSessionStatus::Error(err),
                    );
                    need_notify = true;
                }
            }
        }

        let Some(handle) = sess.handle.as_ref() else {
            return;
        };

        placement.visible &= sess.connected;
        if sess.placement != Some(placement) {
            handle.send(WebViewHostCommand::Place(placement));sess.placement=Some(placement);
        }
        if let Some(backward)=mount.focus_request.take(){
            handle.send(WebViewHostCommand::FocusFromTab{backward});
            #[cfg(target_os = "macos")]
            focus_native(mount,window,cx);
        }
        let mut closed_by_host = false;
        while let Some(ev) = handle.try_recv() {
            match ev {
                WebViewHostEvent::Focused=>{mount.focused.set(true);window.focus(&mount.focus,cx);},
                WebViewHostEvent::MoveFocus{backward}=>{
                    mount.focused.set(false);window.focus(&mount.focus,cx);
                    if backward{window.focus_prev(cx);}else{window.focus_next(cx);}
                    #[cfg(windows)]
                    if let Some(parent)=crate::capture::extract_window_hwnd(window){unsafe{let _=windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(parent));}}
                },
                WebViewHostEvent::Connecting => {
                    sess.services.close();
                    sess.services=Arc::new(super::super::rhine_host_services::ServicesState::for_html(mount.id,plugin_id.clone(),sess.permissions.clone()));
                    sess.collection=Default::default();
                    sess.connected=false;
                    set_mount_status(mount,
                        &sess.plugin_id,
                        &sess.experience_id,
                        HtmlBridgeSessionStatus::Connecting,
                    );
                    need_notify = true;
                }
                WebViewHostEvent::Connected {
                    bridge_version: ver,
                } => {
                    sess.connected = true;
                    set_mount_status(mount,
                        &sess.plugin_id,
                        &sess.experience_id,
                        HtmlBridgeSessionStatus::Connected {
                            bridge_version: ver,
                            tone: sess.tone.clone(),
                        },
                    );
                    let appearance = build_appearance_payload(cx,runtime_opt.as_deref());
                    sess.last_theme_sig = appearance.to_string();
                    handle.send(WebViewHostCommand::PushEvent {
                        event: "appearance".into(),
                        value: appearance,
                    });
                    if sess.permissions.iter().any(|p| p == "player:observe")
                        && let Some(rt) = runtime_opt.as_ref()
                    {
                        // If a song is still opening, the tick below sends the first state later.
                        if let Some(snap) = rt.app().playback().try_shared_snapshot() {
                            sess.last_player_rev = snap.clock.revision;
                            sess.last_player_push = Instant::now();
                            handle.send(WebViewHostCommand::PushEvent {
                                event: "player".into(),
                                value: build_player_state_dto(rt, &snap),
                            });
                        }
                    } else {
                        handle.send(WebViewHostCommand::PushEvent {
                            event: "player".into(),
                            value: Value::Null,
                        });
                    }
                    need_notify = true;
                }
                WebViewHostEvent::ToneChanged(tone) => {
                    sess.tone = tone.clone();
                    if sess.connected {
                        set_mount_status(mount,
                            &sess.plugin_id,
                            &sess.experience_id,
                            HtmlBridgeSessionStatus::Connected {
                                bridge_version: sess.bridge_version,
                                tone,
                            },
                        );
                        need_notify = true;
                    }
                }
                WebViewHostEvent::Error(msg) => {
                    sess.connected = false;
                    set_mount_status(mount,
                        &sess.plugin_id,
                        &sess.experience_id,
                        HtmlBridgeSessionStatus::Error(msg),
                    );
                    need_notify = true;
                }
                WebViewHostEvent::Closed(_) => {
                    closed_by_host = true;
                    break;
                }
                WebViewHostEvent::RpcRequest { document, id, method, args } => {
                    let raw_len = serde_json::to_vec(&args).map(|b| b.len()).unwrap_or(0);
                    if let Err(err) =
                        authorize_bridge_request(&method, raw_len, &sess.permissions, 0)
                    {
                        handle.send(WebViewHostCommand::ReplyRpc {
                            document,
                            id,
                            value: None,
                            error: Some(err.message),
                        });
                        continue;
                    }
                    if method == "host.exit" {
                        handle.send(WebViewHostCommand::ReplyRpc {
                            document,
                            id,
                            value: Some(Value::Null),
                            error: None,
                        });
                        handle.send(WebViewHostCommand::Close);
                        sess.services.close();
                        should_close_overlay = true;
                        break;
                    }
                    let Some(rt) = runtime_opt.clone() else {
                        handle.send(WebViewHostCommand::ReplyRpc {
                            document,
                            id,
                            value: None,
                            error: Some("TwilightRuntime unavailable".into()),
                        });
                        continue;
                    };
                    let cmd_tx = handle.sender();
                    let pid = sess.plugin_id.clone();
                    let perms = sess.permissions.clone();
                    let ver = sess.bridge_version;
                    let data_dir = sess.data_dir.clone();
                    let eq_rpc = eq.clone();
                    let collection=sess.collection.clone();let launch=mount.placement;
                    let services=sess.services.clone();
                    let artwork=method.starts_with("player.")||method.starts_with("library.")||method.starts_with("online.")||method=="music.library";
                    gpui_tokio::Tokio::spawn(cx, async move {
                        let current=rt.plugin_manager().list_descriptors().await.into_iter().find(|d|d.enabled&&d.manifest.id==pid);
                        let res=if let Some(current)=current {
                            let current_permissions=current.manifest.permissions.iter().map(|p|p.as_str().to_owned()).filter(|p|perms.contains(p)).collect::<Vec<_>>();
                            match authorize_bridge_request(&method,raw_len,&current_permissions,0) {
                              Err(error)=>Err(error.message),
                              Ok(_) if method=="host.capabilities"=> {
                                let methods=allowed_methods_for_permissions(&current_permissions).into_iter().filter(|m|
                                    (SUPPORTED_EXPERIENCE_METHODS.contains(m)||super::super::rhine_library_bridge::METHODS.contains(m)||super::super::rhine_host_services::METHODS.contains(m)) && !(launch==Placement::Sidebar && *m=="host.panel")
                                ).collect::<Vec<_>>();
                                Ok(json!({"bridgeVersion":ver,"methods":methods}))
                              },
                              Ok(_)=> {
                                if let Some(result)=super::super::rhine_host_services::dispatch(rt.clone(),services.clone(),&method,args.clone(),eq_rpc.clone()).await {
                                    result
                                } else if super::super::rhine_library_bridge::METHODS.contains(&method.as_str()) {
                                    let runtime=rt.clone();
                                    let result=tokio::task::spawn_blocking(move|| {
                                        let mut tracks=Vec::new();
                                        let result=super::super::rhine_library_bridge::dispatch(&runtime,&collection,&method,&args,&mut tracks).unwrap();
                                        (result,tracks)
                                    }).await.map_err(|e|e.to_string());
                                    match result {
                                        Ok((Ok(value),tracks))=>super::super::rhine_host_services::remember_saved_tracks(&rt,&services,&tracks).await.map(|_|value),
                                        Ok((Err(error),_))|Err(error)=>Err(error),
                                    }
                                } else {dispatch_bridge_rpc(
                            &rt,
                            &pid,
                            data_dir.as_deref(),
                            ver,
                            &current_permissions,
                            &method,
                            args,
                            &eq_rpc,
                        )
                        .await}
                              },
                            }
                        } else {Err("扩展已停用或移除".into())};
                        let res=res.map(|mut value|{
                            if artwork && let Ok(origin)=twilight_win32::webview_host::experience_origin(&pid) {twilight_win32::webview_host::map_cover_urls(&mut value,&origin);}
                            value
                        });
                        let cmd = match res {
                            Ok(val) => WebViewHostCommand::ReplyRpc {
                            document,
                                id,
                                value: Some(val),
                                error: None,
                            },
                            Err(err) => WebViewHostCommand::ReplyRpc {
                            document,
                                id,
                                value: None,
                                error: Some(err),
                            },
                        };
                        let _ = cmd_tx.send(cmd);
                    })
                    .detach();
                }
            }
        }

        if closed_by_host {
            let status = mount.status.borrow().clone();
            let is_error = matches!(status, HtmlBridgeSessionStatus::Error(_));
            sess.handle.take();sess.connected=false;sess.unavailable_latched=true;
            if !is_error {
                clear_html_bridge_status(&plugin_id, &experience_id);
                should_close_overlay = true;
            }
            need_notify = true;
            return;
        }

        if sess.connected {
            let app_appearance = build_appearance_payload(cx,runtime_opt.as_deref());
            let app_sig = app_appearance.to_string();
            if app_sig != sess.last_theme_sig {
                sess.last_theme_sig = app_sig;
                handle.send(WebViewHostCommand::PushEvent {
                    event: "appearance".into(),
                    value: app_appearance,
                });
            }

            if let Some(rt) = runtime_opt.as_ref() {
                // While a song is still opening the page keeps its last state; the next tick updates it.
                if sess.permissions.iter().any(|p| p == "player:observe")
                    && let Some(snap) = rt.app().playback().try_shared_snapshot()
                {
                    let elapsed_ms = sess.last_player_push.elapsed().as_millis();
                    if snap.clock.revision != sess.last_player_rev || elapsed_ms >= 250 {
                        if snap.clock.revision != sess.last_player_rev {
                            handle.send(WebViewHostCommand::PushEvent{event:"queue".into(),value:Value::Null});
                        }
                        sess.last_player_rev = snap.clock.revision;
                        sess.last_player_push = Instant::now();
                        handle.send(WebViewHostCommand::PushEvent {
                            event: "player".into(),
                            value: build_player_state_dto(rt, &snap),
                        });
                    }
                }
                if sess.permissions.iter().any(|p| p == "library:read")
                    && let Ok(rev) = get_browse_revision(rt.app().db(), "library")
                    && rev != sess.last_library_rev
                {
                    if sess.last_library_rev != 0 {
                        handle.send(WebViewHostCommand::PushEvent {
                            event: "library".into(),
                            value: Value::Null,
                        });
                    }
                    sess.last_library_rev = rev;
                }
                for ev in rt.experience_host().recent_events() {
                    if ev.plugin_id == sess.plugin_id && ev.emitted_at_ms > sess.last_event_ms {
                        sess.last_event_ms = ev.emitted_at_ms;
                        let clean_name = ev.event.strip_prefix("experience:").unwrap_or(&ev.event);
                        handle.send(WebViewHostCommand::PushEvent {
                            event: "plugin".into(),
                            value: json!({
                                "event": clean_name,
                                "value": ev.payload,
                            }),
                        });
                    }
                }
            }
        }
    })();

    if should_close_overlay {
        mount.exited.set(true);
        match mount.placement {
            Placement::Page=>push_event(&app.event_queue,AppEvent::Plugin(PluginAction::ClosePluginExperience)),
            Placement::Panel=>app.close_experience_flyout(cx),
            Placement::Sidebar=>{},
        }
    }
    if need_notify { cx.notify();cx.refresh_windows(); }
}

async fn resolve_experience_spec(
    rt: &TwilightRuntime,
    plugin_id: &str,
    experience_id: &str,
) -> ResolveResult {
    let descs = rt.plugin_manager().list_descriptors().await;
    let desc = descs
        .into_iter()
        .find(|d| d.enabled && d.manifest.id == plugin_id)
        .ok_or_else(|| format!("插件 `{plugin_id}` 未安装或已卸载"))?;
    let exps = rt.plugin_manager().list_experiences().await;
    let exp = exps
        .into_iter()
        .find(|(pid, e)| pid == plugin_id && e.id == experience_id)
        .map(|(_, e)| e)
        .ok_or_else(|| format!("未找到体验 `{experience_id}`"))?;
    let entry_rel = exp
        .entry
        .ok_or_else(|| format!("体验 `{experience_id}` 未声明 HTML 入口"))?;
    Ok((
        desc.manifest.version,
        desc.paths.version_root,
        entry_rel,
        desc.paths.data_dir,
        exp.bridge_version,
        desc.manifest.permissions.iter().map(|p|p.as_str().to_owned()).collect(),
    ))
}

fn build_appearance_payload(cx: &App, runtime:Option<&TwilightRuntime>) -> Value {
    let reduced=runtime.is_some_and(|r|matches!(r.app().settings().snapshot().motion_preference,MotionPreference::Off|MotionPreference::Reduced));
    if let Some(theme) = ActiveThemeState::try_global(cx) {
        let mode = if theme.mode == ThemeMode::Dark {
            "dark"
        } else {
            "light"
        };
        let p = &theme.palette;
        let to_hex = |c: gpui::Hsla| -> String {
            let rgba: gpui::Rgba = c.into();
            format!(
                "#{:02x}{:02x}{:02x}",
                (rgba.r * 255.0).round().clamp(0.0, 255.0) as u8,
                (rgba.g * 255.0).round().clamp(0.0, 255.0) as u8,
                (rgba.b * 255.0).round().clamp(0.0, 255.0) as u8
            )
        };
        json!({
            "theme": mode,
            "colors": {
                "text": to_hex(p.fg),
                "muted": to_hex(p.fg_muted),
                "accent": to_hex(p.primary),
                "surface": to_hex(p.card_bg),
                "border": to_hex(p.card_border),
            },
            "fontFamily": theme.font_family,
            "fontSize": p.font_size_body.as_f32(),
            "reducedMotion": reduced,
        })
    } else {
        json!({
            "theme": "dark",
            "colors": {
                "text": "#f8fafc",
                "muted": "#94a3b8",
                "accent": "#3b82f6",
                "surface": "#1e293b",
                "border": "#334155",
            },
            "fontFamily": "Segoe UI",
            "fontSize": 14,
            "reducedMotion": reduced,
        })
    }
}

pub(in crate::app_controller) fn build_player_state_dto(
    rt: &TwilightRuntime,
    state: &PlaybackCoordinatorState,
) -> Value {
    let cur = state.window.as_ref().and_then(|w| w.current.as_ref());
    let favorite = rt.observe_favorite(cur).liked;
    let current_track = cur.map(|entry| {
        if let Some(tr) = &entry.track {
            json!({
                "id": entry.track_id,
                "title": tr.title,
                "artist": tr.artist,
                "album": tr.album,
                "duration": tr.duration,
                "format": tr.codec,
                "trackNumber": tr.track_number,
                "discNumber": tr.disc_number,
                "sampleRate": tr.sample_rate,
                "bitsPerSample": tr.bits_per_sample,
                "bitrate": tr.bitrate,
                "browserPlayable": true,
                "favorite": favorite,
                "queueEntryId": entry.entry_id,
            })
        } else {
            let track=entry.snapshot_json.as_deref().and_then(|s|serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
            let mut dto=json!({"id":entry.track_id,"title":track["title"],"artist":track["artist"],"album":track["album"],"duration":state.clock.duration,"browserPlayable":true,"queueEntryId":entry.entry_id,"favorite":favorite,"audioUrl":"","relativePath":""});
            for key in ["format","trackNumber","discNumber","sampleRate","bitrate","albumId"]{if let Some(v)=track.get(key){dto[key]=v.clone();}}
            dto["bitsPerSample"]=track.get("bitDepth").or_else(||track.get("bitsPerSample")).cloned().unwrap_or(Value::Null);
            dto
        }
    });
    let transport = match state.clock.state {
        PlaybackTransportState::Loading => "loading",
        PlaybackTransportState::Playing => "playing",
        PlaybackTransportState::Paused | PlaybackTransportState::Stalled => "paused",
        PlaybackTransportState::Idle | PlaybackTransportState::Ended => {
            if cur.is_some() {
                "paused"
            } else {
                "idle"
            }
        }
    };
    let play_mode = match state.play_mode {
        PlaybackOrderMode::Sequential => "sequential",
        PlaybackOrderMode::ListLoop => "listLoop",
        PlaybackOrderMode::Repeat => "repeat",
        PlaybackOrderMode::Shuffle => "shuffle",
        PlaybackOrderMode::Heart => "heart",
    };
    let settings = rt.app().settings().snapshot();
    let crossfade = settings.audio_processing.crossfade_seconds;
    json!({
        "transport": transport,
        "currentTrack": current_track,
        "playing": state.clock.state == PlaybackTransportState::Playing,
        "loading": state.clock.state == PlaybackTransportState::Loading,
        "duration": state.clock.duration,
        "currentTime": state.clock.position,
        "volume": state.volume,
        "currentIndex": state.window.as_ref().map(|w| w.queue.index).unwrap_or(-1),
        "playMode": play_mode,
        "error": Value::Null,
        "songTransitionMode": if crossfade > 0.0 { "fade-in-out" } else { "gapless" },
        "backend": "twilight",
        "outputDeviceId": settings.audio_device,
        "sleepTimer": state.sleep_timer,
        "playbackRate": state.clock.rate,
    })
}

#[allow(clippy::too_many_arguments)]
pub(in crate::app_controller) async fn dispatch_bridge_rpc(
    rt: &TwilightRuntime,
    plugin_id: &str,
    data_dir: Option<&Path>,
    bridge_version: u32,
    permissions: &[String],
    method: &str,
    args: Value,
    _eq: &SharedEventQueue,
) -> Result<Value, String> {
    match method {
        "music.library" => {
            let revision=get_browse_revision(rt.app().db(),"library").map_err(|e|e.to_string())?;
            if args["revision"].as_i64()==Some(revision) { return Ok(json!({"unchanged":true,"revision":revision})); }
            let number=|key:&str,default:f64,min:f64,max:f64|->Result<usize,String> {
                args.get(key).filter(|v|!v.is_null()).map_or(Some(default),Value::as_f64)
                    .filter(|v|v.is_finite()&&(min..=max).contains(v)).map(|v|v as usize).ok_or_else(||format!("Invalid {key}"))
            };
            serde_json::to_value(rt.experience_library_page(plugin_id,number("offset",0.,0.,10_000_000.)?,number("limit",100.,1.,100.)?,None).await.map_err(|e|e.to_string())?).map_err(|e|e.to_string())
        }
        "music.metadata.read" => rt.experience_document(plugin_id,None,None,false).await.map_err(|e|e.to_string()),
        "music.metadata.write" => rt.experience_document(plugin_id,Some(args),None,false).await.map_err(|e|e.to_string()),
        "music.metadata.operate" => {
            let operation=args["operation"].as_str().ok_or("Missing metadata operation")?;
            rt.experience_music_operation(plugin_id,operation,args.get("body").cloned().unwrap_or_else(||json!({}))).await.map_err(|e|e.to_string())
        }
        "music.scan" => {
            if let Some(value)=args.get("roots") {
                let values=value.as_array().filter(|v|v.len()<=100).ok_or("Invalid library folders")?;
                let mut roots=Vec::new();
                for value in values {
                    let root=value.as_str().filter(|s|s.encode_utf16().count()<=4096).ok_or("Invalid library folders")?.to_owned();
                    if !roots.contains(&root) { roots.push(root); }
                }
                rt.app().update_settings(|s|s.library_folders=roots).map_err(|e|e.to_string())?;
            }
            rt.app().scan_service().scan_configured(ScanMode::Full).map_err(|e|e.to_string())?;
            Ok(Value::Null)
        }
        "player.transition" => {
            let mode=args["mode"].as_str().filter(|s|matches!(*s,"gapless"|"fade-in-out")).ok_or("当前宿主支持无缝播放和交叉淡化")?.to_owned();
            let app=rt.app().clone();
            tokio::task::spawn_blocking(move|| {
                let native=app.playback().native().ok_or("音频引擎不可用，设置未更改")?;
                let base=native.dsp.rack_state();let mut next=base.clone();
                next.processing.gapless=true;
                next.processing.crossfade_seconds=if mode=="gapless"{0.}else{base.processing.crossfade_seconds.max(2.)};
                app.save_dsp_rack(&base,next).map_err(|e|e.to_string())?;
                Ok::<_,String>(Value::Null)
            }).await.map_err(|e|e.to_string())?
        }
        "host.capabilities" => Ok(json!({
            "bridgeVersion": bridge_version,
            "methods": capabilities_methods_for_permissions(permissions),
        })),
        "host.exit" => Ok(Value::Null),
        "host.environment" => {
            let pref = rt.app().settings().snapshot().motion_preference;
            let reduced = matches!(pref, MotionPreference::Off | MotionPreference::Reduced);
            Ok(json!({ "reducedMotion": reduced }))
        }
        "host.openLink" => {
            let raw = args
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| "Only HTTPS reference links are supported".to_string())?;
            if !validate_external_https_url(raw) {
                return Err("Only HTTPS reference links are supported".into());
            }
            open_external_https_url(raw);
            Ok(Value::Null)
        }
        "plugin.request" => {
            let req = args
                .get("request")
                .filter(|v| v.is_object())
                .ok_or_else(|| "Invalid plugin request".to_string())?;
            rt.invoke_experience_request(plugin_id, req)
                .await
                .map_err(|e| e.to_string())
        }
        "preferences.read" => {
            let pid = plugin_id.to_string();
            let dir = data_dir.map(Path::to_path_buf);
            tokio::task::spawn_blocking(move || read_experience_preferences(&pid, dir.as_deref()))
                .await
                .map_err(|e| e.to_string())?
        }
        "preferences.write" => {
            let pid = plugin_id.to_string();
            let dir = data_dir.map(Path::to_path_buf);
            let val = args
                .get("value")
                .filter(|v| v.is_object())
                .cloned()
                .ok_or_else(|| "Invalid preferences value".to_string())?;
            tokio::task::spawn_blocking(move || {
                write_experience_preferences(&pid, dir.as_deref(), &val)
            })
            .await
            .map_err(|e| e.to_string())?
        }
        "player.state" => {
            let snap = rt.app().playback().snapshot();
            Ok(build_player_state_dto(rt, &snap))
        }
        "player.play" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing track id".to_string())?;
            if get_track_by_id(rt.app().db(), id)
                .map_err(|e| e.to_string())?
                .is_none()
            {
                return Err("Track no longer available".into());
            }
            if let Some(album_id) = args.get("albumId").filter(|_| !args["ids"].is_array()) {
                let album_id = album_id.as_str().ok_or("Album no longer available")?;
                let reader =
                    twilight_core::twilight_db::rhine_library::Reader::new(rt.app().db().clone());
                let mut offset = 0;
                let mut revision = None;
                loop {
                    let page = reader
                        .page(offset, 100, revision)
                        .map_err(|e| e.to_string())?;
                    revision = Some(page.revision);
                    offset += page.albums.len();
                    if let Some(album) = page.albums.into_iter().find(|a| a.id == album_id) {
                        let selected = album
                            .tracks
                            .iter()
                            .position(|t| t.id == id)
                            .ok_or("所选曲目不在队列中")?;
                        let items = album
                            .tracks
                            .into_iter()
                            .map(|track| QueueInsertItem {
                                track_id: track.id,
                                snapshot_json: None,
                            })
                            .collect::<Vec<_>>();
                        let mode = rt.app().playback().snapshot().play_mode;
                        let state = rt
                            .app()
                            .playback()
                            .load_tracks(&items, selected, mode, "experience", true)
                            .map_err(|e| e.to_string())?;
                        return Ok(build_player_state_dto(rt, &state));
                    }
                    if offset >= page.total {
                        return Err("Album no longer available".into());
                    }
                }
            }
            {
                let ids: Vec<String> = args
                    .get("ids")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .take(10_000)
                            .map(|v| v.as_str().map(ToString::to_string).ok_or("Invalid queue"))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?
                    .unwrap_or_else(|| vec![id.to_string()]);
                let mut items = Vec::new();
                let start_idx = ids
                    .iter()
                    .position(|tid| tid == id)
                    .ok_or("所选曲目不在队列中")?;
                for tid in &ids {
                    if get_track_by_id(rt.app().db(), tid)
                        .map_err(|e| e.to_string())?
                        .is_none()
                    {
                        return Err("Track no longer available".into());
                    }
                    items.push(QueueInsertItem {
                        track_id: tid.clone(),
                        snapshot_json: None,
                    });
                }
                let mode = rt.app().playback().snapshot().play_mode;
                let st = rt
                    .app()
                    .playback()
                    .load_tracks(&items, start_idx, mode, "experience", true)
                    .map_err(|e| e.to_string())?;
                Ok(build_player_state_dto(rt, &st))
            }
        }
        "player.pause" => {
            let st = rt.app().playback().pause().map_err(|e| e.to_string())?;
            Ok(build_player_state_dto(rt, &st))
        }
        "player.toggle" => {
            let snap = rt.app().playback().snapshot();
            let st = if snap.clock.state == PlaybackTransportState::Playing {
                rt.app().playback().pause()
            } else {
                rt.app().playback().play()
            }
            .map_err(|e| e.to_string())?;
            Ok(build_player_state_dto(rt, &st))
        }
        "player.stop" => {
            let st = rt.app().playback().stop().map_err(|e| e.to_string())?;
            Ok(build_player_state_dto(rt, &st))
        }
        "player.next" => {
            rt.app().playback().next(true).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "player.previous" => {
            rt.app()
                .playback()
                .previous(true)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "player.seek" => {
            let duration = rt.app().playback().snapshot().clock.duration.max(0.0);
            let pos = args
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && (0.0..=duration).contains(v))
                .ok_or_else(|| "Value outside supported range".to_string())?;
            rt.app().playback().seek(pos).map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "player.volume" => {
            let vol = args
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                .ok_or_else(|| "Value outside supported range".to_string())?;
            rt.app()
                .playback()
                .set_volume(vol)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "player.mode" => {
            if let Some(value) = args.get("value") {
                let raw = value.as_str().ok_or("Invalid play mode")?;
                let mode = match raw {
                    "sequential" => PlaybackOrderMode::Sequential,
                    "listLoop" => PlaybackOrderMode::ListLoop,
                    "repeat" => PlaybackOrderMode::Repeat,
                    "shuffle" => PlaybackOrderMode::Shuffle,
                    "heart" => PlaybackOrderMode::Heart,
                    _ => return Err("Invalid play mode".into()),
                };
                rt.app()
                    .playback()
                    .set_play_mode(mode)
                    .map_err(|e| e.to_string())?;
            } else {
                let cur = rt.app().playback().snapshot().play_mode;
                let next = match cur {
                    PlaybackOrderMode::Sequential => PlaybackOrderMode::ListLoop,
                    PlaybackOrderMode::ListLoop => PlaybackOrderMode::Repeat,
                    PlaybackOrderMode::Repeat => PlaybackOrderMode::Shuffle,
                    PlaybackOrderMode::Shuffle => PlaybackOrderMode::Sequential,
                    PlaybackOrderMode::Heart => PlaybackOrderMode::Sequential,
                };
                rt.app()
                    .playback()
                    .set_play_mode(next)
                    .map_err(|e| e.to_string())?;
            }
            Ok(Value::Null)
        }
        "player.rate" => {
            let rate = args
                .get("value")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && (0.5..=2.0).contains(v))
                .ok_or_else(|| "Value outside supported range".to_string())?;
            if let Some(native) = rt.app().playback().native() {
                native
                    .dsp
                    .request_playback_rate(rate)
                    .map_err(|e| e.to_string())?;
            }
            let snap = rt.app().playback().snapshot();
            Ok(build_player_state_dto(rt, &snap))
        }
        "player.sleep" => {
            let mode_val = args.get("mode");
            if mode_val.is_some_and(Value::is_null) {
                rt.app().playback().cancel_sleep_timer();
            } else {
                let mode = match mode_val.and_then(Value::as_str) {
                    Some("minutes") => SleepTimerMode::Minutes,
                    Some("trackEnd") => SleepTimerMode::TrackEnd,
                    Some("queueEnd") => SleepTimerMode::QueueEnd,
                    _ => return Err("无效的定时模式".into()),
                };
                let mins = match args.get("minutes").filter(|value| !value.is_null()) {
                    Some(value) => value.as_f64().filter(|value| value.is_finite() && (1.0..=720.0).contains(value)).ok_or("Value outside supported range")?,
                    None => 30.0,
                } as u32;
                let settings = rt.app().settings().snapshot().sleep_timer;
                rt.app()
                    .playback()
                    .configure_sleep_timer(mode, mins, settings, false);
            }
            let snap = rt.app().playback().snapshot();
            Ok(build_player_state_dto(rt, &snap))
        }
        "player.queue" => {
            let snap = rt.app().playback().snapshot();
            let Some(win) = snap.window else {
                return Ok(json!([]));
            };
            let page =
                read_queue_page(rt.app().db(), &win.queue.id, 0, win.queue.total.min(10_000))
                    .map_err(|e| e.to_string())?;
            let mut tracks = Vec::new();
            for item in page.items {
                if let Some(tr) = item.track {
                    tracks.push(json!({
                        "id": tr.id,
                        "title": tr.title,
                        "artist": tr.artist,
                        "album": tr.album,
                        "duration": tr.duration,
                        "format": tr.codec,
                        "queueEntryId": item.entry_id,
                    }));
                }
            }
            Ok(Value::Array(tracks))
        }
        "player.lyrics" => {
            let snap = rt.app().playback().snapshot();
            let current = snap
                .window
                .as_ref()
                .and_then(|w| w.current.as_ref())
                .cloned();
            if let Some(entry) = current {
                let resolved = rt.resolve_playing_occurrence(entry.clone()).await.ok();
                let lyrics = resolved
                    .as_ref()
                    .and_then(|s| s.raw.original.as_deref())
                    .unwrap_or("");
                let translated = resolved
                    .as_ref()
                    .and_then(|s| s.raw.translation.as_deref())
                    .unwrap_or("");
                Ok(json!({
                    "id": entry.track_id,
                    "lyrics": lyrics,
                    "translatedLyrics": translated,
                }))
            } else {
                Ok(json!({ "id": Value::Null, "lyrics": "", "translatedLyrics": "" }))
            }
        }
        "player.setQueue" => {
            let ids = args
                .get("ids")
                .and_then(Value::as_array)
                .filter(|arr| arr.len() <= 10_000)
                .ok_or_else(|| "Invalid queue".to_string())?;
            let mut items = Vec::with_capacity(ids.len());
            for v in ids {
                let id = v.as_str().ok_or_else(|| "Invalid queue".to_string())?;
                if get_track_by_id(rt.app().db(), id)
                    .map_err(|e| e.to_string())?
                    .is_none()
                {
                    return Err("Track no longer available".into());
                }
                items.push(QueueInsertItem {
                    track_id: id.to_string(),
                    snapshot_json: None,
                });
            }
            let mode = rt.app().playback().snapshot().play_mode;
            rt.app()
                .playback()
                .load_tracks(&items, 0, mode, "experience", false)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "player.playQueue" => {
            let entry_id = args
                .get("entryId")
                .and_then(Value::as_str)
                .ok_or_else(|| "Queue entry unavailable".to_string())?;
            let st = rt
                .app()
                .playback()
                .jump_to_queue_entry(entry_id, true)
                .map_err(|e| e.to_string())?;
            Ok(build_player_state_dto(rt, &st))
        }
        "player.removeQueue" => {
            if let Some(entry_id) = args.get("entryId").and_then(Value::as_str) {
                rt.app()
                    .playback()
                    .remove_queue_entry(entry_id)
                    .map_err(|e| e.to_string())?;
            } else if let Some(idx) = args.get("index").and_then(Value::as_u64) {
                rt.app()
                    .playback()
                    .remove_queue_index(idx as usize, None)
                    .map_err(|e| e.to_string())?;
            } else {
                return Err("Queue entry unavailable".into());
            }
            Ok(Value::Null)
        }
        "player.clearQueue" => {
            rt.app()
                .playback()
                .clear_queue()
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "library.list" => {
            let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .clamp(1, 500) as usize;
            let page =
                browse_collections(rt.app().db(), CollectionKind::Albums, None, offset, limit)
                    .map_err(|e| e.to_string())?;
            let albums: Vec<Value> = page
                .items
                .into_iter()
                .map(|a| {
                    json!({
                        "id": a.key,
                        "title": a.name,
                        "artist": a.subtitle,
                        "trackCount": a.track_count,
                        "totalDuration": a.total_duration,
                        "tracks": [],
                    })
                })
                .collect();
            Ok(json!({ "albums": albums, "total": page.total }))
        }
        "library.search" => {
            let keyword = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(200)
                .collect::<String>();
            let albums_page = browse_collections(
                rt.app().db(),
                CollectionKind::Albums,
                (!keyword.trim().is_empty()).then_some(keyword.trim()),
                0,
                100,
            )
            .map_err(|e| e.to_string())?;
            let lq = LibraryQuery {
                search: (!keyword.trim().is_empty()).then_some(keyword),
                direction: SortDirection::Asc,
                ..Default::default()
            };
            let snap = query_window_snapshot(rt.app().db(), &lq).map_err(|e| e.to_string())?;
            let tracks_page = LibraryPagedReader::default()
                .hydrate_window(rt.app().db(), &snap, 0, 200)
                .map_err(|e| e.to_string())?;
            let albums: Vec<Value> = albums_page
                .items
                .into_iter()
                .map(|a| {
                    json!({
                        "id": a.key,
                        "title": a.name,
                        "artist": a.subtitle,
                        "trackCount": a.track_count,
                        "totalDuration": a.total_duration,
                        "tracks": [],
                    })
                })
                .collect();
            let tracks = serde_json::to_value(&tracks_page.items).map_err(|e| e.to_string())?;
            Ok(json!({ "albums": albums, "tracks": tracks }))
        }
        "library.playlists" => {
            let pls = list_playlists(rt.app().db()).map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(pls.len());
            for p in pls {
                let items = get_playlist_items(rt.app().db(), &p.id).map_err(|e| e.to_string())?;
                let mut tracks = Vec::with_capacity(items.len());
                for item in items {
                    if let Ok(Some(tr)) = get_track_by_id(rt.app().db(), &item.track_id) {
                        tracks.push(tr);
                    }
                }
                out.push(json!({
                    "id": p.id,
                    "name": p.name,
                    "isDefault": p.is_favorites_backing,
                    "tracks": tracks,
                }));
            }
            Ok(Value::Array(out))
        }
        "library.favorite" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing track id".to_string())?;
            let tr = get_track_by_id(rt.app().db(), id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "Track no longer available".to_string())?;
            let fav = toggle_track_favorites(rt.app().db(), std::slice::from_ref(&tr))
                .map_err(|e| e.to_string())?;
            let mut v = serde_json::to_value(&tr).map_err(|e| e.to_string())?;
            if let Some(obj) = v.as_object_mut() {
                obj.insert("favorite".into(), Value::Bool(fav));
            }
            Ok(v)
        }
        "library.createPlaylist" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().count() <= 80)
                .ok_or_else(|| "Invalid playlist name".to_string())?;
            let id = format!("pl-exp-{}", uuid::Uuid::new_v4());
            upsert_playlist(
                rt.app().db(),
                &id,
                name,
                "manual",
                "",
                None,
                false,
                None,
                None,
                &[],
            )
            .map_err(|e| e.to_string())?;
            Ok(json!({ "id": id, "name": name }))
        }
        "library.addToPlaylist" => {
            let playlist_id = args
                .get("playlistId")
                .and_then(Value::as_str)
                .ok_or_else(|| "Playlist unavailable".to_string())?;
            let track_id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing track id".to_string())?;
            let tr = get_track_by_id(rt.app().db(), track_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "Track no longer available".to_string())?;
            append_tracks_to_manual_playlist(
                rt.app().db(),
                Some(playlist_id),
                "",
                std::slice::from_ref(&tr),
            )
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "library.removeFromPlaylist" => {
            let playlist_id = args
                .get("playlistId")
                .and_then(Value::as_str)
                .ok_or_else(|| "Playlist unavailable".to_string())?;
            let track_id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing track id".to_string())?;
            let tr = get_track_by_id(rt.app().db(), track_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "Track no longer available".to_string())?;
            remove_tracks_from_manual_playlist(
                rt.app().db(),
                playlist_id,
                std::slice::from_ref(&tr),
            )
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "library.scan" => {
            rt.app()
                .scan_service()
                .scan_configured(ScanMode::Full)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "settings.read" => {
            let snap = rt.app().settings().snapshot();
            Ok(json!({
                "settings": snap,
                "defaults": twilight_core::AppSettings::default(),
                "appVersion": env!("CARGO_PKG_VERSION"),
            }))
        }
        "settings.update" => {
            let patch = args
                .get("patch")
                .and_then(Value::as_object)
                .ok_or_else(|| "Invalid settings patch".to_string())?;
            let saved = rt
                .app()
                .try_update_settings(|s| {
                    let mut merged = serde_json::to_value(&*s)?
                        .as_object()
                        .cloned()
                        .unwrap_or_default();
                    for (k, v) in patch {
                        merged.insert(k.clone(), v.clone());
                    }
                    *s = serde_json::from_value(Value::Object(merged))?;
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            serde_json::to_value(saved).map_err(|e| e.to_string())
        }
        "audio.read" => {
            let settings = rt.app().settings().snapshot();
            Ok(json!({
                "processing": settings.audio_processing,
                "output": settings.audio_output,
                "device": settings.audio_device,
            }))
        }
        "dsp.read" => {
            let settings = rt.app().settings().snapshot();
            let status = rt
                .app()
                .playback()
                .native()
                .and_then(|n| n.engine.dsp_graph_status().ok());
            Ok(json!({
                "state": {
                    "scenes": settings.dsp_scenes,
                    "pinnedSceneId": settings.dsp_pinned_scene_id,
                },
                "status": status,
            }))
        }
        "radio.list" => {
            let stations = rt
                .radio()
                .list_stations()
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(stations).map_err(|e| e.to_string())
        }
        "radio.play" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing station id".to_string())?;
            let stations = rt
                .radio()
                .list_stations()
                .await
                .map_err(|e| e.to_string())?;
            let st = stations
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| "Radio station not found".to_string())?;
            rt.play_radio_station(&st, true)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "podcasts.list" => {
            let subs = rt
                .podcasts()
                .list_subscriptions()
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(subs).map_err(|e| e.to_string())
        }
        "network.profiles" => {
            let profs = rt
                .network_sources()
                .list_profiles()
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_value(profs).map_err(|e| e.to_string())
        }
        "stats.read" => {
            let lq = LibraryQuery::default();
            let snap = query_window_snapshot(rt.app().db(), &lq).map_err(|e| e.to_string())?;
            let pls = list_playlists(rt.app().db()).map_err(|e| e.to_string())?;
            Ok(json!({
                "totalTracks": snap.total,
                "totalPlaylists": pls.len(),
            }))
        }
        "plugins.list" => {
            let descs = rt.list_plugins().await;
            let list: Vec<Value> = descs
                .into_iter()
                .map(|d| {
                    json!({
                        "id": d.manifest.id,
                        "name": d.manifest.name,
                        "version": d.manifest.version,
                        "description": d.manifest.description,
                        "enabled": d.enabled,
                        "error": d.error,
                        "builtIn": d.built_in,
                        "permissions": d.manifest.permissions.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
                    })
                })
                .collect();
            Ok(Value::Array(list))
        }
        "online.providers" => {
            let regs = rt.list_providers().await;
            let list: Vec<Value> = regs
                .into_iter()
                .map(|p| {
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "methods": p.supported_methods,
                    })
                })
                .collect();
            Ok(Value::Array(list))
        }
        _ => Err("Unsupported operation".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use twilight_win32::webview_host::required_permission_for_method;

    #[test]
    fn concurrent_preferences_write_has_zero_errors_and_valid_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let plugin_id = "com.example.concurrent-prefs";
        let mut handles = Vec::new();

        for tid in 0..16usize {
            let pdir = root.clone();
            handles.push(std::thread::spawn(move || {
                for iter in 0..25usize {
                    let payload = json!({
                        "thread": tid,
                        "iter": iter,
                        "label": format!("t{tid}-i{iter}")
                    });
                    write_experience_preferences(plugin_id, Some(&pdir), &payload)
                        .expect("concurrent write should succeed");
                    let read_back = read_experience_preferences(plugin_id, Some(&pdir))
                        .expect("concurrent read should succeed");
                    assert!(read_back.is_object());
                }
            }));
        }

        for h in handles {
            h.join().expect("worker thread panicked");
        }

        let final_val =
            read_experience_preferences(plugin_id, Some(&root)).expect("final read succeeds");
        assert!(final_val.get("thread").is_some());
        assert!(final_val.get("iter").is_some());

        // No stray .tmp files left behind
        let leftover_tmps: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "unexpected leftover tmp files: {leftover_tmps:?}"
        );
    }

    #[test]
    fn host_capabilities_only_advertises_implemented_methods() {
        let all_perms: Vec<String> = [
            "ui:inject",
            "player:observe",
            "player:control",
            "library:read",
            "library:write",
            "network",
            "settings",
            "app:settings",
            "plugins:manage",
        ]
        .into_iter()
        .map(ToString::to_string)
        .collect();

        for m in SUPPORTED_EXPERIENCE_METHODS {
            assert!(
                required_permission_for_method(m).is_some(),
                "supported method `{m}` missing from EXPERIENCE_METHOD_PERMISSIONS"
            );
        }

        let advertised = capabilities_methods_for_permissions(&all_perms);
        let advertised_set: HashSet<&str> = advertised.iter().copied().collect();
        let supported_set: HashSet<&str> = twilight_win32::webview_host::EXPERIENCE_METHOD_PERMISSIONS.iter().map(|(method,_)|*method).collect();
        assert_eq!(advertised_set, supported_set);

        // Permission filtering still restricts methods cleanly
        let ui_only = capabilities_methods_for_permissions(&["ui:inject".to_string()]);
        assert!(ui_only.contains(&"host.capabilities"));
        assert!(ui_only.contains(&"host.environment"));
        assert!(ui_only.contains(&"host.exit"));
        assert!(ui_only.contains(&"host.openLink"));
        assert!(!ui_only.contains(&"player.state"));
    }
}
