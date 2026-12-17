//! Store identities that Apple's music store writes into the MP4 files it sells or downloads
//! (`cnID` song, `plID` album, `atID` primary artist). Each confirmation rests on an exact
//! store ID that is read from the file. Titles and names are never scored for similarity.
//!
//! * A recording, release or album project is confirmed when its tagged sources all carry
//!   one store ID.
//! * An artist credit needs an exact spelling proof as well. One proof is that the store
//!   artist's sole credits across the library use only this spelling (and the credit is
//!   either sole or the primary one). The other is that the store's song page lists exactly
//!   one artist under this spelling, or, when none has it, exactly one under the same name
//!   with or without an alias in brackets after it ("黒魔 (Chroma)" = "黒魔").
//! * Combined or split credits ("A feat. B" stored as one artist) stay unresolved rather
//!   than borrowing the primary artist's ID.
//!
//! The write path mirrors an automatic decision of the metadata owner, so the review UI,
//! history, detach and personal-data carry-over treat these links like any other.
use super::explicit::{self, Claim, Matcher, Verdict};
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub use super::explicit::norm;
pub const PROVIDER: &str = "apple";
pub const FILE_RULE: &str = "apple_file_native";
pub const CREDIT_RULE: &str = "apple_song_credits";
const MATCHER: &str = "apple-file-native-v1";
use explicit::{ACTIVE, SCOPE};

/// One artist credited on a store song page, in the order the store lists them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppleCredit {
    pub id: String,
    pub name: String,
}
/// Store song credits keyed by the file's song ID (`cnID`).
pub type AppleCredits = HashMap<String, Vec<AppleCredit>>;

/// A song page whose credits could prove an unresolved artist credit.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppleLookup {
    pub song_id: String,
    pub storefront: Option<String>,
}
pub type AppleScope = explicit::IdentityScope;
pub type AppleReport = explicit::IdentityReport;

/// Spellings that usually join several artists. Such a credit can still be proven by the
/// store's own credit list, but never by the primary-artist ID alone.
pub fn combined(name: &str) -> bool {
    let n = norm(name);
    [
        "feat.", " feat ", " ft.", " ft ", "featuring", " x ", "×", "&", "/", "、", ",", "，",
        " vs", " with ", "(cv", "（cv", ";", "；", " + ",
    ]
    .iter()
    .any(|m| n.find(m).is_some_and(|p| p > 0 && p + m.len() < n.len()))
}
fn store_id(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|s| {
            !s.is_empty()
                && !s.starts_with('0')
                && s.len() <= 16
                && s.bytes().all(|b| b.is_ascii_digit())
        })
        .map(str::to_owned)
}

struct Tagged {
    provider: String,
    rec: String,
    song: String,
    album: String,
    artist: Option<String>,
    storefront: Option<String>,
    artists: Vec<Value>,
}
impl Tagged {
    fn name(&self, i: usize) -> &str {
        self.artists
            .get(i)
            .and_then(|a| a["name"].as_str())
            .unwrap_or("")
            .trim()
    }
}
struct Entry {
    kind: CatalogKind,
    title: String,
    sources: Vec<String>,
}
struct Library {
    tagged: BTreeMap<String, Tagged>,
    entries: BTreeMap<String, Entry>,
    /// Store artist ID → normalized spellings of its uncombined sole credits.
    bound: HashMap<String, BTreeSet<String>>,
}
fn load(c: &Connection, scope: AppleScope) -> DbResult<Library> {
    let mut lib = Library {
        tagged: BTreeMap::new(),
        entries: BTreeMap::new(),
        bound: HashMap::new(),
    };
    if explicit::closed(c, scope)? {
        return Ok(lib);
    }
    // Every tagged file counts towards spelling proofs; only entries in scope are settled.
    let mut st = c.prepare(&format!("SELECT b.entity_id,e.kind,e.title,s.id,s.provider,coalesce(s.recording_id,''),s.payload,({SCOPE}) FROM catalog_sources s JOIN catalog_native_entity_sources b ON b.source_id=s.id JOIN catalog_entities e ON e.id=b.entity_id WHERE e.identity='source' AND json_type(s.payload,'$.identityTags.apple')='object' AND {ACTIVE} ORDER BY b.entity_id,s.id"))?;
    let mut rows = st.query(params![scope.new_imports, scope.history])?;
    let mut invalid = BTreeSet::new();
    while let Some(r) = rows.next()? {
        let sid: String = r.get(3)?;
        if invalid.contains(&sid) {
            continue;
        }
        if !lib.tagged.contains_key(&sid) {
            let t: Value = serde_json::from_str(&r.get::<_, String>(6)?)?;
            let a = &t["identityTags"]["apple"];
            let (Some(song), Some(album)) =
                (store_id(&a["recordingId"]), store_id(&a["releaseId"]))
            else {
                invalid.insert(sid);
                continue;
            };
            let artists = explicit::credited(&t);
            lib.tagged.insert(
                sid.clone(),
                Tagged {
                    provider: r.get(4)?,
                    rec: r.get(5)?,
                    song,
                    album,
                    artist: store_id(&a["artistId"]),
                    storefront: store_id(&a["storefrontId"]),
                    artists,
                },
            );
        }
        if !r.get::<_, bool>(7)? {
            continue;
        }
        let kind = CatalogKind::parse(&r.get::<_, String>(1)?)?;
        lib.entries
            .entry(r.get(0)?)
            .or_insert(Entry {
                kind,
                title: r.get(2)?,
                sources: vec![],
            })
            .sources
            .push(sid);
    }
    for t in lib.tagged.values() {
        if let (Some(at), [_]) = (&t.artist, t.artists.as_slice()) {
            let name = t.name(0);
            if !name.is_empty() && !combined(name) {
                lib.bound.entry(at.clone()).or_default().insert(norm(name));
            }
        }
    }
    Ok(lib)
}

struct Proof {
    value: String,
    name: String,
    sources: BTreeSet<String>,
    matches: BTreeSet<&'static str>,
    pages: BTreeSet<String>,
}
enum Outcome {
    Proven(Proof),
    Conflict,
    Unproven(BTreeSet<AppleLookup>),
}
struct Found<'a> {
    title: &'a str,
    ids: BTreeMap<String, Proof>,
}
impl Found<'_> {
    fn add(&mut self, value: &str, sid: &str, tag: &'static str, credit: Option<(&str, String)>) {
        let title = self.title;
        let p = self.ids.entry(value.to_owned()).or_insert_with(|| Proof {
            value: value.to_owned(),
            name: title.to_owned(),
            sources: BTreeSet::new(),
            matches: BTreeSet::new(),
            pages: BTreeSet::new(),
        });
        p.sources.insert(sid.to_owned());
        p.matches.insert(tag);
        if let Some((name, page)) = credit {
            p.name = name.to_owned();
            p.pages.insert(page);
        }
    }
}
fn prove(
    c: &Connection,
    id: &str,
    e: &Entry,
    lib: &Library,
    credits: &AppleCredits,
) -> DbResult<Outcome> {
    let mut found = Found {
        title: &e.title,
        ids: BTreeMap::new(),
    };
    let mut lookups = BTreeSet::new();
    for sid in &e.sources {
        let t = &lib.tagged[sid];
        match e.kind {
            CatalogKind::Recording => found.add(&t.song, sid, "apple_file_song_id", None),
            CatalogKind::Release | CatalogKind::AlbumProject => {
                found.add(&t.album, sid, "apple_file_album_id", None)
            }
            CatalogKind::Artist => {
                let Some(at) = &t.artist else { continue };
                for i in input::artist_indexes(c, id, &t.provider, &t.rec, &t.artists)? {
                    let name = t.name(i);
                    if name.is_empty() {
                        continue;
                    }
                    let key = norm(name);
                    let mut proven = false;
                    // A file names only its primary artist. Accept it for the first credit
                    // when every sole credit of that store artist uses this exact spelling.
                    if i == 0
                        && (t.artists.len() > 1 || !combined(name))
                        && lib
                            .bound
                            .get(at)
                            .is_some_and(|b| b.len() == 1 && b.contains(&key))
                    {
                        found.add(at, sid, "apple_file_artist_id", None);
                        proven = true;
                    }
                    match credits.get(&t.song) {
                        // The page must describe this file's song, whose primary is `atID`.
                        Some(list) if list.first().is_some_and(|c| &c.id == at) => {
                            let mut how = "apple_song_credit";
                            let mut hits: BTreeMap<&str, &str> = list
                                .iter()
                                .filter(|c| norm(&c.name) == key)
                                .map(|c| (c.id.as_str(), c.name.as_str()))
                                .collect();
                            if hits.is_empty() {
                                how = "apple_song_credit_alias";
                                hits = list
                                    .iter()
                                    .filter(|c| explicit::alike(&c.name, name))
                                    .map(|c| (c.id.as_str(), c.name.as_str()))
                                    .collect();
                            }
                            if hits.len() == 1 {
                                let (credit, spelled) = hits.into_iter().next().unwrap();
                                let page = song_page(&AppleLookup {
                                    song_id: t.song.clone(),
                                    storefront: t.storefront.clone(),
                                });
                                found.add(credit, sid, how, Some((spelled, page)));
                            }
                        }
                        Some(_) => {}
                        None if !proven => {
                            lookups.insert(AppleLookup {
                                song_id: t.song.clone(),
                                storefront: t.storefront.clone(),
                            });
                        }
                        None => {}
                    }
                }
            }
        }
    }
    Ok(match found.ids.len() {
        0 => Outcome::Unproven(lookups),
        1 => Outcome::Proven(found.ids.into_values().next().unwrap()),
        _ => Outcome::Conflict,
    })
}

fn storefront(id: Option<&str>) -> &'static str {
    match id {
        Some("143465") | None => "cn",
        Some("143462") => "jp",
        Some("143466") => "kr",
        Some("143470") => "tw",
        Some("143463") => "hk",
        Some("143464") => "sg",
        Some("143444") => "gb",
        _ => "us",
    }
}
/// The store page of one song, in the storefront that sold the file.
pub fn song_page(lookup: &AppleLookup) -> String {
    format!(
        "https://music.apple.com/{}/song/{}",
        storefront(lookup.storefront.as_deref()),
        lookup.song_id
    )
}

/// Song pages whose credits could prove still-unresolved artist credits.
pub fn pending_lookups(
    db: &TwilightDb,
    scope: AppleScope,
    credits: &AppleCredits,
    limit: usize,
) -> DbResult<Vec<AppleLookup>> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let lib = load(&tx, scope)?;
        let mut out = BTreeSet::new();
        for (id, e) in &lib.entries {
            if e.kind != CatalogKind::Artist || explicit::wanted(&tx, id, e.kind, PROVIDER)? != Some(true) {
                continue;
            }
            if let Outcome::Unproven(l) = prove(&tx, id, e, &lib, credits)? {
                out.extend(l);
            }
        }
        tx.commit()?;
        Ok(out.into_iter().take(limit).collect())
    })
}


struct Apple<'a> {
    scope: AppleScope,
    credits: &'a AppleCredits,
    lib: Library,
}
impl Matcher for Apple<'_> {
    const PROVIDER: &'static str = PROVIDER;
    fn entries(&mut self, tx: &Transaction<'_>) -> DbResult<Vec<(String, CatalogKind)>> {
        self.lib = load(tx, self.scope)?;
        Ok(self.lib.entries.iter().map(|(id, e)| (id.clone(), e.kind)).collect())
    }
    fn prove(&mut self, tx: &Transaction<'_>, id: &str, _: CatalogKind) -> DbResult<Verdict> {
        let Some(e) = self.lib.entries.get(id) else {
            return Ok(Verdict::Unproven);
        };
        Ok(match prove(tx, id, e, &self.lib, self.credits)? {
            Outcome::Proven(p) => Verdict::Proven(claim(e.kind, p)),
            Outcome::Conflict => Verdict::Conflict,
            Outcome::Unproven(_) => Verdict::Unproven,
        })
    }
}
fn claim(kind: CatalogKind, p: Proof) -> Claim {
    let rule = if p.matches.contains("apple_song_credit")
        || p.matches.contains("apple_song_credit_alias")
    {
        CREDIT_RULE
    } else {
        FILE_RULE
    };
    let atoms = match kind {
        CatalogKind::Recording => json!(["cnID"]),
        CatalogKind::Artist if rule == FILE_RULE => json!(["atID"]),
        CatalogKind::Artist => json!(["cnID", "atID"]),
        _ => json!(["plID"]),
    };
    let pages: Vec<&String> = p.pages.iter().take(8).collect();
    Claim {
        provider: PROVIDER,
        id_type: "native",
        provenance: json!({"file":"mp4","atoms":atoms,"songPages":pages}),
        value: p.value,
        name: p.name,
        summary: "Apple Music",
        origin: "explicit_id",
        rule,
        matcher: MATCHER,
        matches: p.matches,
        sources: p.sources,
    }
}

/// Confirms every entry whose tagged files prove one store identity.
pub fn confirm(
    db: &TwilightDb,
    scope: AppleScope,
    credits: &AppleCredits,
    now: i64,
) -> DbResult<AppleReport> {
    let mut m = Apple {
        scope,
        credits,
        lib: Library {
            tagged: BTreeMap::new(),
            entries: BTreeMap::new(),
            bound: HashMap::new(),
        },
    };
    explicit::confirm(db, &mut m, now)
}
