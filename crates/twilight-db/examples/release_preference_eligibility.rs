use rusqlite::{Connection, OpenFlags};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .ok_or("usage: release_preference_eligibility <native-db> <trackId>...")?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    twilight_db::schema::configure_reader_connection(&db)?;
    let mask = twilight_db::music_preferences::automatic_eligibility_for_local_ids(
        &db,
        &args.collect::<Vec<_>>(),
    )?;
    println!("{}", serde_json::to_string(&mask)?);
    Ok(())
}
