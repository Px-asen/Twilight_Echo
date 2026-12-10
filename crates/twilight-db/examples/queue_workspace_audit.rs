use serde_json::{Value, json};
use twilight_db::{TwilightDb, queue_workspace as store};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 2 {
        return Err("usage: queue_workspace_audit <target.sqlite> <request.json>".into());
    }
    let db = TwilightDb::open(&args[0])?;
    let request: Value = serde_json::from_str(&std::fs::read_to_string(&args[1])?)?;
    if let Some(source) = request["source"].as_str() {
        store::import_document(
            &db,
            "audit-source",
            &std::fs::read_to_string(source)?,
            1795168800123,
        )?;
    }
    let mut results = Vec::new();
    if let Some(commands) = request["commands"].as_array() {
        for command in commands {
            let id = command["id"].as_str().unwrap_or("").to_owned();
            let edit = match command["kind"].as_str().unwrap_or("") {
                "rename" => store::Edit::Rename {
                    id,
                    name: command["name"].as_str().unwrap_or("").into(),
                },
                "remove" => store::Edit::Remove { id },
                _ => return Err("unsupported audit command".into()),
            };
            results.push(store::edit(
                &db,
                command["revision"].as_i64().unwrap(),
                edit,
                command["now"].as_i64().unwrap(),
            )?);
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"snapshot":store::read(&db)?,"results":results}))?
    );
    Ok(())
}
