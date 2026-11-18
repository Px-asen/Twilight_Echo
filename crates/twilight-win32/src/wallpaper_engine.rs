//! Wallpaper Engine loopback HTTP bridge (`http://127.0.0.1:3100`) & safe `project.json`
//! property condition AST interpreter (no dynamic script evaluation).
//!
//! Mirrors `docs/wallpaper-engine-integration.md` and `resources/we-background.js` (v5):
//! - Endpoints: `/api/state`, `/api/wallpapers`, `/api/props/:id`, `/api/props`,
//!   `/api/props/reset`, `/api/layout`, `/api/apply`, `/api/control`, `/api/bridge-boot`,
//!   `/api/bridge-error`, `/api/bridge-diag`, `/preview/:id`, `/media/:id`
//! - Layout clamping: `fit` (`cover`/`contain`/`fill`), `scrim` `[0, 80]`, `offsetX/Y` `[-100, 100]`,
//!   `offsetZ` `[-1000, 1000]`, `zoom` `[50, 200]`
//! - Mini-player clamp: `quality = "original"` -> `"720"`, `sceneFps <= 30`
//! - Availability tracker: marks service unavailable after 8 consecutive poll failures (`~16s`)
//! - Safe AST condition evaluator for `project.json` property visibility

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Win32Result;

pub const WALLPAPER_ENGINE_API_BASE: &str = "http://127.0.0.1:3100";
pub const WALLPAPER_POLL_INTERVAL_MS: u64 = 2_000;
pub const WALLPAPER_FAILURE_OFFLINE_THRESHOLD: u32 = 8;
pub const WALLPAPER_BRIDGE_VERSION: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperFit {
    #[default]
    Cover,
    Contain,
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperQuality {
    #[default]
    Original,
    #[serde(rename = "1080")]
    P1080,
    #[serde(rename = "720")]
    P720,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperKind {
    Video,
    Scene,
    Web,
    Application,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperEngineState {
    pub active: bool,
    #[serde(default)]
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: Option<WallpaperKind>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub interactive: bool,
    #[serde(default)]
    pub scene: bool,
    #[serde(default)]
    pub fit: WallpaperFit,
    #[serde(default)]
    pub scrim: f64,
    #[serde(default)]
    pub quality: WallpaperQuality,
    #[serde(default = "default_true")]
    pub mini_cover: bool,
    #[serde(default = "default_true")]
    pub playback_bg: bool,
    #[serde(default)]
    pub offset_x: f64,
    #[serde(default)]
    pub offset_y: f64,
    #[serde(default)]
    pub offset_z: f64,
    #[serde(default = "default_zoom")]
    pub zoom: f64,
}

fn default_true() -> bool {
    true
}

fn default_zoom() -> f64 {
    100.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClampedWallpaperLayout {
    pub fit: WallpaperFit,
    pub scrim: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
    pub zoom: f64,
}

impl ClampedWallpaperLayout {
    pub fn from_state(state: &WallpaperEngineState) -> Self {
        Self {
            fit: state.fit,
            scrim: state.scrim.clamp(0.0, 80.0),
            offset_x: state.offset_x.clamp(-100.0, 100.0),
            offset_y: state.offset_y.clamp(-100.0, 100.0),
            offset_z: state.offset_z.clamp(-1000.0, 1000.0),
            zoom: if state.zoom == 0.0 {
                100.0
            } else {
                state.zoom.clamp(50.0, 200.0)
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperCatalogItem {
    pub id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperCatalogResponse {
    #[serde(default)]
    pub items: Vec<WallpaperCatalogItem>,
    #[serde(default)]
    pub selected: Option<String>,
    #[serde(default)]
    pub state: Option<WallpaperEngineState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperPropOption {
    pub label: String,
    pub value: Value,
    #[serde(default)]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperProperty {
    pub name: String,
    #[serde(default)]
    pub ptype: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub value: Value,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub precision: Option<u32>,
    #[serde(default)]
    pub options: Vec<WallpaperPropOption>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub condition: Option<String>,
    #[serde(default)]
    pub overridden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperPropsResponse {
    pub ok: bool,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub props: Vec<WallpaperProperty>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperControlResult {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub state: Option<WallpaperEngineState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperApplyRequest {
    pub id: String,
    pub fit: WallpaperFit,
    pub scrim: f64,
    pub quality: WallpaperQuality,
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
    pub zoom: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperLayoutPatch {
    pub offset_x: f64,
    pub offset_y: f64,
    pub offset_z: f64,
    pub zoom: f64,
}

/// Applies the mini-player display caps documented in `docs/wallpaper-engine-integration.md`:
/// `"original"` quality clamps to `"720"` (only display raster, not decoder), and scene FPS
/// clamps to `<= 30`.
pub fn clamp_mini_player_quality(quality: WallpaperQuality) -> WallpaperQuality {
    match quality {
        WallpaperQuality::Original => WallpaperQuality::P720,
        other => other,
    }
}

pub fn clamp_mini_scene_fps(fps: Option<u32>) -> u32 {
    match fps {
        Some(v) if v > 0 && v <= 30 => v,
        _ => 30,
    }
}

/// Tracks poll failures so transient glitches don't flicker off, while `>= 8` consecutive
/// failures (`~16s`) mark the Wallpaper Engine service unavailable.
#[derive(Debug, Default)]
pub struct WallpaperServiceTracker {
    consecutive_failures: u32,
    service_available: bool,
}

impl WallpaperServiceTracker {
    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.service_available = true;
    }

    /// Returns `true` if the service just transitioned from available to unavailable (`failures >= 8`).
    pub fn record_failure(&mut self) -> bool {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.service_available
            && self.consecutive_failures >= WALLPAPER_FAILURE_OFFLINE_THRESHOLD
        {
            self.service_available = false;
            return true;
        }
        false
    }

    pub fn is_available(&self) -> bool {
        self.service_available
    }
}

/// HTTP client for the Wallpaper Engine plugin loopback bridge (`http://127.0.0.1:3100`).
pub struct WallpaperEngineBridge {
    base_url: String,
    http: reqwest::Client,
}

impl WallpaperEngineBridge {
    pub fn new(base_url: impl Into<String>) -> Win32Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .no_proxy()
            .build()?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            http,
        })
    }

    pub fn loopback() -> Win32Result<Self> {
        Self::new(WALLPAPER_ENGINE_API_BASE)
    }

    pub fn preview_url(&self, id: &str) -> String {
        format!("{}/preview/{id}", self.base_url)
    }

    pub fn media_url(&self, id: &str) -> String {
        format!("{}/media/{id}", self.base_url)
    }

    pub fn resolve_relative_url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else if path.starts_with('/') {
            format!("{}{path}", self.base_url)
        } else {
            format!("{}/{path}", self.base_url)
        }
    }

    pub async fn get_state(&self) -> Win32Result<WallpaperEngineState> {
        let resp = self
            .http
            .get(format!("{}/api/state", self.base_url))
            .send()
            .await?
            .error_for_status()?;
        let text = resp.text().await?;
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn list_wallpapers(&self) -> Win32Result<WallpaperCatalogResponse> {
        let resp = self
            .http
            .get(format!("{}/api/wallpapers", self.base_url))
            .send()
            .await?
            .error_for_status()?;
        let text = resp.text().await?;
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn get_props(&self, id: &str) -> Win32Result<WallpaperPropsResponse> {
        let encoded = url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>();
        let resp = self
            .http
            .get(format!("{}/api/props/{encoded}", self.base_url))
            .send()
            .await?
            .error_for_status()?;
        let text = resp.text().await?;
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn set_prop(
        &self,
        id: &str,
        name: &str,
        value: &Value,
    ) -> Win32Result<WallpaperControlResult> {
        let body = serde_json::json!({
            "id": id,
            "name": name,
            "value": value,
        });
        self.post_json("/api/props", &body).await
    }

    pub async fn reset_props(&self, id: &str) -> Win32Result<WallpaperPropsResponse> {
        let body = serde_json::json!({ "id": id });
        let resp = self
            .http
            .post(format!("{}/api/props/reset", self.base_url))
            .header("Content-Type", "text/plain")
            .body(serde_json::to_string(&body)?)
            .send()
            .await?
            .error_for_status()?;
        Ok(serde_json::from_str(&resp.text().await?)?)
    }

    pub async fn set_layout(
        &self,
        patch: &WallpaperLayoutPatch,
    ) -> Win32Result<WallpaperControlResult> {
        self.post_json("/api/layout", patch).await
    }

    pub async fn apply(&self, req: &WallpaperApplyRequest) -> Win32Result<WallpaperControlResult> {
        self.post_json("/api/apply", req).await
    }

    pub async fn control(
        &self,
        action: &str,
        value: Option<bool>,
    ) -> Win32Result<WallpaperControlResult> {
        let body = match value {
            Some(v) => serde_json::json!({ "action": action, "value": v }),
            None => serde_json::json!({ "action": action }),
        };
        self.post_json("/api/control", &body).await
    }

    pub async fn bridge_boot(&self) -> Win32Result<()> {
        let _ = self
            .http
            .get(format!("{}/api/bridge-boot", self.base_url))
            .send()
            .await?;
        Ok(())
    }

    pub async fn bridge_diag(&self, diag: &Value) -> Win32Result<()> {
        let _ = self
            .http
            .post(format!("{}/api/bridge-diag", self.base_url))
            .header("Content-Type", "text/plain")
            .body(serde_json::to_string(diag)?)
            .send()
            .await?;
        Ok(())
    }

    async fn post_json<T: Serialize>(
        &self,
        path: &str,
        body: &T,
    ) -> Win32Result<WallpaperControlResult> {
        let resp = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header("Content-Type", "text/plain")
            .body(serde_json::to_string(body)?)
            .send()
            .await?
            .error_for_status()?;
        let text = resp.text().await?;
        Ok(serde_json::from_str(&text)?)
    }
}

// ============================================================================
// Safe WE project.json Condition AST Parser & Evaluator
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
enum Token {
    OrOr,
    AndAnd,
    StrictEq,
    StrictNe,
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
    Plus,
    Minus,
    Mul,
    Div,
    Mod,
    Bang,
    LParen,
    RParen,
    Bool(bool),
    Null,
    Number(f64),
    Str(String),
    Ident(String),
}

#[derive(Debug, Clone, PartialEq)]
enum ExprVal {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
}

impl ExprVal {
    fn from_json(v: &Value) -> Self {
        match v {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => Self::Num(n.as_f64().unwrap_or(f64::NAN)),
            Value::String(s) => Self::Str(s.clone()),
            Value::Array(_) | Value::Object(_) => Self::Bool(true),
        }
    }

    fn is_truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Bool(b) => *b,
            Self::Num(n) => !n.is_nan() && *n != 0.0,
            Self::Str(s) => !s.is_empty(),
        }
    }

    fn to_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Num(n) => *n,
            Self::Str(s) => {
                let t = s.trim();
                if t.is_empty() {
                    0.0
                } else {
                    t.parse::<f64>().unwrap_or(f64::NAN)
                }
            }
        }
    }

    fn strict_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Num(a), Self::Num(b)) => a == b,
            (Self::Str(a), Self::Str(b)) => a == b,
            _ => false,
        }
    }

    fn loose_eq(&self, other: &Self) -> bool {
        if std::mem::discriminant(self) == std::mem::discriminant(other) {
            return self.strict_eq(other);
        }
        match (self, other) {
            (Self::Null, Self::Undefined) | (Self::Undefined, Self::Null) => true,
            (Self::Num(n), Self::Str(_)) | (Self::Str(_), Self::Num(n)) => {
                let _ = n;
                self.to_number() == other.to_number()
            }
            (Self::Bool(_), _) | (_, Self::Bool(_)) => self.to_number() == other.to_number(),
            _ => false,
        }
    }

    fn add(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Str(a), b) => Self::Str(format!("{a}{}", b.to_js_string())),
            (a, Self::Str(b)) => Self::Str(format!("{}{b}", a.to_js_string())),
            _ => Self::Num(self.to_number() + other.to_number()),
        }
    }

    fn to_js_string(&self) -> String {
        match self {
            Self::Undefined => "undefined".into(),
            Self::Null => "null".into(),
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => n.to_string(),
            Self::Str(s) => s.clone(),
        }
    }
}

fn tokenize_condition(src: &str) -> Result<Vec<Token>, ()> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let rest = &src[i..];
        if rest.starts_with("===") {
            tokens.push(Token::StrictEq);
            i += 3;
        } else if rest.starts_with("!==") {
            tokens.push(Token::StrictNe);
            i += 3;
        } else if rest.starts_with("==") {
            tokens.push(Token::Eq);
            i += 2;
        } else if rest.starts_with("!=") {
            tokens.push(Token::Ne);
            i += 2;
        } else if rest.starts_with(">=") {
            tokens.push(Token::Ge);
            i += 2;
        } else if rest.starts_with("<=") {
            tokens.push(Token::Le);
            i += 2;
        } else if rest.starts_with("&&") {
            tokens.push(Token::AndAnd);
            i += 2;
        } else if rest.starts_with("||") {
            tokens.push(Token::OrOr);
            i += 2;
        } else {
            match bytes[i] {
                b'(' => {
                    tokens.push(Token::LParen);
                    i += 1;
                }
                b')' => {
                    tokens.push(Token::RParen);
                    i += 1;
                }
                b'!' => {
                    tokens.push(Token::Bang);
                    i += 1;
                }
                b'>' => {
                    tokens.push(Token::Gt);
                    i += 1;
                }
                b'<' => {
                    tokens.push(Token::Lt);
                    i += 1;
                }
                b'+' => {
                    tokens.push(Token::Plus);
                    i += 1;
                }
                b'-' => {
                    tokens.push(Token::Minus);
                    i += 1;
                }
                b'*' => {
                    tokens.push(Token::Mul);
                    i += 1;
                }
                b'/' => {
                    tokens.push(Token::Div);
                    i += 1;
                }
                b'%' => {
                    tokens.push(Token::Mod);
                    i += 1;
                }
                b'"' | b'\'' => {
                    let quote = bytes[i];
                    i += 1;
                    let mut out = String::new();
                    let mut closed = false;
                    while i < bytes.len() {
                        let ch = src[i..].chars().next().ok_or(())?;
                        if ch as u32 == u32::from(quote) {
                            i += ch.len_utf8();
                            closed = true;
                            break;
                        }
                        if ch == '\\' {
                            i += 1;
                            if i >= bytes.len() {
                                return Err(());
                            }
                            let esc = src[i..].chars().next().ok_or(())?;
                            i += esc.len_utf8();
                            match esc {
                                'n' => out.push('\n'),
                                'r' => out.push('\r'),
                                't' => out.push('\t'),
                                other => out.push(other),
                            }
                        } else {
                            i += ch.len_utf8();
                            out.push(ch);
                        }
                    }
                    if !closed {
                        return Err(());
                    }
                    tokens.push(Token::Str(out));
                }
                b'0'..=b'9' | b'.' => {
                    let start = i;
                    let mut seen_dot = bytes[i] == b'.';
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i].is_ascii_digit() {
                            i += 1;
                        } else if bytes[i] == b'.' && !seen_dot {
                            seen_dot = true;
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    let num = src[start..i].parse::<f64>().map_err(|_| ())?;
                    tokens.push(Token::Number(num));
                }
                c if c.is_ascii_alphabetic() || c == b'_' || c == b'$' => {
                    let start = i;
                    i += 1;
                    while i < bytes.len()
                        && (bytes[i].is_ascii_alphanumeric()
                            || bytes[i] == b'_'
                            || bytes[i] == b'$')
                    {
                        i += 1;
                    }
                    if src[i..].starts_with(".value")
                        && !src[i + 6..]
                            .chars()
                            .next()
                            .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$')
                    {
                        let ident = &src[start..i];
                        i += 6;
                        tokens.push(Token::Ident(ident.to_string()));
                    } else {
                        let ident = &src[start..i];
                        match ident {
                            "true" => tokens.push(Token::Bool(true)),
                            "false" => tokens.push(Token::Bool(false)),
                            "null" => tokens.push(Token::Null),
                            _ => tokens.push(Token::Ident(ident.to_string())),
                        }
                    }
                }
                _ => return Err(()),
            }
        }
    }
    Ok(tokens)
}

struct ConditionParser<'a> {
    tokens: &'a [Token],
    pos: usize,
    values: &'a HashMap<String, Value>,
}

impl<'a> ConditionParser<'a> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let tok = self.tokens.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn precedence(tok: &Token) -> u8 {
        match tok {
            Token::OrOr => 1,
            Token::AndAnd => 2,
            Token::Eq | Token::Ne | Token::StrictEq | Token::StrictNe => 3,
            Token::Gt | Token::Lt | Token::Ge | Token::Le => 4,
            Token::Plus | Token::Minus => 5,
            Token::Mul | Token::Div | Token::Mod => 6,
            _ => 0,
        }
    }

    fn atom(&mut self) -> Result<ExprVal, ()> {
        match self.next().ok_or(())? {
            Token::Bang => Ok(ExprVal::Bool(!self.atom()?.is_truthy())),
            Token::Minus => Ok(ExprVal::Num(-self.atom()?.to_number())),
            Token::Plus => Ok(ExprVal::Num(self.atom()?.to_number())),
            Token::LParen => {
                let inner = self.expr(1)?;
                match self.next() {
                    Some(Token::RParen) => Ok(inner),
                    _ => Err(()),
                }
            }
            Token::Bool(b) => Ok(ExprVal::Bool(b)),
            Token::Null => Ok(ExprVal::Null),
            Token::Number(n) => Ok(ExprVal::Num(n)),
            Token::Str(s) => Ok(ExprVal::Str(s)),
            Token::Ident(name) => Ok(self
                .values
                .get(&name)
                .map(ExprVal::from_json)
                .unwrap_or(ExprVal::Undefined)),
            _ => Err(()),
        }
    }

    fn expr(&mut self, min_prec: u8) -> Result<ExprVal, ()> {
        let mut left = self.atom()?;
        while let Some(op) = self.peek().cloned() {
            let prec = Self::precedence(&op);
            if prec < min_prec || prec == 0 {
                break;
            }
            self.next();
            let right = self.expr(prec + 1)?;
            left = match op {
                Token::OrOr => {
                    if left.is_truthy() {
                        left
                    } else {
                        right
                    }
                }
                Token::AndAnd => {
                    if left.is_truthy() {
                        right
                    } else {
                        left
                    }
                }
                Token::Eq => ExprVal::Bool(left.loose_eq(&right)),
                Token::Ne => ExprVal::Bool(!left.loose_eq(&right)),
                Token::StrictEq => ExprVal::Bool(left.strict_eq(&right)),
                Token::StrictNe => ExprVal::Bool(!left.strict_eq(&right)),
                Token::Gt => ExprVal::Bool(left.to_number() > right.to_number()),
                Token::Lt => ExprVal::Bool(left.to_number() < right.to_number()),
                Token::Ge => ExprVal::Bool(left.to_number() >= right.to_number()),
                Token::Le => ExprVal::Bool(left.to_number() <= right.to_number()),
                Token::Plus => left.add(&right),
                Token::Minus => ExprVal::Num(left.to_number() - right.to_number()),
                Token::Mul => ExprVal::Num(left.to_number() * right.to_number()),
                Token::Div => ExprVal::Num(left.to_number() / right.to_number()),
                Token::Mod => ExprVal::Num(left.to_number() % right.to_number()),
                _ => return Err(()),
            };
        }
        Ok(left)
    }
}

/// Evaluates a Wallpaper Engine `project.json` visibility condition expression without dynamic code
/// execution. Matches `we-background.js`: empty conditions return `true`, and unrecognized syntax
/// fails open (`true`) so properties stay visible rather than silently disappearing.
pub fn eval_prop_condition(expr: Option<&str>, values: &HashMap<String, Value>) -> bool {
    let Some(raw) = expr.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Ok(tokens) = tokenize_condition(raw) else {
        return true;
    };
    let mut parser = ConditionParser {
        tokens: &tokens,
        pos: 0,
        values,
    };
    match parser.expr(1) {
        Ok(val) if parser.pos == tokens.len() => val.is_truthy(),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn condition_ast_handles_we_expressions_and_fails_open() {
        let mut values = HashMap::new();
        values.insert("enable_blur".into(), json!(true));
        values.insert("quality".into(), json!(2));
        values.insert("mode".into(), json!("aurora"));

        assert!(eval_prop_condition(None, &values));
        assert!(eval_prop_condition(
            Some("enable_blur.value && (quality.value >= 2 || mode == 'neon')"),
            &values
        ));
        assert!(!eval_prop_condition(
            Some("!enable_blur.value || quality == '3'"),
            &values
        ));
        assert!(eval_prop_condition(
            Some("(1 + 2 * 3) === 7 && mode === 'aurora'"),
            &values
        ));
        assert!(!eval_prop_condition(Some("quality === '2'"), &values));
        assert!(eval_prop_condition(Some("quality == '2'"), &values));
        // Invalid syntax fails open (true)
        assert!(eval_prop_condition(Some("window.eval('bad')"), &values));
    }

    #[test]
    fn mini_player_and_tracker_clamps_match_spec() {
        assert_eq!(
            clamp_mini_player_quality(WallpaperQuality::Original),
            WallpaperQuality::P720
        );
        assert_eq!(
            clamp_mini_player_quality(WallpaperQuality::P1080),
            WallpaperQuality::P1080
        );
        assert_eq!(clamp_mini_scene_fps(Some(60)), 30);
        assert_eq!(clamp_mini_scene_fps(Some(24)), 24);

        let mut tracker = WallpaperServiceTracker::default();
        tracker.record_success();
        assert!(tracker.is_available());
        for _ in 0..7 {
            assert!(!tracker.record_failure());
            assert!(tracker.is_available());
        }
        assert!(tracker.record_failure());
        assert!(!tracker.is_available());
    }

    #[tokio::test]
    async fn loopback_http_bridge_fetches_state_props_and_controls() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let body = if first_line.starts_with("GET /api/state ") {
                    r#"{"active":true,"id":"wp-1","type":"video","url":"/media/wp-1","fit":"cover","scrim":20,"quality":"original","miniCover":true,"playbackBg":true,"zoom":100}"#
                } else if first_line.starts_with("GET /api/props/wp-1 ") {
                    r#"{"ok":true,"id":"wp-1","props":[{"name":"speed","ptype":"slider","value":1.5,"default":1.0,"condition":"true"}]}"#
                } else if first_line.starts_with("POST /api/control ") {
                    r#"{"ok":true,"state":{"active":true,"id":"wp-1","paused":true}}"#
                } else {
                    "{}"
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let bridge = WallpaperEngineBridge::new(format!("http://{addr}")).unwrap();
        let st = bridge.get_state().await.expect("/api/state");
        assert!(st.active);
        assert_eq!(st.id, "wp-1");
        assert_eq!(st.kind, Some(WallpaperKind::Video));

        let props = bridge.get_props("wp-1").await.expect("/api/props/wp-1");
        assert!(props.ok);
        assert_eq!(props.props.len(), 1);
        assert_eq!(props.props[0].name, "speed");

        let ctrl = bridge.control("pause", None).await.expect("/api/control");
        assert!(ctrl.ok);
        assert_eq!(ctrl.state.unwrap().paused, true);

        server.await.unwrap();
    }
}
