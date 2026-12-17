//! NetEase artist IDs for artist identities that other evidence already confirmed. The ID is
//! read from the credits of the NetEase songs that are the library's own recordings, and is
//! never looked up by artist name.
//!
//! * A NetEase song stands for a recording when title and length agree. The songs come from the
//!   metadata owner's matches and from searches the NetEase pass makes for recordings the owner
//!   has no match for. Titles agree when they are equal once a featured-artist part such as
//!   "(feat. X)" is left out, lengths when they are within two seconds; an owner match that
//!   agreed on both is taken as it is.
//! * On those songs, every credited NetEase artist whose name, or one of the aliases NetEase
//!   lists for that same artist, is spelled like one of the identity's own credits or like the
//!   name of the MusicBrainz artist the identity is linked to (apart from width, case and
//!   spacing, and taking "Name (Alias)" as "Name"), votes. Exactly one NetEase artist may receive votes. The MusicBrainz name and
//!   the aliases cover artists the library credits in romaji or English while NetEase credits
//!   them in their own script.
//! * That artist needs two distinct recordings, or one recording whose owner match also agreed
//!   on the whole artist credit, or one recording whose NetEase song is on an album of the name
//!   the library has for it.
//! * A NetEase artist proposed for two identities proves neither, and neither does one that
//!   differs from a NetEase link the identity already reached through MusicBrainz.
//! * The ID only joins identities that are confirmed already; it never links an unresolved
//!   entry.
//!
//! The write path is the one the store and ISRC matchers use, so the review UI, history and
//! detach treat the reference like any other, and enrichment follows it to the artist page.
use super::explicit::{self, ACTIVE, Claim, Matcher, SCOPE, Verdict, bare, norm};
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unicode_normalization::UnicodeNormalization;

pub const PROVIDER: &str = "ncm";
pub const RULE: &str = "ncm_song_credits";
const MATCHER: &str = "ncm-song-credits-v2";
/// How far apart two lengths of the same recording may be.
const LENGTH_SLACK_MS: u64 = 2000;
/// Recordings of one identity the NetEase pass searches for; two prove it.
const SEARCHES_PER_IDENTITY: usize = 3;

/// One artist credited on a NetEase song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NcmCredit {
    pub id: String,
    pub name: String,
    /// Other names NetEase lists for this artist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
}
/// What NetEase says about one of its songs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NcmSong {
    pub credits: Vec<NcmCredit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
}
/// What the NetEase pass knows: songs keyed by song ID (a song NetEase no longer has has no
/// credits), and the songs its own search returned for each recording.
#[derive(Clone, Debug, Default)]
pub struct NcmKnown {
    pub songs: HashMap<String, NcmSong>,
    pub searched: HashMap<String, Vec<String>>,
}
/// A recording to search NetEase for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NcmQuery {
    pub recording: String,
    pub keywords: String,
}
pub type NcmScope = explicit::IdentityScope;
pub type NcmReport = explicit::IdentityReport;

/// A NetEase song or artist ID: digits without a leading zero, as its pages use them.
pub fn native_id(v: &str) -> bool {
    (1..=16).contains(&v.len()) && !v.starts_with('0') && v.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `rest` starts a featured-artist part: "feat.", "ft." or "featuring", then a name.
fn featuring(rest: &str) -> bool {
    ["feat.", "feat ", "ft.", "ft ", "featuring "]
        .iter()
        .any(|p| rest.starts_with(p))
}
/// A title folded like a name, without featured-artist parts, so "Song (feat. X)" and
/// "Song feat.X" are the title "Song".
pub fn title_key(title: &str) -> String {
    let s: String = title.nfkc().collect::<String>().to_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(c) = rest.chars().next() {
        let close = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            _ => None,
        };
        if let Some(close) = close
            && featuring(rest[1..].trim_start())
            && let Some(end) = rest.find(close)
        {
            rest = &rest[end + 1..];
            continue;
        }
        if c.is_whitespace() && featuring(rest.trim_start()) {
            break;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    let key = norm(&out);
    if key.is_empty() { norm(&s) } else { key }
}
/// An album name folded like a name, without the store's " - Single" and " - EP" suffixes.
fn album_key(album: &str) -> String {
    let key = norm(album);
    [" - single", " - ep"]
        .iter()
        .find_map(|s| key.strip_suffix(s))
        .map(str::to_owned)
        .unwrap_or(key)
}

/// Artist identities still without a NetEase reference, with what speaks for each.
#[derive(Default)]
struct Library {
    /// Confirmed artist entries in the automatic scope, and their identity.
    entries: BTreeMap<String, String>,
    targets: BTreeMap<String, Evidence>,
}
#[derive(Default)]
struct Evidence {
    /// Folded spellings of every entry confirmed to the identity, and of its MusicBrainz name.
    names: BTreeSet<String>,
    recordings: BTreeMap<String, Recording>,
    /// NetEase artists the identity's MusicBrainz link already led to.
    linked: BTreeSet<String>,
    /// Whether any source gave the identity a picture; those without are searched for first.
    pictured: bool,
}
#[derive(Default)]
struct Recording {
    /// NetEase songs the owner matched by title and length.
    songs: BTreeSet<String>,
    /// Whether one of those matches also agreed on the whole artist credit.
    full: bool,
    /// Sources carrying the recording, each credited to the identity.
    sources: BTreeSet<String>,
    titles: BTreeSet<String>,
    lengths: BTreeSet<u64>,
    albums: BTreeSet<String>,
    /// What to search NetEase for: a title and the identity's credit as the library spells it.
    keywords: Option<String>,
}
impl Recording {
    fn agrees(&self, song: &NcmSong) -> bool {
        song.title
            .as_deref()
            .is_some_and(|t| self.titles.contains(&title_key(t)))
            && song.duration_ms.is_some_and(|d| {
                self.lengths
                    .iter()
                    .any(|l| l.abs_diff(d) <= LENGTH_SLACK_MS)
            })
    }
}

const IN_SCOPE: &str = "SELECT l.entity_id,l.target_id FROM metadata_identity_links l
    JOIN catalog_entities e ON e.id=l.entity_id AND e.kind='artist'
    WHERE l.kind='artist' AND l.state='confirmed' AND l.target_id IS NOT NULL
      AND NOT EXISTS(SELECT 1 FROM metadata_identity_refs r
                     WHERE r.target_id=l.target_id AND r.provider='ncm' AND r.kind='artist')";
const NAMES: &str = "SELECT l.target_id,e.title FROM metadata_identity_links l
    JOIN catalog_entities e ON e.id=l.entity_id
    WHERE l.kind='artist' AND l.state='confirmed' AND l.target_id IS NOT NULL";
/// The name MusicBrainz gives the artist the identity links to, read through that link.
const MB_NAMES: &str = "SELECT f.target_id,CAST(json_extract(f.payload,'$.value') AS TEXT)
    FROM metadata_facts f WHERE f.provider='musicbrainz' AND f.field='name'
      AND json_extract(f.payload,'$.attribution.externalId') IN (SELECT r.value
        FROM metadata_identity_refs r
        WHERE r.target_id=f.target_id AND r.provider='musicbrainz' AND r.kind='artist')";
const PICTURED: &str = "SELECT DISTINCT target_id FROM metadata_facts WHERE field='artwork'";
const LINKED: &str =
    "SELECT target_id,CAST(json_extract(payload,'$.attribution.externalId') AS TEXT)
    FROM metadata_facts WHERE provider='platform.ncm' AND field IN ('artwork','introduction')";

fn load(tx: &Transaction<'_>, scope: NcmScope) -> DbResult<Library> {
    let mut lib = Library::default();
    let sql = format!("{IN_SCOPE} AND ({SCOPE})");
    let mut st = tx.prepare(&sql)?;
    let rows = st.query_map(params![scope.new_imports, scope.history], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (entity, target) = row?;
        lib.targets.entry(target.clone()).or_default();
        lib.entries.insert(entity, target);
    }
    if lib.targets.is_empty() {
        return Ok(lib);
    }
    let mut st = tx.prepare_cached(NAMES)?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (target, title) = row?;
        if let Some(e) = lib.targets.get_mut(&target) {
            e.names.insert(norm(&title));
            e.names.extend(bare(&title));
        }
    }
    let mut st = tx.prepare_cached(MB_NAMES)?;
    for row in st.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })? {
        let (target, Some(name)) = row? else {
            continue;
        };
        if let Some(e) = lib.targets.get_mut(&target)
            && !name.trim().is_empty()
        {
            e.names.insert(norm(&name));
            e.names.extend(bare(&name));
        }
    }
    let mut st = tx.prepare_cached(PICTURED)?;
    for target in st.query_map([], |r| r.get::<_, String>(0))? {
        if let Some(e) = lib.targets.get_mut(&target?) {
            e.pictured = true;
        }
    }
    let mut st = tx.prepare_cached(LINKED)?;
    for row in st.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })? {
        let (target, Some(id)) = row? else {
            continue;
        };
        if let Some(e) = lib.targets.get_mut(&target) {
            e.linked.insert(id);
        }
    }
    // The recordings credited to every entry of the identity, in or out of scope, with the
    // title, length and album each of their sources gives.
    let sql = format!(
        "SELECT l.target_id,s.recording_id,s.id,e.title,CAST(json_extract(s.payload,'$.title') AS TEXT),
                json_extract(s.payload,'$.duration'),CAST(json_extract(s.payload,'$.album') AS TEXT),
                (SELECT r.title FROM catalog_entities r WHERE r.id=s.release_id AND r.kind='release')
         FROM metadata_identity_links l
         JOIN catalog_entities e ON e.id=l.entity_id
         JOIN catalog_source_artists a ON a.artist_id=l.entity_id
         JOIN catalog_sources s ON s.id=a.source_id
         WHERE l.kind='artist' AND l.state='confirmed' AND s.recording_id IS NOT NULL AND {ACTIVE}
         ORDER BY s.recording_id,s.id"
    );
    let mut st = tx.prepare(&sql)?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<f64>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    })?;
    for row in rows {
        let (target, recording, source, credit, title, seconds, album, release) = row?;
        let Some(e) = lib.targets.get_mut(&target) else {
            continue;
        };
        let slot = e.recordings.entry(recording).or_default();
        slot.sources.insert(source);
        if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
            if slot.keywords.is_none() && !credit.trim().is_empty() {
                // "Name (Alias)" is searched as "Name", the part NetEase credits.
                let credit = bare(&credit).unwrap_or_else(|| credit.trim().to_owned());
                slot.keywords = Some(format!("{} {credit}", title_key(&title)));
            }
            slot.titles.insert(title_key(&title));
        }
        if let Some(s) = seconds.filter(|s| s.is_finite() && *s > 0.0) {
            slot.lengths.insert((s * 1000.0).round() as u64);
        }
        for a in album.iter().chain(release.iter()) {
            if !a.trim().is_empty() {
                slot.albums.insert(album_key(a));
            }
        }
    }
    // The songs the owner matched those recordings to.
    let sql = format!(
        "SELECT DISTINCT s.recording_id,k.payload FROM metadata_identity_links l
         JOIN catalog_source_artists a ON a.artist_id=l.entity_id
         JOIN catalog_sources s ON s.id=a.source_id
         JOIN metadata_identity_candidates k ON k.entity_id=s.recording_id AND k.kind='recording'
           AND k.state IN ('candidate','confirmed')
         WHERE l.kind='artist' AND l.state='confirmed' AND s.recording_id IS NOT NULL
           AND json_extract(k.payload,'$.provider')='ncm' AND {ACTIVE}"
    );
    let mut recordings: HashMap<String, Vec<&mut Recording>> = HashMap::new();
    for e in lib.targets.values_mut() {
        for (id, r) in e.recordings.iter_mut() {
            recordings.entry(id.clone()).or_default().push(r);
        }
    }
    let mut st = tx.prepare(&sql)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (recording, payload) = row?;
        let Some(slots) = recordings.get_mut(&recording) else {
            continue;
        };
        let Ok(k) = serde_json::from_str::<Value>(&payload) else {
            continue;
        };
        let songs: Vec<String> = k["references"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["provider"] == PROVIDER && r["kind"] == "recording")
            .filter_map(|r| r["value"].as_str()?.strip_prefix("ncm:"))
            .filter(|v| native_id(v))
            .map(str::to_owned)
            .collect();
        if songs.is_empty() {
            continue;
        }
        for slot in slots.iter_mut() {
            let Some(full) = owner_match(&k, slot) else {
                continue;
            };
            slot.songs.extend(songs.iter().cloned());
            slot.full |= full;
        }
    }
    Ok(lib)
}
/// Whether the owner's match agreed on title and length with nothing but the artist credit in
/// dispute; `Some(true)` when the artist credit agreed as well. A match that agreed on length
/// and only disputed the title counts when the titles are equal without featured artists.
fn owner_match(k: &Value, r: &Recording) -> Option<bool> {
    if k["suppressed"] == true {
        return None;
    }
    let list = |v: &Value| -> BTreeSet<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect()
    };
    let matches = list(&k["evidence"]["matches"]);
    let conflicts = list(&k["evidence"]["conflicts"]);
    if !matches.contains("duration")
        || conflicts
            .iter()
            .any(|c| c != "artist_credit" && c != "name")
    {
        return None;
    }
    let named = matches.contains("name") && !conflicts.contains("name");
    if !named
        && !k["name"]
            .as_str()
            .is_some_and(|t| r.titles.contains(&title_key(t)))
    {
        return None;
    }
    Some(named && matches.contains("artist_credit") && conflicts.is_empty())
}

enum Decision {
    Proven {
        id: String,
        name: String,
        recordings: usize,
        album: bool,
        songs: BTreeSet<String>,
        sources: BTreeSet<String>,
    },
    Conflict,
    Unproven,
}
/// The NetEase songs that stand for the recording: the owner's matches, and searched songs
/// whose title and length agree with it.
fn standing<'a>(id: &str, r: &'a Recording, known: &'a NcmKnown) -> BTreeSet<&'a str> {
    let mut out: BTreeSet<&str> = r.songs.iter().map(String::as_str).collect();
    for s in known.searched.get(id).into_iter().flatten() {
        if known.songs.get(s).is_some_and(|song| r.agrees(song)) {
            out.insert(s);
        }
    }
    out
}
fn decide(e: &Evidence, known: &NcmKnown) -> Decision {
    // Undecided until every song that could speak has been read.
    if e.recordings
        .values()
        .any(|r| r.songs.iter().any(|s| !known.songs.contains_key(s)))
    {
        return Decision::Unproven;
    }
    let speaks = |c: &NcmCredit| {
        native_id(&c.id)
            && std::iter::once(&c.name)
                .chain(&c.aliases)
                .any(|n| {
                    e.names.contains(&norm(n)) || bare(n).is_some_and(|b| e.names.contains(&b))
                })
    };
    // Per NetEase artist: recordings, whether one alone would do, and the name it goes by.
    let mut votes: BTreeMap<&str, (usize, bool, bool, &str)> = BTreeMap::new();
    let mut songs = BTreeSet::new();
    let mut sources = BTreeSet::new();
    for (rid, r) in &e.recordings {
        let mut ids: BTreeMap<&str, (&str, bool)> = BTreeMap::new();
        for s in standing(rid, r, known) {
            let song = &known.songs[s];
            let on_album = song
                .album
                .as_deref()
                .is_some_and(|a| r.albums.contains(&album_key(a)));
            for c in song.credits.iter().filter(|c| speaks(c)) {
                let slot = ids.entry(&c.id).or_insert((&c.name, false));
                slot.1 |= on_album;
                songs.insert(s.to_owned());
            }
        }
        if !ids.is_empty() {
            sources.extend(r.sources.iter().cloned());
        }
        for (id, (name, on_album)) in ids {
            let v = votes.entry(id).or_insert((0, false, false, name));
            v.0 += 1;
            v.1 |= r.full;
            v.2 |= on_album;
        }
    }
    let mut it = votes.into_iter();
    let Some((id, (n, full, album, name))) = it.next() else {
        return Decision::Unproven;
    };
    if it.next().is_some() || e.linked.iter().any(|l| l != id) {
        return Decision::Conflict;
    }
    if n < 2 && !full && !album {
        return Decision::Unproven;
    }
    Decision::Proven {
        id: id.to_owned(),
        name: name.to_owned(),
        recordings: n,
        album: n < 2 && !full,
        songs,
        sources,
    }
}
fn decisions(lib: &Library, known: &NcmKnown) -> BTreeMap<String, Decision> {
    let mut out: BTreeMap<String, Decision> = lib
        .targets
        .iter()
        .map(|(t, e)| (t.clone(), decide(e, known)))
        .collect();
    let mut claims: HashMap<String, usize> = HashMap::new();
    for d in out.values() {
        if let Decision::Proven { id, .. } = d {
            *claims.entry(id.clone()).or_default() += 1;
        }
    }
    for d in out.values_mut() {
        if matches!(d, Decision::Proven { id, .. } if claims[id] > 1) {
            *d = Decision::Conflict;
        }
    }
    out
}

fn open_library(db: &TwilightDb, scope: NcmScope) -> DbResult<Library> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        if explicit::closed(&tx, scope)? {
            return Ok(Library::default());
        }
        let lib = load(&tx, scope)?;
        tx.commit()?;
        Ok(lib)
    })
}
/// NetEase songs the owner matched, whose credits could prove an identity, sorted.
pub fn songs(db: &TwilightDb, scope: NcmScope) -> DbResult<Vec<String>> {
    let lib = open_library(db, scope)?;
    let all: BTreeSet<String> = lib
        .targets
        .values()
        .flat_map(|e| e.recordings.values())
        .flat_map(|r| r.songs.iter().cloned())
        .collect();
    Ok(all.into_iter().collect())
}
/// Recordings worth searching NetEase for: those without an owner match, of identities with
/// fewer than two recordings that have one, a few per identity. Every identity's first
/// recording comes before any identity's second, so a search that settles an identity spares
/// the rest of its own.
pub fn queries(db: &TwilightDb, scope: NcmScope) -> DbResult<Vec<NcmQuery>> {
    let lib = open_library(db, scope)?;
    // Identities without a picture first, then the rest; within each, every identity's first
    // search before any identity's second.
    let mut ranks: Vec<Vec<NcmQuery>> = vec![Vec::new(); 2 * SEARCHES_PER_IDENTITY];
    for e in lib.targets.values() {
        let ranks = &mut ranks[usize::from(e.pictured) * SEARCHES_PER_IDENTITY..];
        let matched = e.recordings.values().filter(|r| !r.songs.is_empty()).count();
        if matched >= 2 {
            continue;
        }
        let wanted = e
            .recordings
            .iter()
            .filter(|(_, r)| r.songs.is_empty() && !r.lengths.is_empty())
            .filter_map(|(id, r)| Some((id, r.keywords.clone()?)))
            .take(SEARCHES_PER_IDENTITY);
        for (rank, (id, keywords)) in wanted.enumerate() {
            ranks[rank].push(NcmQuery {
                recording: id.clone(),
                keywords,
            });
        }
    }
    let mut seen = BTreeSet::new();
    Ok(ranks
        .into_iter()
        .flatten()
        .filter(|q| seen.insert(q.recording.clone()))
        .collect())
}

struct Ncm<'a> {
    scope: NcmScope,
    known: &'a NcmKnown,
    lib: Library,
    decisions: BTreeMap<String, Decision>,
}
impl Matcher for Ncm<'_> {
    const PROVIDER: &'static str = PROVIDER;
    fn entries(&mut self, tx: &Transaction<'_>) -> DbResult<Vec<(String, CatalogKind)>> {
        if explicit::closed(tx, self.scope)? {
            self.lib = Library::default();
        } else {
            self.lib = load(tx, self.scope)?;
        }
        self.decisions = decisions(&self.lib, self.known);
        Ok(self
            .lib
            .entries
            .keys()
            .map(|id| (id.clone(), CatalogKind::Artist))
            .collect())
    }
    fn prove(&mut self, tx: &Transaction<'_>, id: &str, _: CatalogKind) -> DbResult<Verdict> {
        // Attach only: the entry must still be confirmed to the identity it was judged for.
        let Some(target) = self.lib.entries.get(id) else {
            return Ok(Verdict::Unproven);
        };
        if explicit::link(tx, id)?
            .is_none_or(|l| l.state != "confirmed" || l.target.as_ref() != Some(target))
        {
            return Ok(Verdict::Unproven);
        }
        Ok(match self.decisions.get(target) {
            Some(Decision::Proven {
                id,
                name,
                recordings,
                album,
                songs,
                sources,
            }) => {
                let mut matches = BTreeSet::from(["name", "duration", "ncm_song_credit"]);
                if *recordings > 1 {
                    matches.insert("distinct_recordings");
                }
                if *album {
                    matches.insert("recording_album");
                }
                let shown: Vec<&String> = songs.iter().take(8).collect();
                Verdict::Proven(Claim {
                    provider: PROVIDER,
                    id_type: "native",
                    value: id.clone(),
                    name: name.clone(),
                    summary: "网易云音乐",
                    origin: "cross_reference",
                    rule: RULE,
                    matcher: MATCHER,
                    matches,
                    sources: sources.clone(),
                    provenance: json!({"songs": shown, "recordings": recordings}),
                })
            }
            Some(Decision::Conflict) => Verdict::Conflict,
            _ => Verdict::Unproven,
        })
    }
}

/// Attaches the NetEase artist that the credits prove to each confirmed identity.
pub fn confirm(
    db: &TwilightDb,
    scope: NcmScope,
    known: &NcmKnown,
    now: i64,
) -> DbResult<NcmReport> {
    let mut m = Ncm {
        scope,
        known,
        lib: Library::default(),
        decisions: BTreeMap::new(),
    };
    explicit::confirm(db, &mut m, now)
}
