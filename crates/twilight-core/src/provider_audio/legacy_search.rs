//! Only the four historical search adapters issued this process-local scheme. A ticket
//! proves neither ownership nor authorization; rebuild from the occurrence's recording
//! identity and let the current pinned provider grant access. Never replay its URL or headers.
use super::{Binding, Record};
use serde_json::{Value, json};
use twilight_db::queue::QueueEntryView;
pub(super) enum Legacy {
    NotApplicable,
    Incomplete,
    Known(Record),
}
fn safe_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
fn owner(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "bili" => "com.twilightecho.provider.bilibili",
        "qq" => "com.twilightecho.provider.qqmusic",
        "kugou" => "com.twilightecho.provider.kugou",
        "ytm" => "com.twilightecho.provider.ytmusic",
        _ => return None,
    })
}
pub(super) fn inspect(entry: &QueueEntryView, raw: &str, quality: &str) -> Legacy {
    const TICKET: &str = "twilight-provider-media:";
    if !raw.contains(TICKET)
        || entry
            .track
            .as_ref()
            .is_some_and(|t| t.source == "local" && !t.portable_path.is_empty())
    {
        return Legacy::NotApplicable;
    }
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Legacy::NotApplicable;
    };
    let Some(ticket) = v["streamUrl"].as_str().and_then(|s| s.strip_prefix(TICKET)) else {
        return Legacy::NotApplicable;
    };
    // Other extensions keep their locator contract. Recognizing an opaque URL never grants
    // those providers the identity (and private read permissions) of an official package.
    let p = v["source"].as_str().unwrap_or_default();
    let Some(plugin) = owner(p) else {
        return Legacy::Incomplete;
    };
    if v.get("nativeProviderAudio").is_some()
        || v["playlistSourceSnapshot"] != true
        || uuid::Uuid::parse_str(ticket).is_err()
        || v["id"] != entry.track_id
        || v["filePath"] != entry.track_id
        || v["providerId"].as_str().is_some_and(|s| s != p)
        || v["pluginId"].as_str().is_some_and(|s| s != plugin)
    {
        return Legacy::Incomplete;
    }
    recording(entry, &v, p, plugin, quality)
}
// An Electron queue backed by its own imported SQLite document is a separate source of
// provenance. The original persistence strips non-local stream URLs before crash restore.
pub(super) fn electron(entry: &QueueEntryView, raw: &str, quality: &str) -> Legacy {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Legacy::NotApplicable;
    };
    let Some(p) = v["source"].as_str() else {
        return Legacy::NotApplicable;
    };
    let plugin = match p {
        "ncm" => "com.twilightecho.provider.ncm",
        "qishui" => "com.twilightecho.provider.qishui",
        "jellyfin" => "com.twilightecho.provider.jellyfin",
        "navidrome" => "com.twilightecho.provider.navidrome",
        x => match owner(x) {
            Some(s) => s,
            None => return Legacy::NotApplicable,
        },
    };
    if v["id"] != entry.track_id
        || v["pluginId"].as_str().is_some_and(|s| s != plugin)
        || v["providerId"].as_str().is_some_and(|s| s != p)
    {
        return Legacy::Incomplete;
    }
    recording(entry, &v, p, plugin, quality)
}
fn recording(entry: &QueueEntryView, v: &Value, p: &str, plugin: &str, quality: &str) -> Legacy {
    let Some(local) = entry
        .track_id
        .strip_prefix(p)
        .and_then(|s| s.strip_prefix(':'))
    else {
        return Legacy::Incomplete;
    };
    let valid = if p == "bili" {
        local.split_once(':').is_some_and(|(bv, cid)| {
            bv.starts_with("BV") && safe_key(bv) && cid.parse::<u64>().is_ok_and(|c| c > 0)
        })
    } else {
        safe_key(local)
    };
    if !valid
        || v["sourceTrackId"]
            .as_str()
            .is_some_and(|s| s != local && s != entry.track_id)
        || (p == "ytm" && v["ytmVideoId"].as_str().is_some_and(|s| s != local))
    {
        return Legacy::Incomplete;
    }
    let mut dto = json!({"id":entry.track_id,"source":p});
    let fields: &[&str] = match p {
        "qq" => &["providerMediaId", "media_mid", "mediaMid"],
        "kugou" => &["providerAlbumId", "providerAlbumAudioId"],
        _ => &[],
    };
    for &k in fields {
        if let Some(val) = v.get(k).filter(|v| !v.is_null()) {
            if !val.as_str().is_some_and(safe_key) && val.as_u64().is_none() {
                return Legacy::Incomplete;
            }
            dto[k] = val.clone();
        }
    }
    Legacy::Known(Record {
        binding: Binding {
            provider_id: p.into(),
            plugin_id: plugin.into(),
            from_history: false,
            quality: quality.into(),
            token: format!("restored:{}", json!([p, entry.entry_id, entry.track_id])),
        },
        dto,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: &str, source: &str) -> (QueueEntryView, Value) {
        (
            QueueEntryView {
                entry_id: "duplicate-slot-2".into(),
                position: 2,
                original_position: 7,
                track_id: id.into(),
                snapshot_json: None,
                track: None,
            },
            json!({"id":id,"source":source,"filePath":id,"playlistSourceSnapshot":true,"streamUrl":"twilight-provider-media:59497629-6bbc-4bf0-9593-82c581f37315","headers":{"Authorization":"excluded"},"cookies":"excluded","url":"https://not-used.example","providerSource":{"url":"not-used"}}),
        )
    }
    #[test]
    fn old_grant_is_not_authority_or_input() {
        for (source, id, plugin) in [
            ("bili", "bili:BV1xx411c7XZ:701", "bilibili"),
            ("qq", "qq:TESTQQMID", "qqmusic"),
            ("kugou", "kugou:ABCD012345", "kugou"),
            ("ytm", "ytm:offline1234", "ytmusic"),
        ] {
            let (q, v) = row(id, source);
            let Legacy::Known(r) = inspect(&q, &v.to_string(), "hires") else {
                panic!("missing old {source} recording")
            };
            assert_eq!(
                r.binding.plugin_id,
                format!("com.twilightecho.provider.{plugin}")
            );
            assert_eq!(r.binding.quality, "hires");
            assert_eq!(
                r.binding.token,
                format!("restored:{}", json!([source, "duplicate-slot-2", id]))
            );
            assert_eq!(r.dto, json!({"id":id,"source":source}));
            assert!(!r.binding.from_history);
        }
    }
    #[test]
    fn ambiguous_identity_and_other_extensions_do_not_get_an_official_binding() {
        let (q, mut v) = row("ytm:clip-one", "ytm");
        v["ytmVideoId"] = "clip-two".into();
        assert!(matches!(
            inspect(&q, &v.to_string(), "auto"),
            Legacy::Incomplete
        ));
        let (q, mut v) = row("bili:BV1xx411c7XZ:701", "bili");
        v["id"] = "bili:BV1xx411c7XZ:702".into();
        assert!(matches!(
            inspect(&q, &v.to_string(), "auto"),
            Legacy::Incomplete
        ));
        let (q, mut v) = row("custom:abc", "custom");
        assert!(matches!(
            inspect(&q, &v.to_string(), "auto"),
            Legacy::Incomplete
        ));
        v["streamUrl"] = "https://example.test/audio.wav".into();
        assert!(matches!(
            inspect(&q, &v.to_string(), "auto"),
            Legacy::NotApplicable
        ));
        let (q, mut v) = row("qq:TESTQQMID", "qq");
        v["streamUrl"] = "file:///D:/Music/local.wav".into();
        assert!(matches!(
            inspect(&q, &v.to_string(), "auto"),
            Legacy::NotApplicable
        ));
        let (q, mut v) = row("kugou:ABCD012345", "kugou");
        v["providerAlbumId"] = json!(913);
        v["providerAlbumAudioId"] = json!("a17");
        let Legacy::Known(r) = inspect(&q, &v.to_string(), "standard") else {
            panic!()
        };
        assert_eq!(r.dto["providerAlbumId"], 913);
        assert_eq!(r.dto["providerAlbumAudioId"], "a17");
    }
}
