use twilight_db::{TwilightDb, music_identity};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 4 {
        return Err(
            "usage: identity_detach_audit <copied.sqlite> <link-id> <revision> <now-ms>".into(),
        );
    }
    let db = TwilightDb::open(&args[0])?;
    let current = music_identity::detach(&db, &args[1], args[2].parse()?, args[3].parse()?)?;
    let history = music_identity::history(&db, &current.entity_id, 0, 100)?;
    println!(
        "{}",
        serde_json::to_string(&serde_json::json!({"current":current,"history":history}))?
    );
    Ok(())
}
