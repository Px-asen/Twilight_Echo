//! First-run flow: only visited sections contribute to the finish transaction.
use crate::{AppSettings, CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scene {
    Welcome,
    Usage,
    Local,
    Streaming,
    Player,
    Audio,
    System,
    Finish,
}
impl Scene {
    pub fn label(self) -> &'static str {
        self.label_for(crate::i18n::AppLocale::ZhCn)
    }

    pub fn label_for(self, locale: crate::i18n::AppLocale) -> &'static str {
        match self {
            Self::Welcome => crate::i18n::pick(locale, "欢迎", "Welcome"),
            Self::Usage => crate::i18n::pick(locale, "听歌习惯", "Listening Habits"),
            Self::Local => crate::i18n::pick(locale, "本地曲库", "Local Library"),
            Self::Streaming => crate::i18n::pick(locale, "流媒体", "Streaming"),
            Self::Player => crate::i18n::pick(locale, "播放器形态", "Player Mode"),
            Self::Audio => crate::i18n::pick(locale, "声音输出", "Audio Output"),
            Self::System => crate::i18n::pick(locale, "任务栏与后台", "Tray & Background"),
            Self::Finish => crate::i18n::pick(locale, "完成", "Finish"),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    pub scene: Scene,
    pub visited: Vec<Scene>,
    pub draft: Value,
    pub serial: u64,
    pub backward: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finish {
    pub preferences: Value,
    pub exclusive: Option<bool>,
    pub destination: String,
    pub market: bool,
    pub mini: bool,
}
fn overlay(base: &mut Value, source: &Value) {
    if let (Some(b), Some(s)) = (base.as_object_mut(), source.as_object()) {
        for (k, v) in s {
            if let Some(old) = b.get_mut(k) {
                overlay(old, v)
            } else {
                b.insert(k.clone(), v.clone());
            }
        }
    } else if !source.is_null() {
        *base = source.clone()
    }
}
pub fn effective_bar(settings: &AppSettings) -> Value {
    let defaults: Value = serde_json::from_str(include_str!("../assets/onboarding-defaults.json"))
        .expect("checked-in default settings");
    let mut b = defaults["playerBar"].clone();
    if let Some(v) = &settings.player_bar {
        overlay(&mut b, v);
        if v.get("playingPageVisibility").is_none() && v["autoHideOnPlayingPage"] == true {
            b["playingPageVisibility"] = Value::from("autoHide");
        }
    }
    b
}
pub fn effective_mini(s: &AppSettings) -> Value {
    let defaults: Value =
        serde_json::from_str(include_str!("../assets/onboarding-defaults.json")).unwrap();
    let mut mini = defaults["miniPlayer"].clone();
    if let Some(m) = &s.mini_player {
        overlay(&mut mini, m)
    }
    mini
}
impl Flow {
    pub fn new(s: &AppSettings) -> Self {
        let mut bar = effective_bar(s);
        let mini = effective_mini(s);
        if !s.onboarding_completed && bar["modeSource"] == "theme" {
            bar["mode"] = json!("standard");
            bar["modeSource"] = json!("user");
            bar["playingPageMode"] = json!("compact");
        }
        Self {
            scene: Scene::Welcome,
            visited: vec![Scene::Welcome],
            serial: 0,
            backward: false,
            draft: json!({"usage":null,"audioExclusiveMode":s.audio_exclusive_mode,"closeWindowBehavior":s.close_window_behavior,"launchAtLogin":s.launch_at_login,"playerBar":bar,"miniPlayer":mini,"openMiniPlayerOnFinish":false,"taskbarThumbarButtonsEnabled":s.taskbar_thumbar_buttons_enabled,"watchLibrary":s.watch_library,"autoAnalyzeBpm":s.auto_analyze_bpm,"onlineLyricsFallback":s.online_lyrics_fallback,"cachePolicy":s.cache_policy,"globalShortcuts":s.global_shortcuts,"smtcEnabled":s.smtc_enabled,"discordRpcEnabled":s.discord_rpc_enabled,"ncmPlaybackQuality":s.ncm_playback_quality,"playbackResumeMode":s.playback_resume_mode,"wantsStreamingLogin":false,"wantsPluginMarket":false,"nowPlayingBackground":s.now_playing_background,"autoMixMode":s.auto_mix_mode,"trackActivationMode":s.track_activation_mode,"ncmListeningSyncEnabled":s.ncm_listening_sync_enabled}),
        }
    }
    pub fn steps(&self) -> Vec<Scene> {
        use Scene::*;
        let usage = self.draft["usage"].as_str();
        let mut v = vec![Welcome, Usage];
        if matches!(usage, Some("local" | "both")) {
            v.push(Local)
        }
        if matches!(usage, Some("streaming" | "both")) {
            v.push(Streaming)
        }
        v.extend([Player, Audio, System, Finish]);
        v
    }
    pub fn index(&self) -> usize {
        self.steps()
            .iter()
            .position(|v| *v == self.scene)
            .unwrap_or(0)
    }
    pub fn can_next(&self) -> bool {
        self.scene != Scene::Usage || !self.draft["usage"].is_null()
    }
    pub fn next(&mut self) {
        if self.can_next()
            && let Some(next) = self.steps().get(self.index() + 1)
        {
            self.enter(*next, false)
        }
    }
    pub fn back(&mut self) {
        let i = self.index();
        if i > 0 {
            self.enter(self.steps()[i - 1], true)
        }
    }
    pub fn go(&mut self, step: Scene) {
        if self.visited.contains(&step)
            && let Some(i) = self.steps().iter().position(|s| *s == step)
            && step != self.scene
        {
            self.enter(step, i < self.index())
        }
    }
    fn enter(&mut self, step: Scene, backward: bool) {
        self.scene = step;
        self.backward = backward;
        self.serial += 1;
        if !self.visited.contains(&step) {
            self.visited.push(step)
        }
    }
    pub fn set(&mut self, key: &str, value: Value) -> bool {
        let valid = match key {
            "usage" => matches!(value.as_str(), Some("local" | "both" | "streaming")),
            "closeWindowBehavior" => matches!(value.as_str(), Some("quit" | "tray" | "miniPlayer")),
            "playbackResumeMode" => {
                matches!(value.as_str(), Some("off" | "trackAndPosition" | "track"))
            }
            "ncmPlaybackQuality" => matches!(
                value.as_str(),
                Some("auto" | "standard" | "exhigh" | "lossless" | "hires")
            ),
            "cachePolicy.streamingAudio" => matches!(value.as_str(), Some("provider" | "off")),
            "nowPlayingBackground" => matches!(value.as_str(), Some("fluid" | "blur" | "solid")),
            "autoMixMode" => matches!(value.as_str(), Some("off" | "natural" | "dj")),
            "trackActivationMode" => matches!(value.as_str(), Some("singleClick" | "doubleClick")),
            "playerBar.mode" | "playerBar.playingPageMode" => {
                matches!(value.as_str(), Some("standard" | "mini" | "compact"))
            }
            "playerBar.visibility" | "playerBar.playingPageVisibility" => {
                matches!(value.as_str(), Some("visible" | "autoHide" | "hidden"))
            }
            "audioExclusiveMode"
            | "launchAtLogin"
            | "openMiniPlayerOnFinish"
            | "taskbarThumbarButtonsEnabled"
            | "watchLibrary"
            | "autoAnalyzeBpm"
            | "onlineLyricsFallback"
            | "globalShortcuts"
            | "smtcEnabled"
            | "discordRpcEnabled"
            | "wantsStreamingLogin"
            | "wantsPluginMarket"
            | "ncmListeningSyncEnabled"
            | "miniPlayer.showInTaskbar"
            | "miniPlayer.alwaysOnTop" => value.is_boolean(),
            _ => false,
        };
        if !valid {
            return false;
        }
        if key == "playerBar.mode" {
            self.draft["playerBar"]["modeSource"] = json!("user");
        }
        if matches!(key, "playerBar.mode" | "playerBar.playingPageMode") && value == "standard" {
            let field = if key == "playerBar.mode" {
                "visibility"
            } else {
                "playingPageVisibility"
            };
            if self.draft["playerBar"][field] == "autoHide"
                || self.draft["playerBar"][field] == "inherit"
                    && self.draft["playerBar"]["visibility"] == "autoHide"
            {
                self.draft["playerBar"][field] = json!("visible");
            }
        }
        if let Some((a, b)) = key.split_once('.') {
            self.draft[a][b] = value
        } else {
            self.draft[key] = value
        };
        true
    }
    pub fn finish(&self, startup: &str, explicit: Option<&str>) -> Finish {
        use Scene::*;
        let d = &self.draft;
        let has = |s| self.visited.contains(&s);
        let usage = d["usage"].as_str();
        let local = usage != Some("streaming") && has(Local);
        let stream = usage != Some("local") && has(Streaming);
        let mut patch = json!({"onboardingCompleted":true});
        if usage.is_some() {
            if has(Usage) {
                patch["startupHomePage"] = json!(if usage == Some("streaming") {
                    "streaming"
                } else {
                    "local"
                });
            }
            for (on, keys) in [
                (
                    local,
                    &["watchLibrary", "autoAnalyzeBpm", "onlineLyricsFallback"][..],
                ),
                (stream, &["ncmPlaybackQuality", "cachePolicy", "ncmListeningSyncEnabled"]),
                (
                    has(Player),
                    &[
                        "miniPlayer",
                        "playerBar",
                        "nowPlayingBackground",
                        "autoMixMode",
                        "trackActivationMode",
                    ],
                ),
                (
                    has(System),
                    &[
                        "closeWindowBehavior",
                        "launchAtLogin",
                        "taskbarThumbarButtonsEnabled",
                        "globalShortcuts",
                        "smtcEnabled",
                        "discordRpcEnabled",
                        "playbackResumeMode",
                    ],
                ),
            ] {
                if on {
                    for k in keys {
                        patch[*k] = d[*k].clone()
                    }
                }
            }
            if has(System) {
                patch["closeToTray"] = json!(d["closeWindowBehavior"] == "tray");
            }
        }
        let login = stream && d["wantsStreamingLogin"] == true;
        let market = stream && d["wantsPluginMarket"] == true;
        let dest = explicit.unwrap_or(if usage.is_none() {
            startup
        } else if login {
            "streaming-login"
        } else if usage == Some("streaming") {
            "streaming"
        } else {
            "local"
        });
        self::Finish {
            preferences: patch,
            exclusive: (usage.is_some() && has(Audio)).then(|| d["audioExclusiveMode"] == true),
            destination: dest.into(),
            mini: explicit.is_none()
                && has(Player)
                && !login
                && !market
                && d["openMiniPlayerOnFinish"] == true,
            market: explicit.is_none() && market,
        }
    }
}
impl Finish {
    pub fn apply(&self, s: &mut AppSettings) -> CoreResult<()> {
        let mut value = serde_json::to_value(&*s).map_err(CoreError::invalid_arg)?;
        for (k, v) in self.preferences.as_object().unwrap() {
            value[k] = v.clone()
        }
        *s = serde_json::from_value(value).map_err(CoreError::invalid_arg)?;
        Ok(())
    }
}

/// Matches the original content-addressed background cache, so repeated import
/// preserves the portable reference even across clients.
pub fn background_filename(bytes: &[u8], ext: &str) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "{}.{}",
        &format!("{:x}", Sha256::digest(bytes))[..24],
        if ext == "jpeg" { "jpg" } else { ext }
    )
}
