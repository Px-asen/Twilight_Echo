//! Import a copied Electron profile into a new database without starting UI or audio.
use std::path::PathBuf;
use twilight_db::{TwilightDb, sync_from_legacy_userdata};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() != 2 {
        return Err(
            "usage: legacy_migration_audit <source-snapshot-directory> <new-target.sqlite>".into(),
        );
    }
    let source = PathBuf::from(&args[0]).canonicalize()?;
    let target = PathBuf::from(&args[1]);
    if target.exists() {
        return Err("audit target must be a new database".into());
    }
    let db = TwilightDb::open(&target)?;
    let first = sync_from_legacy_userdata(&db, Some(&source))?;
    let second = sync_from_legacy_userdata(&db, Some(&source))?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "first": first, "repeat": second,
            "playlistConflicts": twilight_db::playlist_migration::conflicts(&db)?.len()
        }))?
    );
    Ok(())
}
