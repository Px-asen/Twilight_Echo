//! Localization catalogs (`zh-CN` & `en-US`) and ICU/CJK-aware message formatting,
//! ported verbatim from `src/shared/i18n/{locale,translate}.ts` and `messages/{zh-CN,en-US}.ts`.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

const ZH_CN_JSON: &str = include_str!("i18n_zh_cn.json");
const EN_US_JSON: &str = include_str!("i18n_en_us.json");

static ZH_CN_MAP: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(ZH_CN_JSON).expect("valid embedded i18n_zh_cn.json"));

static EN_US_MAP: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(EN_US_JSON).expect("valid embedded i18n_en_us.json"));

/// Shipped application locales (`zh-CN` is the baseline / source of truth).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AppLocale {
    /// Simplified Chinese (`zh-CN`, baseline fallback).
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    /// US English (`en-US`).
    #[serde(rename = "en-US")]
    EnUs,
}

impl AppLocale {
    /// Canonical BCP-47 locale tag (`"zh-CN"` or `"en-US"`).
    pub const fn tag(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// All supported locales.
    pub const ALL: [Self; 2] = [Self::ZhCn, Self::EnUs];

    /// Encodes this locale into a compact integer for lock-free atomic storage.
    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::ZhCn => 0,
            Self::EnUs => 1,
        }
    }

    /// Decodes a locale from [`Self::to_u8`], defaulting to [`Self::ZhCn`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::EnUs,
            _ => Self::ZhCn,
        }
    }
}

/// Selects a static string literal for `locale` (`zh-CN` baseline vs `en-US`).
#[inline]
pub const fn pick(locale: AppLocale, zh: &'static str, en: &'static str) -> &'static str {
    match locale {
        AppLocale::ZhCn => zh,
        AppLocale::EnUs => en,
    }
}

impl fmt::Display for AppLocale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.tag())
    }
}

/// User language setting (`system` follows the OS locale).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LanguagePreference {
    /// Follow the host operating system locale.
    #[default]
    #[serde(rename = "system")]
    System,
    /// Explicit Simplified Chinese (`zh-CN`).
    #[serde(rename = "zh-CN")]
    ZhCn,
    /// Explicit US English (`en-US`).
    #[serde(rename = "en-US")]
    EnUs,
}

impl<'de> Deserialize<'de> for LanguagePreference {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value.as_str().map(Self::parse_lossy).unwrap_or_default())
    }
}

impl LanguagePreference {
    pub const fn tag(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }
    /// Parses a persisted raw language tag (`"system"`, `"zh-CN"`, `"zh-Hans-CN"`, `"en-GB"`, etc.)
    /// into a normalized [`LanguagePreference`].
    pub fn parse_lossy(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("system") {
            return Self::System;
        }
        match match_system_locale(trimmed) {
            Some(AppLocale::ZhCn) => Self::ZhCn,
            Some(AppLocale::EnUs) => Self::EnUs,
            None => Self::System,
        }
    }
}

/// Maps an arbitrary BCP-47 tag onto a shipped [`AppLocale`] by primary language subtag.
pub fn match_system_locale(system_locale: &str) -> Option<AppLocale> {
    let normalized = system_locale.trim().to_ascii_lowercase().replace('_', "-");
    if normalized.is_empty() {
        return None;
    }
    let primary = normalized.split('-').next()?;
    match primary {
        "zh" => Some(AppLocale::ZhCn),
        "en" => Some(AppLocale::EnUs),
        _ => None,
    }
}

/// Resolves the effective [`AppLocale`] given user preference and optional OS locale string.
pub fn resolve_locale(
    preference: LanguagePreference,
    system_locale: Option<&str>,
    fallback: AppLocale,
) -> AppLocale {
    match preference {
        LanguagePreference::ZhCn => AppLocale::ZhCn,
        LanguagePreference::EnUs => AppLocale::EnUs,
        LanguagePreference::System => system_locale
            .and_then(match_system_locale)
            .unwrap_or(fallback),
    }
}

/// Parameter value substituted into `{name}` message placeholders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageArg(pub String);

impl From<&str> for MessageArg {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

impl From<String> for MessageArg {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl From<i64> for MessageArg {
    fn from(n: i64) -> Self {
        Self(n.to_string())
    }
}

impl From<usize> for MessageArg {
    fn from(n: usize) -> Self {
        Self(n.to_string())
    }
}

impl From<f64> for MessageArg {
    fn from(n: f64) -> Self {
        Self(n.to_string())
    }
}

impl From<bool> for MessageArg {
    fn from(b: bool) -> Self {
        Self(if b { "true" } else { "false" }.to_string())
    }
}

#[inline]
fn is_cjk_spacing_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
    )
}

/// Substitutes `{name}` placeholders and removes inter-script ASCII spaces introduced between
/// adjacent CJK template fragments and CJK interpolated parameters (`CJK_SPACE_CJK`).
pub fn format_message(template: &str, params: &BTreeMap<&str, MessageArg>) -> String {
    if params.is_empty() {
        return template.to_string();
    }

    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut replaced_any = false;

    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('}') {
            let name = &after_open[..close];
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                if let Some(arg) = params.get(name) {
                    out.push_str(&arg.0);
                    replaced_any = true;
                } else {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
                rest = &after_open[close + 1..];
                continue;
            }
        }
        out.push('{');
        rest = after_open;
    }
    out.push_str(rest);

    if !replaced_any {
        return out;
    }

    collapse_cjk_interscript_spaces(&out)
}

fn collapse_cjk_interscript_spaces(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut cleaned = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        cleaned.push(ch);
        if is_cjk_spacing_char(ch) {
            let mut j = i + 1;
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            if j > i + 1 && j < chars.len() && is_cjk_spacing_char(chars[j]) {
                i = j;
                continue;
            }
        }
        i += 1;
    }
    cleaned
}

/// Returns the backing message map for `locale`.
pub fn catalog_for(locale: AppLocale) -> &'static HashMap<String, String> {
    match locale {
        AppLocale::ZhCn => &ZH_CN_MAP,
        AppLocale::EnUs => &EN_US_MAP,
    }
}

/// Returns `true` when `key` exists in the baseline `zh-CN` message catalog.
pub fn has_message(key: &str) -> bool {
    ZH_CN_MAP.contains_key(key)
}

/// Looks up `key` in `locale`, falling back to `zh-CN`, and finally returning `key` itself so
/// missing keys remain diagnosable rather than rendering blank UI chrome.
pub fn translate(locale: AppLocale, key: &str) -> String {
    catalog_for(locale)
        .get(key)
        .or_else(|| ZH_CN_MAP.get(key))
        .cloned()
        .unwrap_or_else(|| key.to_string())
}

/// Looks up `key` in `locale` (with `zh-CN` fallback) and formats `{name}` parameters.
pub fn translate_with(locale: AppLocale, key: &str, params: &BTreeMap<&str, MessageArg>) -> String {
    let raw = catalog_for(locale)
        .get(key)
        .or_else(|| ZH_CN_MAP.get(key))
        .map(String::as_str)
        .unwrap_or(key);
    format_message(raw, params)
}

/// Looks up `key` in `locale`, returning `default_value` when absent across all catalogs.
pub fn translate_or_default(
    locale: AppLocale,
    key: &str,
    params: &BTreeMap<&str, MessageArg>,
    default_value: &str,
) -> String {
    let Some(template) = catalog_for(locale).get(key).or_else(|| ZH_CN_MAP.get(key)) else {
        return default_value.to_string();
    };
    format_message(template, params)
}

/// Convenience bound translator holding a fixed [`AppLocale`].
#[derive(Debug, Clone, Copy)]
pub struct Translator {
    /// Active locale bound to this translator.
    pub locale: AppLocale,
}

impl Translator {
    /// Creates a translator bound to `locale`.
    pub const fn new(locale: AppLocale) -> Self {
        Self { locale }
    }

    /// Translates `key` without parameters.
    pub fn tr(&self, key: &str) -> String {
        translate(self.locale, key)
    }

    /// Translates `key` with parameter substitution.
    pub fn fmt(&self, key: &str, params: &BTreeMap<&str, MessageArg>) -> String {
        translate_with(self.locale, key, params)
    }
}

/// Returns a sorted list of all message keys defined in `locale`'s catalog.
pub fn message_keys(locale: AppLocale) -> Vec<&'static str> {
    let mut keys: Vec<&'static str> = catalog_for(locale).keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}
