//! Selection of one automatic consumer and of a bounded history page must
//! seek the source's captured sequence, not materialize the whole catalog.
use rusqlite::StatementStatus;
use twilight_db::TwilightDb;

#[test]
fn history_lookup_and_page_cost_do_not_scale_with_unrelated_rows() {
    let db = TwilightDb::open_in_memory().unwrap();
    db.write(|tx|{
        tx.execute("INSERT INTO metadata_history_imports VALUES('source',10000,1)",[])?;
        tx.execute("INSERT INTO metadata_identification_schedule(entity_id,origin,demand_id) VALUES('entry:50','history','auto:test')",[])?;
        tx.execute("INSERT INTO metadata_demands VALUES('job','auto:test')",[])?;
        Ok(())
    }).unwrap();
    let seed = |lo: i64, hi: i64| {
        db.write(|tx|{
        tx.execute("WITH RECURSIVE n(i) AS(SELECT ?1 UNION ALL SELECT i+1 FROM n WHERE i<?2)
        INSERT INTO catalog_entities SELECT 'entry:'||i,'recording','Title','Artist','source' FROM n",[lo,hi])?;
        tx.execute("WITH RECURSIVE n(i) AS(SELECT ?1 UNION ALL SELECT i+1 FROM n WHERE i<?2)
        INSERT INTO metadata_history_sequences SELECT 'source',i,'entry:'||i FROM n",[lo,hi])?;
        Ok(())
    }).unwrap()
    };
    let cost = || {
        db.read(|c|{
        let mut one=c.prepare("SELECT max((SELECT h.rowid FROM native_metadata_history_catalog h WHERE h.id=a.entity_id)<=10000)
        FROM metadata_demands d JOIN metadata_identification_schedule a ON a.demand_id=d.batch_id
        JOIN catalog_entities e ON e.id=a.entity_id WHERE d.job_id='job'")?;
        assert!(one.query_row([],|r|r.get::<_,bool>(0))?);
        let mut page=c.prepare("SELECT rowid FROM native_imported_history_catalog WHERE rowid>40 AND rowid<=10000 ORDER BY rowid LIMIT 16")?;
        let ids=page.query_map([],|r|r.get::<_,i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(ids,(41..=56).collect::<Vec<_>>());
        assert_eq!(one.get_status(StatementStatus::AutoIndex),0);
        assert_eq!(page.get_status(StatementStatus::Sort),0);
        Ok([one.get_status(StatementStatus::VmStep),page.get_status(StatementStatus::VmStep)])
    }).unwrap()
    };
    seed(1, 100);
    let small = cost();
    seed(101, 10000);
    let large = cost();
    println!(
        "100 versus 10,000 frozen identities: {small:?} vs {large:?} VM steps (consumer, page)"
    );
    for (before, after) in small.into_iter().zip(large) {
        assert!(after <= before + 30, "{small:?} -> {large:?}")
    }
}
