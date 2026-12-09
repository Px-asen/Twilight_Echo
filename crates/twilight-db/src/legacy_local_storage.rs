//! Import selected renderer preferences from a private copy of Chromium LevelDB.
//! The source profile is never opened by LevelDB, which may recover logs on open.
use crate::{
    DbError, DbResult, TwilightDb,
    collection_view::{Kind, Sort, State},
};
use rusqlite::{OptionalExtension, params};
use rusty_leveldb::{DB, Options};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const COLLECTION_KEY: &str = "twilight-echo:library-collection-view:v1";
const RECEIPT: &str = "migration:chromium-collection-view:v1";

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub found: bool,
    pub imported: usize,
    pub retained_native: usize,
    /// Optional preferences must not prevent importing songs and playlists.
    pub error: Option<String>,
}

/// Chromium stores strings with byte 0 for little-endian UTF-16 and byte 1 for Latin-1.
fn decode_string(bytes: &[u8]) -> Option<String> {
    let (format, body) = bytes.split_first()?;
    match format {
        1 => Some(body.iter().map(|b| char::from(*b)).collect()),
        0 if body.len().is_multiple_of(2) => String::from_utf16(
            &body
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .ok(),
        _ => None,
    }
}

fn storage_key(format: u8, name: &str) -> Vec<u8> {
    // Production Electron uses loadFile; dev-server and embedded web origins do not own this key.
    let mut key = b"_file://\0".to_vec();
    key.push(format);
    if format == 1 {
        key.extend_from_slice(name.as_bytes());
    } else {
        key.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
    }
    key
}

type FileStamp = BTreeMap<PathBuf, (u64, SystemTime)>;
fn files(source: &Path) -> DbResult<FileStamp> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let label = name.to_string_lossy();
        if label == "LOCK" || label == "LOG" || label.starts_with("LOG.old") {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(DbError::Sync(
                "Chromium storage snapshot contains a symbolic link".into(),
            ));
        }
        if !kind.is_file() {
            continue;
        }
        let metadata = entry.metadata()?;
        files.insert(PathBuf::from(name), (metadata.len(), metadata.modified()?));
    }
    Ok(files)
}

fn read_copy(source: &Path, name: &str) -> DbResult<Option<String>> {
    let before = files(source)?;
    let snapshot = tempfile::tempdir()?;
    for name in before.keys() {
        fs::copy(source.join(name), snapshot.path().join(name))?;
    }
    if before != files(source)? {
        return Err(DbError::Sync(
            "Electron Local Storage changed while copying; retry after it settles".into(),
        ));
    }
    let mut legacy = DB::open(
        snapshot.path(),
        Options {
            create_if_missing: false,
            paranoid_checks: true,
            ..Default::default()
        },
    )
    .map_err(|e| DbError::Sync(format!("Could not read Chromium Local Storage copy: {e}")))?;
    if legacy.get(b"VERSION").as_deref() != Some(b"1".as_slice()) {
        return Err(DbError::Sync(
            "Unsupported Chromium Local Storage version".into(),
        ));
    }
    let encoded = legacy
        .get(&storage_key(1, name))
        .or_else(|| legacy.get(&storage_key(0, name)));
    match encoded {
        None => Ok(None),
        Some(bytes) => decode_string(&bytes)
            .map(Some)
            .ok_or_else(|| DbError::Sync("Invalid Chromium preference string encoding".into())),
    }
}

fn normalize(value: &serde_json::Value) -> State {
    State {
        sort: value
            .get("sort")
            .and_then(serde_json::Value::as_str)
            .and_then(|key| Sort::ALL.into_iter().find(|s| s.key() == key))
            .unwrap_or_default(),
        genre: value
            .get("genre")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_owned),
    }
}

/// One-way initial migration. Existing native records always win, including defaults saved by users.
fn import_collections(db: &TwilightDb, root: &Path) -> DbResult<ImportReport> {
    let source = root.join("Local Storage/leveldb");
    if !source.join("CURRENT").is_file() {
        return Ok(ImportReport::default());
    }
    if crate::personal::get_app_kv_domain(db, RECEIPT)?.is_some() {
        return Ok(ImportReport {
            found: true,
            ..Default::default()
        });
    }
    let raw = match read_copy(&source, COLLECTION_KEY) {
        Ok(Some(raw)) => raw,
        Ok(None) => {
            return Ok(ImportReport {
                found: true,
                ..Default::default()
            });
        }
        Err(e) => {
            return Ok(ImportReport {
                found: true,
                error: Some(e.to_string()),
                ..Default::default()
            });
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(e) => {
            return Ok(ImportReport {
                found: true,
                error: Some(format!("Invalid collection preference JSON: {e}")),
                ..Default::default()
            });
        }
    };
    let mut records = Vec::new();
    for kind in [Kind::Albums, Kind::Artists] {
        if let Some(value) = value.get(kind.key()) {
            records.push((
                format!("library-collection-view:{}", kind.key()),
                serde_json::to_string(&normalize(value))?,
            ));
        }
    }
    if records.is_empty() {
        return Ok(ImportReport {
            found: true,
            ..Default::default()
        });
    }
    let root = root.to_string_lossy().into_owned();
    db.write(move|tx| {
        let mut report=ImportReport{found:true,..Default::default()};
        if tx.query_row("SELECT 1 FROM app_kv_domains WHERE domain=?1",[RECEIPT],|r|r.get::<_,i32>(0)).optional()?.is_some() {return Ok(report);}
        let now=crate::library::now_epoch_ms();
        for (domain,payload) in &records {
            let inserted=tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO NOTHING",params![domain,payload,now])?;
            report.imported+=inserted;
            report.retained_native+=usize::from(inserted==0);
        }
        tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3)",params![RECEIPT,serde_json::to_string(&serde_json::json!({"root":root,"origin":"file://","key":COLLECTION_KEY,"imported":report.imported,"retainedNative":report.retained_native}))?,now])?;
        Ok(report)
    })
}

pub fn import(db: &TwilightDb, root: &Path) -> DbResult<ImportReport> {
    let mut report = import_collections(db, root)?;
    let source = root.join("Local Storage/leveldb");
    const RECEIPT_VIEW: &str = "migration:chromium-playlist-view:v2";
    const KEY: &str = "twilight-echo:library-view-preferences:v2";
    if !source.join("CURRENT").is_file()
        || crate::personal::get_app_kv_domain(db, RECEIPT_VIEW)?.is_some()
    {
        return Ok(report);
    }
    let imported = (|| -> DbResult<(usize, usize)> {
        let Some(raw) = read_copy(&source, KEY)? else {
            return Ok((0, 0));
        };
        let document: serde_json::Value = serde_json::from_str(&raw)?;
        let records = document
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| key.starts_with("playlists:playlist:"))
            .map(|(key, value)| {
                Ok((
                    key.clone(),
                    serde_json::to_string(&crate::album_view::AlbumViewState::normalize_playlist(
                        value,
                    ))?,
                ))
            })
            .collect::<DbResult<Vec<_>>>()?;
        if records.is_empty() {
            return Ok((0, 0));
        }
        db.write(|tx|{
            let current:Option<String>=tx.query_row("SELECT payload_json FROM app_kv_domains WHERE domain=?1",[KEY],|r|r.get(0)).optional()?;
            let current:serde_json::Value=current.map(|v|serde_json::from_str(&v)).transpose()?.unwrap_or_default();
            let (mut added,mut kept)=(0,0);let now=crate::library::now_epoch_ms();
            for (key,value) in records {
                if current.get(&key).is_some(){kept+=1;continue;}
                let n=tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO NOTHING",params![key,value,now])?;
                added+=n;kept+=usize::from(n==0);
            }
            tx.execute("INSERT INTO app_kv_domains(domain,revision,payload_json,updated_at) VALUES(?1,1,?2,?3) ON CONFLICT(domain) DO NOTHING",params![RECEIPT_VIEW,serde_json::json!({"root":root.to_string_lossy(),"origin":"file://","key":KEY}).to_string(),now])?;
            Ok((added,kept))
        })
    })();
    match imported {
        Ok((n, k)) => {
            report.imported += n;
            report.retained_native += k;
        }
        Err(e) => {
            report.error = Some(e.to_string());
        }
    }
    Ok(report)
}
