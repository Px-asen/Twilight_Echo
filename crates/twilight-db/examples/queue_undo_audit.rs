//! Undo requested queues on a copied database and return persisted occurrence order.
use twilight_db::{TwilightDb, queue::*};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() < 2 {
        return Err("usage: queue_undo_audit <copied.sqlite> <queue-id>...".into());
    }
    let db = TwilightDb::open(&args[0])?;
    let mut records = Vec::new();
    for id in &args[1..] {
        let before = get_queue_snapshot(&db, id)?;
        let after = edit_library_queue(&db, id, before.revision, LibraryQueueEdit::Undo)?;
        let rows = db.read(|conn| {
            let mut stmt = conn.prepare("SELECT position,original_position,entry_id,track_id FROM queue_entries WHERE queue_id=?1 ORDER BY position")?;
            Ok(stmt.query_map([id], |row| Ok(serde_json::json!({
                "position":row.get::<_,i64>(0)?, "original_position":row.get::<_,i64>(1)?,
                "entry_id":row.get::<_,String>(2)?, "track_id":row.get::<_,String>(3)?
            })))?.collect::<Result<Vec<_>,_>>()?)
        })?;
        records.push(serde_json::json!({"id":id,"before":before,"after":{"queue":after.queue,"reachedEnd":after.reached_end},"rows":rows}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({"records":records}))?
    );
    Ok(())
}
