//! Temporary transfer files scoped to the authenticated client and destination.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) const CHUNK_BYTES: usize = 768 * 1024;
const TTL: Duration = Duration::from_secs(600);

pub(super) struct Upload {
    pub owner: String,
    pub scope: String,
    pub kind: String,
    pub file_name: String,
    pub size: u64,
    pub offset: u64,
    pub path: PathBuf,
    expires: Instant,
    _directory: tempfile::TempDir,
}
#[derive(Default)]
pub(super) struct Uploads(HashMap<String, Upload>);
impl Uploads {
    pub(super) fn expire(&mut self) {
        self.0.retain(|_, v| v.expires > Instant::now());
    }
    pub fn begin(
        &mut self,
        owner: &str,
        scope: &str,
        kind: &str,
        file_name: &str,
        size: u64,
        maximum: u64,
    ) -> Result<Value> {
        self.expire();
        if size == 0 || size > maximum || !safe_name(file_name) {
            return Err(Failure("INVALID_REQUEST"));
        }
        if self.0.values().filter(|v| v.scope == scope).count() >= 2 {
            return Err(Failure("BUSY"));
        }
        let directory = tempfile::Builder::new()
            .prefix("twilight-remote-upload-")
            .tempdir()
            .map_err(|_| Failure("FAILED"))?;
        let path = directory.path().join(file_name);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| Failure("FAILED"))?;
        let id = uuid::Uuid::new_v4().to_string();
        self.0.insert(
            id.clone(),
            Upload {
                owner: owner.into(),
                scope: scope.into(),
                kind: kind.into(),
                file_name: file_name.into(),
                size,
                offset: 0,
                path,
                expires: Instant::now() + TTL,
                _directory: directory,
            },
        );
        Ok(json!({"uploadId":id,"chunkBytes":CHUNK_BYTES}))
    }
    pub fn get(&mut self, owner: &str, scope: &str, id: &str, complete: bool) -> Result<&Upload> {
        self.expire();
        let v = self
            .0
            .get_mut(id)
            .filter(|v| v.owner == owner && v.scope == scope)
            .ok_or(Failure("NOT_FOUND"))?;
        if complete && v.offset != v.size {
            return Err(Failure("INVALID_REQUEST"));
        }
        v.expires = Instant::now() + TTL;
        Ok(v)
    }
    pub fn chunk(
        &mut self,
        owner: &str,
        scope: &str,
        id: &str,
        offset: u64,
        data: &str,
    ) -> Result<Value> {
        let bytes = decode_chunk(data)?;
        self.get(owner, scope, id, false)?;
        let v = self.0.get_mut(id).unwrap();
        if v.offset != offset
            || offset
                .checked_add(bytes.len() as u64)
                .is_none_or(|n| n > v.size)
        {
            return Err(Failure("INVALID_REQUEST"));
        }
        let result = OpenOptions::new()
            .append(true)
            .open(&v.path)
            .and_then(|mut f| f.write_all(&bytes));
        if result.is_err() {
            self.0.remove(id);
            return Err(Failure("FAILED"));
        }
        v.offset += bytes.len() as u64;
        Ok(json!({"offset":v.offset}))
    }
    pub fn take(&mut self, owner: &str, scope: &str, id: &str) -> Result<Upload> {
        self.get(owner, scope, id, true)?;
        Ok(self.0.remove(id).unwrap())
    }
    pub fn cancel(&mut self, owner: &str, scope: &str, id: &str) -> Result<()> {
        self.get(owner, scope, id, false)?;
        self.0.remove(id);
        Ok(())
    }
    pub fn disconnect(&mut self, owner: &str) {
        self.0.retain(|_, v| v.owner != owner);
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}
pub(super) fn safe_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.encode_utf16().count() <= 160
        && !name.starts_with('.')
        && !name.contains(['\\', '/', ':', '\0', '\r', '\n'])
}
pub(super) fn decode_chunk(data: &str) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() > CHUNK_BYTES / 3 * 4 || data.len() % 4 != 0 {
        return Err(Failure("INVALID_REQUEST"));
    }
    let bytes = STANDARD
        .decode(data)
        .map_err(|_| Failure("INVALID_REQUEST"))?;
    if bytes.is_empty() || bytes.len() > CHUNK_BYTES || STANDARD.encode(&bytes) != data {
        return Err(Failure("INVALID_REQUEST"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owner_offset_completion_and_retirement() {
        let mut uploads = Uploads::default();
        let begin = uploads
            .begin("phone-a", "dsp:local", "profile", "room.tedsp", 6, 64)
            .unwrap();
        let id = begin["uploadId"].as_str().unwrap();
        assert_eq!(
            uploads
                .chunk("phone-b", "dsp:local", id, 0, "YWJj")
                .unwrap_err(),
            Failure("NOT_FOUND")
        );
        assert_eq!(
            uploads
                .chunk("phone-a", "dsp:other", id, 0, "YWJj")
                .unwrap_err(),
            Failure("NOT_FOUND")
        );
        assert_eq!(
            uploads
                .chunk("phone-a", "dsp:local", id, 1, "YWJj")
                .unwrap_err(),
            Failure("INVALID_REQUEST")
        );
        uploads
            .chunk("phone-a", "dsp:local", id, 0, "YWJj")
            .unwrap();
        assert!(uploads.take("phone-a", "dsp:local", id).is_err());
        uploads
            .chunk("phone-a", "dsp:local", id, 3, "ZGVm")
            .unwrap();
        let upload = uploads.take("phone-a", "dsp:local", id).unwrap();
        let path = upload.path.clone();
        assert_eq!(std::fs::read(&path).unwrap(), b"abcdef");
        drop(upload);
        assert!(!path.exists());
        assert!(decode_chunk("YR==").is_err());
    }
    #[test]
    fn bounded_expiring_uploads_and_disconnect() {
        let mut uploads = Uploads::default();
        assert!(
            uploads
                .begin("a", "plugins", "plugin", "../bad.tep", 1, 10)
                .is_err()
        );
        let a = uploads
            .begin("a", "plugins", "plugin", "a.tep", 1, 10)
            .unwrap();
        uploads
            .begin("b", "plugins", "plugin", "b.tep", 1, 10)
            .unwrap();
        assert_eq!(
            uploads
                .begin("c", "plugins", "plugin", "c.tep", 1, 10)
                .unwrap_err(),
            Failure("BUSY")
        );
        let id = a["uploadId"].as_str().unwrap();
        let path = uploads.0[id].path.clone();
        uploads.disconnect("a");
        assert!(!path.exists());
        uploads
            .0
            .values_mut()
            .for_each(|v| v.expires = Instant::now() - Duration::from_secs(1));
        uploads
            .begin("c", "plugins", "plugin", "c.tep", 1, 10)
            .unwrap();
        assert_eq!(uploads.0.len(), 1);
    }
}
