//! AcoustID fingerprints of local files, for the ISRC pass: a file without ISRCs can still prove
//! its MusicBrainz recording when its audio matches one AcoustID knows. The engine decodes the
//! first two minutes of the track in short segments, Chromaprint (the same algorithm as
//! `fpcalc`) turns them into a fingerprint, and AcoustID names the recordings that carry this
//! audio. Each answer is cached by file, checked against the file's size and time, and asked
//! again after a month when it named nothing or a year when it did. One lookup a second at
//! most, and work pauses when the service refuses.
use super::*;
use crate::music_metadata_settings::AcoustidAccount;
use base64::Engine as _;
use rusty_chromaprint::{Configuration, FingerprintCompressor, Fingerprinter};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use twilight_db::music_identity::isrc::{self, PrintMatch, Printable};
use twilight_plugins::proxy::SafeFetchOptions;

pub(super) const CACHE_FILE: &str = "acoustid.json";
const USER_FILE: &str = "acoustid-user.json";
const LOOKUP_URL: &str = "https://api.acoustid.org/v2/lookup";
const LINK_URL: &str = "https://api.acoustid.org/v2/user/request_link";
const STATUS_URL: &str = "https://api.acoustid.org/v2/user/link_status";
/// How often a link waiting for the user's approval is checked.
const LINK_POLL: Duration = Duration::from_secs(5);
/// An unapproved link lasts this long when AcoustID does not say.
const LINK_LIFETIME_MS: i64 = 15 * 60 * 1000;
/// The name the user sees when approving the link; not the computer's name.
const DEVICE: &str = "Twilight Echo";
/// The application key AcoustID issued to Twilight Echo. Application keys identify the app and
/// ship with it; each user's own key comes from linking their AcoustID account.
const APP_KEY: &str = "aMsZIV6fO3";
const CACHE_LIMIT: usize = 100_000;
const RETRY_EMPTY_MS: i64 = 30 * 24 * 3600 * 1000;
const RETRY_FOUND_MS: i64 = 365 * 24 * 3600 * 1000;
/// AcoustID allows three requests a second; one is plenty for background work.
const REQUEST_GAP: Duration = Duration::from_millis(1000);
const THROTTLED_RETRIES: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];
const THROTTLED_PAUSE: Duration = Duration::from_secs(600);
const FAILED_PAUSE: Duration = Duration::from_secs(3600);
const REFUSED_PAUSE: Duration = Duration::from_secs(24 * 3600);
/// New fingerprints per round of the ISRC pass, so its other questions are not held up.
pub(super) const PRINTS_PER_ROUND: usize = 8;
/// `fpcalc` fingerprints the first two minutes, and so did the fingerprints AcoustID holds.
const PRINT_SECONDS: f64 = 120.0;
const SEGMENT_SECONDS: f64 = 15.0;
const MIN_SECONDS: f64 = 10.0;
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// The application key, unless AcoustID lookups are switched off.
pub(super) fn acoustid_client() -> Option<String> {
    let env = |n: &str| std::env::var(n).ok().filter(|s| !s.trim().is_empty());
    if env("TWILIGHT_ACOUSTID_ENABLED").is_some_and(|v| v.trim() == "0") {
        return None;
    }
    Some(env("TWILIGHT_ACOUSTID_CLIENT").map_or_else(|| APP_KEY.to_owned(), |s| s.trim().to_owned()))
}

/// Decoded 16-bit samples of one WAV segment, interleaved.
#[derive(Debug, PartialEq)]
struct Pcm {
    rate: u32,
    channels: u32,
    samples: Vec<i16>,
}
fn sample(v: f64) -> i16 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}
/// Reads the PCM WAV files the engine renders: 8 to 32-bit integers or floats, plain or
/// extensible.
fn read_wav(b: &[u8]) -> Result<Pcm, String> {
    let bad = |why: &str| format!("unreadable WAV segment: {why}");
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad("no RIFF header"));
    }
    let (mut fmt, mut data) = (None, None);
    let mut at = 12usize;
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body = at + 8;
        let end = body.saturating_add(size).min(b.len());
        match &b[at..at + 4] {
            b"fmt " => fmt = Some(&b[body..end]),
            b"data" => {
                data = Some(&b[body..end]);
                break;
            }
            _ => {}
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    let (f, d) = (fmt.ok_or_else(|| bad("no format"))?, data.ok_or_else(|| bad("no data"))?);
    if f.len() < 16 {
        return Err(bad("short format"));
    }
    let word = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
    let mut tag = word(0);
    let channels = u32::from(word(2));
    let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
    let bits = word(14);
    if tag == 0xfffe {
        if f.len() < 26 {
            return Err(bad("short extensible format"));
        }
        tag = word(24);
    }
    let width = usize::from(bits / 8);
    if channels == 0 || rate == 0 || width == 0 || bits % 8 != 0 {
        return Err(bad("empty format"));
    }
    let frame = width * channels as usize;
    let d = &d[..d.len() / frame * frame];
    let samples = match (tag, bits) {
        (1, 8) => d.iter().map(|&x| (i16::from(x) - 128) << 8).collect(),
        (1, 16) => d.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect(),
        (1, 24) => d.chunks_exact(3).map(|x| i16::from_le_bytes([x[1], x[2]])).collect(),
        (1, 32) => d.chunks_exact(4).map(|x| i16::from_le_bytes([x[2], x[3]])).collect(),
        (3, 32) => d
            .chunks_exact(4)
            .map(|x| sample(f64::from(f32::from_le_bytes([x[0], x[1], x[2], x[3]]))))
            .collect(),
        (3, 64) => d
            .chunks_exact(8)
            .map(|x| sample(f64::from_le_bytes(x.try_into().unwrap_or([0; 8]))))
            .collect(),
        _ => return Err(format!("unsupported WAV samples (format {tag}, {bits} bits)")),
    };
    Ok(Pcm {
        rate,
        channels,
        samples,
    })
}

/// Chromaprint over consecutive segments of one track.
struct Printer {
    config: Configuration,
    inner: Fingerprinter,
    format: Option<(u32, u32)>,
}
impl Printer {
    fn new() -> Self {
        // Algorithm 2, the one `fpcalc` uses and AcoustID indexes.
        let config = Configuration::preset_test2();
        let inner = Fingerprinter::new(&config);
        Self {
            config,
            inner,
            format: None,
        }
    }
    fn feed(&mut self, pcm: &Pcm) -> Result<(), String> {
        let format = (pcm.rate, pcm.channels);
        match self.format {
            None => {
                self.inner
                    .start(pcm.rate, pcm.channels)
                    .map_err(|e| format!("cannot fingerprint this audio: {e:?}"))?;
                self.format = Some(format);
            }
            Some(f) if f != format => return Err("segments differ in format".into()),
            Some(_) => {}
        }
        self.inner.consume(&pcm.samples);
        Ok(())
    }
    /// The compressed fingerprint in `fpcalc`'s text form.
    fn finish(mut self) -> Result<String, String> {
        if self.format.is_none() {
            return Err("no audio".into());
        }
        self.inner.finish();
        let raw = self.inner.fingerprint();
        if raw.is_empty() {
            return Err("audio too short to fingerprint".into());
        }
        let packed = FingerprintCompressor::from(&self.config).compress(raw);
        Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(packed))
    }
}

/// The fingerprint of a track's first two minutes. Blocks while the engine decodes.
fn fingerprint(job: &Printable, dir: &Path) -> Result<String, String> {
    let span = job.end.map_or(job.seconds, |e| e - job.start);
    // The engine refuses a segment past the decodable audio, and a track's stated length can
    // run a little long, so a short track leaves out its last second.
    let length = if span > PRINT_SECONDS + 1.0 {
        PRINT_SECONDS
    } else {
        span - 1.0
    };
    if !(length >= MIN_SECONDS) {
        return Err(format!("track too short ({span:.1} s)"));
    }
    let out = dir.join("segment.wav");
    let mut printer = Printer::new();
    let mut at = 0.0;
    while at < length {
        let to = (at + SEGMENT_SECONDS).min(length);
        if let Err(error) =
            Engine::render_pcm_segment_to_file(&job.path, &out, job.start + at, job.start + to, 0.0)
        {
            // Audio that ends early still leaves a usable fingerprint.
            if at >= 2.0 * SEGMENT_SECONDS {
                break;
            }
            return Err(format!("decoding failed: {error}"));
        }
        let bytes = std::fs::read(&out).map_err(|e| format!("segment unreadable: {e}"))?;
        printer.feed(&read_wav(&bytes)?)?;
        at = to;
    }
    let _ = std::fs::remove_file(&out);
    printer.finish()
}

/// What AcoustID said about one file, and which version of the file.
#[derive(Clone, Serialize, Deserialize)]
struct Printed {
    at: i64,
    size: u64,
    modified: i64,
    #[serde(default)]
    matches: Vec<PrintMatch>,
    /// The file could not be fingerprinted, or AcoustID could not use its fingerprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}
#[derive(Default, Serialize, Deserialize)]
pub(super) struct PrintCache {
    #[serde(default)]
    files: BTreeMap<String, Printed>,
}
fn cache_key(job: &Printable) -> String {
    if job.start > 0.0 {
        format!("{}#{:.3}", job.path, job.start)
    } else {
        job.path.clone()
    }
}
/// The file's size and modification time, or nothing when it is gone.
fn stat(path: &str) -> Option<(u64, i64)> {
    let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Some((meta.len(), modified))
}
impl PrintCache {
    pub(super) fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub(super) fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if self.files.len() > CACHE_LIMIT {
            let mut ages: Vec<_> = self.files.iter().map(|(k, v)| (v.at, k.clone())).collect();
            ages.sort();
            for (_, k) in ages.into_iter().take(self.files.len() - CACHE_LIMIT) {
                self.files.remove(&k);
            }
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)
    }
    /// The cached matches of this version of the file, while fresh.
    fn known(&self, job: &Printable, file: (u64, i64), now: i64) -> Option<Vec<PrintMatch>> {
        let p = self.files.get(&cache_key(job))?;
        let wait = if p.matches.is_empty() { RETRY_EMPTY_MS } else { RETRY_FOUND_MS };
        ((p.size, p.modified) == file && now - p.at < wait).then(|| p.matches.clone())
    }
    fn record(&mut self, job: &Printable, file: (u64, i64), matches: Vec<PrintMatch>, failed: Option<String>) {
        let printed = Printed {
            at: now_epoch_ms(),
            size: file.0,
            modified: file.1,
            matches,
            failed,
        };
        self.files.insert(cache_key(job), printed);
    }
}

fn load_account(data_dir: &Path) -> AcoustidAccount {
    std::fs::read(data_dir.join(USER_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn save_account(data_dir: &Path, account: &AcoustidAccount) -> std::io::Result<()> {
    let path = data_dir.join(USER_FILE);
    if account.state.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(account)?)?;
    std::fs::rename(tmp, path)
}
/// An AcoustID time such as `2026-12-01T12:15:00+00:00`, in epoch ms.
fn epoch_ms(v: &Value) -> Option<i64> {
    let t = chrono::DateTime::parse_from_rfc3339(v.as_str()?).ok()?;
    Some(t.timestamp_millis())
}

enum Lookup {
    Found(Vec<PrintMatch>),
    /// AcoustID cannot use this fingerprint or length; the file is not asked again for a while.
    Unusable(String),
    Throttled(String),
    /// The keys were refused, or AcoustID wants the user's own key; nothing more can be asked
    /// until that changes.
    Refused(String),
    Failed(String),
}

impl TwilightRuntime {
    /// The application key while the user keeps AcoustID lookups on.
    pub(super) fn acoustid_on(&self) -> Option<String> {
        let on = self.app.settings().snapshot().music_identification.acoustid != Some(false);
        on.then(acoustid_client).flatten()
    }
    /// The user's AcoustID link as last known; no network.
    pub fn acoustid_account(&self) -> AcoustidAccount {
        load_account(&self.config.paths.data_dir)
    }
    /// Asks AcoustID for a link the user approves on acoustid.org, keeps the key it gives,
    /// and watches for the approval.
    pub async fn acoustid_link(&self) -> CoreResult<AcoustidAccount> {
        let locale = self.app().resolved_locale();
        let failed = |why: String| {
            CoreError::Conflict(crate::i18n::pick(locale, "AcoustID 暂时无法关联：", "AcoustID could not start linking: ").to_owned() + &why)
        };
        let client = acoustid_client().ok_or_else(|| failed("disabled".into()))?;
        let (_, body) = self
            .acoustid_post(LINK_URL, &client, None, &[("device", DEVICE)])
            .await
            .map_err(failed)?;
        let user = &body["user"];
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
        let account = AcoustidAccount {
            state: "pending".into(),
            key: text(&user["apikey"]),
            link_url: text(&user["link"]["url"]),
            link_code: text(&user["link"]["code"]),
            link_expires: epoch_ms(&user["link"]["expires"]).unwrap_or(now_epoch_ms() + LINK_LIFETIME_MS),
        };
        if body["status"].as_str() != Some("ok") || account.key.is_empty() || !account.link_url.starts_with("https://") {
            let why = body["error"]["message"].as_str().unwrap_or("unexpected answer");
            return Err(failed(why.to_owned()));
        }
        save_account(&self.config.paths.data_dir, &account)?;
        self.watch_acoustid_link();
        Ok(account)
    }
    /// Forgets the user's key; lookups go on with the application key alone while AcoustID
    /// allows that.
    pub fn acoustid_unlink(&self) -> CoreResult<()> {
        if let Some(task) = self.apple_identity.lock().acoustid_link_task.take() {
            task.abort();
        }
        save_account(&self.config.paths.data_dir, &AcoustidAccount::default())?;
        Ok(())
    }
    fn watch_acoustid_link(&self) {
        let weak = self.weak.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(LINK_POLL).await;
                let (Some(rt), Some(client)) = (weak.upgrade(), acoustid_client()) else {
                    return;
                };
                let account = match rt.acoustid_check_link(&client).await {
                    Some(account) => account,
                    None => rt.acoustid_account(),
                };
                if !account.pending() {
                    return;
                }
            }
        });
        if let Some(old) = self.apple_identity.lock().acoustid_link_task.replace(task) {
            old.abort();
        }
    }
    /// Asks AcoustID about the stored key once and keeps what it says. A key the user
    /// declined, revoked or let expire is dropped; an approved one resumes the lookups.
    async fn acoustid_check_link(&self, client: &str) -> Option<AcoustidAccount> {
        let dir = self.config.paths.data_dir.clone();
        let mut account = load_account(&dir);
        if account.key.is_empty() {
            return None;
        }
        let state = if account.pending() && now_epoch_ms() > account.link_expires {
            "expired".to_owned()
        } else {
            let (_, body) = self.acoustid_post(STATUS_URL, client, Some(&account.key), &[]).await.ok()?;
            body["key"]["state"].as_str()?.to_owned()
        };
        if state == account.state {
            return Some(account);
        }
        match state.as_str() {
            "approved" => {
                account.link_url.clear();
                account.link_code.clear();
                account.link_expires = 0;
            }
            "pending" => {}
            _ => account.key.clear(),
        }
        account.state = state;
        if let Err(error) = save_account(&dir, &account) {
            warn!(%error, "AcoustID link not saved");
        }
        tracing::info!(state = %account.state, "AcoustID account link");
        if account.linked() {
            self.apple_identity.lock().acoustid_paused_until = None;
            self.refresh_apple_identities();
        }
        Some(account)
    }
    /// One AcoustID call, with the keys in headers as AcoustID recommends and in the form for
    /// older servers. The status and the answer, or why there was none.
    async fn acoustid_post(
        &self,
        url: &str,
        client: &str,
        user: Option<&str>,
        pairs: &[(&str, &str)],
    ) -> Result<(u16, Value), String> {
        let body = {
            let mut form = url::form_urlencoded::Serializer::new(String::new());
            form.append_pair("client", client);
            if let Some(user) = user {
                form.append_pair("user", user);
            }
            form.append_pair("format", "json");
            for (k, v) in pairs {
                form.append_pair(k, v);
            }
            form.finish().into_bytes()
        };
        let agent = self
            .musicbrainz_agent()
            .unwrap_or_else(|| "TwilightEcho/1.3.1".to_owned());
        let mut headers = vec![
            ("User-Agent".to_owned(), agent),
            ("Accept".to_owned(), "application/json".to_owned()),
            (
                "Content-Type".to_owned(),
                "application/x-www-form-urlencoded".to_owned(),
            ),
            ("Acoustid-App-Key".to_owned(), client.to_owned()),
        ];
        if let Some(user) = user {
            headers.push(("Acoustid-User-Key".to_owned(), user.to_owned()));
        }
        let opts = SafeFetchOptions {
            max_bytes: MAX_BYTES,
            ..Default::default()
        };
        let r = self
            .http
            .request_safe(reqwest::Method::POST, url, &headers, Some(body), opts)
            .await
            .map_err(|e| e.to_string())?;
        let value = serde_json::from_slice(&r.body).map_err(|_| format!("HTTP {}", r.status))?;
        Ok((r.status, value))
    }
    /// Answers what it can of `jobs`: from the cache, then by fingerprinting at most a round's
    /// worth of files and asking AcoustID, unless AcoustID is paused. Matches go into `found`
    /// by source. Returns how many jobs were answered, and a pause when AcoustID refused.
    pub(super) async fn acoustid_prints(
        &self,
        jobs: &[Printable],
        cache: &mut PrintCache,
        found: &mut HashMap<String, Vec<PrintMatch>>,
    ) -> (usize, Option<(String, Duration)>) {
        let files = {
            let paths: Vec<String> = jobs.iter().map(|j| j.path.clone()).collect();
            tokio::task::spawn_blocking(move || paths.iter().map(|p| stat(p)).collect::<Vec<_>>())
                .await
                .unwrap_or_default()
        };
        let now = now_epoch_ms();
        let mut answered = 0;
        let mut fresh = Vec::new();
        for (job, file) in jobs.iter().zip(files) {
            match file {
                // A file that is gone proves nothing this pass, and is not remembered.
                None => {
                    found.insert(job.source.clone(), Vec::new());
                    answered += 1;
                }
                Some(file) => match cache.known(job, file, now) {
                    Some(matches) => {
                        found.insert(job.source.clone(), matches);
                        answered += 1;
                    }
                    None => fresh.push((job, file)),
                },
            }
        }
        let paused = self
            .apple_identity
            .lock()
            .acoustid_paused_until
            .is_some_and(|t| Instant::now() < t);
        let Some(client) = self.acoustid_on().filter(|_| !paused) else {
            return (answered, None);
        };
        if fresh.is_empty() {
            return (answered, None);
        }
        let mut account = self.acoustid_account();
        // A link approved while the app was closed.
        if account.pending() {
            account = self.acoustid_check_link(&client).await.unwrap_or(account);
        }
        let user = account.linked().then_some(account.key);
        let mut last: Option<Instant> = None;
        for (job, file) in fresh.into_iter().take(PRINTS_PER_ROUND) {
            if self.apple_scope().is_none() {
                break;
            }
            let printed = {
                let job = job.clone();
                tokio::task::spawn_blocking(move || {
                    let dir = tempfile::Builder::new()
                        .prefix("twilight-acoustid-")
                        .tempdir()
                        .map_err(|e| format!("no scratch folder: {e}"))?;
                    fingerprint(&job, dir.path())
                })
                .await
                .unwrap_or_else(|e| Err(format!("fingerprinting stopped: {e}")))
            };
            let print = match printed {
                Ok(print) => print,
                Err(reason) => {
                    tracing::debug!(path = %job.path, %reason, "AcoustID fingerprint skipped");
                    cache.record(job, file, Vec::new(), Some(reason));
                    found.insert(job.source.clone(), Vec::new());
                    answered += 1;
                    continue;
                }
            };
            if let Some(t) = last {
                tokio::time::sleep((t + REQUEST_GAP).saturating_duration_since(Instant::now())).await;
            }
            let mut lookup = Lookup::Throttled(String::new());
            for wait in std::iter::once(Duration::ZERO).chain(THROTTLED_RETRIES) {
                if !matches!(lookup, Lookup::Throttled(_)) {
                    break;
                }
                tokio::time::sleep(wait).await;
                last = Some(Instant::now());
                lookup = self
                    .acoustid_lookup(&client, user.as_deref(), &print, job.seconds)
                    .await;
            }
            match lookup {
                Lookup::Found(matches) => {
                    cache.record(job, file, matches.clone(), None);
                    found.insert(job.source.clone(), matches);
                }
                Lookup::Unusable(reason) => {
                    cache.record(job, file, Vec::new(), Some(reason));
                    found.insert(job.source.clone(), Vec::new());
                }
                Lookup::Throttled(reason) => return (answered, Some((reason, THROTTLED_PAUSE))),
                Lookup::Refused(reason) => {
                    // A key the user revoked or let lapse is dropped; lookups go on without it.
                    let dropped = user.is_some()
                        && self.acoustid_check_link(&client).await.is_some_and(|a| !a.linked());
                    let wait = if dropped { THROTTLED_PAUSE } else { REFUSED_PAUSE };
                    return (answered, Some((reason, wait)));
                }
                Lookup::Failed(reason) => return (answered, Some((reason, FAILED_PAUSE))),
            }
            answered += 1;
        }
        (answered, None)
    }
    async fn acoustid_lookup(
        &self,
        client: &str,
        user: Option<&str>,
        print: &str,
        seconds: f64,
    ) -> Lookup {
        let duration = format!("{}", seconds.round().max(1.0) as u64);
        let pairs = [
            ("meta", "recordingids"),
            ("duration", duration.as_str()),
            ("fingerprint", print),
        ];
        let (status, body) = match self.acoustid_post(LOOKUP_URL, client, user, &pairs).await {
            Ok(answer) => answer,
            Err(reason) if reason == "HTTP 429" || reason == "HTTP 503" => {
                return Lookup::Throttled(reason);
            }
            Err(reason) => return Lookup::Failed(reason),
        };
        if let Some(matches) = isrc::parse_acoustid(&body) {
            return Lookup::Found(matches);
        }
        let code = body["error"]["code"].as_i64();
        let reason = format!(
            "AcoustID HTTP {status} error {}: {}",
            code.unwrap_or(0),
            body["error"]["message"].as_str().unwrap_or("")
        );
        match code {
            Some(13 | 14) => Lookup::Throttled(reason),
            _ if status == 429 || status == 503 => Lookup::Throttled(reason),
            // Missing parameter, invalid fingerprint, invalid duration.
            Some(2 | 3 | 8) => Lookup::Unusable(reason),
            // Invalid application or user key, not allowed, unknown application, user key
            // required.
            Some(4 | 6 | 12 | 17 | 21) => Lookup::Refused(reason),
            _ => Lookup::Failed(reason),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(tag: u16, channels: u16, rate: u32, bits: u16, extensible: bool, data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        let fmt_len: u32 = if extensible { 40 } else { 16 };
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(4 + 8 + fmt_len + 8 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVE");
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&fmt_len.to_le_bytes());
        b.extend_from_slice(&(if extensible { 0xfffe } else { tag }).to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        let align = channels * bits / 8;
        b.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
        b.extend_from_slice(&align.to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        if extensible {
            b.extend_from_slice(&22u16.to_le_bytes());
            b.extend_from_slice(&bits.to_le_bytes());
            b.extend_from_slice(&3u32.to_le_bytes());
            b.extend_from_slice(&u32::from(tag).to_le_bytes());
            b.extend_from_slice(&[0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
        }
        if tag == 3 {
            b.extend_from_slice(b"fact");
            b.extend_from_slice(&4u32.to_le_bytes());
            b.extend_from_slice(&0u32.to_le_bytes());
        }
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(data);
        b
    }

    #[test]
    fn reads_the_engine_wav_formats() {
        let s16: Vec<u8> = [1000i16, -2000, 32767, -32768].iter().flat_map(|v| v.to_le_bytes()).collect();
        let pcm = read_wav(&wav(1, 2, 44100, 16, false, &s16)).unwrap();
        assert_eq!((pcm.rate, pcm.channels), (44100, 2));
        assert_eq!(pcm.samples, vec![1000, -2000, 32767, -32768]);

        let s24 = [0x00, 0xe8, 0x03, 0x00, 0x30, 0xf8];
        assert_eq!(read_wav(&wav(1, 1, 96000, 24, true, &s24)).unwrap().samples, vec![1000, -2000]);

        let s32: Vec<u8> = [1000i32 << 16, -2000 << 16].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(read_wav(&wav(1, 2, 48000, 32, true, &s32)).unwrap().samples, vec![1000, -2000]);

        let f32s: Vec<u8> = [0.5f32, -1.5, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let pcm = read_wav(&wav(3, 1, 352800, 32, false, &f32s)).unwrap();
        assert_eq!(pcm.samples, vec![16384, -32768, 0]);
        assert_eq!(read_wav(&wav(3, 1, 352800, 32, true, &f32s)).unwrap().samples, pcm.samples);

        assert!(read_wav(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(read_wav(&wav(1, 1, 44100, 12, false, &[0, 0])).is_err());
    }

    /// A tune of a few seconds' notes with an overtone and a little noise.
    fn tune(rate: u32, channels: u16, seconds: u32) -> Vec<u8> {
        let notes = [261.63, 329.63, 392.0, 523.25, 440.0, 349.23, 293.66, 246.94];
        let mut seed = 0x2545_f491_u32;
        let mut out = Vec::new();
        for n in 0..rate * seconds {
            let t = f64::from(n) / f64::from(rate);
            let f = notes[(t * 2.0) as usize % notes.len()];
            let g = notes[(t * 0.5) as usize % notes.len()] / 2.0;
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = f64::from(seed) / f64::from(u32::MAX) - 0.5;
            let v = 0.4 * (std::f64::consts::TAU * f * t).sin()
                + 0.2 * (std::f64::consts::TAU * g * t).sin()
                + 0.1 * (std::f64::consts::TAU * 2.0 * f * t).sin()
                + 0.02 * noise;
            for _ in 0..channels {
                out.extend_from_slice(&sample(v).to_le_bytes());
            }
        }
        out
    }

    fn print_of(file: &[u8], segments: usize) -> String {
        let pcm = read_wav(file).unwrap();
        let mut printer = Printer::new();
        let frame = pcm.channels as usize;
        let per = pcm.samples.len() / frame / segments * frame;
        for part in pcm.samples.chunks(per.max(frame)) {
            printer
                .feed(&Pcm {
                    rate: pcm.rate,
                    channels: pcm.channels,
                    samples: part.to_vec(),
                })
                .unwrap();
        }
        printer.finish().unwrap()
    }

    #[test]
    fn segments_print_like_one_stream() {
        let file = wav(1, 2, 44100, 16, false, &tune(44100, 2, 40));
        let whole = print_of(&file, 1);
        assert_eq!(print_of(&file, 7), whole);
        // Algorithm 2 is written as 1 in the header, as `fpcalc` does.
        assert!(whole.starts_with("AQ"), "{whole}");
    }

    fn fpcalc(path: &Path, raw: bool) -> String {
        let exe = std::env::var("FPCALC").expect("FPCALC names fpcalc.exe");
        let mut cmd = std::process::Command::new(exe);
        if raw {
            cmd.arg("-raw");
        }
        let out = cmd.arg("-length").arg("120").arg(path).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.lines()
            .find_map(|l| l.strip_prefix("FINGERPRINT="))
            .unwrap_or_else(|| panic!("fpcalc said {text}"))
            .to_owned()
    }
    fn raw_print(file: &[u8]) -> Vec<u32> {
        let pcm = read_wav(file).unwrap();
        let config = Configuration::preset_test2();
        let mut p = Fingerprinter::new(&config);
        p.start(pcm.rate, pcm.channels).unwrap();
        p.consume(&pcm.samples);
        p.finish();
        p.fingerprint().to_vec()
    }
    /// Share of equal bits over the shorter print.
    fn similarity(a: &[u32], b: &[u32]) -> f64 {
        let n = a.len().min(b.len());
        let diff: u32 = a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum();
        1.0 - f64::from(diff) / (32.0 * n as f64)
    }

    /// Run with `FPCALC=<fpcalc.exe> cargo test -p twilight-core acoustid -- --ignored`.
    #[test]
    #[ignore = "needs fpcalc"]
    fn prints_match_fpcalc() {
        let dir = tempfile::tempdir().unwrap();
        // Audio already at Chromaprint's rate needs no resampling: the prints are the same.
        let native = dir.path().join("native.wav");
        let file = wav(1, 1, 11025, 16, false, &tune(11025, 1, 60));
        std::fs::write(&native, &file).unwrap();
        assert_eq!(print_of(&file, 4), fpcalc(&native, false));
        // Resamplers differ slightly; the prints still agree closely.
        for (rate, channels) in [(44100, 2), (96000, 2), (352800, 2)] {
            let path = dir.path().join(format!("{rate}.wav"));
            let file = wav(1, channels, rate, 16, false, &tune(rate, channels, 60));
            std::fs::write(&path, &file).unwrap();
            let theirs: Vec<u32> = fpcalc(&path, true).split(',').map(|v| v.trim().parse::<i64>().unwrap() as u32).collect();
            let ours = raw_print(&file);
            let s = similarity(&ours, &theirs);
            eprintln!("{rate} Hz: {} vs {} items, {:.3} similar", ours.len(), theirs.len(), s);
            assert!(s > 0.9, "{rate} Hz prints differ ({s:.3})");
        }
    }
}
