//! Artist pictures and biographies from the store's own artist page, read only by the store
//! artist ID a confirmed identity already carries. Nothing is looked up by name. A page
//! without its own artist picture contributes no picture: the store's album-cover stand-in
//! is never taken for a photo of the artist.
//!
//! The facts carry the same shape as the ones the metadata owner stores: an artwork fact names
//! the identity reference it belongs to, and every fact carries the read receipt
//! [`CONTEXT`] so a change of format retires older facts instead of misreading them.
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const PROVIDER: &str = super::apple::PROVIDER;
/// Read receipt stamped on every fact written here.
pub const CONTEXT: &str = "apple-artist-page-v1";
/// Longest biography kept; the profile editor accepts no more either.
pub const BIO_LIMIT: usize = 20_000;

/// What one store artist page says about the artist itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleArtistPage {
    /// The canonical page the facts were read from.
    pub url: String,
    /// Language family of the biography (`zh-Hans`, `zh-Hant`, `en`, `ja`, `ko`, `und`).
    pub language: String,
    /// The artist's own picture, already sized.
    pub photo: Option<String>,
    pub bio: Option<String>,
    pub retrieved_at: i64,
}

const ARTIST_REFS: &str = "SELECT r.value,r.target_id FROM metadata_identity_refs r
    WHERE r.provider='apple' AND r.kind='artist' AND r.id_type='native'
      AND EXISTS(SELECT 1 FROM metadata_identity_links l
                 WHERE l.target_id=r.target_id AND l.kind='artist' AND l.state='confirmed')
    ORDER BY r.value";

/// Store artist IDs carried by confirmed artist identities.
pub fn artist_ids(db: &TwilightDb) -> DbResult<Vec<String>> {
    db.read(|c| {
        let mut st = c.prepare_cached(ARTIST_REFS)?;
        let ids = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<BTreeSet<_>, _>>()?;
        Ok(ids.into_iter().collect())
    })
}

fn attribution(id: &str, page: &AppleArtistPage) -> Value {
    json!({
        "provider": PROVIDER,
        "externalId": id,
        "url": page.url,
        "revision": "",
        "attribution": "Apple Music",
        "license": "",
        "licenseUrl": "",
        "retrievedAt": page.retrieved_at,
    })
}
fn usage() -> Value {
    json!({"display": true, "cache": true, "crossSource": true, "export": false})
}
/// `(field, language, payload)` rows for one page.
fn facts(id: &str, page: &AppleArtistPage) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    if let Some(photo) = page.photo.as_deref().filter(|s| s.starts_with("https://")) {
        let v = json!({
            "field": "artwork",
            "scope": "artist",
            "resource": photo,
            "targetId": id,
            "targetRef": {"provider": PROVIDER, "kind": "artist", "idType": "native", "value": id},
            "providerContext": CONTEXT,
            "usage": usage(),
            "attribution": attribution(id, page),
        });
        out.push(("artwork", "artist".to_owned(), v.to_string()));
    }
    if let Some(bio) = page.bio.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let bio: String = bio.chars().take(BIO_LIMIT).collect();
        let language = if page.language.is_empty() {
            "und"
        } else {
            &page.language
        };
        let v = json!({
            "field": "introduction",
            "value": bio,
            "language": language,
            "sourceProvider": PROVIDER,
            "providerContext": CONTEXT,
            "usage": usage(),
            "attribution": attribution(id, page),
        });
        out.push(("introduction", language.to_owned(), v.to_string()));
    }
    out
}

fn sync(tx: &Transaction<'_>, id: &str, target: &str, page: &AppleArtistPage) -> DbResult<bool> {
    let wanted: BTreeMap<(String, String), String> = facts(id, page)
        .into_iter()
        .map(|(f, l, p)| ((f.to_owned(), l), p))
        .collect();
    let mut st = tx.prepare_cached(
        "SELECT field,language,payload FROM metadata_facts
         WHERE target_id=? AND provider=? AND json_extract(payload,'$.providerContext')=?",
    )?;
    let have: BTreeMap<(String, String), String> = st
        .query_map(params![target, PROVIDER, CONTEXT], |r| {
            Ok(((r.get(0)?, r.get(1)?), r.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    if have == wanted {
        return Ok(false);
    }
    for (field, language) in have.keys().filter(|k| !wanted.contains_key(*k)) {
        tx.execute(
            "DELETE FROM metadata_facts WHERE target_id=? AND provider=? AND field=? AND language=?",
            params![target, PROVIDER, field, language],
        )?;
    }
    for ((field, language), payload) in &wanted {
        if have.get(&(field.clone(), language.clone())) != Some(payload) {
            tx.execute(
                "INSERT OR REPLACE INTO metadata_facts VALUES(?,?,?,?,?)",
                params![target, PROVIDER, field, language, payload],
            )?;
        }
    }
    Ok(true)
}

/// Stores what each known page says for the identities carrying its artist ID, and drops
/// facts whose identity no longer carries the ID they were read for. An ID without a known
/// page keeps what it has. Returns how many identities changed plus facts dropped; zero means
/// nothing was written.
pub fn apply(
    db: &TwilightDb,
    pages: &BTreeMap<String, AppleArtistPage>,
    now: i64,
) -> DbResult<usize> {
    db.write(|tx| {
        let refs: Vec<(String, String)> = {
            let mut st = tx.prepare_cached(ARTIST_REFS)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut changed = 0;
        let mut done = BTreeSet::new();
        for (id, target) in &refs {
            let Some(page) = pages.get(id) else {
                continue;
            };
            // One store artist speaks for an identity: the first ID with a known page, so two
            // IDs on a merged identity do not overwrite each other on every pass.
            if done.insert(target.as_str()) && sync(tx, id, target, page)? {
                changed += 1;
            }
        }
        changed += tx.execute(
            "DELETE FROM metadata_facts WHERE provider=?1
               AND json_extract(payload,'$.providerContext')=?2
               AND NOT EXISTS(SELECT 1 FROM metadata_identity_refs r
                 WHERE r.provider=?1 AND r.kind='artist' AND r.id_type='native'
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
