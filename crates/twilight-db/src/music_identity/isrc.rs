//! MusicBrainz identities reached through the ISRCs in audio files. An ISRC names one master
//! recording, so it is an exact key into MusicBrainz, and every other proof hangs off it.
//! Titles and names are never scored for similarity.
//!
//! * A recording is confirmed when its files' ISRCs name one MusicBrainz recording whose
//!   length agrees with the file (±4 s).
//! * A release is confirmed when every ISRC-proven file sits on it at its own disc and track
//!   number, on a medium with the file's track total; files without an ISRC must match the
//!   release's track at their position by length. Several such releases stay unresolved unless
//!   the file's barcode or Apple album link picks one. An album project needs only that every
//!   remaining release belongs to one release group.
//! * An artist credit is confirmed when an ISRC-proven recording credits exactly one artist
//!   under the file's spelling (credited name, artist name, or one of its MusicBrainz aliases).
//!   Only when none of those match exactly may the writing differ, and then only in
//!   punctuation and spacing, word order, or Han script (米津玄师 = 米津玄師), and failing
//!   that, by an alias, group or label in brackets after the name ("ryo (supercell)" = "ryo").
//!   Combined credits ("A feat. B" as one artist) never match a single artist.
//!
//! A file whose tags carry no usable ISRC may be anchored by its audio instead: AcoustID
//! names the MusicBrainz recordings that carry the file's fingerprint. Only matches scoring
//! at least 0.8 count, the recording must run as long as the file (±4 s), and several
//! remaining recordings stay unresolved unless exactly one sits at the file's place on a
//! release. From there releases and artist credits follow the same rules as above.
use super::explicit::{self, ACTIVE, Claim, Matcher, SCOPE, Verdict, alike, norm};
use super::*;
use rusqlite::Transaction;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const PROVIDER: &str = "musicbrainz";
pub const RECORDING_RULE: &str = "musicbrainz_isrc";
pub const RELEASE_RULE: &str = "musicbrainz_isrc_tracklist";
pub const ARTIST_RULE: &str = "musicbrainz_isrc_credit";
pub const ACOUSTID_RULE: &str = "musicbrainz_acoustid";
const MATCHER: &str = "musicbrainz-isrc-v1";
/// How far a recording named by the file's own ISRC may run from the file: masters and
/// encoders differ by a couple of seconds, a wrongly assigned ISRC far more.
const ISRC_TOLERANCE_MS: i64 = 4000;
/// How far a release track may run from a file that has no ISRC to anchor it.
const TRACK_TOLERANCE_MS: i64 = 2000;
/// Candidate releases of one album that may be looked up one by one.
const RELEASE_LOOKUPS: usize = 4;
/// The least AcoustID score that names the recording of a file's audio.
const PRINT_SCORE: f64 = 0.8;

pub type IsrcScope = explicit::IdentityScope;
pub type IsrcReport = explicit::IdentityReport;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbCredit {
    pub id: String,
    /// The name as credited on the recording.
    pub credited: String,
    /// The artist's own name.
    pub name: String,
    /// The artist's aliases, which the recording search carries along.
    #[serde(default)]
    pub aliases: Vec<String>,
}
/// Where a recording sits on one release, as the recording search reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbAppearance {
    pub release: String,
    pub group: String,
    pub title: String,
    /// Tracks on the whole release.
    pub tracks: u32,
    pub medium: u32,
    pub medium_tracks: u32,
    pub position: u32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbRecording {
    pub id: String,
    pub title: String,
    /// Milliseconds.
    pub length: Option<i64>,
    pub isrcs: Vec<String>,
    pub credits: Vec<MbCredit>,
    pub appearances: Vec<MbAppearance>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbTrack {
    pub position: u32,
    pub title: String,
    pub length: Option<i64>,
    pub recording: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbMedium {
    pub position: u32,
    pub tracks: Vec<MbTrack>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MbRelease {
    pub id: String,
    pub title: String,
    pub group: String,
    pub barcode: String,
    /// Apple album IDs among the release's URL relations.
    pub apple_albums: Vec<String>,
    pub media: Vec<MbMedium>,
}
/// One AcoustID match of a file's audio fingerprint: a MusicBrainz recording that carries
/// this audio, and how closely the fingerprints agree (0 to 1).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PrintMatch {
    pub recording: String,
    pub score: f64,
}
/// A local file whose audio fingerprint could prove its recording, and what to decode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Printable {
    pub source: String,
    /// The file, as the library stores its path.
    pub path: String,
    /// Where the track starts in the file and, for a CUE track, where it ends (seconds).
    pub start: f64,
    pub end: Option<f64>,
    /// The track's length in seconds.
    pub seconds: f64,
}
/// What MusicBrainz and AcoustID said so far. A missing key has not been asked yet; an empty
/// or `None` answer means the service has nothing under it.
#[derive(Clone, Debug, Default)]
pub struct MbData {
    pub isrcs: HashMap<String, Vec<MbRecording>>,
    pub releases: HashMap<String, Option<MbRelease>>,
    /// Recordings by MusicBrainz ID.
    pub recordings: HashMap<String, Option<MbRecording>>,
    /// AcoustID matches of a file's audio, by source ID.
    pub prints: HashMap<String, Vec<PrintMatch>>,
    /// The caller can fingerprint local files: entries without ISRCs are judged too, and their
    /// files are asked for.
    pub printing: bool,
}
/// Questions whose answers could prove still-unresolved entries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MbNeeds {
    pub isrcs: Vec<String>,
    pub releases: Vec<String>,
    /// MusicBrainz recordings that AcoustID named.
    pub recordings: Vec<String>,
    /// Files to fingerprint and look up in AcoustID.
    pub prints: Vec<Printable>,
}
impl MbNeeds {
    pub fn is_empty(&self) -> bool {
        self.isrcs.is_empty()
            && self.releases.is_empty()
            && self.recordings.is_empty()
            && self.prints.is_empty()
    }
}
#[derive(Default)]
struct Asks {
    isrcs: BTreeSet<String>,
    releases: BTreeSet<String>,
    recordings: BTreeSet<String>,
    prints: BTreeSet<String>,
}

/// The canonical form of an ISRC: twelve characters, upper case, no separators.
pub fn isrc(code: &str) -> Option<String> {
    let c: String = code
        .chars()
        .filter(|c| !matches!(c, '-' | ' '))
        .collect::<String>()
        .to_ascii_uppercase();
    let b = c.as_bytes();
    (b.len() == 12
        && b[..2].iter().all(u8::is_ascii_alphabetic)
        && b[2..5].iter().all(u8::is_ascii_alphanumeric)
        && b[5..].iter().all(u8::is_ascii_digit))
    .then_some(c)
}
fn mbid(v: &Value) -> Option<String> {
    v.as_str()
        .filter(|s| s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
        .map(str::to_ascii_lowercase)
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").trim().to_owned()
}
fn count(v: &Value) -> u32 {
    v.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}
fn millis(v: &Value) -> Option<i64> {
    v.as_f64().filter(|n| *n > 0.0).map(|n| n.round() as i64)
}
fn credits(v: &Value) -> Vec<MbCredit> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some(MbCredit {
                id: mbid(&c["artist"]["id"])?,
                credited: text(&c["name"]),
                name: text(&c["artist"]["name"]),
                aliases: c["artist"]["aliases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| text(&a["name"]))
                    .filter(|a| !a.is_empty())
                    .collect(),
            })
        })
        .collect()
}
/// One recording of a recording search page.
pub fn parse_recording(v: &Value) -> Option<MbRecording> {
    let id = mbid(&v["id"])?;
    let mut appearances = Vec::new();
    for r in v["releases"].as_array().into_iter().flatten() {
        let Some(release) = mbid(&r["id"]) else {
            continue;
        };
        for m in r["media"].as_array().into_iter().flatten() {
            let (Some(medium), Some(offset)) = (m["position"].as_u64(), m["track-offset"].as_u64())
            else {
                continue;
            };
            appearances.push(MbAppearance {
                release: release.clone(),
                group: mbid(&r["release-group"]["id"]).unwrap_or_default(),
                title: text(&r["title"]),
                tracks: count(&r["track-count"]),
                medium: u32::try_from(medium).unwrap_or(0),
                medium_tracks: count(&m["track-count"]),
                position: u32::try_from(offset + 1).unwrap_or(0),
            });
        }
    }
    Some(MbRecording {
        id,
        title: text(&v["title"]),
        length: millis(&v["length"]),
        isrcs: v["isrcs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| isrc(c.as_str()?))
            .collect(),
        credits: credits(&v["artist-credit"]),
        appearances,
    })
}
/// One page of a recording search for `isrc:A OR isrc:B ...`. Every asked code gets an entry.
/// The flag is false when the page is not the whole answer; ask again in smaller batches.
pub fn parse_isrc_search(
    body: &Value,
    asked: &[String],
) -> Option<(HashMap<String, Vec<MbRecording>>, bool)> {
    let list = body["recordings"].as_array()?;
    let complete = body["count"].as_u64().is_none_or(|n| n as usize <= list.len());
    let mut out: HashMap<String, Vec<MbRecording>> =
        asked.iter().map(|c| (c.clone(), Vec::new())).collect();
    for v in list {
        let Some(r) = parse_recording(v) else {
            continue;
        };
        for code in &r.isrcs {
            if let Some(found) = out.get_mut(code) {
                found.push(r.clone());
            }
        }
    }
    Some((out, complete))
}
/// One page of a recording search for `rid:A OR rid:B ...`. Every asked ID gets an entry.
pub fn parse_recording_search(
    body: &Value,
    asked: &[String],
) -> Option<HashMap<String, Option<MbRecording>>> {
    let list = body["recordings"].as_array()?;
    let mut out: HashMap<String, Option<MbRecording>> =
        asked.iter().map(|id| (id.clone(), None)).collect();
    for r in list.iter().filter_map(parse_recording) {
        if let Some(slot) = out.get_mut(&r.id) {
            *slot = Some(r);
        }
    }
    Some(out)
}
/// The recordings of an AcoustID lookup with `meta=recordingids`, each once at its best
/// score. `None` unless the service answered the lookup.
pub fn parse_acoustid(body: &Value) -> Option<Vec<PrintMatch>> {
    if body["status"].as_str() != Some("ok") {
        return None;
    }
    let mut best: BTreeMap<String, f64> = BTreeMap::new();
    for r in body["results"].as_array()? {
        let score = r["score"].as_f64().unwrap_or(0.0);
        for id in r["recordings"].as_array().into_iter().flatten().filter_map(|x| mbid(&x["id"])) {
            let s = best.entry(id).or_insert(score);
            *s = s.max(score);
        }
    }
    Some(
        best.into_iter()
            .map(|(recording, score)| PrintMatch { recording, score })
            .collect(),
    )
}
/// The album ID of an Apple Music or iTunes album link.
fn apple_album(url: &str) -> Option<String> {
    let u = url.split(['?', '#']).next()?;
    if !(u.contains("://music.apple.com/") || u.contains("://itunes.apple.com/"))
        || !u.contains("/album/")
    {
        return None;
    }
    let last = u.trim_end_matches('/').rsplit('/').next()?;
    let id = last.strip_prefix("id").unwrap_or(last);
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_owned())
}
/// A release lookup with `inc=recordings+url-rels+release-groups`.
pub fn parse_release(v: &Value) -> Option<MbRelease> {
    Some(MbRelease {
        id: mbid(&v["id"])?,
        title: text(&v["title"]),
        group: mbid(&v["release-group"]["id"]).unwrap_or_default(),
        barcode: barcode(v["barcode"].as_str().unwrap_or("")),
        apple_albums: v["relations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| apple_album(r["url"]["resource"].as_str()?))
            .collect(),
        media: v["media"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| MbMedium {
                position: count(&m["position"]),
                tracks: m["tracks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|t| MbTrack {
                        position: count(&t["position"]),
                        title: text(&t["title"]),
                        length: millis(&t["length"]).or_else(|| millis(&t["recording"]["length"])),
                        recording: mbid(&t["recording"]["id"]).unwrap_or_default(),
                    })
                    .collect(),
            })
            .collect(),
    })
}
/// Digits of a UPC or EAN, without the leading zeros that tell the two apart.
fn barcode(s: &str) -> String {
    let d: String = s.chars().filter(char::is_ascii_digit).collect();
    if d.len() < 8 || d.len() != s.trim().len() {
        return String::new();
    }
    d.trim_start_matches('0').to_owned()
}

struct Source {
    provider: String,
    rec: String,
    artists: Vec<Value>,
    isrcs: Vec<String>,
    title: String,
    length: Option<i64>,
    disc: u32,
    track: Option<u32>,
    track_total: Option<u32>,
    disc_total: Option<u32>,
    barcode: String,
    apple_album: Option<String>,
    release_entity: Option<String>,
    /// The local file to fingerprint.
    print: Option<Printable>,
}
impl Source {
    fn parse(t: &Value) -> Self {
        let tags = &t["identityTags"];
        let number = |top: &str, tag: &str| {
            t[top]
                .as_u64()
                .or_else(|| tags[tag]["value"].as_u64())
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
        };
        Source {
            provider: String::new(),
            rec: String::new(),
            artists: explicit::credited(t),
            isrcs: tags["isrcs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| isrc(c.as_str()?))
                .collect(),
            title: tags["title"]["value"]
                .as_str()
                .or_else(|| t["title"].as_str())
                .unwrap_or("")
                .trim()
                .to_owned(),
            length: t["duration"]
                .as_f64()
                .or_else(|| tags["durationSeconds"]["value"].as_f64())
                .filter(|s| *s > 0.0)
                .map(|s| (s * 1000.0).round() as i64),
            disc: number("discNumber", "discNumber").unwrap_or(1),
            track: number("trackNumber", "trackNumber"),
            track_total: number("trackTotal", "trackTotal"),
            disc_total: number("discTotal", "discTotal"),
            barcode: barcode(tags["barcode"].as_str().unwrap_or("")),
            apple_album: tags["apple"]["releaseId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            release_entity: None,
            print: None,
        }
    }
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
    sources: Vec<String>,
}
#[derive(Default)]
struct Library {
    sources: BTreeMap<String, Source>,
    entries: BTreeMap<String, Entry>,
}
/// Source `s` is a local file, track `t`, that the audio engine can decode as one track (SACD
/// images are left out).
fn printable(s: &str, t: &str) -> String {
    format!("{s}.provider='local' AND {t}.id={s}.track_id AND {t}.sacd_iso_track IS NULL AND {t}.portable_path<>'' AND {t}.duration>0")
}
/// The entry still needs a MusicBrainz identity: unresolved, or confirmed without one.
const UNPROVEN: &str = "NOT EXISTS(SELECT 1 FROM metadata_identity_links l WHERE l.entity_id=e.id AND (l.state NOT IN ('unresolved','confirmed') OR l.state='confirmed' AND EXISTS(SELECT 1 FROM metadata_identity_refs r WHERE r.target_id=l.target_id AND r.provider='musicbrainz' AND r.kind=e.kind)))";
fn load(c: &Connection, scope: IsrcScope, printing: bool) -> DbResult<Library> {
    let mut lib = Library::default();
    if explicit::closed(c, scope)? {
        return Ok(lib);
    }
    // Every active source of an entry that has at least one file with an ISRC: files without
    // one still have to fit a release's tracklist. While files can be fingerprinted, also
    // every entry still without a MusicBrainz identity that has a local file.
    let printed = format!(
        "?3 AND {UNPROVEN} AND EXISTS(SELECT 1 FROM catalog_native_entity_sources b4 JOIN catalog_sources s4 ON s4.id=b4.source_id JOIN tracks t4 ON {} WHERE b4.entity_id=e.id)",
        printable("s4", "t4")
    );
    let file = printable("s", "t0");
    let mut st = c.prepare(&format!("SELECT b.entity_id,e.kind,s.id,s.provider,coalesce(s.recording_id,''),s.payload,(SELECT b3.entity_id FROM catalog_native_entity_sources b3 JOIN catalog_entities e3 ON e3.id=b3.entity_id WHERE b3.source_id=s.id AND e3.kind='release' LIMIT 1),(SELECT json_array(t0.portable_path,coalesce(t0.cue_start_sec,0),t0.cue_end_sec,t0.duration) FROM tracks t0 WHERE {file}) FROM catalog_sources s JOIN catalog_native_entity_sources b ON b.source_id=s.id JOIN catalog_entities e ON e.id=b.entity_id WHERE e.identity='source' AND ({SCOPE}) AND {ACTIVE} AND (EXISTS(SELECT 1 FROM catalog_native_entity_sources b2 JOIN catalog_sources s2 ON s2.id=b2.source_id WHERE b2.entity_id=e.id AND json_array_length(s2.payload,'$.identityTags.isrcs')>0) OR {printed}) ORDER BY b.entity_id,s.id"))?;
    let mut rows = st.query(params![scope.new_imports, scope.history, printing])?;
    while let Some(r) = rows.next()? {
        let sid: String = r.get(2)?;
        if !lib.sources.contains_key(&sid) {
            let t: Value = serde_json::from_str(&r.get::<_, String>(5)?)?;
            let mut s = Source::parse(&t);
            s.provider = r.get(3)?;
            s.rec = r.get(4)?;
            s.release_entity = r.get(6)?;
            s.print = r
                .get::<_, Option<String>>(7)?
                .and_then(|j| serde_json::from_str::<Value>(&j).ok())
                .and_then(|f| {
                    Some(Printable {
                        source: sid.clone(),
                        path: f[0].as_str()?.to_owned(),
                        start: f[1].as_f64()?,
                        end: f[2].as_f64(),
                        seconds: f[3].as_f64()?,
                    })
                });
            lib.sources.insert(sid.clone(), s);
        }
        let kind = CatalogKind::parse(&r.get::<_, String>(1)?)?;
        lib.entries
            .entry(r.get(0)?)
            .or_insert(Entry {
                kind,
                sources: vec![],
            })
            .sources
            .push(sid);
    }
    Ok(lib)
}

fn fits(
    tolerance: i64,
    a: Option<i64>,
    b: Option<i64>,
    title_a: &str,
    title_b: &str,
) -> Option<&'static str> {
    match (a, b) {
        (Some(a), Some(b)) => ((a - b).abs() <= tolerance).then_some("track_duration"),
        _ => (!title_a.is_empty() && norm(title_a) == norm(title_b)).then_some("track_title"),
    }
}
/// Where a source sits on an appearance: its disc and track number, and its medium's size.
fn placed(s: &Source, a: &MbAppearance) -> bool {
    s.track == Some(a.position)
        && s.disc == a.medium
        && s.track_total.is_none_or(|t| t == a.medium_tracks)
}

struct Judge<'a> {
    data: &'a MbData,
    asks: Asks,
}
impl<'a> Judge<'a> {
    /// The recordings the source's ISRCs name whose length agrees with the file, or without
    /// any, those its audio fingerprint names; with what anchored them (`isrc` or `acoustid`).
    /// Several remain only when MusicBrainz holds duplicates; the one at the file's own place
    /// on a release wins. `None` while an ISRC has not been searched; a fingerprint or
    /// recording still to be looked up leaves the file without recordings meanwhile.
    fn recordings(&mut self, sid: &str, s: &Source) -> Option<(Vec<&'a MbRecording>, &'static str)> {
        let mut out: Vec<&MbRecording> = Vec::new();
        let mut asked = false;
        for code in &s.isrcs {
            let Some(found) = self.data.isrcs.get(code) else {
                self.asks.isrcs.insert(code.clone());
                asked = true;
                continue;
            };
            for r in found {
                if r.isrcs.contains(code)
                    && fits(ISRC_TOLERANCE_MS, r.length, s.length, &r.title, &s.title).is_some()
                    && !out.iter().any(|x| x.id == r.id)
                {
                    out.push(r);
                }
            }
        }
        if asked {
            return None;
        }
        let anchor = if out.is_empty() {
            out = self.printed(sid, s);
            "acoustid"
        } else {
            "isrc"
        };
        if out.len() > 1 {
            let here: Vec<_> = out
                .iter()
                .copied()
                .filter(|r| r.appearances.iter().any(|a| placed(s, a)))
                .collect();
            if here.len() == 1 {
                return Some((here, anchor));
            }
        }
        Some((out, anchor))
    }
    /// The recordings AcoustID found the file's audio on whose length agrees with the file and
    /// that credit one of its artists.
    fn printed(&mut self, sid: &str, s: &Source) -> Vec<&'a MbRecording> {
        let Some(found) = self.data.prints.get(sid) else {
            if self.data.printing && s.print.is_some() {
                self.asks.prints.insert(sid.to_owned());
            }
            return Vec::new();
        };
        let mut out: Vec<&MbRecording> = Vec::new();
        let mut missing = false;
        for m in found.iter().filter(|m| m.score >= PRINT_SCORE) {
            match self.data.recordings.get(&m.recording) {
                None => {
                    self.asks.recordings.insert(m.recording.clone());
                    missing = true;
                }
                Some(Some(r))
                    if fits(ISRC_TOLERANCE_MS, r.length, s.length, &r.title, &s.title).is_some()
                        && credits_file(s, r)
                        && !out.iter().any(|x| x.id == r.id) =>
                {
                    out.push(r)
                }
                Some(_) => {}
            }
        }
        if missing { Vec::new() } else { out }
    }
    /// The best AcoustID score of a recording for this file.
    fn score(&self, sid: &str, recording: &str) -> f64 {
        self.data.prints.get(sid).into_iter().flatten().filter(|m| m.recording == recording).map(|m| m.score).fold(0.0, f64::max)
    }
    fn recording(&mut self, lib: &Library, e: &Entry) -> Verdict {
        let mut ids: BTreeMap<&str, (&MbRecording, BTreeSet<String>, BTreeSet<&str>)> =
            BTreeMap::new();
        let mut anchors = BTreeSet::new();
        let mut score: f64 = 0.0;
        let mut waiting = false;
        for sid in &e.sources {
            let s = &lib.sources[sid];
            let Some((found, anchor)) = self.recordings(sid, s) else {
                waiting = true;
                continue;
            };
            if found.len() > 1 {
                return Verdict::Conflict;
            }
            for r in found {
                let slot = ids.entry(&r.id).or_insert((r, BTreeSet::new(), BTreeSet::new()));
                slot.1.insert(sid.clone());
                slot.2.extend(s.isrcs.iter().filter(|c| r.isrcs.contains(c)).map(String::as_str));
                anchors.insert(anchor);
                if anchor == "acoustid" {
                    score = score.max(self.score(sid, &r.id));
                }
            }
        }
        match ids.len() {
            0 => Verdict::Unproven,
            1 if !waiting => {
                let (r, sources, codes) = ids.into_values().next().unwrap();
                let s = &lib.sources[sources.iter().next().unwrap()];
                let how = fits(ISRC_TOLERANCE_MS, r.length, s.length, &r.title, &s.title)
                    .unwrap_or("track_duration");
                let isrc = anchors.contains("isrc");
                let mut provenance = json!({"isrcs":codes});
                if anchors.contains("acoustid") {
                    provenance["acoustid"] = json!((score * 1000.0).round() / 1000.0);
                }
                Verdict::Proven(claim(
                    &r.id,
                    &r.title,
                    if isrc { RECORDING_RULE } else { ACOUSTID_RULE },
                    if isrc { "explicit_id" } else { "cross_reference" },
                    anchors.into_iter().chain([how]),
                    sources,
                    provenance,
                ))
            }
            1 => Verdict::Unproven,
            _ => Verdict::Conflict,
        }
    }

    /// The releases one set of files (one local release) fits, with how each was checked.
    /// `None` while an answer is missing.
    fn releases(
        &mut self,
        lib: &Library,
        sources: &[&String],
    ) -> Option<BTreeMap<String, (MbAppearance, BTreeSet<&'static str>)>> {
        let mut fit: Option<BTreeMap<String, (MbAppearance, BTreeSet<&'static str>)>> = None;
        let mut loose = Vec::new();
        let mut waiting = false;
        for sid in sources {
            let s = &lib.sources[*sid];
            let Some((found, anchor)) = self.recordings(sid, s) else {
                waiting = true;
                continue;
            };
            let mut here: BTreeMap<String, MbAppearance> = BTreeMap::new();
            for r in &found {
                for a in r.appearances.iter().filter(|a| placed(s, a)) {
                    here.entry(a.release.clone()).or_insert_with(|| a.clone());
                }
            }
            if here.is_empty() {
                loose.push(s);
                continue;
            }
            fit = Some(match fit {
                None => here
                    .into_iter()
                    .map(|(k, a)| (k, (a, BTreeSet::from([anchor, "track_position"]))))
                    .collect(),
                Some(mut f) => {
                    f.retain(|k, _| here.contains_key(k));
                    for (_, how) in f.values_mut() {
                        how.insert(anchor);
                    }
                    f
                }
            });
        }
        if waiting {
            return None;
        }
        let mut fit = fit.unwrap_or_default();
        // A one-disc album belongs on a one-disc release when MusicBrainz has one.
        let single = sources.iter().all(|sid| {
            let s = &lib.sources[*sid];
            s.disc == 1 && s.disc_total.is_none_or(|d| d == 1)
        });
        if single && fit.values().any(|(a, _)| a.tracks == a.medium_tracks) {
            fit.retain(|_, (a, _)| a.tracks == a.medium_tracks);
        }
        if fit.is_empty() || loose.is_empty() {
            return Some(fit);
        }
        // Files without an ISRC anchor must match the release's own track at their place.
        if fit.len() > RELEASE_LOOKUPS {
            return Some(BTreeMap::new());
        }
        let mut missing = false;
        fit.retain(|id, (_, how)| match self.data.releases.get(id) {
            None => {
                self.asks.releases.insert(id.clone());
                missing = true;
                true
            }
            Some(None) => false,
            Some(Some(rel)) => loose.iter().all(|s| {
                let Some(m) = rel.media.iter().find(|m| m.position == s.disc) else {
                    return false;
                };
                let Some(t) = s.track.and_then(|n| m.tracks.iter().find(|t| t.position == n))
                else {
                    return false;
                };
                if s.track_total.is_some_and(|n| n as usize != m.tracks.len()) {
                    return false;
                }
                match fits(TRACK_TOLERANCE_MS, t.length, s.length, &t.title, &s.title) {
                    Some(m) => {
                        how.insert(m);
                        true
                    }
                    None => false,
                }
            }),
        });
        (!missing).then_some(fit)
    }
    /// Picks one of several fitting releases by the files' barcode or Apple album link.
    fn tie_break(
        &mut self,
        lib: &Library,
        sources: &[&String],
        fit: &BTreeMap<String, (MbAppearance, BTreeSet<&'static str>)>,
    ) -> Option<Option<(String, &'static str)>> {
        let codes: BTreeSet<&str> = sources
            .iter()
            .map(|s| lib.sources[*s].barcode.as_str())
            .filter(|b| !b.is_empty())
            .collect();
        let albums: BTreeSet<&str> = sources
            .iter()
            .filter_map(|s| lib.sources[*s].apple_album.as_deref())
            .collect();
        if (codes.is_empty() && albums.is_empty()) || fit.len() > RELEASE_LOOKUPS {
            return Some(None);
        }
        let mut hits = Vec::new();
        let mut missing = false;
        for id in fit.keys() {
            match self.data.releases.get(id) {
                None => {
                    self.asks.releases.insert(id.clone());
                    missing = true;
                }
                Some(Some(r)) => {
                    if codes.len() == 1 && codes.contains(r.barcode.as_str()) {
                        hits.push((id.clone(), "barcode"));
                    } else if albums.len() == 1
                        && r.apple_albums.iter().any(|a| albums.contains(a.as_str()))
                    {
                        hits.push((id.clone(), "apple_album_link"));
                    }
                }
                Some(None) => {}
            }
        }
        if missing {
            return None;
        }
        Some((hits.len() == 1).then(|| hits.pop().unwrap()))
    }
    fn release(&mut self, lib: &Library, e: &Entry) -> Verdict {
        // Each local release of an album project must fit, and all of them one release group.
        let mut parts: BTreeMap<Option<&str>, Vec<&String>> = BTreeMap::new();
        for sid in &e.sources {
            let key = match e.kind {
                CatalogKind::AlbumProject => lib.sources[sid].release_entity.as_deref(),
                _ => None,
            };
            parts.entry(key).or_default().push(sid);
        }
        let mut groups: BTreeMap<String, (String, BTreeSet<&'static str>)> = BTreeMap::new();
        let mut chosen = None;
        for sources in parts.values() {
            let Some(fit) = self.releases(lib, sources) else {
                return Verdict::Unproven;
            };
            if fit.is_empty() {
                return Verdict::Unproven;
            }
            if e.kind == CatalogKind::Release {
                if fit.len() == 1 {
                    let (id, (a, how)) = fit.into_iter().next().unwrap();
                    chosen = Some((id, a.title, how));
                } else {
                    match self.tie_break(lib, sources, &fit) {
                        None | Some(None) => return Verdict::Unproven,
                        Some(Some((id, by))) => {
                            let (a, mut how) = fit[&id].clone();
                            how.insert(by);
                            chosen = Some((id, a.title, how));
                        }
                    }
                }
                continue;
            }
            for (a, how) in fit.into_values() {
                if a.group.is_empty() {
                    return Verdict::Unproven;
                }
                let g = groups.entry(a.group).or_insert((a.title, BTreeSet::new()));
                g.1.extend(how);
            }
        }
        let sources = e.sources.iter().cloned().collect();
        if let Some((id, title, how)) = chosen {
            return Verdict::Proven(claim(&id, &title, RELEASE_RULE, "cross_reference", how, sources, json!({"release":id})));
        }
        match groups.len() {
            1 => {
                let (id, (title, how)) = groups.into_iter().next().unwrap();
                Verdict::Proven(claim(&id, &title, RELEASE_RULE, "cross_reference", how, sources, json!({"releaseGroup":id})))
            }
            0 => Verdict::Unproven,
            _ => Verdict::Conflict,
        }
    }

    fn artist(&mut self, c: &Connection, id: &str, lib: &Library, e: &Entry) -> DbResult<Verdict> {
        let mut ids: BTreeMap<String, (String, BTreeSet<String>, BTreeSet<&'static str>)> =
            BTreeMap::new();
        let mut recordings = BTreeSet::new();
        let mut waiting = false;
        for sid in &e.sources {
            let s = &lib.sources[sid];
            let Some((found, anchor)) = self.recordings(sid, s) else {
                waiting = true;
                continue;
            };
            let [r] = found.as_slice() else {
                continue;
            };
            for i in input::artist_indexes(c, id, &s.provider, &s.rec, &s.artists)? {
                let key = norm(s.name(i));
                if key.is_empty() {
                    continue;
                }
                let mut hits: BTreeMap<&str, (&str, &'static str)> = r
                    .credits
                    .iter()
                    .filter(|c| norm(&c.credited) == key || norm(&c.name) == key)
                    .map(|c| (c.id.as_str(), (c.name.as_str(), "artist_credit")))
                    .collect();
                if hits.is_empty() {
                    hits = r
                        .credits
                        .iter()
                        .filter(|c| c.aliases.iter().any(|a| norm(a) == key))
                        .map(|c| (c.id.as_str(), (c.name.as_str(), "artist_alias")))
                        .collect();
                }
                if hits.is_empty() {
                    let want = spellings(s.name(i));
                    hits = r
                        .credits
                        .iter()
                        .filter(|c| {
                            [&c.credited, &c.name]
                                .into_iter()
                                .chain(&c.aliases)
                                .any(|n| same_spelling(&want, &spellings(n)))
                        })
                        .map(|c| (c.id.as_str(), (c.name.as_str(), "artist_spelling")))
                        .collect();
                }
                if hits.is_empty() {
                    hits = r
                        .credits
                        .iter()
                        .filter(|c| {
                            [&c.credited, &c.name]
                                .into_iter()
                                .chain(&c.aliases)
                                .any(|n| alike(s.name(i), n))
                        })
                        .map(|c| (c.id.as_str(), (c.name.as_str(), "artist_bracket_alias")))
                        .collect();
                }
                if hits.len() != 1 {
                    continue;
                }
                let (artist, (name, how)) = hits.into_iter().next().unwrap();
                let slot = ids
                    .entry(artist.to_owned())
                    .or_insert((name.to_owned(), BTreeSet::new(), BTreeSet::new()));
                slot.1.insert(sid.clone());
                slot.2.extend([anchor, how]);
                recordings.insert(r.id.clone());
            }
        }
        Ok(match ids.len() {
            0 => Verdict::Unproven,
            1 if !waiting => {
                let (artist, (name, sources, how)) = ids.into_iter().next().unwrap();
                let recordings: Vec<_> = recordings.into_iter().take(8).collect();
                Verdict::Proven(claim(&artist, &name, ARTIST_RULE, "cross_reference", how, sources, json!({"recordings":recordings})))
            }
            1 => Verdict::Unproven,
            _ => Verdict::Conflict,
        })
    }
    fn judge(&mut self, c: &Connection, id: &str, lib: &Library) -> DbResult<Verdict> {
        let Some(e) = lib.entries.get(id) else {
            return Ok(Verdict::Unproven);
        };
        Ok(match e.kind {
            CatalogKind::Recording => self.recording(lib, e),
            CatalogKind::Release | CatalogKind::AlbumProject => self.release(lib, e),
            CatalogKind::Artist => self.artist(c, id, lib, e)?,
        })
    }
}
/// Two comparison keys of a name, for writings that differ only in punctuation and spacing,
/// in the order of its words, or in script (Japanese, traditional or simplified Han): its
/// letters and digits in order, and its words in sorted order.
fn spellings(name: &str) -> (String, Vec<String>) {
    let folded: String = norm(name).chars().map(super::script_fold::fold).collect();
    let mut words: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let joined = words.concat();
    words.sort();
    (joined, words)
}
fn same_spelling(a: &(String, Vec<String>), b: &(String, Vec<String>)) -> bool {
    !a.0.is_empty() && (a.0 == b.0 || a.1 == b.1)
}
/// Whether the recording credits one of the file's artists, by name, alias or spelling. A
/// fingerprint proves the audio, not who put it out: the same audio re-released under another
/// artist's name fingerprints alike, and must not take that artist's recording and releases.
fn credits_file(s: &Source, r: &MbRecording) -> bool {
    (0..s.artists.len()).map(|i| s.name(i)).any(|n| {
        let (key, want) = (norm(n), spellings(n));
        !key.is_empty()
            && r.credits.iter().any(|c| {
                [&c.credited, &c.name]
                    .into_iter()
                    .chain(&c.aliases)
                    .any(|x| norm(x) == key || same_spelling(&want, &spellings(x)) || alike(n, x))
            })
    })
}
fn claim(
    value: &str,
    name: &str,
    rule: &'static str,
    origin: &'static str,
    matches: impl IntoIterator<Item = &'static str>,
    sources: BTreeSet<String>,
    provenance: Value,
) -> Claim {
    Claim {
        provider: PROVIDER,
        id_type: "mbid",
        value: value.to_owned(),
        name: name.to_owned(),
        summary: "MusicBrainz",
        origin,
        rule,
        matcher: MATCHER,
        matches: matches.into_iter().collect(),
        sources,
        provenance,
    }
}

/// MusicBrainz and AcoustID answers that could prove still-unresolved entries, at most
/// `limit` of each.
pub fn pending(db: &TwilightDb, scope: IsrcScope, data: &MbData, limit: usize) -> DbResult<MbNeeds> {
    db.read(|c| {
        let tx = c.unchecked_transaction()?;
        let lib = load(&tx, scope, data.printing)?;
        let mut judge = Judge {
            data,
            asks: Asks::default(),
        };
        for (id, e) in &lib.entries {
            if explicit::wanted(&tx, id, e.kind, PROVIDER)?.is_some() {
                judge.judge(&tx, id, &lib)?;
            }
        }
        tx.commit()?;
        let take = |s: BTreeSet<String>| s.into_iter().take(limit).collect();
        let prints = judge
            .asks
            .prints
            .iter()
            .filter_map(|sid| lib.sources.get(sid)?.print.clone())
            .take(limit)
            .collect();
        Ok(MbNeeds {
            isrcs: take(judge.asks.isrcs),
            releases: take(judge.asks.releases),
            recordings: take(judge.asks.recordings),
            prints,
        })
    })
}

struct Isrc<'a> {
    scope: IsrcScope,
    data: &'a MbData,
    lib: Library,
}
impl Matcher for Isrc<'_> {
    const PROVIDER: &'static str = PROVIDER;
    fn entries(&mut self, tx: &Transaction<'_>) -> DbResult<Vec<(String, CatalogKind)>> {
        self.lib = load(tx, self.scope, self.data.printing)?;
        Ok(self.lib.entries.iter().map(|(id, e)| (id.clone(), e.kind)).collect())
    }
    fn prove(&mut self, tx: &Transaction<'_>, id: &str, _: CatalogKind) -> DbResult<Verdict> {
        Judge {
            data: self.data,
            asks: Asks::default(),
        }
        .judge(tx, id, &self.lib)
    }
}
/// Confirms every entry whose ISRCs prove one MusicBrainz identity, and attaches it to
/// identities confirmed by other evidence.
pub fn confirm(db: &TwilightDb, scope: IsrcScope, data: &MbData, now: i64) -> DbResult<IsrcReport> {
    explicit::confirm(
        db,
        &mut Isrc {
            scope,
            data,
            lib: Library::default(),
        },
        now,
    )
}
