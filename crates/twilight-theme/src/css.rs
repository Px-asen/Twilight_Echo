//! CSS parsing, `--te-*` custom property extraction, `data:` URI extraction,
//! and Workshop CSS static diagnostics powered by `lightningcss`.

#[path = "container_syntax.rs"]
pub(crate) mod container_syntax;

use crate::assets::{
    is_valid_asset_magic_bytes, is_valid_woff2_container, parse_font_data_url, parse_image_data_url,
};
use crate::color::ThemeTone;
use crate::tokens::{find_theme_token_by_css_var, normalize_theme_token_value};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use indexmap::IndexMap;
use lightningcss::properties::Property;
use lightningcss::properties::custom::CustomPropertyName;
use lightningcss::rules::CssRule;
use lightningcss::stylesheet::{ParserFlags, ParserOptions, PrinterOptions, StyleSheet};
use lightningcss::traits::ToCss;
use lightningcss::values::url::Url as CssUrl;
use lightningcss::visit_types;
use lightningcss::visitor::{Visit, VisitTypes, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::sync::{Arc, RwLock};

/// Origin buffer of a CSS diagnostic (`base` imported theme CSS vs user `draft` CSS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CssDiagnosticSource {
    Base,
    Draft,
}

impl CssDiagnosticSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Draft => "draft",
        }
    }
}

/// Severity of a stylesheet diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CssDiagnosticSeverity {
    Error,
    Warning,
    Info,
}

/// Static CSS syntax/security diagnostic emitted by `lightningcss` inspection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CssDiagnostic {
    pub id: String,
    pub code: String,
    pub message: String,
    pub severity: CssDiagnosticSeverity,
    pub line: u32,
    pub column: u32,
    pub source: CssDiagnosticSource,
}

/// Extracted & validated inline `data:` asset URI found inside a theme stylesheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedDataUri {
    pub data_url: String,
    pub mime_type: String,
    pub extension: String,
    pub valid_magic_bytes: bool,
    pub decoded_bytes_len: usize,
}

/// Structured result of parsing `theme.css` or Workshop CSS with `lightningcss`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExtractedThemeCss {
    /// `--te-*` declarations without explicit `[data-theme=...]` qualifier (applies to base/global).
    pub te_variables_global: IndexMap<String, String>,
    /// `--te-*` declarations scoped under `[data-theme='pureWhite']`.
    pub te_variables_pure_white: IndexMap<String, String>,
    /// `--te-*` declarations scoped under `[data-theme='dark']`.
    pub te_variables_dark: IndexMap<String, String>,
    /// Validated canonical token IDs mapped from `te_variables_global`.
    pub te_tokens_global: IndexMap<String, String>,
    /// Validated canonical token IDs mapped from `te_variables_pure_white`.
    pub te_tokens_pure_white: IndexMap<String, String>,
    /// Validated canonical token IDs mapped from `te_variables_dark`.
    pub te_tokens_dark: IndexMap<String, String>,
    /// All custom CSS variables (`--*`, e.g. `--te-*`, `--workshop-*`) encountered.
    pub custom_variables: IndexMap<String, String>,
    /// Every inline `data:` URI parsed from `url(...)` nodes anywhere in the stylesheet.
    pub inline_data_uris: Vec<ExtractedDataUri>,
    /// External or relative non-`data:` / non-`#` `url(...)` references.
    pub external_urls: Vec<String>,
    /// Targets of any `@import` rules.
    pub import_urls: Vec<String>,
    /// Syntax, `@import`, and external resource diagnostics.
    pub diagnostics: Vec<CssDiagnostic>,
}

impl ExtractedThemeCss {
    /// Merges global and tone-specific `--te-*` variables for `tone`.
    pub fn te_variables_for_tone(&self, tone: ThemeTone) -> IndexMap<String, String> {
        let mut out = self.te_variables_global.clone();
        let specific = match tone {
            ThemeTone::PureWhite => &self.te_variables_pure_white,
            ThemeTone::Dark => &self.te_variables_dark,
        };
        for (k, v) in specific {
            out.insert(k.clone(), v.clone());
        }
        out
    }

    /// Merges global and tone-specific canonical token overrides for `tone`.
    pub fn te_tokens_for_tone(&self, tone: ThemeTone) -> IndexMap<String, String> {
        let mut out = self.te_tokens_global.clone();
        let specific = match tone {
            ThemeTone::PureWhite => &self.te_tokens_pure_white,
            ThemeTone::Dark => &self.te_tokens_dark,
        };
        for (k, v) in specific {
            out.insert(k.clone(), v.clone());
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectorTone {
    Global,
    PureWhite,
    Dark,
}

impl SelectorTone {
    fn from_selector(selector: &str) -> Self {
        let compact: String = selector.chars().filter(|c| !c.is_whitespace()).collect();
        let has_dark = compact.contains("data-theme='dark'")
            || compact.contains("data-theme=\"dark\"")
            || compact.contains("data-theme=dark");
        let has_light = compact.contains("data-theme='pureWhite'")
            || compact.contains("data-theme=\"pureWhite\"")
            || compact.contains("data-theme=pureWhite");
        match (has_light, has_dark) {
            (false, true) => Self::Dark,
            (true, false) => Self::PureWhite,
            _ => Self::Global,
        }
    }
}

/// Parses a CSS stylesheet with `lightningcss`, extracting all `--te-*` token overrides,
/// inline `data:` asset URIs, `@import` rules, external URLs, and syntax errors.
pub fn extract_theme_css(css: &str) -> ExtractedThemeCss {
    extract_theme_css_with_source(css, CssDiagnosticSource::Draft)
}

/// Diagnoses Workshop CSS (`base` or `draft`) matching `diagnoseWorkshopCss` in `themeWorkshopCssDiagnostics.ts`.
pub fn diagnose_workshop_css(css: &str, source: CssDiagnosticSource) -> Vec<CssDiagnostic> {
    extract_theme_css_with_source(css, source).diagnostics
}

fn extract_theme_css_with_source(css: &str, source: CssDiagnosticSource) -> ExtractedThemeCss {
    if css.trim().is_empty() {
        return ExtractedThemeCss::default();
    }
    on_parser_worker(|| parse_theme_css(css, source)).unwrap_or_else(|error| {
        let mut result = ExtractedThemeCss::default();
        push_unique_diagnostic(
            &mut result.diagnostics,
            "css.parser",
            &format!("CSS 解析工作线程不可用：{error}"),
            source,
            1,
            1,
        );
        result
    })
}

/// Both the importer and native Studio must keep Lightning CSS off the Windows window stack.
pub(super) fn on_parser_worker<T: Send>(parse: impl FnOnce() -> T + Send) -> std::io::Result<T> {
    #[cfg(windows)]
    {
        std::thread::scope(|scope| {
            let thread = std::thread::Builder::new()
                .name("twilight-theme-css".into())
                .stack_size(8 * 1024 * 1024)
                .spawn_scoped(scope, parse)?;
            Ok(thread
                .join()
                .unwrap_or_else(|cause| std::panic::resume_unwind(cause)))
        })
    }
    #[cfg(not(windows))]
    {
        Ok(parse())
    }
}

fn parse_theme_css(css: &str, source: CssDiagnosticSource) -> ExtractedThemeCss {
    let mut extracted = ExtractedThemeCss::default();
    for (offset, message) in container_syntax::entry_errors(css) {
        let before = &css[..offset];
        let line = before.bytes().filter(|c| *c == b'\n').count() as u32 + 1;
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .encode_utf16()
            .count() as u32
            + 1;
        push_unique_diagnostic(
            &mut extracted.diagnostics,
            "css.syntax",
            message,
            source,
            line,
            column,
        );
    }

    let warnings = Arc::new(RwLock::new(Vec::new()));
    let mut flags = ParserFlags::empty();
    flags.insert(ParserFlags::NESTING);
    let options = ParserOptions {
        error_recovery: true,
        warnings: Some(warnings.clone()),
        flags,
        ..ParserOptions::default()
    };

    let mut stylesheet = match StyleSheet::parse(css, options) {
        Ok(sheet) => sheet,
        Err(err) => {
            report_parse_diagnostic(css, &mut extracted.diagnostics, source, &err);
            return extracted;
        }
    };

    if let Ok(guard) = warnings.read() {
        for warn in guard.iter() {
            report_parse_diagnostic(css, &mut extracted.diagnostics, source, warn);
        }
    }

    let mut collector = CssExtractor {
        source,
        extracted: &mut extracted,
        tone_stack: vec![SelectorTone::Global],
        seen_data_uris: BTreeSet::new(),
    };
    let _ = stylesheet.visit(&mut collector);

    extracted
}

struct CssExtractor<'a> {
    source: CssDiagnosticSource,
    extracted: &'a mut ExtractedThemeCss,
    tone_stack: Vec<SelectorTone>,
    seen_data_uris: BTreeSet<String>,
}

impl<'a> CssExtractor<'a> {
    fn current_tone(&self) -> SelectorTone {
        self.tone_stack
            .last()
            .copied()
            .unwrap_or(SelectorTone::Global)
    }

    fn record_custom_property(&mut self, name: &str, raw_value: &str) {
        let value = raw_value.trim().to_string();
        if value.is_empty() {
            return;
        }
        self.extracted
            .custom_variables
            .insert(name.to_string(), value.clone());
        if !name.starts_with("--te-") {
            return;
        }
        let tone = self.current_tone();
        match tone {
            SelectorTone::Global => {
                self.extracted
                    .te_variables_global
                    .insert(name.to_string(), value.clone());
            }
            SelectorTone::PureWhite => {
                self.extracted
                    .te_variables_pure_white
                    .insert(name.to_string(), value.clone());
            }
            SelectorTone::Dark => {
                self.extracted
                    .te_variables_dark
                    .insert(name.to_string(), value.clone());
            }
        }
        if let Some(def) = find_theme_token_by_css_var(name) {
            if let Some(normalized) = normalize_theme_token_value(def.id, &value) {
                match tone {
                    SelectorTone::Global => {
                        self.extracted
                            .te_tokens_global
                            .insert(def.id.to_string(), normalized);
                    }
                    SelectorTone::PureWhite => {
                        self.extracted
                            .te_tokens_pure_white
                            .insert(def.id.to_string(), normalized);
                    }
                    SelectorTone::Dark => {
                        self.extracted
                            .te_tokens_dark
                            .insert(def.id.to_string(), normalized);
                    }
                }
            }
        }
    }
}

impl<'a, 'i> Visitor<'i> for CssExtractor<'a> {
    type Error = Infallible;

    fn visit_types(&self) -> VisitTypes {
        visit_types!(RULES | PROPERTIES | URLS | TOKENS)
    }

    fn visit_rule(&mut self, rule: &mut CssRule<'i>) -> Result<(), Self::Error> {
        match rule {
            CssRule::Import(imp) => {
                self.extracted.import_urls.push(imp.url.to_string());
                push_unique_diagnostic(
                    &mut self.extracted.diagnostics,
                    "css.import",
                    "独立主题不能使用 @import，请将样式合并到此项目",
                    self.source,
                    imp.loc.line + 1,
                    imp.loc.column,
                );
                Ok(())
            }
            CssRule::Style(style_rule) => {
                let selector_str = style_rule
                    .selectors
                    .to_css_string(PrinterOptions::default())
                    .unwrap_or_default();
                let rule_tone = match SelectorTone::from_selector(&selector_str) {
                    SelectorTone::Global => self.current_tone(),
                    explicit => explicit,
                };
                self.tone_stack.push(rule_tone);
                let res = style_rule.visit_children(self);
                self.tone_stack.pop();
                res
            }
            _ => rule.visit_children(self),
        }
    }

    fn visit_property(&mut self, property: &mut Property<'i>) -> Result<(), Self::Error> {
        if let Property::Custom(custom) = property {
            if let CustomPropertyName::Custom(dashed) = &custom.name {
                let name = dashed.as_ref().to_string();
                if let Ok(rendered) = property.value_to_css_string(PrinterOptions::default()) {
                    self.record_custom_property(&name, &rendered);
                }
            }
        }
        property.visit_children(self)
    }

    fn visit_url(&mut self, url: &mut CssUrl<'i>) -> Result<(), Self::Error> {
        let raw = url.url.trim();
        let lower = raw.to_ascii_lowercase();
        if lower.starts_with("data:") {
            if self.seen_data_uris.insert(raw.to_string()) {
                self.extracted.inline_data_uris.push(inspect_data_uri(raw));
            }
        } else if !raw.is_empty() && !raw.starts_with('#') {
            self.extracted.external_urls.push(raw.to_string());
            push_unique_diagnostic(
                &mut self.extracted.diagnostics,
                "css.resource",
                "请通过素材库使用内嵌素材，外部或相对 URL 无法独立打包",
                self.source,
                url.loc.line + 1,
                url.loc.column,
            );
        }
        Ok(())
    }
}

fn inspect_data_uri(uri: &str) -> ExtractedDataUri {
    if let Some((ext, b64)) = parse_image_data_url(uri) {
        let mime_type = match ext {
            ".png" => "image/png",
            ".jpeg" => "image/jpeg",
            ".webp" => "image/webp",
            _ => "application/octet-stream",
        };
        let (valid, len) = match BASE64_STANDARD.decode(b64) {
            Ok(bytes) => (is_valid_asset_magic_bytes(&bytes, ext), bytes.len()),
            Err(_) => (false, 0),
        };
        return ExtractedDataUri {
            data_url: uri.to_string(),
            mime_type: mime_type.to_string(),
            extension: ext.to_string(),
            valid_magic_bytes: valid,
            decoded_bytes_len: len,
        };
    }
    if let Some(b64) = parse_font_data_url(uri) {
        let (valid, len) = match BASE64_STANDARD.decode(b64) {
            Ok(bytes) => (is_valid_woff2_container(&bytes), bytes.len()),
            Err(_) => (false, 0),
        };
        return ExtractedDataUri {
            data_url: uri.to_string(),
            mime_type: "font/woff2".to_string(),
            extension: ".woff2".to_string(),
            valid_magic_bytes: valid,
            decoded_bytes_len: len,
        };
    }
    let mime_type = uri
        .strip_prefix("data:")
        .and_then(|s| s.split([';', ',']).next())
        .unwrap_or("application/octet-stream")
        .to_string();
    ExtractedDataUri {
        data_url: uri.to_string(),
        mime_type,
        extension: String::new(),
        valid_magic_bytes: false,
        decoded_bytes_len: 0,
    }
}

/// Lightning CSS rejects a late import before adding it to the stylesheet.
/// Its parser cursor is after the at-keyword; the author needs the start of
/// the forbidden directive, just like a successfully parsed import. Only
/// remap this specific parser error, never syntax errors from other rules.
fn report_parse_diagnostic(css:&str,out:&mut Vec<CssDiagnostic>,source:CssDiagnosticSource,err:&lightningcss::error::Error<lightningcss::error::ParserError<'_>>){
    let (line,column)=err.loc.as_ref().map(|p|(p.line+1,p.column)).unwrap_or((1,1));
    if matches!(err.kind,lightningcss::error::ParserError::UnexpectedImportRule){
        let mut units=0;let mut at=None;
        if let Some(text)=css.split('\n').nth(line.saturating_sub(1) as usize){
            for ch in text.chars(){
                if units>=column.saturating_sub(1){break}
                if ch=='@'{at=Some(units+1);}
                units+=ch.len_utf16() as u32;
            }
        }
        push_unique_diagnostic(out,"css.import","独立主题不能使用 @import，请将样式合并到此项目",source,line,at.unwrap_or(column));
    }else{push_unique_diagnostic(out,"css.syntax",&err.to_string(),source,line,column);}
}

fn push_unique_diagnostic(
    diagnostics: &mut Vec<CssDiagnostic>,
    code: &str,
    message: &str,
    source: CssDiagnosticSource,
    line: u32,
    column: u32,
) {
    let id = format!("{code}:{}:{line}:{column}", source.as_str());
    if diagnostics.iter().any(|item| item.id == id) {
        return;
    }
    diagnostics.push(CssDiagnostic {
        id,
        code: code.to_string(),
        message: message.to_string(),
        severity: CssDiagnosticSeverity::Error,
        line,
        column,
        source,
    });
}
