use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Win32Error {
    #[error("I/O error: {0}")] Io(#[from] std::io::Error),
    #[error("HTTP error: {0}")] Http(#[from] reqwest::Error),
    #[error("JSON error: {0}")] Json(#[from] serde_json::Error),
    #[error("URL parse error: {0}")] Url(#[from] url::ParseError),
    #[error("invalid argument: {0}")] InvalidArgument(String),
    #[error("operation timed out: {0}")] Timeout(String),
    #[error("invalid state: {0}")] InvalidState(String),
    #[error("{0}")] Message(String),
}
pub type Win32Result<T> = Result<T, Win32Error>;
pub mod error { pub use super::{Win32Error, Win32Result}; }

pub mod app_identity {
    pub const WINDOWS_APP_USER_MODEL_ID: &str = "com.twilightecho.nova";
}
pub mod afterglow { pub use crate::afterglow_state::*; }
pub mod crash_capture {
    use super::*;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CrashCollectorReceipt {
        pub process_id: u32,
        pub status: String,
        #[serde(default)] pub architecture: Option<String>,
        #[serde(default)] pub stage: Option<String>,
        #[serde(default)] pub error_code: Option<i64>,
        #[serde(default)] pub error: Option<String>,
    }
    #[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CrashCaptureInstallStatus {
        pub main_state: String,
        pub helper_available: bool,
        pub helper_path: Option<PathBuf>,
        pub error: Option<String>,
    }
    static TARGET:parking_lot::Mutex<Option<(String,PathBuf)>>=parking_lot::Mutex::new(None);
    static HOOK:std::sync::Once=std::sync::Once::new();
    pub fn install_in_process_capture(session_id: &str, session_dir: &Path) -> CrashCaptureInstallStatus {
        let crashes_dir = session_dir.join("crashes");
        match std::fs::create_dir_all(&crashes_dir) {
            Ok(()) => {
                HOOK.call_once(||{
                    let previous=std::panic::take_hook();
                    std::panic::set_hook(Box::new(move |info|{
                        if let Some(target)=TARGET.try_lock() && let Some((id,dir))=target.as_ref() {
                            let record=json!({"sessionId":id,"processId":std::process::id(),"location":info.location().map(|l|l.to_string()),"thread":std::thread::current().name(),"backtrace":std::backtrace::Backtrace::force_capture().to_string()});
                            for index in 0..3 {
                                if let Ok(file)=std::fs::File::create_new(dir.join(format!("panic-{index}.json"))) {
                                    let _=serde_json::to_writer(file,&record);
                                    break;
                                }
                            }
                        }
                        previous(info);
                    }));
                });
                *TARGET.lock()=Some((session_id.into(),crashes_dir));
                CrashCaptureInstallStatus { main_state: "portable-panic-hook".into(), helper_available: false, helper_path: None, error: None }
            },
            Err(error) => CrashCaptureInstallStatus { main_state: "failed".into(), helper_available: false, helper_path: None, error: Some(error.to_string()) },
        }
    }
    pub fn collect_windows_modules(pids: &[u32]) -> Vec<Value> {
        pids.iter().map(|pid| json!({
            "processId": pid,
            "status": "unsupported",
            "platform": std::env::consts::OS,
            "error": "Windows module inventory is unavailable on this platform",
        })).collect()
    }
    pub fn collect_windows_crash_evidence(_since_rfc3339: &str, _pids: &[u32]) -> Value {
        json!({
            "status": "unsupported",
            "platform": std::env::consts::OS,
            "error": "Windows Application Error events are unavailable on this platform",
        })
    }
    pub fn clear_in_process_capture() {TARGET.lock().take();}
    // Do not mutate the process environment on a running, multithreaded Unix desktop.
    pub fn configure_debug_env(session:Option<&str>,directory:Option<&Path>,capture:bool)->Option<PathBuf>{
        if !capture || session.is_none() || directory.is_none(){clear_in_process_capture();}
        None
    }
}
pub mod provider_sign_in {
    pub fn available() -> bool { false }
    pub fn open(_: tokio::sync::oneshot::Receiver<()>) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> {
        Box::pin(async {Err("Native sign-in requires an embedded browser".into())})
    }
    pub use open as open_qqmusic;
}
pub mod taskbar {
    use std::time::Instant;
    #[derive(Debug, Clone, PartialEq, Eq)] pub enum TaskbarEvent { Created, Command(ThumbbarCommand), BrowserHistory { forward: bool, at: Instant } }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum TaskbarProgressState { NoProgress, Indeterminate, Normal, Error, Paused }
    #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum ThumbbarCommand { Previous, Next, TogglePlay, ToggleFavorite }
    #[derive(Debug, Clone, PartialEq, Eq, Default)] pub struct ThumbbarState {
        pub enabled: bool, pub track_id: Option<String>, pub is_playing: bool,
        pub favorite_available: bool, pub favorite_liked: bool, pub favorite_loading: bool,
        pub dark_system_ui: bool, pub locale: crate::Win32Locale,
    }
    impl ThumbbarState {
        pub fn has_track(&self) -> bool { self.track_id.is_some() }
        pub fn signature(&self) -> String { format!("{}:{}:{}:{}:{}:{}:{}:{}", self.enabled, self.track_id.as_deref().unwrap_or(""), self.is_playing, self.favorite_available, self.favorite_liked, self.favorite_loading, self.dark_system_ui, self.locale.code()) }
    }
}
pub mod window_ops {
    use super::*;
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)] pub struct Win32Rect { pub x:i32, pub y:i32, pub width:i32, pub height:i32 }
    pub use crate::{launch::*, unix_launch::*};
    pub const DESKTOP_LYRICS_HOVER_CHECK_INTERVAL_MS:u64=120;
    pub const TASKBAR_TOPMOST_GUARD_INTERVAL_MS:u64=500;
    #[derive(Debug,Clone,Copy,PartialEq,Eq)] pub struct DesktopLyricsWindowConfig { pub taskbar:bool,pub always_on_top:bool,pub locked:bool,pub interaction_active:bool,pub paused_hidden:bool }
    impl DesktopLyricsWindowConfig { pub fn should_ignore_mouse(&self)->bool{self.taskbar||self.paused_hidden||(self.locked&&!self.interaction_active)} pub fn effective_always_on_top(&self)->bool{self.taskbar||self.always_on_top} }
    #[derive(Debug,Default)] pub struct DesktopLyricsHoverTracker { inside:bool }
    impl DesktopLyricsHoverTracker { pub fn poll<T>(&mut self, _:T, enabled:bool)->Option<bool>{if !enabled&&self.inside{self.inside=false;Some(false)}else{None}} pub fn is_pointer_inside(&self)->bool{self.inside} }
    pub use crate::lyric_geometry::{constrain_desktop_lyrics_bounds, taskbar_lyrics_bounds};
    pub use crate::island_transition::{DYNAMIC_ISLAND_SHAPE_TRANSITION_MS, DynamicIslandShapeTransition};
}
