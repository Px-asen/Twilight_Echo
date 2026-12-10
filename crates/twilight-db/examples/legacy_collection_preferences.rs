//! Validate a real Chromium fixture through the production legacy sync entry point.
use std::{fs, path::PathBuf};
use twilight_db::{
    TwilightDb,
    collection_view::{Kind, Sort, State},
    sync_from_legacy_userdata,
};
fn source_bytes(
    path: &std::path::Path,
) -> Result<std::collections::BTreeMap<String, Vec<u8>>, std::io::Error> {
    fs::read_dir(path.join("Local Storage/leveldb"))?
        .map(|entry| {
            let entry = entry?;
            Ok((
                entry.file_name().to_string_lossy().into_owned(),
                fs::read(entry.path())?,
            ))
        })
        .collect()
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("fixture output directory required")?,
    );
    let source = PathBuf::from(fs::read_to_string(out.join("profile-path.txt"))?);
    let before = source_bytes(&source)?;
    let db = TwilightDb::open_in_memory()?;
    let first = sync_from_legacy_userdata(&db, Some(&source))?;
    assert_eq!(first.browser_preferences.imported, 2, "{first:?}");
    let album = State::read(&db, Kind::Albums)?;
    let artist = State::read(&db, Kind::Artists)?;
    assert_eq!(
        album,
        State {
            sort: Sort::AddedNewest,
            genre: Some("华语".into())
        }
    );
    assert_eq!(
        artist,
        State {
            sort: Sort::NameDesc,
            genre: Some("Jazz".into())
        }
    );
    State::default().save(&db, Kind::Albums)?;
    let repeat = sync_from_legacy_userdata(&db, Some(&source))?;
    assert_eq!(repeat.browser_preferences.imported, 0);
    assert_eq!(State::read(&db, Kind::Albums)?, State::default());
    assert_eq!(
        source_bytes(&source)?,
        before,
        "source Chromium files changed"
    );
    let result = serde_json::json!({"first":first,"repeat":repeat,"importedAlbums":album,"importedArtists":artist,"nativeEditRetained":true,"sourceUnchanged":true});
    fs::write(
        out.join("native-readback.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}
