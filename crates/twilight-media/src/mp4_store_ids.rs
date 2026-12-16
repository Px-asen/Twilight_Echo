//! Reads the iTunes store ID atoms (`cnID`, `atID`, `plID`, `sfID`) straight from
//! `moov/udta/meta/ilst`. Lofty only accepts integer atoms of up to four bytes (apart from
//! `plID`), but song and artist IDs issued past 2^32 are stored in eight, so lofty drops them.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::mp4::{Atom, AtomData, AtomIdent, DataType, Mp4File};
use lofty::tag::TagExt;

use crate::error::{MediaError, Result};

/// Keeps a damaged file from making the walk list children without end.
const MAX_CHILDREN: usize = 4096;

/// [`read_store_ids`] for a file on disk; an unreadable file has none.
pub(crate) fn read_path(path: &Path) -> Vec<([u8; 4], u64)> {
    File::open(path).and_then(|mut file| read_store_ids(&mut file)).unwrap_or_default()
}

/// Writes back the store IDs that a lofty save left out. Lofty rebuilds the item list from what
/// it parsed and never parses the eight-byte IDs, so a tag edit would otherwise erase them.
pub(crate) fn restore_dropped(path: &Path, before: &[([u8; 4], u64)]) -> Result<()> {
    let after = if before.is_empty() { Vec::new() } else { read_path(path) };
    let lost: Vec<_> = before.iter().filter(|(key, _)| !after.iter().any(|(k, _)| k == key)).collect();
    if lost.is_empty() {
        return Ok(());
    }
    let fail = |e: &dyn std::fmt::Display| MediaError::Tag {
        path: path.to_path_buf(),
        message: format!("restoring store IDs: {e}"),
    };
    let mp4 = Mp4File::read_from(&mut File::open(path)?, ParseOptions::new().read_properties(false))
        .map_err(|e| fail(&e))?;
    let mut ilst = mp4.ilst().cloned().unwrap_or_default();
    for (key, value) in lost {
        let data = match u32::try_from(*value) {
            Ok(narrow) if narrow <= i32::MAX as u32 => narrow.to_be_bytes().to_vec(),
            _ => value.to_be_bytes().to_vec(),
        };
        let data = AtomData::Unknown { code: DataType::BeSignedInteger, data };
        ilst.insert(Atom::new(AtomIdent::Fourcc(*key), data));
    }
    ilst.save_to_path(path, WriteOptions::default()).map_err(|e| fail(&e))
}

/// Store IDs from the file's item list, keyed by atom name. A file without an item list gives
/// an empty list.
pub(crate) fn read_store_ids<R: Read + Seek>(r: &mut R) -> io::Result<Vec<([u8; 4], u64)>> {
    let end = r.seek(SeekFrom::End(0))?;
    let Some(ilst) = item_list(r, end)? else {
        return Ok(Vec::new());
    };
    let mut ids = Vec::new();
    for (name, start, end) in children(r, ilst.0, ilst.1)? {
        if matches!(&name, b"cnID" | b"atID" | b"plID" | b"sfID")
            && let Some(value) = data_value(r, start, end)?
        {
            ids.push((name, value));
        }
    }
    Ok(ids)
}

fn item_list<R: Read + Seek>(r: &mut R, end: u64) -> io::Result<Option<(u64, u64)>> {
    let Some(moov) = child(r, 0, end, b"moov")? else { return Ok(None) };
    let Some(udta) = child(r, moov.0, moov.1, b"udta")? else { return Ok(None) };
    let Some(meta) = child(r, udta.0, udta.1, b"meta")? else { return Ok(None) };
    // `meta` is a full box (version and flags first), except in some QuickTime writers.
    let mut head = [0u8; 8];
    r.seek(SeekFrom::Start(meta.0))?;
    let full = meta.1 - meta.0 < 8 || {
        r.read_exact(&mut head)?;
        &head[4..] != b"hdlr"
    };
    child(r, meta.0 + if full { 4 } else { 0 }, meta.1, b"ilst")
}

fn child<R: Read + Seek>(r: &mut R, start: u64, end: u64, name: &[u8; 4]) -> io::Result<Option<(u64, u64)>> {
    Ok(children(r, start, end)?.into_iter().find(|(n, ..)| n == name).map(|(_, s, e)| (s, e)))
}

/// Each child atom of `start..end` as its name and body range.
fn children<R: Read + Seek>(r: &mut R, start: u64, end: u64) -> io::Result<Vec<([u8; 4], u64, u64)>> {
    let mut found = Vec::new();
    let mut at = start;
    while end.saturating_sub(at) >= 8 && found.len() < MAX_CHILDREN {
        let mut head = [0u8; 8];
        r.seek(SeekFrom::Start(at))?;
        r.read_exact(&mut head)?;
        let name = [head[4], head[5], head[6], head[7]];
        let (size, header) = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            0 => (end - at, 8),
            1 if end - at >= 16 => {
                let mut wide = [0u8; 8];
                r.read_exact(&mut wide)?;
                (u64::from_be_bytes(wide), 16)
            }
            1 => break,
            n => (u64::from(n), 8),
        };
        if size < header || size > end - at {
            break;
        }
        found.push((name, at + header, at + size));
        at += size;
    }
    Ok(found)
}

/// The integer held by an item's `data` atom: a type and locale word, then four or eight bytes.
fn data_value<R: Read + Seek>(r: &mut R, start: u64, end: u64) -> io::Result<Option<u64>> {
    let Some((body, body_end)) = child(r, start, end, b"data")? else { return Ok(None) };
    let len = body_end - body;
    if len != 12 && len != 16 {
        return Ok(None);
    }
    let mut buf = [0u8; 16];
    r.seek(SeekFrom::Start(body))?;
    r.read_exact(&mut buf[..len as usize])?;
    let code = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) & 0x00FF_FFFF;
    let raw = &buf[8..len as usize];
    let wide = |raw: &[u8]| u64::from_be_bytes(raw.try_into().unwrap_or_default());
    let narrow = |raw: &[u8]| u32::from_be_bytes(raw.try_into().unwrap_or_default());
    let value = match (code, raw.len()) {
        // Implicit (0) and the big-endian signed types (21, 67, 74).
        (0 | 21 | 67 | 74, 4) => u64::try_from(narrow(raw) as i32).ok(),
        (0 | 21 | 67 | 74, _) => u64::try_from(wide(raw) as i64).ok(),
        // The big-endian unsigned types (22, 77, 78).
        (22 | 77 | 78, 4) => Some(u64::from(narrow(raw))),
        (22 | 77 | 78, _) => Some(wide(raw)),
        _ => None,
    };
    Ok(value.filter(|v| *v > 0))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use lofty::config::{ParseOptions, WriteOptions};
    use lofty::file::AudioFile;
    use lofty::mp4::{AtomData, AtomIdent, Mp4File};
    use lofty::tag::TagExt;

    use super::{read_path, read_store_ids, restore_dropped};

    fn atom(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        out
    }

    fn item(name: &[u8; 4], code: u32, value: &[u8]) -> Vec<u8> {
        let mut data = code.to_be_bytes().to_vec();
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(value);
        atom(name, &atom(b"data", &data))
    }

    fn file(full_meta: bool, items: &[Vec<u8>]) -> Vec<u8> {
        let hdlr = atom(b"hdlr", b"\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0");
        let mut meta = if full_meta { vec![0; 4] } else { Vec::new() };
        meta.extend_from_slice(&hdlr);
        meta.extend_from_slice(&atom(b"ilst", &items.concat()));
        let mut moov = atom(b"mvhd", &[0; 100]);
        moov.extend_from_slice(&atom(b"udta", &atom(b"meta", &meta)));
        let mut out = atom(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
        out.extend_from_slice(&atom(b"moov", &moov));
        out.extend_from_slice(&atom(b"mdat", &[7; 64]));
        out
    }

    fn ids(bytes: Vec<u8>) -> Vec<([u8; 4], u64)> {
        read_store_ids(&mut Cursor::new(bytes)).unwrap()
    }

    #[test]
    fn reads_eight_byte_song_ids_beside_four_byte_ones() {
        let items = [
            item(b"\xa9nam", 1, b"Z__"),
            item(b"cnID", 21, &6_808_080_377u64.to_be_bytes()),
            item(b"atID", 21, &1_653_544_496u32.to_be_bytes()),
            item(b"plID", 21, &6_808_080_371u64.to_be_bytes()),
            item(b"geID", 21, &27u32.to_be_bytes()),
            item(b"sfID", 21, &143_465u32.to_be_bytes()),
        ];
        let want = vec![
            (*b"cnID", 6_808_080_377),
            (*b"atID", 1_653_544_496),
            (*b"plID", 6_808_080_371),
            (*b"sfID", 143_465),
        ];
        assert_eq!(ids(file(true, &items)), want);
        assert_eq!(ids(file(false, &items)), want, "QuickTime meta without version and flags");
    }

    #[test]
    fn a_lofty_save_loses_wide_ids_and_restoring_puts_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.m4a");
        let items = [
            item(b"\xa9nam", 1, b"Z__"),
            item(b"cnID", 21, &6_808_080_377u64.to_be_bytes()),
            item(b"atID", 21, &1_653_544_496u32.to_be_bytes()),
            item(b"plID", 21, &6_808_080_371u64.to_be_bytes()),
            item(b"sfID", 21, &143_465u32.to_be_bytes()),
        ];
        std::fs::write(&path, file(true, &items)).unwrap();
        let before = read_path(&path);
        assert_eq!(before.len(), 4);

        let reread = || {
            let mut file = std::fs::File::open(&path).unwrap();
            Mp4File::read_from(&mut file, ParseOptions::new().read_properties(false)).unwrap()
        };
        reread().ilst().unwrap().save_to_path(&path, WriteOptions::default()).unwrap();
        let saved = read_path(&path);
        assert!(!saved.iter().any(|(k, _)| k == b"cnID"), "lofty drops the eight-byte song ID");
        assert_eq!(saved.len(), 3);

        restore_dropped(&path, &before).unwrap();
        let mut restored = read_path(&path);
        restored.sort();
        let mut want = before.clone();
        want.sort();
        assert_eq!(restored, want);
        let ilst = reread().ilst().cloned().unwrap();
        let title = ilst.get(&AtomIdent::Fourcc(*b"\xa9nam")).and_then(|a| a.data().next().cloned());
        assert_eq!(title, Some(AtomData::UTF8("Z__".into())), "other items survive the restore");

        restore_dropped(&path, &before).unwrap();
        assert_eq!(read_path(&path).len(), 4, "nothing lost, nothing written");
        restore_dropped(&path, &[]).unwrap();
    }

    #[test]
    fn ignores_unusable_values_and_damaged_files() {
        let items = [
            item(b"cnID", 21, &(-5i32).to_be_bytes()),
            item(b"atID", 1, b"12345678"),
            item(b"plID", 21, &[1, 2, 3]),
            item(b"sfID", 22, &0u32.to_be_bytes()),
        ];
        assert!(ids(file(true, &items)).is_empty());
        assert!(ids(atom(b"ftyp", b"M4A ")).is_empty(), "no moov");

        let whole = file(true, &[item(b"cnID", 21, &6_808_080_377u64.to_be_bytes())]);
        let moov = whole.windows(4).position(|w| w == b"moov").unwrap() - 4;
        let moov_end = moov + u32::from_be_bytes(whole[moov..moov + 4].try_into().unwrap()) as usize;
        for cut in [3, 10, moov + 6, moov + 40, moov_end - 1] {
            assert!(ids(whole[..cut].to_vec()).is_empty(), "cut at {cut}");
        }
        assert_eq!(ids(whole[..moov_end + 3].to_vec()), vec![(*b"cnID", 6_808_080_377)], "cut media data");
        let mut lying = whole.clone();
        lying[moov..moov + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(ids(lying).is_empty(), "a size past the end stops the walk");
    }
}
