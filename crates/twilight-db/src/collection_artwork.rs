//! Join through a card's current tracks, never by an album or artist name alone.
use super::*;
use crate::{collection_view::Kind, personal_artwork::Bitmap};

pub enum Picture {
    Personal(Bitmap),
    Hidden,
    Provider(String),
}

/// NetEase serves one grey avatar to artists without a photo; older libraries also
/// cached one generic portrait across many IDs. Neither shows a real person.
pub fn ncm_default_portrait(url: &str) -> bool {
    url.ends_with("/18686200114669622.jpg") || url.ends_with("/5639395138885805.jpg")
}

/// The artist page shows the first stored photo; skip the same NetEase placeholder the
/// card grid does. Its NetEase ID may come from MusicBrainz URL relations, not a ref.
pub fn platform_portrait_shown(provider: &str, url: &str) -> bool {
    !(provider == "platform.ncm" && ncm_default_portrait(url))
}

const ALBUMS: &str = "SELECT DISTINCT t.album_key AS card, s.release_id AS entity
    FROM tracks t JOIN catalog_sources s ON s.track_id=t.id AND s.provider=t.source
    JOIN catalog_memberships m ON m.source_id=s.id AND m.owner='local'
    WHERE t.source='local' AND s.availability='indexed' AND s.release_id IS NOT NULL";
const ARTISTS: &str = "SELECT DISTINCT c.artist_key AS card, a.artist_id AS entity
    FROM track_artist_credits c JOIN tracks t ON t.id=c.track_id
    JOIN catalog_sources s ON s.track_id=t.id AND s.provider=t.source
    JOIN catalog_memberships m ON m.source_id=s.id AND m.owner='local'
    JOIN catalog_source_artists a ON a.source_id=s.id
    JOIN catalog_entities e ON e.id=a.artist_id AND e.kind='artist' AND e.title=c.artist_name COLLATE NOCASE
    WHERE t.source='local' AND s.availability='indexed'";

impl Browser {
    pub fn collection_artwork(&self, kind: Kind) -> DbResult<(Token, BTreeMap<String, Picture>)> {
        let (members, scope) = match kind {
            Kind::Albums => (ALBUMS, "release"),
            Kind::Artists => (ARTISTS, "artist"),
        };
        // A collection can contain several source entities. An ambiguous identity
        // may still have its own local jacket, but must not borrow a provider photo.
        let sql = format!("WITH members AS ({members}), cards AS (
            SELECT m.card, min(l.target_id) AS target, min(o.entity_id) AS personal,
                   min(p.provider) AS preferred
            FROM members m LEFT JOIN metadata_identity_links l
              ON l.entity_id=m.entity AND l.kind=?1 AND l.state='confirmed'
            LEFT JOIN metadata_artwork_overrides o ON o.entity_id=m.entity
            LEFT JOIN metadata_source_preferences p ON p.entity_id=m.entity
            GROUP BY m.card HAVING count(o.entity_id)=1 OR
                (count(o.entity_id)=0 AND count(DISTINCT l.target_id)=1)
        ) SELECT c.card,o.payload,f.provider,f.payload
          FROM cards c LEFT JOIN metadata_artwork_overrides o ON o.entity_id=c.personal
          LEFT JOIN metadata_facts f ON c.personal IS NULL AND f.target_id=c.target AND f.field='artwork'
          WHERE o.payload IS NOT NULL OR (f.payload IS NOT NULL AND (EXISTS (
              SELECT 1 FROM metadata_identity_refs r
              WHERE r.provider=json_extract(f.payload,'$.targetRef.provider') AND r.kind=?1
                AND r.id_type=json_extract(f.payload,'$.targetRef.idType')
                AND r.value=json_extract(f.payload,'$.targetRef.value') AND r.target_id=c.target)
            -- Commons portraits name the MusicBrainz artist they were found for, not a ref.
            OR ?1='artist' AND f.provider='public-artwork'
              AND json_extract(f.payload,'$.targetRef') IS NULL AND EXISTS (
              SELECT 1 FROM metadata_identity_refs r
              WHERE r.provider='musicbrainz' AND r.kind='artist' AND r.id_type='mbid'
                AND r.value=json_extract(f.payload,'$.targetId') AND r.target_id=c.target)))
          ORDER BY c.card,coalesce(f.provider=c.preferred,0) DESC,
            CASE f.provider WHEN 'public-artwork' THEN 0 WHEN 'platform.ncm' THEN 2 ELSE 1 END,
            f.provider,f.language");
        self.context_snapshot(None, |conn, token, ctx| {
            let mut out = BTreeMap::new();
            let mut stmt = conn.prepare_cached(&sql)?;
            let mut rows = stmt.query([scope])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(0)?;
                if out.contains_key(&key) {
                    continue;
                }
                if let Some(raw) = row.get::<_, Option<String>>(1)? {
                    let Ok(v) = serde_json::from_str::<Value>(&raw) else { continue };
                    match v["mode"].as_str() {
                        Some("clear") => { out.insert(key, Picture::Hidden); }
                        Some("value") => {
                            if let Some(image) = v["dataUrl"].as_str().and_then(|s| Bitmap::from_data_url(s).ok()) {
                                out.insert(key, Picture::Personal(image));
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                let provider: String = row.get(2)?;
                let raw: String = row.get(3)?;
                let Ok(v) = serde_json::from_str::<Value>(&raw) else { continue };
                let id = provider.strip_prefix("platform.").unwrap_or(&provider);
                let usage = &v["usage"];
                if v["field"] == "artwork" && v["scope"] == scope
                    && (v["targetRef"]["kind"] == scope && v["targetRef"]["provider"] == id
                        || id == "public-artwork" && scope == "artist" && v["targetRef"].is_null()
                        // fanart.tv pictures name the MusicBrainz artist they were read for.
                        || id == crate::music_identity::fanart_artist::PROVIDER && scope == "artist"
                            && v["targetRef"]["kind"] == "artist" && v["targetRef"]["provider"] == "musicbrainz")
                    && usage["display"] == true && usage["cache"] == true && usage["crossSource"] == true
                    && usage.get("expiresAt").is_none_or(|t| t.as_i64().is_some_and(|e| e > token.as_of))
                    && metadata::context_matches(id, v["providerContext"].as_str(), ctx.providers.get(id).map(String::as_str))
                    && let Some(url) = v["resource"].as_str().filter(|s| s.starts_with("https://"))
                    // Older libraries cached the same generic portrait across many NCM IDs, and
                    // artists without a photo of their own get NetEase's grey default avatar.
                    && !(id == "ncm" && scope == "artist" && ncm_default_portrait(url))
                {
                    out.insert(key, Picture::Provider(url.to_owned()));
                }
            }
            Ok((token, out))
        })
    }
}
