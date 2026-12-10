//! Exercise the real bounded scheduler on an isolated snapshot; never invokes a provider.
use serde_json::{Value, json};
use twilight_db::{
    TwilightDb,
    metadata_work::{Command, execute},
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() < 2 {
        return Err("usage: metadata_schedule_audit <copied-db> <status|schedule|sync> [configuration-json-or-profile]".into());
    }
    let db = TwilightDb::open(&args[0])?;
    let status = || execute(&db, Command::ScheduleStatus, json!([]));
    let mut pages = Vec::new();
    match args[1].as_str() {
        "status" => {}
        "sync" => {
            twilight_db::sync_from_legacy_userdata(
                &db,
                Some(std::path::Path::new(
                    args.get(2).ok_or("missing source snapshot")?,
                )),
            )?;
        }
        "schedule" => {
            let request: Value =
                serde_json::from_str(args.get(2).ok_or("missing schedule configuration")?)?;
            loop {
                let v = execute(&db, Command::Schedule, json!([request, 1001]))?;
                if v["processed"].as_u64().unwrap() > 200 || pages.len() > 1000 {
                    return Err("unbounded scheduler page".into());
                }
                let more = v["more"] == true;
                pages.push(v);
                if !more {
                    break;
                }
            }
        }
        _ => return Err("unknown action".into()),
    }
    println!("{}", json!({"status":status()?,"pages":pages}));
    Ok(())
}
