//! Atomic JSON persistence with `.tmp` staging, `.bak` recovery, `.corrupt`
//! forensic preservation, and linear nesting depth checks.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{MediaError, PersistentJsonCorruptDetails, Result};

/// Maximum JSON container nesting depth permitted before refusing parse/write.
pub const MAX_JSON_NESTING_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct JsonFileOptions<'a> {
    pub label: &'a str,
    pub max_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonFileLoadResult<T> {
    Missing,
    Loaded(T),
    Recovered {
        value: T,
        corrupt_copy_path: Option<PathBuf>,
        restore_error: Option<String>,
    },
}

#[derive(Debug)]
enum JsonCandidate<T> {
    Missing,
    Loaded(T),
    Invalid(String),
}

pub fn backup_path_for(file_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.bak", file_path.display()))
}

pub fn corrupt_path_for(file_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.corrupt", file_path.display()))
}

fn temporary_path_for(file_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.tmp", file_path.display()))
}

/// Checks JSON nesting linearly without allocating a parsed tree, skipping
/// string literals and escaped characters.
pub fn is_json_nesting_within_limit(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => in_string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > MAX_JSON_NESTING_DEPTH {
                        return false;
                    }
                }
                b'}' | b']' => {
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
        }
        i += 1;
    }
    true
}

pub fn parse_json_with_nesting_limit<T: DeserializeOwned>(raw: &str, label: &str) -> Result<T> {
    if !is_json_nesting_within_limit(raw) {
        return Err(MediaError::LimitExceeded(format!(
            "{label} is too deeply nested"
        )));
    }
    serde_json::from_str::<T>(raw)
        .map_err(|_| MediaError::InvalidInput(format!("{label} is not valid JSON")))
}

fn read_json_candidate<T, F>(
    file_path: &Path,
    options: JsonFileOptions<'_>,
    validate: &F,
) -> JsonCandidate<T>
where
    T: DeserializeOwned,
    F: Fn(&T) -> bool,
{
    let meta = match fs::metadata(file_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return JsonCandidate::Missing,
        Err(err) => return JsonCandidate::Invalid(err.to_string()),
    };

    if meta.len() == 0 {
        return JsonCandidate::Invalid("file is empty".to_string());
    }
    if meta.len() as usize > options.max_bytes {
        return JsonCandidate::Invalid("file is too large".to_string());
    }

    let raw = match fs::read_to_string(file_path) {
        Ok(s) => s,
        Err(err) => return JsonCandidate::Invalid(err.to_string()),
    };

    if raw.len() > options.max_bytes {
        return JsonCandidate::Invalid("file is too large".to_string());
    }
    if !is_json_nesting_within_limit(&raw) {
        return JsonCandidate::Invalid("JSON is too deeply nested".to_string());
    }

    let parsed = match serde_json::from_str::<T>(&raw) {
        Ok(v) => v,
        Err(err) => return JsonCandidate::Invalid(err.to_string()),
    };

    if !validate(&parsed) {
        return JsonCandidate::Invalid("JSON structure is invalid".to_string());
    }

    JsonCandidate::Loaded(parsed)
}

fn preserve_corrupt_copy(file_path: &Path) -> Option<PathBuf> {
    if !file_path.exists() {
        return None;
    }
    let corrupt_path = corrupt_path_for(file_path);
    let _ = fs::remove_file(&corrupt_path);
    fs::copy(file_path, &corrupt_path)
        .ok()
        .map(|_| corrupt_path)
}

fn candidate_error<T>(candidate: &JsonCandidate<T>) -> String {
    match candidate {
        JsonCandidate::Invalid(msg) => msg.clone(),
        JsonCandidate::Missing => "file is missing".to_string(),
        JsonCandidate::Loaded(_) => String::new(),
    }
}

pub fn load_json_file_with_backup<T, F>(
    file_path: &Path,
    options: JsonFileOptions<'_>,
    validate: F,
) -> Result<JsonFileLoadResult<T>>
where
    T: DeserializeOwned,
    F: Fn(&T) -> bool,
{
    let primary = read_json_candidate(file_path, options, &validate);
    if let JsonCandidate::Loaded(value) = primary {
        return Ok(JsonFileLoadResult::Loaded(value));
    }

    let backup_path = backup_path_for(file_path);
    let backup = read_json_candidate(&backup_path, options, &validate);
    if let JsonCandidate::Loaded(value) = backup {
        let corrupt_copy_path = if matches!(primary, JsonCandidate::Invalid(_)) {
            preserve_corrupt_copy(file_path)
        } else {
            None
        };
        let mut restore_error = None;
        if let Some(parent) = file_path.parent()
            && !parent.as_os_str().is_empty()
            && let Err(err) = fs::create_dir_all(parent)
        {
            restore_error = Some(err.to_string());
        }
        if restore_error.is_none()
            && let Err(err) = fs::copy(&backup_path, file_path)
        {
            restore_error = Some(err.to_string());
        }
        return Ok(JsonFileLoadResult::Recovered {
            value,
            corrupt_copy_path,
            restore_error,
        });
    }

    if matches!(primary, JsonCandidate::Missing) && matches!(backup, JsonCandidate::Missing) {
        return Ok(JsonFileLoadResult::Missing);
    }

    let corrupt_copy_path = if matches!(primary, JsonCandidate::Invalid(_)) {
        preserve_corrupt_copy(file_path)
    } else {
        None
    };
    let corrupt_backup_copy_path = if matches!(backup, JsonCandidate::Invalid(_)) {
        preserve_corrupt_copy(&backup_path)
    } else {
        None
    };

    Err(MediaError::PersistentJsonCorrupt(Box::new(
        PersistentJsonCorruptDetails {
            label: options.label.to_string(),
            file_path: file_path.to_path_buf(),
            backup_path,
            primary_error: candidate_error(&primary),
            backup_error: candidate_error(&backup),
            corrupt_copy_path,
            corrupt_backup_copy_path,
        },
    )))
}

pub fn write_json_value_atomic<T, F>(
    file_path: &Path,
    value: &T,
    options: JsonFileOptions<'_>,
    validate: F,
) -> Result<()>
where
    T: Serialize + DeserializeOwned,
    F: Fn(&T) -> bool,
{
    write_json_value_with_recovery(file_path,value,options,validate,false)
}

/// Revocations cannot be undone by ordinary corruption recovery. Both recoverable
/// copies receive the validated new state; normal writes keep their previous-generation backup.
pub fn write_json_value_after_revocation<T, F>(
    file_path: &Path,
    value: &T,
    options: JsonFileOptions<'_>,
    validate: F,
) -> Result<()>
where
    T: Serialize + DeserializeOwned,
    F: Fn(&T) -> bool,
{
    write_json_value_with_recovery(file_path,value,options,validate,true)
}

fn write_json_value_with_recovery<T, F>(
    file_path: &Path,
    value: &T,
    options: JsonFileOptions<'_>,
    validate: F,
    mirror: bool,
) -> Result<()>
where
    T: Serialize + DeserializeOwned,
    F: Fn(&T) -> bool,
{
    if !validate(value) {
        return Err(MediaError::InvalidInput(format!(
            "{} has an invalid structure",
            options.label
        )));
    }
    let json = serde_json::to_string(value)?;
    if json.len() > options.max_bytes {
        return Err(MediaError::LimitExceeded(format!(
            "{} is too large",
            options.label
        )));
    }
    if !is_json_nesting_within_limit(&json) {
        return Err(MediaError::LimitExceeded(format!(
            "{} is too deeply nested",
            options.label
        )));
    }

    write_validated_json_file_atomic(file_path, &json, options, &validate,mirror)
}

fn write_validated_json_file_atomic<T, F>(
    file_path: &Path,
    json: &str,
    options: JsonFileOptions<'_>,
    validate: &F,
    mirror: bool,
) -> Result<()>
where
    T: DeserializeOwned,
    F: Fn(&T) -> bool,
{
    if let Some(parent) = file_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temporary_path_for(file_path);
    let backup_path = backup_path_for(file_path);
    let current: JsonCandidate<T> = read_json_candidate(file_path, options, validate);
    let mut backup_is_known_valid = false;

    let result: Result<()> = (|| {
        {
            let mut tmp_file = File::create(&tmp_path)?;
            tmp_file.write_all(json.as_bytes())?;
            tmp_file.sync_all()?;
        }

        if mirror {
            let staged_backup=temporary_path_for(&backup_path);
            let publish_backup=(||->std::io::Result<()>{
                fs::copy(&tmp_path,&staged_backup)?;
                fs::OpenOptions::new().write(true).open(&staged_backup)?.sync_all()?;
                fs::rename(&staged_backup,&backup_path)
            })();
            if let Err(error)=publish_backup { let _=fs::remove_file(&staged_backup); return Err(error.into()); }
            backup_is_known_valid=true;
        } else if matches!(current, JsonCandidate::Loaded(_)) {
            fs::copy(file_path, &backup_path)?;
            backup_is_known_valid = true;
        } else if matches!(current, JsonCandidate::Invalid(_)) {
            preserve_corrupt_copy(file_path);
        }

        if let Err(_rename_err) = fs::rename(&tmp_path, file_path) {
            if file_path.exists() {
                fs::remove_file(file_path)?;
            }
            fs::rename(&tmp_path, file_path)?;
        }

        if !backup_is_known_valid {
            let active_backup: JsonCandidate<T> =
                read_json_candidate(&backup_path, options, validate);
            if !matches!(active_backup, JsonCandidate::Loaded(_)) {
                fs::copy(file_path, &backup_path)?;
            }
        }
        Ok(())
    })();

    if result.is_err() {
        let recovery_backup: JsonCandidate<T> =
            read_json_candidate(&backup_path, options, validate);
        if !file_path.exists() && matches!(recovery_backup, JsonCandidate::Loaded(_)) {
            let _ = fs::copy(&backup_path, file_path);
        }
    }

    let _ = fs::remove_file(&tmp_path);
    result
}

fn artifacts(path: &Path) -> [PathBuf; 4] {
    [
        path.to_path_buf(),
        backup_path_for(path),
        temporary_path_for(path),
        corrupt_path_for(path),
    ]
}

pub fn clear_json_file_artifacts(file_path: &Path) {
    for target in artifacts(file_path) {
        let _ = fs::remove_file(target);
    }
}

/// User-confirmed cache maintenance must report a locked backup too: leaving
/// it behind would make an erased result recoverable on the next read.
pub fn try_clear_json_file_artifacts(path: &Path) -> Result<()> {
    for target in artifacts(path) {
        match fs::remove_file(target) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
