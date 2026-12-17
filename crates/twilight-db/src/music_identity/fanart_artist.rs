//! Artist pictures from fanart.tv, read only by the MusicBrainz artist ID a confirmed identity
//! already carries. Nothing is looked up by name, and only the site's artist thumbnail is kept:
//! backgrounds, logos and banners are not photos of the artist.
//!
//! The artwork fact names the MusicBrainz reference it was read for and carries the read receipt
//! [`CONTEXT`], so a change of format retires older facts instead of misreading them. Its
//! attribution links back to the artist's page on fanart.tv, where its pictures come from.
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const PROVIDER: &str = "fanarttv";
/// Read receipt stamped on every fact written here.
pub const CONTEXT: &str = "fanarttv-artist-v1";

/// The artist's page on fanart.tv, where its pictures can be seen and new ones added.
pub fn artist_page(mbid: &str) -> String {
    format!("https://fanart.tv/artist/{mbid}")
}

/// What fanart.tv answered for one MusicBrainz artist.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanartArtist {
    /// The artist thumbnail the site's users like best; `None` when it has none.
    pub photo: Option<String>,
    pub retrieved_at: i64,
}

const ARTIST_REFS: &str = "SELECT r.value,r.target_id FROM metadata_identity_refs r
    WHERE r.provider='musicbrainz' AND r.kind='artist' AND r.id_type='mbid'
      AND EXISTS(SELECT 1 FROM metadata_identity_links l
                 WHERE l.target_id=r.target_id AND l.kind='artist' AND l.state='confirmed')
    ORDER BY r.value";
/// Identities that already show a picture from another source. NetEase's grey stand-in avatar
/// is not a picture.
const PICTURED: &str = "SELECT DISTINCT target_id FROM metadata_facts
    WHERE field='artwork' AND provider<>?1
      AND NOT (provider='platform.ncm'
               AND (json_extract(payload,'$.resource') LIKE '%/18686200114669622.jpg'
                    OR json_extract(payload,'$.resource') LIKE '%/5639395138885805.jpg'))";

/// MusicBrainz artist IDs of confirmed artist identities that have no picture from another
/// source, so only the pictures the library is missing are asked for.
pub fn artist_ids(db: &TwilightDb) -> DbResult<Vec<String>> {
    db.read(|c| {
        let pictured = c
            .prepare_cached(PICTURED)?
            .query_map([PROVIDER], |r| r.get::<_, String>(0))?
            .collect::<Result<BTreeSet<_>, _>>()?;
        let mut st = c.prepare_cached(ARTIST_REFS)?;
        let ids = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(|row| match row {
                Ok((_, target)) if pictured.contains(&target) => None,
                Ok((id, _)) => Some(Ok(id)),
                Err(e) => Some(Err(e)),
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        Ok(ids.into_iter().collect())
    })
}

fn fact(mbid: &str, artist: &FanartArtist) -> Option<String> {
    let photo = artist.photo.as_deref().filter(|s| s.starts_with("https://"))?;
    Some(
        json!({
            "field": "artwork",
            "scope": "artist",
            "resource": photo,
            "targetId": mbid,
            "targetRef": {"provider": "musicbrainz", "kind": "artist", "idType": "mbid", "value": mbid},
            "providerContext": CONTEXT,
            "usage": {"display": true, "cache": true, "crossSource": true, "export": false},
            "attribution": {
                "provider": PROVIDER,
                "externalId": mbid,
                "url": artist_page(mbid),
                "revision": "",
                "attribution": "fanart.tv",
                "license": "",
                "licenseUrl": "",
                "retrievedAt": artist.retrieved_at,
            },
        })
        .to_string(),
    )
}

fn sync(tx: &Transaction<'_>, mbid: &str, target: &str, artist: &FanartArtist) -> DbResult<bool> {
    let wanted = fact(mbid, artist);
    let have: Option<String> = tx
        .query_row(
            "SELECT payload FROM metadata_facts
             WHERE target_id=? AND provider=? AND field='artwork' AND language='artist'",
            params![target, PROVIDER],
            |r| r.get(0),
        )
        .optional()?;
    if have == wanted {
        return Ok(false);
    }
    match wanted {
        Some(payload) => tx.execute(
            "INSERT OR REPLACE INTO metadata_facts VALUES(?,?,'artwork','artist',?)",
            params![target, PROVIDER, payload],
        )?,
        None => tx.execute(
            "DELETE FROM metadata_facts WHERE target_id=? AND provider=? AND field='artwork'",
            params![target, PROVIDER],
        )?,
    };
    Ok(true)
}

/// Stores the picture fanart.tv has for each identity carrying the MusicBrainz ID it was read
/// for, and drops pictures whose identity no longer carries that ID. An ID without a known
/// answer keeps what it has. Returns how many identities changed plus pictures dropped; zero
/// means nothing was written.
pub fn apply(db: &TwilightDb, artists: &BTreeMap<String, FanartArtist>, now: i64) -> DbResult<usize> {
    db.write(|tx| {
        let refs: Vec<(String, String)> = {
            let mut st = tx.prepare_cached(ARTIST_REFS)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut known: BTreeMap<&str, Vec<(&str, &FanartArtist)>> = BTreeMap::new();
        for (id, target) in &refs {
            if let Some(artist) = artists.get(id) {
                known.entry(target).or_default().push((id, artist));
            }
        }
        let mut changed = 0;
        for (target, answers) in known {
            // A merged identity carrying several MusicBrainz artists shows the first one that
            // has a picture, so they do not trade places on every pass.
            let (id, artist) = answers
                .iter()
                .find(|(_, a)| a.photo.is_some())
                .unwrap_or(&answers[0]);
            if sync(tx, id, target, artist)? {
                changed += 1;
            }
        }
        changed += tx.execute(
            "DELETE FROM metadata_facts WHERE provider=?1
               AND json_extract(payload,'$.providerContext')=?2
               AND NOT EXISTS(SELECT 1 FROM metadata_identity_refs r
                 WHERE r.provider='musicbrainz' AND r.kind='artist' AND r.id_type='mbid'
                   AND r.target_id=metadata_facts.target_id
                   AND r.value=json_extract(metadata_facts.payload,'$.attribution.externalId')
                   AND EXISTS(SELECT 1 FROM metadata_identity_links l WHERE l.target_id=r.target_id
                              AND l.kind='artist' AND l.state='confirmed'))",
            params![PROVIDER, CONTEXT],
        )?;
        if changed > 0 {
            // Open artist views and the artist wall read this scope to know they are stale.
            tx.execute(
                "UPDATE browse_revisions SET revision=revision+1,updated_at=?1 WHERE scope='metadata'",
                [now],
            )?;
        }
        Ok(changed)
    })
}
