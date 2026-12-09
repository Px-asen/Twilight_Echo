//! Inspect a disposable native profile for a paired release-browser run.
use serde_json::json;
use std::{env, fs, path::Path};
use twilight_db::{TwilightDb, album_browse::Browser};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 3 || !Path::new(&args[0]).is_file() || Path::new(&args[2]).exists() {
        return Err(
            "usage: album_release_audit <copied sqlite> <physical release id> <new result.json>"
                .into(),
        );
    }
    let db = TwilightDb::open(&args[0])?;
    let browser = Browser::new(db);
    let p = browser.browse(&args[1], 0, 6, None)?;
    let release = p
        .current_release
        .as_ref()
        .ok_or("no current physical release")?;
    let first = browser.sources(&args[1], &release.id, 0, 20, &p.token)?;
    let second = browser.sources(&args[1], &release.id, 20, 20, &p.token)?;
    fs::write(
        &args[2],
        serde_json::to_string_pretty(&json!({"browse":p,"first":first,"second":second}))?,
    )?;
    Ok(())
}
