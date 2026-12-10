//! An NCM song ID is a provider-native positive safe integer. A local library ID,
//! or the numeric ID of a different provider, does not identify an NCM song.
use serde_json::Value;
use twilight_db::{
    DbResult, TwilightDb, library::metadata_match, playlist_migration, queue::QueueEntryView,
};

const MAX_ID: u64 = (1 << 53) - 1; // JavaScript provider API: Number.isSafeInteger

pub(super) fn parse(id: &str) -> Option<u64> {
    let id = id.trim();
    let digits = id.strip_prefix("ncm:").unwrap_or(id);
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| (1..=MAX_ID).contains(n))
}

fn value(id: &Value) -> Option<u64> {
    id.as_u64()
        .filter(|n| (1..=MAX_ID).contains(n))
        .or_else(|| parse(id.as_str()?))
}

pub(super) fn matched(link: &Value) -> Option<u64> {
    if link["providerId"] == "ncm" && link["confidence"] == "high" {
        value(&link["trackId"])
    } else {
        None
    }
}

pub(super) fn streamed(snapshot: &Value, native_id: Option<&str>, track_id: &str) -> Option<u64> {
    value(&snapshot["ncmSongId"])
        .or_else(|| native_id.and_then(parse))
        .or_else(|| value(&snapshot["sourceTrackId"]))
        .or_else(|| parse(track_id))
}

pub(super) fn listening(
    db: &TwilightDb,
    entry: &QueueEntryView,
    snapshot: &Value,
) -> DbResult<Option<u64>> {
    let row = entry.track.as_ref();
    let source = match row {
        Some(row) => {
            if snapshot["source"]
                .as_str()
                .map(str::trim)
                .is_some_and(|source| {
                    !source.is_empty() && !row.source.eq_ignore_ascii_case(source)
                })
            {
                // An old snapshot and its same-ID library row identify different providers.
                return Ok(None);
            }
            row.source.to_ascii_lowercase()
        }
        None => playlist_migration::track_source(&entry.track_id, snapshot),
    };
    let native_id = row.and_then(|t| t.source_track_id.as_deref());
    Ok(match source.as_str() {
        "ncm" => streamed(snapshot, native_id, &entry.track_id),
        "local" => {
            // The scanner places a file's embedded NCM ID in source_track_id.
            let direct = value(&snapshot["ncmSongId"]).or_else(|| native_id.and_then(parse));
            if direct.is_some() {
                direct
            } else if let Some(row) = row {
                // Queue snapshots predate rematches/clears. For catalog tracks, only
                // the current stored match is authoritative (including its absence).
                metadata_match::stored_match(db, &row.id)?
                    .as_ref()
                    .and_then(matched)
            } else {
                matched(&snapshot["metadataMatch"])
            }
        }
        _ => None,
    })
}
