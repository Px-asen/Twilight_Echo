//! Content-addressed DSP Asset Library (`.wav`/`.flac`/`.aiff` IR, REW/APO/AutoEq correction
//! profiles, `.vstpreset`/`.vststate` state files) and Stored-ZIP `.tedsp` archive codec.

use crate::dsp::DspScene;
use crate::error::{TaeError, TaeResult};
use crate::types::{DspGraphConfig, DspNode, DspNodeType, EqBand};
use serde::{Deserialize, Serialize};
use serde_json::{Value,json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_DSP_ASSET_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TEDSP_FILES: usize = 1024;
pub const MAX_TEDSP_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_AUTOEQ_CSV_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_AUTOEQ_CSV_ROWS: usize = 100_000;
const MIN_AUTOEQ_CURVE_POINTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DspAssetKind {
    ImpulseResponse,
    CorrectionProfile,
    Vst3Preset,
    Vst3State,
    /// A stored legacy server `.tedsp` archive, distinct from an EQ correction curve.
    Profile,
}

impl DspAssetKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ImpulseResponse => "impulseResponse",
            Self::CorrectionProfile => "correctionProfile",
            Self::Vst3Preset => "vst3Preset",
            Self::Vst3State => "vst3State",
            Self::Profile => "profile",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "impulseResponse" => Some(Self::ImpulseResponse),
            "correctionProfile" => Some(Self::CorrectionProfile),
            "vst3Preset" => Some(Self::Vst3Preset),
            "vst3State" => Some(Self::Vst3State),
            "profile" => Some(Self::Profile),
            _ => None,
        }
    }

    #[must_use]
    pub const fn allowed_extensions(self) -> &'static [&'static str] {
        match self {
            Self::ImpulseResponse => &["wav", "flac", "aiff", "aif"],
            Self::CorrectionProfile => &["txt", "apo"],
            Self::Vst3Preset => &["vstpreset"],
            Self::Vst3State => &["vststate", "bin"],
            Self::Profile => &["tedsp"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DspAssetRecord {
    pub id: String,
    pub kind: DspAssetKind,
    #[serde(default)]
    pub name: String,
    pub file_name: String,
    pub path: PathBuf,
    pub byte_size: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssetManifestFile {
    #[serde(default = "default_one")]
    version: u32,
    #[serde(default)]
    assets: Vec<DspAssetRecord>,
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CorrectionProfileData {
    pub preamp_db: f64,
    pub bands: Vec<EqBand>,
}

/// Parses Equalizer APO / REW / AutoEq `.txt` / `.apo` parametric filter text.
pub fn parse_correction_profile_text(text: &str) -> TaeResult<CorrectionProfileData> {
    let mut preamp_db = 0.0_f64;
    let mut bands = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Preamp:") {
            let num_str = rest
                .trim()
                .strip_suffix("dB")
                .or_else(|| rest.trim().strip_suffix("db"))
                .unwrap_or(rest.trim())
                .trim();
            if let Ok(v) = num_str.parse::<f64>()
                && v.is_finite()
            {
                preamp_db = v.clamp(-24.0, 24.0);
            }
            continue;
        }
        if !line.starts_with("Filter") {
            continue;
        }
        let Some((_, spec)) = line.split_once(':') else {
            continue;
        };
        let tokens: Vec<&str> = spec.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let mut idx = 0usize;
        let enabled = match tokens[0] {
            "ON" => {
                idx = 1;
                true
            }
            "OFF" => {
                idx = 1;
                false
            }
            _ => true,
        };
        if idx >= tokens.len() {
            continue;
        }
        let filter_type = match tokens[idx] {
            "PK" | "PEQ" => "peaking",
            "LS" | "LSC" => "lowshelf",
            "HS" | "HSC" => "highshelf",
            "LP" | "LPQ" => "lowpass",
            "HP" | "HPQ" => "highpass",
            "NO" => "notch",
            _ => continue,
        };
        idx += 1;
        let mut fc: Option<f64> = None;
        let mut gain = 0.0_f64;
        let mut q = 1.0_f64;
        while idx + 1 < tokens.len() {
            match tokens[idx] {
                "Fc" => {
                    if let Ok(v) = tokens[idx + 1].parse::<f64>()
                        && v.is_finite()
                    {
                        fc = Some(v.clamp(10.0, 24_000.0));
                    }
                    idx += 2;
                    if idx < tokens.len() && tokens[idx].eq_ignore_ascii_case("Hz") {
                        idx += 1;
                    }
                }
                "Gain" => {
                    if let Ok(v) = tokens[idx + 1].parse::<f64>()
                        && v.is_finite()
                    {
                        gain = v.clamp(-24.0, 24.0);
                    }
                    idx += 2;
                    if idx < tokens.len() && tokens[idx].eq_ignore_ascii_case("dB") {
                        idx += 1;
                    }
                }
                "Q" => {
                    if let Ok(v) = tokens[idx + 1].parse::<f64>()
                        && v.is_finite()
                        && v > 0.0
                    {
                        q = v.clamp(0.1, 30.0);
                    }
                    idx += 2;
                }
                _ => {
                    idx += 1;
                }
            }
        }
        if let Some(frequency) = fc {
            bands.push(EqBand {
                frequency,
                gain,
                q,
                filter_type: filter_type.to_string(),
                enabled,
                channel_mask: None,
            });
        }
    }
    if bands.is_empty() {
        return Err(TaeError::EngineOperation(
            "校正文件未包含有效的滤波器频段 (Filter N: ON PK Fc ... Gain ... Q ...)".into(),
        ));
    }
    Ok(CorrectionProfileData { preamp_db, bands })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoEqCsvColumn {
    Smoothed,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqCurvePoint {
    pub frequency: f64,
    pub db: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqFrequencyResponse {
    pub source_name: String,
    pub source_column: AutoEqCsvColumn,
    pub source_curve: Vec<AutoEqCurvePoint>,
    pub target_curve: Vec<AutoEqCurvePoint>,
}

fn parse_autoeq_csv_rows(text: &str) -> TaeResult<Vec<Vec<String>>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }

        match ch {
            '"' => {
                if !field.is_empty() {
                    return Err(TaeError::EngineOperation(
                        "AutoEq CSV contains an invalid quoted field".into(),
                    ));
                }
                quoted = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
            }
            '\n' | '\r' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                if row.iter().any(|v| !v.trim().is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
                if rows.len() > MAX_AUTOEQ_CSV_ROWS + 1 {
                    return Err(TaeError::EngineOperation(format!(
                        "AutoEq CSV exceeds the {MAX_AUTOEQ_CSV_ROWS} row limit"
                    )));
                }
            }
            _ => field.push(ch),
        }
    }

    if quoted {
        return Err(TaeError::EngineOperation(
            "AutoEq CSV contains an unterminated quoted field".into(),
        ));
    }
    row.push(field);
    if row.iter().any(|v| !v.trim().is_empty()) {
        rows.push(row);
    }
    if rows.len() > MAX_AUTOEQ_CSV_ROWS + 1 {
        return Err(TaeError::EngineOperation(format!(
            "AutoEq CSV exceeds the {MAX_AUTOEQ_CSV_ROWS} row limit"
        )));
    }
    Ok(rows)
}

fn normalize_autoeq_header(value: &str) -> String {
    let trimmed = value
        .trim_start_matches('\u{FEFF}')
        .trim()
        .to_ascii_lowercase();
    let mut out = String::with_capacity(trimmed.len());
    let mut prev_sep = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() || ch == '-' {
            if !prev_sep {
                out.push('_');
                prev_sep = true;
            }
        } else {
            out.push(ch);
            prev_sep = false;
        }
    }
    out
}

fn find_autoeq_column(headers: &[String], aliases: &[&str]) -> Option<usize> {
    headers
        .iter()
        .position(|h| aliases.iter().any(|a| h == a))
}

fn parse_autoeq_finite_number(
    value: Option<&str>,
    label: &str,
    row_number: usize,
) -> TaeResult<f64> {
    let raw = value.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
        TaeError::EngineOperation(format!("AutoEq CSV row {row_number} is missing {label}"))
    })?;
    let parsed = raw.parse::<f64>().map_err(|_| {
        TaeError::EngineOperation(format!("AutoEq CSV row {row_number} has an invalid {label}"))
    })?;
    if !parsed.is_finite() {
        return Err(TaeError::EngineOperation(format!(
            "AutoEq CSV row {row_number} has an invalid {label}"
        )));
    }
    Ok(parsed)
}

/// Parses AutoEq headphone frequency-response CSV text (e.g. `frequency,raw,target,smoothed`).
/// Mirrors `parseAutoEqCsv` in `src/shared/frequencyResponse.ts`.
pub fn parse_auto_eq_csv(text: &str, source_name: &str) -> TaeResult<AutoEqFrequencyResponse> {
    if text.len() > MAX_AUTOEQ_CSV_BYTES {
        return Err(TaeError::EngineOperation(
            "AutoEq CSV exceeds the 5 MiB size limit".into(),
        ));
    }
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if text.trim().is_empty() {
        return Err(TaeError::EngineOperation(
            "AutoEq CSV must be non-empty text".into(),
        ));
    }
    if text.contains('\0') || text.contains('\u{FFFD}') {
        return Err(TaeError::EngineOperation(
            "AutoEq CSV must be valid UTF-8 text".into(),
        ));
    }

    let rows = parse_autoeq_csv_rows(text)?;
    if rows.len() < 2 {
        return Err(TaeError::EngineOperation(
            "AutoEq CSV must contain a header and data rows".into(),
        ));
    }

    let headers: Vec<String> = rows[0].iter().map(|h| normalize_autoeq_header(h)).collect();
    let frequency_idx =
        find_autoeq_column(&headers, &["frequency", "frequency_hz", "freq", "hz"]).ok_or_else(
            || TaeError::EngineOperation("AutoEq CSV is missing the frequency column".into()),
        )?;
    let target_idx = find_autoeq_column(&headers, &["target", "target_response"]).ok_or_else(
        || TaeError::EngineOperation("AutoEq CSV is missing the target column".into()),
    )?;
    let smoothed_idx = find_autoeq_column(&headers, &["smoothed", "smoothed_response"]);
    let raw_idx = find_autoeq_column(&headers, &["raw", "raw_response"]);

    let (source_column, source_idx) = match (smoothed_idx, raw_idx) {
        (Some(idx), _) => (AutoEqCsvColumn::Smoothed, idx),
        (None, Some(idx)) => (AutoEqCsvColumn::Raw, idx),
        (None, None) => {
            return Err(TaeError::EngineOperation(
                "AutoEq CSV must contain a smoothed or raw source response column".into(),
            ));
        }
    };
    let source_label = match source_column {
        AutoEqCsvColumn::Smoothed => "smoothed",
        AutoEqCsvColumn::Raw => "raw",
    };

    // Group duplicate frequencies (keyed by exact IEEE-754 bits after checking > 0.0) and average.
    let mut grouped: BTreeMap<u64, (f64, f64, f64, usize)> = BTreeMap::new();
    for (idx, row) in rows[1..].iter().enumerate() {
        let row_number = idx + 2;
        let frequency = parse_autoeq_finite_number(
            row.get(frequency_idx).map(String::as_str),
            "frequency",
            row_number,
        )?;
        if frequency <= 0.0 {
            return Err(TaeError::EngineOperation(format!(
                "AutoEq CSV row {row_number} has a non-positive frequency"
            )));
        }
        let source_db = parse_autoeq_finite_number(
            row.get(source_idx).map(String::as_str),
            source_label,
            row_number,
        )?;
        let target_db = parse_autoeq_finite_number(
            row.get(target_idx).map(String::as_str),
            "target",
            row_number,
        )?;
        let entry = grouped
            .entry(frequency.to_bits())
            .or_insert((frequency, 0.0, 0.0, 0));
        entry.1 += source_db;
        entry.2 += target_db;
        entry.3 += 1;
    }

    let mut merged: Vec<(f64, f64, f64)> = grouped
        .into_values()
        .map(|(f, s_sum, t_sum, count)| (f, s_sum / count as f64, t_sum / count as f64))
        .collect();
    merged.sort_by(|a, b| a.0.total_cmp(&b.0));

    if merged.len() < MIN_AUTOEQ_CURVE_POINTS {
        return Err(TaeError::EngineOperation(format!(
            "AutoEq CSV must contain at least {MIN_AUTOEQ_CURVE_POINTS} unique frequencies"
        )));
    }

    let mut source_curve = Vec::with_capacity(merged.len());
    let mut target_curve = Vec::with_capacity(merged.len());
    for (frequency, source_db, target_db) in merged {
        source_curve.push(AutoEqCurvePoint {
            frequency,
            db: source_db,
        });
        target_curve.push(AutoEqCurvePoint {
            frequency,
            db: target_db,
        });
    }

    Ok(AutoEqFrequencyResponse {
        source_name: {
            let trimmed = source_name.trim();
            if trimmed.is_empty() {
                "Imported AutoEq CSV".to_string()
            } else {
                trimmed.to_string()
            }
        },
        source_column,
        source_curve,
        target_curve,
    })
}

#[derive(Debug, Clone)]
pub struct DspAssetLibrary {
    root_dir: PathBuf,
    manifest_path: PathBuf,
    assets: Vec<DspAssetRecord>,
}

impl DspAssetLibrary {
    pub fn load(root_dir: impl Into<PathBuf>) -> TaeResult<Self> {
        let root_dir = root_dir.into();
        let manifest_path = root_dir.join("assets.json");
        let assets = if manifest_path.is_file() {
            let text = fs::read_to_string(&manifest_path)?;
            serde_json::from_str::<AssetManifestFile>(&text)
                .map(|m| m.assets)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Self {
            root_dir,
            manifest_path,
            assets,
        })
    }

    pub fn save(&self) -> TaeResult<()> {
        fs::create_dir_all(&self.root_dir)?;
        let payload = serde_json::to_string_pretty(&AssetManifestFile {
            version: 1,
            assets: self.assets.clone(),
        })?;
        let tmp = self.manifest_path.with_extension("json.tmp");
        fs::write(&tmp, payload)?;
        fs::rename(tmp, &self.manifest_path)?;
        Ok(())
    }

    #[must_use]
    pub fn list(&self) -> &[DspAssetRecord] {
        &self.assets
    }

    /// Adopt already managed files without changing legacy identifiers or paths.
    /// The caller owns file creation; a failed manifest save leaves this owner unchanged.
    pub fn adopt(&mut self, records: Vec<DspAssetRecord>) -> TaeResult<()> {
        let previous = self.assets.clone();
        for record in records {
            if record.id.trim().is_empty() {
                self.assets = previous;
                return Err(TaeError::EngineOperation("DSP asset id is empty".into()));
            }
            self.assets.retain(|a| a.id != record.id);
            self.assets.push(record);
        }
        if let Err(error) = self.save() {
            self.assets = previous;
            return Err(error);
        }
        Ok(())
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&DspAssetRecord> {
        self.assets.iter().find(|a| a.id == id)
    }

    #[must_use]
    pub fn ir_map(&self) -> BTreeMap<String, PathBuf> {
        self.assets
            .iter()
            .filter(|a| a.kind == DspAssetKind::ImpulseResponse)
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect()
    }

    pub fn import_file(
        &mut self,
        kind: DspAssetKind,
        source_path: &Path,
        custom_name: Option<&str>,
    ) -> TaeResult<DspAssetRecord> {
        if !source_path.is_file() {
            return Err(TaeError::EngineOperation(format!(
                "资料文件不存在: {}",
                source_path.display()
            )));
        }
        let meta = fs::metadata(source_path)?;
        if meta.len() == 0 || meta.len() > MAX_DSP_ASSET_BYTES {
            return Err(TaeError::EngineOperation("DSP 资料文件大小无效或超过 64 MiB".into()));
        }
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !kind
            .allowed_extensions()
            .iter()
            .any(|allowed| *allowed == ext)
        {
            return Err(TaeError::EngineOperation(format!(
                "不支持的资料扩展名 `.{ext}`"
            )));
        }
        let bytes = fs::read(source_path)?;
        let file_name = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("asset.bin")
            .to_string();
        let name = custom_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                source_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .to_string()
            });
        self.import_bytes(kind, &file_name, &name, &bytes)
    }

    pub fn import_bytes(
        &mut self,
        kind: DspAssetKind,
        file_name: &str,
        name: &str,
        bytes: &[u8],
    ) -> TaeResult<DspAssetRecord> {
        if bytes.is_empty() || bytes.len() as u64 > MAX_DSP_ASSET_BYTES {
            return Err(TaeError::EngineOperation("DSP 资料内容为空或超过 64 MiB".into()));
        }
        if kind == DspAssetKind::CorrectionProfile {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| TaeError::EngineOperation("校正文件必须为 UTF-8 文本".into()))?;
            let _ = parse_correction_profile_text(text)?;
        }
        let sha = sha256_bytes_hex(bytes);
        if let Some(existing) = self
            .assets
            .iter()
            .find(|a| a.kind == kind && a.sha256 == sha && a.path.is_file())
        {
            return Ok(existing.clone());
        }
        let ext = Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| format!(".{}", kind.allowed_extensions()[0]));
        let kind_dir = self.root_dir.join(kind.as_str());
        fs::create_dir_all(&kind_dir)?;
        let id = format!("{}-{}", kind.as_str(), &sha[..16]);
        let dest = kind_dir.join(format!("{}{ext}", &sha[..24]));
        fs::write(&dest, bytes)?;
        let record = DspAssetRecord {
            id,
            kind,
            name: if name.trim().is_empty() {
                file_name.to_string()
            } else {
                name.trim().to_string()
            },
            file_name: file_name.to_string(),
            path: dest,
            byte_size: bytes.len() as u64,
            sha256: sha,
            created_at: now_epoch_string(),
        };
        self.assets.push(record.clone());
        if let Err(error) = self.save() {
            self.assets.pop();
            return Err(error);
        }
        Ok(record)
    }

    #[must_use]
    pub fn reference_count(
        &self,
        id: &str,
        scenes: &[DspScene],
        active_graph: Option<&DspGraphConfig>,
    ) -> usize {
        let mut refs = 0usize;
        for scene in scenes {
            refs += count_graph_asset_refs(&scene.graph, id);
        }
        if let Some(g) = active_graph {
            refs += count_graph_asset_refs(g, id);
        }
        refs
    }

    pub fn remove(
        &mut self,
        id: &str,
        scenes: &[DspScene],
        active_graph: Option<&DspGraphConfig>,
    ) -> TaeResult<()> {
        let refs = self.reference_count(id, scenes, active_graph);
        if refs > 0 {
            return Err(TaeError::EngineOperation(format!(
                "该资料仍被 {refs} 个场景或效果链节点引用，请先解除绑定"
            )));
        }
        let idx = self
            .assets
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| TaeError::EngineOperation("DSP 资料不存在".into()))?;
        let removed = self.assets.remove(idx);
        if let Err(error) = self.save() {
            self.assets.insert(idx, removed);
            return Err(error);
        }
        let still_shared = self.assets.iter().any(|a| a.path == removed.path);
        if !still_shared && removed.path.is_file() {
            let _ = fs::remove_file(&removed.path);
        }
        Ok(())
    }
}

fn node_asset_ids(node: &DspNode) -> Vec<&str> {
    let mut ids = Vec::new();
    if let Some(id)=node.extra.get("vst3").and_then(|v|v.get("stateAssetId")).and_then(Value::as_str).filter(|v|!v.is_empty()){ids.push(id);}
    for key in [
        "impulseResponseAssetId",
        "impulseAssetId",
        "correctionAssetId",
        "opraAssetId",
        "vst3StateAssetId",
        "stateAssetId",
    ] {
        if let Some(s) = node.params.get(key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            ids.push(s.trim());
        }
    }
    ids
}

fn count_graph_asset_refs(graph: &DspGraphConfig, id: &str) -> usize {
    graph
        .nodes
        .iter()
        .filter(|n| node_asset_ids(n).contains(&id))
        .count()
}

fn collect_all_asset_ids(scenes: &[DspScene]) -> HashSet<String> {
    let mut ids = HashSet::new();
    for scene in scenes {
        for node in &scene.graph.nodes {
            for id in node_asset_ids(node) {
                ids.insert(id.to_string());
            }
        }
    }
    ids
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspAssetMeta {
    pub id: String,
    pub kind: DspAssetKind,
    #[serde(default)]
    pub name: String,
    pub file_name: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub byte_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspArchiveAssetEntry {
    pub asset: TedspAssetMeta,
    pub archive_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspProfile {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub scenes: Vec<DspScene>,
    #[serde(default)]
    pub pinned_scene_id: Option<String>,
    #[serde(default)]
    pub asset_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TedspArchiveManifest {
    pub kind: String,
    pub schema_version: u32,
    pub profile: TedspProfile,
    #[serde(default)]
    pub assets: Vec<TedspArchiveAssetEntry>,
}

#[derive(Debug, Clone)]
pub struct TedspImportOutcome {
    pub profile_name: String,
    pub scenes: Vec<DspScene>,
    pub pinned_scene_id: Option<String>,
    pub imported_assets: Vec<DspAssetRecord>,
    pub vst3_references: Vec<String>,
}

pub fn export_tedsp_archive_bytes(
    name: &str,
    scenes: &[DspScene],
    pinned_scene_id: Option<String>,
    available_assets: &[DspAssetRecord],
) -> TaeResult<Vec<u8>> {
    let profile_name = name.trim();
    if profile_name.is_empty() {
        return Err(TaeError::InvalidArgument);
    }
    let referenced = collect_all_asset_ids(scenes);
    let mut entries = Vec::new();
    let mut manifest_assets = Vec::new();
    let mut included_ids = Vec::new();

    for asset in available_assets {
        if !referenced.contains(&asset.id) || !asset.path.is_file() {
            continue;
        }
        let data = fs::read(&asset.path)?;
        let sha = sha256_bytes_hex(&data);
        let ext = Path::new(&asset.file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_else(|| ".bin".into());
        let safe_id: String = asset
            .id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let archive_path = format!("assets/{}/{safe_id}{ext}", asset.kind.as_str());
        included_ids.push(asset.id.clone());
        manifest_assets.push(TedspArchiveAssetEntry {
            asset: TedspAssetMeta {
                id: asset.id.clone(),
                kind: asset.kind,
                name: asset.name.clone(),
                file_name: asset.file_name.clone(),
                sha256: sha,
                byte_size: data.len() as u64,
            },
            archive_path: archive_path.clone(),
        });
        entries.push((archive_path, data));
    }

    let now = now_epoch_string();
    let manifest = TedspArchiveManifest {
        kind: "twilight-echo-dsp-profile".into(),
        schema_version: 1,
        profile: TedspProfile {
            schema_version: 1,
            id: format!("dsp-profile-{}", now),
            name: profile_name.to_string(),
            created_at: now.clone(),
            updated_at: now,
            scenes: scenes.to_vec(),
            pinned_scene_id,
            asset_ids: included_ids,
        },
        assets: manifest_assets,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
    let mut zip_files = Vec::with_capacity(entries.len() + 1);
    zip_files.push(("manifest.json".to_string(), manifest_bytes));
    zip_files.extend(entries);
    write_stored_zip(&zip_files)
}

pub fn import_tedsp_archive(
    bytes: &[u8],
    library: &mut DspAssetLibrary,
) -> TaeResult<TedspImportOutcome> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_DSP_ASSET_BYTES {
        return Err(TaeError::EngineOperation("DSP 配置包为空或超过 64 MiB".into()));
    }
    let embedded = if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        read_stored_zip(bytes)?
    } else {
        return Err(TaeError::EngineOperation("无效的 .tedsp ZIP 归档".into()));
    };
    let manifest_raw = embedded
        .get("manifest.json")
        .ok_or_else(|| TaeError::EngineOperation(".tedsp 缺少 manifest.json".into()))?;
    if manifest_raw.len() > MAX_TEDSP_MANIFEST_BYTES {
        return Err(TaeError::EngineOperation("manifest.json 超过 4 MiB 限制".into()));
    }
    let mut manifest: TedspArchiveManifest = serde_json::from_slice(manifest_raw)?;
    if manifest.kind != "twilight-echo-dsp-profile"
        || manifest.schema_version != 1
        || manifest.profile.schema_version != 1
        || manifest.profile.name.trim().is_empty()
    {
        return Err(TaeError::EngineOperation(".tedsp 清单版本或格式不受支持".into()));
    }

    struct ValidatedTedspAsset<'a> {
        entry: &'a TedspArchiveAssetEntry,
        payload: &'a [u8],
        sha256: String,
    }

    let mut seen_asset_ids: HashSet<String> = HashSet::new();
    let mut seen_archive_paths: HashSet<String> = HashSet::new();
    let mut validated: Vec<ValidatedTedspAsset<'_>> = Vec::with_capacity(manifest.assets.len());

    // Phase 1: Validate every manifest asset entry before writing any file or mutating library.
    for entry in &manifest.assets {
        if entry.asset.id.trim().is_empty()
            || entry.asset.file_name.trim().is_empty()
            || entry.asset.file_name.contains('/')
            || entry.asset.file_name.contains('\\')
        {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 资源元数据无效: {}",
                entry.asset.file_name
            )));
        }
        if !seen_asset_ids.insert(entry.asset.id.clone()) {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 包含重复资源 ID: {}",
                entry.asset.id
            )));
        }
        if !is_safe_archive_entry_path(&entry.archive_path)
            || !entry.archive_path.starts_with("assets/")
        {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 包含越界路径: {}",
                entry.archive_path
            )));
        }
        if !seen_archive_paths.insert(entry.archive_path.to_ascii_lowercase()) {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 包含重复资源路径: {}",
                entry.archive_path
            )));
        }
        let file_ext = Path::new(&entry.asset.file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !entry
            .asset
            .kind
            .allowed_extensions()
            .iter()
            .any(|allowed| *allowed == file_ext)
        {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 资源 `{}` 扩展名不受 `{}` 类型支持",
                entry.asset.file_name,
                entry.asset.kind.as_str()
            )));
        }
        if let Some(arch_ext) = Path::new(&entry.archive_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            && !entry
                .asset
                .kind
                .allowed_extensions()
                .iter()
                .any(|allowed| *allowed == arch_ext)
        {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 归档路径 `{}` 扩展名不受 `{}` 类型支持",
                entry.archive_path,
                entry.asset.kind.as_str()
            )));
        }
        let payload = embedded.get(&entry.archive_path).ok_or_else(|| {
            TaeError::EngineOperation(format!(".tedsp 缺少资源文件: {}", entry.archive_path))
        })?;
        if payload.is_empty() || payload.len() as u64 > MAX_DSP_ASSET_BYTES {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 资源 `{}` 大小无效或超过 64 MiB",
                entry.asset.file_name
            )));
        }
        let expected_sha = entry.asset.sha256.trim();
        if expected_sha.is_empty() {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 资源 `{}` 缺少 SHA-256 校验值",
                entry.asset.file_name
            )));
        }
        let actual_sha = sha256_bytes_hex(payload);
        if !actual_sha.eq_ignore_ascii_case(expected_sha) {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 资源 `{}` SHA-256 校验失败",
                entry.asset.file_name
            )));
        }
        if entry.asset.kind == DspAssetKind::CorrectionProfile {
            let text = std::str::from_utf8(payload).map_err(|_| {
                TaeError::EngineOperation(format!(
                    ".tedsp 校正文件 `{}` 必须为 UTF-8 文本",
                    entry.asset.file_name
                ))
            })?;
            let _ = parse_correction_profile_text(text)?;
        }
        validated.push(ValidatedTedspAsset {
            entry,
            payload,
            sha256: actual_sha,
        });
    }

    // Phase 2: Stage new files and commit library atomically (rolling back on any I/O failure).
    let prev_assets_len = library.assets.len();
    let mut newly_written_files: Vec<PathBuf> = Vec::new();
    let mut id_remap: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();
    let mut imported_assets = Vec::new();

    let commit_res: TaeResult<()> = (|| {
        for item in &validated {
            let existing = library
                .assets
                .iter()
                .find(|a| a.kind == item.entry.asset.kind && a.sha256 == item.sha256 && a.path.is_file())
                .cloned();
            let rec = if let Some(found) = existing {
                found
            } else {
                let ext = Path::new(&item.entry.asset.file_name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e.to_ascii_lowercase()))
                    .unwrap_or_else(|| format!(".{}", item.entry.asset.kind.allowed_extensions()[0]));
                let kind_dir = library.root_dir.join(item.entry.asset.kind.as_str());
                fs::create_dir_all(&kind_dir)?;
                let id = format!("{}-{}", item.entry.asset.kind.as_str(), &item.sha256[..16]);
                let dest = kind_dir.join(format!("{}{ext}", &item.sha256[..24]));
                let existed_before = dest.exists();
                fs::write(&dest, item.payload)?;
                if !existed_before {
                    newly_written_files.push(dest.clone());
                }
                let record = DspAssetRecord {
                    id,
                    kind: item.entry.asset.kind,
                    name: if item.entry.asset.name.trim().is_empty() {
                        item.entry.asset.file_name.clone()
                    } else {
                        item.entry.asset.name.trim().to_string()
                    },
                    file_name: item.entry.asset.file_name.clone(),
                    path: dest,
                    byte_size: item.payload.len() as u64,
                    sha256: item.sha256.clone(),
                    created_at: now_epoch_string(),
                };
                library.assets.push(record.clone());
                record
            };
            id_remap.insert(
                item.entry.asset.id.clone(),
                (rec.id.clone(), rec.path.clone()),
            );
            imported_assets.push(rec);
        }
        if !validated.is_empty() && library.assets.len() != prev_assets_len {
            library.save()?;
        }
        Ok(())
    })();

    if let Err(err) = commit_res {
        library.assets.truncate(prev_assets_len);
        for p in newly_written_files {
            let _ = fs::remove_file(p);
        }
        return Err(err);
    }

    let mut vst3_references = Vec::new();
    for scene in &mut manifest.profile.scenes {
        for node in &mut scene.graph.nodes {
            if let Some(old)=node.extra.get("vst3").and_then(|v|v.get("stateAssetId")).and_then(Value::as_str).map(str::to_owned)
                && let Some((new_id,new_path))=id_remap.get(&old){
                node.extra.get_mut("vst3").unwrap()["stateAssetId"]=json!(new_id);
                node.params.insert("vst3StateAssetId".into(),json!(new_id));
                node.params.insert("vst3StatePath".into(),json!(new_path));
            }
            if let Some(old_id) = node
                .params
                .get("impulseResponseAssetId")
                .or_else(|| node.params.get("impulseAssetId"))
                .and_then(Value::as_str)
                .map(str::to_string)
                && let Some((new_id, new_path)) = id_remap.get(&old_id)
            {
                node.params.remove("impulseAssetId");
                node.params
                    .insert("impulseResponseAssetId".into(), Value::String(new_id.clone()));
                node.params.insert(
                    "impulseResponsePath".into(),
                    Value::String(new_path.to_string_lossy().into_owned()),
                );
            }
            if let Some(old_id) = node
                .params
                .get("correctionAssetId")
                .and_then(Value::as_str)
                .map(str::to_string)
                && let Some((new_id, _)) = id_remap.get(&old_id)
            {
                node.params
                    .insert("correctionAssetId".into(), Value::String(new_id.clone()));
            }
            if let Some(old_id) = node
                .params
                .get("vst3StateAssetId")
                .or_else(|| node.params.get("stateAssetId"))
                .and_then(Value::as_str)
                .map(str::to_string)
                && let Some((new_id, new_path)) = id_remap.get(&old_id)
            {
                node.params.remove("stateAssetId");
                node.params
                    .insert("vst3StateAssetId".into(), Value::String(new_id.clone()));
                node.params.insert(
                    "vst3StatePath".into(),
                    Value::String(new_path.to_string_lossy().into_owned()),
                );
            }
            if node.node_type == DspNodeType::Vst3Plugin
                && let Some(cid) = node
                    .params
                    .get("vst3CatalogId")
                    .or_else(|| node.params.get("vst3ClassId"))
                    .or_else(|| node.params.get("classId"))
                    .or_else(|| node.params.get("catalogId"))
                    .and_then(Value::as_str)
                && !vst3_references.contains(&cid.to_string())
            {
                vst3_references.push(cid.to_string());
            }
        }
    }

    Ok(TedspImportOutcome {
        profile_name: manifest.profile.name,
        scenes: manifest.profile.scenes,
        pinned_scene_id: manifest.profile.pinned_scene_id,
        imported_assets,
        vst3_references,
    })
}

pub fn is_safe_archive_entry_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 4096
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.contains('\0')
    {
        return false;
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
    }
    Path::new(trimmed)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
}

fn write_stored_zip(entries: &[(String, Vec<u8>)]) -> TaeResult<Vec<u8>> {
    if entries.len() > MAX_TEDSP_FILES {
        return Err(TaeError::InvalidArgument);
    }
    let mut local_parts = Vec::new();
    let mut central_parts = Vec::new();
    let mut total_uncompressed = 0u64;

    for (path, data) in entries {
        if !is_safe_archive_entry_path(path) {
            return Err(TaeError::EngineOperation(format!("非法归档路径: {path}")));
        }
        total_uncompressed = total_uncompressed.saturating_add(data.len() as u64);
        if total_uncompressed > MAX_DSP_ASSET_BYTES {
            return Err(TaeError::EngineOperation(".tedsp 总大小超过 64 MiB".into()));
        }
        let name = path.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let offset = local_parts.len() as u32;

        local_parts.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        local_parts.extend_from_slice(&20u16.to_le_bytes());
        local_parts.extend_from_slice(&0u16.to_le_bytes());
        local_parts.extend_from_slice(&0u16.to_le_bytes());
        local_parts.extend_from_slice(&0u16.to_le_bytes());
        local_parts.extend_from_slice(&0u16.to_le_bytes());
        local_parts.extend_from_slice(&crc.to_le_bytes());
        local_parts.extend_from_slice(&size.to_le_bytes());
        local_parts.extend_from_slice(&size.to_le_bytes());
        local_parts.extend_from_slice(&(name.len() as u16).to_le_bytes());
        local_parts.extend_from_slice(&0u16.to_le_bytes());
        local_parts.extend_from_slice(name);
        local_parts.extend_from_slice(data);

        central_parts.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_parts.extend_from_slice(&20u16.to_le_bytes());
        central_parts.extend_from_slice(&20u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&crc.to_le_bytes());
        central_parts.extend_from_slice(&size.to_le_bytes());
        central_parts.extend_from_slice(&size.to_le_bytes());
        central_parts.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u16.to_le_bytes());
        central_parts.extend_from_slice(&0u32.to_le_bytes());
        central_parts.extend_from_slice(&offset.to_le_bytes());
        central_parts.extend_from_slice(name);
    }

    let central_offset = local_parts.len() as u32;
    let central_size = central_parts.len() as u32;
    let count = entries.len() as u16;
    let mut out = Vec::with_capacity(local_parts.len() + central_parts.len() + 22);
    out.extend_from_slice(&local_parts);
    out.extend_from_slice(&central_parts);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

fn read_stored_zip(bytes: &[u8]) -> TaeResult<BTreeMap<String, Vec<u8>>> {
    if bytes.len() < 22 {
        return Err(TaeError::EngineOperation("ZIP 归档不完整".into()));
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=bytes.len() - 22)
        .rev()
        .find(|&i| &bytes[i..i + 4] == b"PK\x05\x06")
        .ok_or_else(|| TaeError::EngineOperation("ZIP 缺少中央目录结束标记".into()))?;
    let entry_count = u16::from_le_bytes([bytes[eocd_pos + 10], bytes[eocd_pos + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        bytes[eocd_pos + 12],
        bytes[eocd_pos + 13],
        bytes[eocd_pos + 14],
        bytes[eocd_pos + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd_pos + 16],
        bytes[eocd_pos + 17],
        bytes[eocd_pos + 18],
        bytes[eocd_pos + 19],
    ]) as usize;
    if entry_count > MAX_TEDSP_FILES
        || cd_offset
            .checked_add(cd_size)
            .is_none_or(|end| end > bytes.len())
    {
        return Err(TaeError::EngineOperation(".tedsp 条目数或中央目录越界".into()));
    }
    let mut pos = cd_offset;
    let mut seen_lower = HashSet::new();
    let mut files = BTreeMap::new();
    let mut total_uncompressed = 0u64;

    for _ in 0..entry_count {
        if pos + 46 > cd_offset + cd_size || &bytes[pos..pos + 4] != b"PK\x01\x02" {
            return Err(TaeError::EngineOperation("ZIP 中央目录头损坏".into()));
        }
        let method = u16::from_le_bytes([bytes[pos + 10], bytes[pos + 11]]);
        let expected_crc = u32::from_le_bytes([
            bytes[pos + 16],
            bytes[pos + 17],
            bytes[pos + 18],
            bytes[pos + 19],
        ]);
        let comp_size = u32::from_le_bytes([
            bytes[pos + 20],
            bytes[pos + 21],
            bytes[pos + 22],
            bytes[pos + 23],
        ]) as usize;
        let uncomp_size = u32::from_le_bytes([
            bytes[pos + 24],
            bytes[pos + 25],
            bytes[pos + 26],
            bytes[pos + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
        let ext_attrs = u32::from_le_bytes([
            bytes[pos + 38],
            bytes[pos + 39],
            bytes[pos + 40],
            bytes[pos + 41],
        ]);
        let local_offset = u32::from_le_bytes([
            bytes[pos + 42],
            bytes[pos + 43],
            bytes[pos + 44],
            bytes[pos + 45],
        ]) as usize;
        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_offset + cd_size {
            return Err(TaeError::EngineOperation("ZIP 文件名越界".into()));
        }
        let name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| TaeError::EngineOperation("ZIP 文件名 UTF-8 无效".into()))?
            .to_string();
        pos = next_pos;

        if !is_safe_archive_entry_path(&name) {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 包含非法或越界路径: {name}"
            )));
        }
        let unix_mode = (ext_attrs >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err(TaeError::EngineOperation(".tedsp 不能包含符号链接".into()));
        }
        if !seen_lower.insert(name.to_ascii_lowercase()) {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 包含重复条目: {name}"
            )));
        }
        if name.ends_with('/') {
            continue;
        }
        if method != 0 || comp_size != uncomp_size {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 条目 `{name}` 压缩方式或长度无效"
            )));
        }
        total_uncompressed = total_uncompressed.saturating_add(uncomp_size as u64);
        if total_uncompressed > MAX_DSP_ASSET_BYTES {
            return Err(TaeError::EngineOperation(".tedsp 解压后超过 64 MiB".into()));
        }
        if local_offset + 30 > bytes.len() || &bytes[local_offset..local_offset + 4] != b"PK\x03\x04"
        {
            return Err(TaeError::EngineOperation("ZIP 本地文件头损坏".into()));
        }
        let lh_name_len =
            u16::from_le_bytes([bytes[local_offset + 26], bytes[local_offset + 27]]) as usize;
        let lh_extra_len =
            u16::from_le_bytes([bytes[local_offset + 28], bytes[local_offset + 29]]) as usize;
        let data_start = local_offset + 30 + lh_name_len + lh_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| TaeError::EngineOperation("ZIP 条目大小溢出".into()))?;
        if data_end > bytes.len() {
            return Err(TaeError::EngineOperation("ZIP 条目数据截断".into()));
        }
        let payload = &bytes[data_start..data_end];
        if crc32_ieee(payload) != expected_crc {
            return Err(TaeError::EngineOperation(format!(
                ".tedsp 条目 `{name}` CRC-32 校验失败"
            )));
        }
        files.insert(name, payload.to_vec());
    }
    Ok(files)
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn sha256_bytes_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn now_epoch_string() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    #[test]
    fn parses_apo_correction_profile_and_rejects_empty() {
        let apo = "Preamp: -4.2 dB\nFilter 1: ON PK Fc 125 Hz Gain -3.5 dB Q 1.41\nFilter 2: ON LS Fc 80 Hz Gain 2.0 dB Q 0.71\n";
        let parsed = parse_correction_profile_text(apo).unwrap();
        assert!((parsed.preamp_db - (-4.2)).abs() < 1e-6);
        assert_eq!(parsed.bands.len(), 2);
        assert_eq!(parsed.bands[0].filter_type, "peaking");
        assert_eq!(parsed.bands[1].filter_type, "lowshelf");
        assert!(parse_correction_profile_text("# empty").is_err());
    }

    #[test]
    fn tedsp_roundtrip_and_zip_slip_sha_mismatch_rejection() {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let base = std::env::temp_dir().join(format!(
            "tae_dsp_assets_test_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&base).unwrap();
        let dir = TempDir(base);
        let mut lib1 = DspAssetLibrary::load(dir.0.join("lib1")).unwrap();
        let ir_src = dir.0.join("hall.wav");
        fs::write(&ir_src, b"RIFF0000WAVEfmt ").unwrap();
        let rec = lib1
            .import_file(DspAssetKind::ImpulseResponse, &ir_src, Some("Concert Hall"))
            .unwrap();

        let mut params = Map::new();
        params.insert("impulseResponseAssetId".into(), Value::String(rec.id.clone()));
        let scene = DspScene {
            extra: Default::default(),
            id: "scene-1".into(),
            name: "Hall".into(),
            priority: 10,
            device_match: None,
            genre_match: None,
            graph: DspGraphConfig {
                nodes: vec![DspNode {
                    extra: Default::default(),
                    id: "conv-1".into(),
                    node_type: DspNodeType::Convolver,
                    enabled: true,
                    bypassed: false,
                    params,
                    label: None,
                }],
                ..Default::default()
            },
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        // Reference guard blocks deletion while referenced
        assert!(lib1.remove(&rec.id, std::slice::from_ref(&scene), None).is_err());

        let archive =
            export_tedsp_archive_bytes("MyProfile", &[scene], Some("scene-1".into()), lib1.list())
                .unwrap();

        let mut lib2 = DspAssetLibrary::load(dir.0.join("lib2")).unwrap();
        let outcome = import_tedsp_archive(&archive, &mut lib2).unwrap();
        assert_eq!(outcome.profile_name, "MyProfile");
        assert_eq!(outcome.imported_assets.len(), 1);
        assert!(outcome.imported_assets[0].path.is_file());

        // Zip-slip rejection
        let bad_zip = write_stored_zip(&[("../evil.txt".into(), b"bad".to_vec())]);
        assert!(bad_zip.is_err());
        // Checksum tamper rejection
        let mut tampered = archive.clone();
        if let Some(pos) = tampered.windows(8).position(|w| w == b"RIFF0000") {
            tampered[pos] = b'X';
        }
        assert!(import_tedsp_archive(&tampered, &mut lib2).is_err());
    }

    #[test]
    fn tedsp_atomic_multi_asset_import_mandatory_sha256_and_selective_export() {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(100);
        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let base = std::env::temp_dir().join(format!(
            "tae_dsp_atomic_test_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&base).unwrap();
        let dir = TempDir(base);

        // 1. Selective export: unreferenced asset must NOT be exported when referenced is empty.
        let mut lib_exp = DspAssetLibrary::load(dir.0.join("lib_exp")).unwrap();
        let ir_bytes = b"RIFF0000WAVEfmt ";
        let unref = lib_exp
            .import_bytes(DspAssetKind::ImpulseResponse, "unused.wav", "Unused", ir_bytes)
            .unwrap();
        assert!(!unref.id.is_empty());
        let empty_scene = DspScene {
            extra: Default::default(),
            id: "empty-scene".into(),
            name: "Empty".into(),
            priority: 0,
            device_match: None,
            genre_match: None,
            graph: DspGraphConfig::default(),
            equalizer_enabled: None,
            crossfeed_enabled: None,
        };
        let selective_zip =
            export_tedsp_archive_bytes("EmptyProfile", &[empty_scene], None, lib_exp.list())
                .unwrap();
        let mut lib_check = DspAssetLibrary::load(dir.0.join("lib_check")).unwrap();
        let selective_out = import_tedsp_archive(&selective_zip, &mut lib_check).unwrap();
        assert_eq!(selective_out.imported_assets.len(), 0);

        // 2. Multi-asset archive: Asset 1 valid, Asset 2 invalid APO -> 0 files written, 0 entries added.
        let valid_wav = b"RIFF0000WAVEfmt valid";
        let valid_sha = sha256_bytes_hex(valid_wav);
        let bad_apo = b"# no filters at all";
        let bad_apo_sha = sha256_bytes_hex(bad_apo);
        let manifest_bad_apo = TedspArchiveManifest {
            kind: "twilight-echo-dsp-profile".into(),
            schema_version: 1,
            profile: TedspProfile {
                schema_version: 1,
                id: "p1".into(),
                name: "AtomicFail".into(),
                created_at: "1".into(),
                updated_at: "1".into(),
                scenes: vec![],
                pinned_scene_id: None,
                asset_ids: vec!["a1".into(), "a2".into()],
            },
            assets: vec![
                TedspArchiveAssetEntry {
                    asset: TedspAssetMeta {
                        id: "a1".into(),
                        kind: DspAssetKind::ImpulseResponse,
                        name: "ValidIR".into(),
                        file_name: "valid.wav".into(),
                        sha256: valid_sha.clone(),
                        byte_size: valid_wav.len() as u64,
                    },
                    archive_path: "assets/impulseResponse/valid.wav".into(),
                },
                TedspArchiveAssetEntry {
                    asset: TedspAssetMeta {
                        id: "a2".into(),
                        kind: DspAssetKind::CorrectionProfile,
                        name: "BadAPO".into(),
                        file_name: "bad.apo".into(),
                        sha256: bad_apo_sha,
                        byte_size: bad_apo.len() as u64,
                    },
                    archive_path: "assets/correctionProfile/bad.apo".into(),
                },
            ],
        };
        let zip_bad_apo = write_stored_zip(&[
            ("manifest.json".into(), serde_json::to_vec(&manifest_bad_apo).unwrap()),
            ("assets/impulseResponse/valid.wav".into(), valid_wav.to_vec()),
            ("assets/correctionProfile/bad.apo".into(), bad_apo.to_vec()),
        ])
        .unwrap();

        let atomic_dir = dir.0.join("lib_atomic");
        let mut lib_atomic = DspAssetLibrary::load(&atomic_dir).unwrap();
        assert!(import_tedsp_archive(&zip_bad_apo, &mut lib_atomic).is_err());
        assert_eq!(lib_atomic.list().len(), 0);
        assert!(!atomic_dir.exists());

        // 3. Empty sha256 must be rejected.
        let mut manifest_empty_sha = manifest_bad_apo.clone();
        manifest_empty_sha.assets.truncate(1);
        manifest_empty_sha.assets[0].asset.sha256.clear();
        let zip_empty_sha = write_stored_zip(&[
            ("manifest.json".into(), serde_json::to_vec(&manifest_empty_sha).unwrap()),
            ("assets/impulseResponse/valid.wav".into(), valid_wav.to_vec()),
        ])
        .unwrap();
        let mut lib_empty_sha = DspAssetLibrary::load(dir.0.join("lib_empty_sha")).unwrap();
        assert!(import_tedsp_archive(&zip_empty_sha, &mut lib_empty_sha).is_err());
        assert_eq!(lib_empty_sha.list().len(), 0);

        // 4. Disallowed file extension must be rejected in Phase 1 with 0 files written on disk.
        let evil_bytes = b"MZ-NOT-AN-IR-EXE";
        let evil_sha = sha256_bytes_hex(evil_bytes);
        let manifest_evil_ext = TedspArchiveManifest {
            kind: "twilight-echo-dsp-profile".into(),
            schema_version: 1,
            profile: TedspProfile {
                schema_version: 1,
                id: "p-evil".into(),
                name: "EvilExt".into(),
                created_at: "1".into(),
                updated_at: "1".into(),
                scenes: vec![],
                pinned_scene_id: None,
                asset_ids: vec!["evil-1".into()],
            },
            assets: vec![TedspArchiveAssetEntry {
                asset: TedspAssetMeta {
                    id: "evil-1".into(),
                    kind: DspAssetKind::ImpulseResponse,
                    name: "Evil".into(),
                    file_name: "evil.exe".into(),
                    sha256: evil_sha,
                    byte_size: evil_bytes.len() as u64,
                },
                archive_path: "assets/impulseResponse/evil.exe".into(),
            }],
        };
        let zip_evil_ext = write_stored_zip(&[
            ("manifest.json".into(), serde_json::to_vec(&manifest_evil_ext).unwrap()),
            ("assets/impulseResponse/evil.exe".into(), evil_bytes.to_vec()),
        ])
        .unwrap();
        let evil_dir = dir.0.join("lib_evil_ext");
        let mut lib_evil_ext = DspAssetLibrary::load(&evil_dir).unwrap();
        assert!(import_tedsp_archive(&zip_evil_ext, &mut lib_evil_ext).is_err());
        assert_eq!(lib_evil_ext.list().len(), 0);
        assert!(!evil_dir.exists());
    }

    #[test]
    fn parses_autoeq_fr_csv_with_smoothed_preference_raw_fallback_and_validation() {
        // 1. BOM + CRLF + quoted headers + duplicate frequency averaging + ascending sort + smoothed preference.
        let csv_smoothed = "\u{FEFF}\"Frequency Hz\",raw,\"Smoothed Response\",\"Target-Response\"\r\n\
            1000,-2.0,-1.5,0.5\r\n\
            20,1.0,1.2,4.0\r\n\
            1000,-3.0,-2.5,1.5\r\n";
        let parsed = parse_auto_eq_csv(csv_smoothed, "  HD650  ").unwrap();
        assert_eq!(parsed.source_name, "HD650");
        assert_eq!(parsed.source_column, AutoEqCsvColumn::Smoothed);
        assert_eq!(parsed.source_curve.len(), 2);
        assert_eq!(parsed.source_curve[0].frequency, 20.0);
        assert!((parsed.source_curve[0].db - 1.2).abs() < 1e-9);
        assert_eq!(parsed.source_curve[1].frequency, 1000.0);
        assert!((parsed.source_curve[1].db - (-2.0)).abs() < 1e-9);
        assert!((parsed.target_curve[1].db - 1.0).abs() < 1e-9);

        // 2. Raw fallback when smoothed column is absent.
        let csv_raw = "freq,raw_response,target\n20,-3.0,3.0\n20000,-6.0,-2.0\n";
        let parsed_raw = parse_auto_eq_csv(csv_raw, "").unwrap();
        assert_eq!(parsed_raw.source_name, "Imported AutoEq CSV");
        assert_eq!(parsed_raw.source_column, AutoEqCsvColumn::Raw);
        assert_eq!(parsed_raw.source_curve.len(), 2);

        // 3. Rejects missing columns, non-positive frequency, NaN, < 2 unique points, null byte / U+FFFD.
        assert!(parse_auto_eq_csv("frequency,target\n20,0\n1000,0\n", "x").is_err());
        assert!(parse_auto_eq_csv("frequency,raw,target\n0,0,0\n1000,0,0\n", "x").is_err());
        assert!(parse_auto_eq_csv("frequency,raw,target\n20,NaN,0\n1000,0,0\n", "x").is_err());
        assert!(parse_auto_eq_csv("frequency,raw,target\n100,1,0\n100,3,2\n", "x").is_err());
        assert!(parse_auto_eq_csv("frequency,raw,target\n20,0,0\n1000,0,0\0\n", "x").is_err());
        assert!(parse_auto_eq_csv("frequency,raw,target\n20,0,0\n1000,\u{FFFD},0\n", "x").is_err());
    }
}
