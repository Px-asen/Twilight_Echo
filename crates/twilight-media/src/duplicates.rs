//! 5-pass exclusive waterfall duplicate detector (`path -> contentHash ->
//! verifiedAcoustic -> metadataCandidate -> logicalTrack`) with streaming
//! collision-only SHA-256 hashing and non-destructive `DuplicateActionPlan`s.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::thread;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cue::CueRange;
use crate::playlists::normalize_portable_library_path;
use crate::tags::{AcousticFingerprint, AcousticFingerprintEvidence};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DuplicateEvidenceKind {
    Path,
    ContentHash,
    AudioFingerprint,
    MetadataCandidate,
    LogicalTrack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DuplicateConfidence {
    Exact,
    Probable,
    Possible,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCandidate {
    pub id: String,
    pub file_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_track: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue_range: Option<CueRange>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_fingerprint: Option<AcousticFingerprint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub key: String,
    pub kind: DuplicateEvidenceKind,
    pub confidence: DuplicateConfidence,
    pub items: Vec<DuplicateCandidate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DuplicatePlanAction {
    Mark,
    Exclude,
    MergeSuggestion,
}

/// Presentation-only recommendation. Never mutates files, deletes tracks,
/// or picks an automatic survivor without explicit user confirmation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateActionPlan {
    pub action: DuplicatePlanAction,
    pub group: DuplicateGroup,
    pub keep_id: Option<String>,
    pub affected_ids: Vec<String>,
    pub requires_confirmation: bool,
    pub destructive: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateDetectionResult {
    pub groups: Vec<DuplicateGroup>,
    pub suggestions: Vec<DuplicateActionPlan>,
    pub content_hash_unavailable_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateDetectionOptions {
    pub hash_concurrency: usize,
    pub compute_missing_hashes: bool,
}

impl Default for DuplicateDetectionOptions {
    fn default() -> Self {
        Self {
            hash_concurrency: 4,
            compute_missing_hashes: true,
        }
    }
}

fn normalize_logical_field(value: &str) -> String {
    value
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn cue_segment_key(sub_track: Option<&str>, cue_range: Option<CueRange>) -> String {
    let sub = sub_track.map(str::trim).unwrap_or("");
    let range = match cue_range {
        Some(r) => {
            let start_ms = (r.start_seconds * 1000.0).round() as i64;
            let end_ms = r
                .end_seconds
                .map(|e| (e * 1000.0).round() as i64)
                .unwrap_or(-1);
            format!("{start_ms}:{end_ms}")
        }
        None => String::new(),
    };
    if sub.is_empty() && range.is_empty() {
        String::new()
    } else {
        format!("\0{sub}\0{range}")
    }
}

fn quantize_half_seconds(duration: f64) -> Option<i64> {
    if !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    Some((duration * 2.0).round() as i64)
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn stream_file_sha256(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

fn compute_hashes_bounded(paths: &[String], concurrency: usize) -> HashMap<String, Option<String>> {
    let workers = concurrency.clamp(1, 8).min(paths.len().max(1));
    if paths.is_empty() {
        return HashMap::new();
    }
    if workers == 1 || paths.len() == 1 {
        return paths
            .iter()
            .map(|p| (p.clone(), stream_file_sha256(Path::new(p)).ok()))
            .collect();
    }

    let chunk_size = paths.len().div_ceil(workers);
    thread::scope(|scope| {
        let handles: Vec<_> = paths
            .chunks(chunk_size)
            .map(|slice| {
                scope.spawn(move || {
                    slice
                        .iter()
                        .map(|p| (p.clone(), stream_file_sha256(Path::new(p)).ok()))
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        let mut merged = HashMap::with_capacity(paths.len());
        for handle in handles {
            if let Ok(items) = handle.join() {
                for (path, hash) in items {
                    merged.insert(path, hash);
                }
            }
        }
        merged
    })
}

fn sort_candidates(items: &mut [DuplicateCandidate]) {
    // A rescan can return a drive letter or separator spelled differently from
    // an imported row. Sort the physical path, so refreshing tags cannot move
    // a file to another page in the duplicate inspector.
    items.sort_by_cached_key(|item| {
        (
            canonical_physical_path_key(&item.file_path),
            item.id.clone(),
        )
    });
}

fn canonical_physical_path_key(file_path: &str) -> String {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    normalize_portable_library_path(trimmed).to_lowercase()
}

fn filter_same_file_distinct_subtracks(items: Vec<DuplicateCandidate>) -> Vec<DuplicateCandidate> {
    let mut segments_by_file: HashMap<String, HashSet<String>> = HashMap::new();
    for item in &items {
        let file_key = canonical_physical_path_key(&item.file_path);
        if file_key.is_empty() {
            continue;
        }
        let seg = cue_segment_key(item.sub_track.as_deref(), item.cue_range);
        segments_by_file.entry(file_key).or_default().insert(seg);
    }
    let multi_subtrack_files: HashSet<String> = segments_by_file
        .into_iter()
        .filter_map(|(file_key, segs)| (segs.len() > 1).then_some(file_key))
        .collect();
    if multi_subtrack_files.is_empty() {
        return items;
    }
    items
        .into_iter()
        .filter(|item| {
            let file_key = canonical_physical_path_key(&item.file_path);
            file_key.is_empty() || !multi_subtrack_files.contains(&file_key)
        })
        .collect()
}

fn flush_groups(
    buckets: BTreeMap<String, Vec<DuplicateCandidate>>,
    kind: DuplicateEvidenceKind,
    confidence: DuplicateConfidence,
    assigned: &mut HashSet<String>,
    groups: &mut Vec<DuplicateGroup>,
) {
    for (key, items) in buckets {
        let mut items = filter_same_file_distinct_subtracks(items);
        if items.len() < 2 {
            continue;
        }
        sort_candidates(&mut items);
        for item in &items {
            assigned.insert(item.id.clone());
        }
        groups.push(DuplicateGroup {
            key,
            kind,
            confidence,
            items,
        });
    }
}

pub fn create_duplicate_action_plans(groups: &[DuplicateGroup]) -> Vec<DuplicateActionPlan> {
    groups
        .iter()
        .cloned()
        .map(|group| {
            let action = match group.kind {
                DuplicateEvidenceKind::Path | DuplicateEvidenceKind::ContentHash => {
                    DuplicatePlanAction::Exclude
                }
                DuplicateEvidenceKind::AudioFingerprint => DuplicatePlanAction::MergeSuggestion,
                DuplicateEvidenceKind::MetadataCandidate | DuplicateEvidenceKind::LogicalTrack => {
                    DuplicatePlanAction::Mark
                }
            };
            DuplicateActionPlan {
                action,
                group,
                keep_id: None,
                affected_ids: Vec::new(),
                requires_confirmation: true,
                destructive: false,
            }
        })
        .collect()
}

pub fn detect_duplicates(
    candidates: &[DuplicateCandidate],
    options: DuplicateDetectionOptions,
) -> DuplicateDetectionResult {
    let mut assigned = HashSet::<String>::new();
    let mut groups = Vec::<DuplicateGroup>::new();
    let mut content_hash_unavailable_ids = Vec::<String>::new();

    // Pass 1: exact normalized path (+ segment/CUE range).
    let mut pass1: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();
    for c in candidates {
        let trimmed = c.file_path.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = format!(
            "path:{}{}",
            normalize_portable_library_path(trimmed),
            cue_segment_key(c.sub_track.as_deref(), c.cue_range)
        );
        pass1.entry(key).or_default().push(c.clone());
    }
    flush_groups(
        pass1,
        DuplicateEvidenceKind::Path,
        DuplicateConfidence::Exact,
        &mut assigned,
        &mut groups,
    );

    // Pass 2: contentHash (streaming SHA-256 ONLY for colliding size > 0 files).
    let mut size_buckets: HashMap<(u64, String), Vec<&DuplicateCandidate>> = HashMap::new();
    for c in candidates {
        if assigned.contains(&c.id) || c.size == 0 || c.file_path.trim().is_empty() {
            continue;
        }
        let seg = cue_segment_key(c.sub_track.as_deref(), c.cue_range);
        size_buckets.entry((c.size, seg)).or_default().push(c);
    }

    let mut to_hash_paths = Vec::<String>::new();
    let mut seen_paths = HashSet::<String>::new();
    let mut colliding_candidates = Vec::<(&DuplicateCandidate, String)>::new();
    for ((_, seg), bucket) in size_buckets {
        if bucket.len() < 2 {
            continue;
        }
        for c in bucket {
            let needs_hash = !c.content_hash.as_deref().is_some_and(is_valid_sha256_hex);
            if needs_hash && options.compute_missing_hashes {
                let norm = normalize_portable_library_path(&c.file_path);
                if seen_paths.insert(norm) {
                    to_hash_paths.push(c.file_path.clone());
                }
            }
            colliding_candidates.push((c, seg.clone()));
        }
    }

    let computed_hashes = if options.compute_missing_hashes {
        compute_hashes_bounded(&to_hash_paths, options.hash_concurrency)
    } else {
        HashMap::new()
    };

    let mut pass2: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();
    for (c, seg) in colliding_candidates {
        let resolved_hash = c
            .content_hash
            .as_deref()
            .filter(|h| is_valid_sha256_hex(h))
            .map(|h| h.to_ascii_lowercase())
            .or_else(|| {
                computed_hashes
                    .get(&c.file_path)
                    .and_then(|opt| opt.clone())
            });
        match resolved_hash {
            Some(hash) => {
                let key = format!("hash:{hash}{seg}");
                pass2.entry(key).or_default().push(c.clone());
            }
            None => {
                content_hash_unavailable_ids.push(c.id.clone());
            }
        }
    }
    content_hash_unavailable_ids.sort();
    flush_groups(
        pass2,
        DuplicateEvidenceKind::ContentHash,
        DuplicateConfidence::Exact,
        &mut assigned,
        &mut groups,
    );

    // Pass 3: verified acoustic fingerprint only.
    let mut pass3: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();
    for c in candidates {
        if assigned.contains(&c.id) {
            continue;
        }
        if let Some(fp) = &c.audio_fingerprint
            && fp.evidence == Some(AcousticFingerprintEvidence::VerifiedAcoustic)
            && !fp.algorithm.trim().is_empty()
            && !fp.value.trim().is_empty()
        {
            let key = format!(
                "acoustic:{}:{}",
                fp.algorithm.trim().to_ascii_lowercase(),
                fp.value.trim()
            );
            pass3.entry(key).or_default().push(c.clone());
        }
    }
    flush_groups(
        pass3,
        DuplicateEvidenceKind::AudioFingerprint,
        DuplicateConfidence::Probable,
        &mut assigned,
        &mut groups,
    );

    // Pass 4: unverified fingerprint OR technical metadata signature (0.5s quantized + size + rate + bitrate + format).
    let mut pass4_fp: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();
    for c in candidates {
        if assigned.contains(&c.id) {
            continue;
        }
        if let Some(fp) = &c.audio_fingerprint
            && fp.evidence != Some(AcousticFingerprintEvidence::VerifiedAcoustic)
            && !fp.algorithm.trim().is_empty()
            && !fp.value.trim().is_empty()
        {
            let key = format!(
                "meta-fp:{}:{}",
                fp.algorithm.trim().to_ascii_lowercase(),
                fp.value.trim()
            );
            pass4_fp.entry(key).or_default().push(c.clone());
        }
    }
    flush_groups(
        pass4_fp,
        DuplicateEvidenceKind::MetadataCandidate,
        DuplicateConfidence::Possible,
        &mut assigned,
        &mut groups,
    );

    let mut pass4_tech: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();
    for c in candidates {
        if assigned.contains(&c.id) || c.size == 0 {
            continue;
        }
        let Some(half_sec) = quantize_half_seconds(c.duration) else {
            continue;
        };
        let fmt = c
            .format
            .as_deref()
            .map(normalize_logical_field)
            .unwrap_or_default();
        if fmt.is_empty() && c.sample_rate.is_none() && c.bitrate.is_none() {
            continue;
        }
        let seg = cue_segment_key(c.sub_track.as_deref(), c.cue_range);
        let key = format!(
            "meta-tech:{}:{}:{}:{}:{}{}",
            half_sec,
            c.size,
            c.sample_rate.unwrap_or(0),
            c.bitrate.unwrap_or(0),
            fmt,
            seg
        );
        pass4_tech.entry(key).or_default().push(c.clone());
    }
    flush_groups(
        pass4_tech,
        DuplicateEvidenceKind::MetadataCandidate,
        DuplicateConfidence::Possible,
        &mut assigned,
        &mut groups,
    );

    // Pass 5: logical track identity ([normTitle, normArtist, normAlbum, 0.5s quantized duration]).
    let mut pass5: BTreeMap<String, Vec<DuplicateCandidate>> = BTreeMap::new();
    for c in candidates {
        if assigned.contains(&c.id) {
            continue;
        }
        let title = normalize_logical_field(&c.title);
        let artist = normalize_logical_field(&c.artist);
        if title.is_empty() || artist.is_empty() {
            continue;
        }
        let Some(half_sec) = quantize_half_seconds(c.duration) else {
            continue;
        };
        let album = normalize_logical_field(&c.album);
        let key = format!("logical:{title}\0{artist}\0{album}\0{half_sec}");
        pass5.entry(key).or_default().push(c.clone());
    }
    flush_groups(
        pass5,
        DuplicateEvidenceKind::LogicalTrack,
        DuplicateConfidence::Possible,
        &mut assigned,
        &mut groups,
    );

    groups.sort_by(|left, right| {
        left.kind
            .cmp(&right.kind)
            .then_with(|| {
                let lp = left
                    .items
                    .first()
                    .map(|i| i.file_path.as_str())
                    .unwrap_or("");
                let rp = right
                    .items
                    .first()
                    .map(|i| i.file_path.as_str())
                    .unwrap_or("");
                lp.cmp(rp)
            })
            .then_with(|| left.key.cmp(&right.key))
    });

    let suggestions = create_duplicate_action_plans(&groups);
    DuplicateDetectionResult {
        groups,
        suggestions,
        content_hash_unavailable_ids,
    }
}

#[cfg(test)]
mod member_order_tests {
    use super::*;
    #[test]
    fn refreshed_windows_path_stays_in_its_filename_position() {
        let candidate = |id: &str, path: &str| {
            serde_json::from_value::<DuplicateCandidate>(serde_json::json!({
            "id":id,"filePath":path,"title":id,"artist":"A","album":"B","duration":1.0,"size":16044
        })).unwrap()
        };
        let mut rows = vec![
            candidate("2", r"D:\Music\Review-002.wav"),
            candidate("0", r"d:/Music\Review-000.wav"),
            candidate("1", r"D:\Music\Review-001.wav"),
        ];
        sort_candidates(&mut rows);
        assert_eq!(
            rows.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["0", "1", "2"]
        );
    }
}
