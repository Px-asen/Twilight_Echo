//! Durable metadata commands run on the sole SQLite writer. This realm evaluates only a
//! compiled first-party database module; it has no loader, plugin code, network or file APIs.
use crate::{
    DbError, DbResult, TwilightDb,
    catalog::CatalogKind,
    music_identity::{ExternalReference, impact::Domain},
};
use rquickjs::{Context, Function, Runtime};
use rusqlite::{
    Connection, Transaction, TransactionBehavior, params_from_iter,
    types::{Value as Sql, ValueRef},
};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

const OWNER: &str = include_str!("../assets/metadata-owner.js");
struct Realm {
    context: Context,
    _rt: Runtime,
}
thread_local! {static REALM:RefCell<Option<Realm>>=const{RefCell::new(None)};}
pub(crate) fn sql(c: &Connection, mode: &str, text: &str, args: &str) -> DbResult<Value> {
    let a: Vec<Value> = serde_json::from_str(args)?;
    let binds =
        a.into_iter()
            .map(|v| {
                Ok(match v {
                    Value::Null => Sql::Null,
                    Value::String(s) => Sql::Text(s),
                    Value::Bool(b) => Sql::Integer(i64::from(b)),
                    Value::Number(n) => {
                        if let Some(i) = n.as_i64() {
                            Sql::Integer(i)
                        } else {
                            Sql::Real(n.as_f64().ok_or_else(|| {
                                DbError::invalid_arg("invalid metadata parameter")
                            })?)
                        }
                    }
                    _ => return Err(DbError::invalid_arg("expected a scalar metadata parameter")),
                })
            })
            .collect::<DbResult<Vec<_>>>()?;
    let mut st = c.prepare_cached(text)?;
    if mode == "run" {
        let n = st.execute(params_from_iter(binds))?;
        return Ok(json!({"changes":n,"lastInsertRowid":c.last_insert_rowid()}));
    }
    let columns: Vec<String> = st.column_names().into_iter().map(str::to_owned).collect();
    let mut rows = st.query(params_from_iter(binds))?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let mut v = Vec::with_capacity(columns.len());
        for i in 0..columns.len() {
            v.push(match row.get_ref(i)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(n) => json!(n),
                ValueRef::Text(s) => json!(std::str::from_utf8(s).map_err(DbError::invalid_arg)?),
                ValueRef::Blob(_) => {
                    return Err(DbError::invalid_arg("unexpected binary database field"));
                }
            });
        }
        out.push(v);
        if mode == "get" {
            break;
        }
    }
    Ok(json!({"columns":columns,"rows":out}))
}
fn personal(c: &Connection, domain: &str, op: &str, args: &str) -> DbResult<Value> {
    let a: Value = serde_json::from_str(args)?;
    let k = CatalogKind::parse(a[1].as_str().unwrap_or(""))?;
    let id = a[0]
        .as_str()
        .ok_or_else(|| DbError::invalid_arg("missing music identity"))?;
    let d = match domain {
        "rating" => Domain::Rating,
        "preference" => Domain::Preference,
        _ => return Err(DbError::invalid_arg("unknown personal domain")),
    };
    let refs: Vec<ExternalReference> = serde_json::from_value(a[3].clone())?;
    let target = a[2].as_str();
    let impact = d.impact(c, id, k, target, &refs)?;
    if op == "apply" {
        let choice = &a[4];
        if !choice.is_null() && choice["revision"].as_i64() != impact.as_ref().map(|i| i.revision) {
            return Err(DbError::invalid_arg("个人资料已变化"));
        }
        d.apply(
            c,
            k,
            target.ok_or_else(|| DbError::invalid_arg("missing proposed identity"))?,
            impact.as_ref(),
            choice["choice"].as_str(),
            a[5].as_i64()
                .ok_or_else(|| DbError::invalid_arg("missing decision time"))?,
        )?;
    }
    let out=impact.map(|i|{
 let mut v=json!({"revision":i.revision,"current":i.current,"target":i.target,"action":i.action,"conflict":i.conflict});
 if !i.related.is_empty(){v["related"]=json!(i.related.into_iter().map(|r|json!({"entityId":r.entity,"title":r.title,"value":r.value})).collect::<Vec<_>>())}v
 });
    Ok(json!({"result":out}))
}
fn response(r: DbResult<Value>) -> String {
    r.unwrap_or_else(|e| json!({"error":e.to_string()}))
        .to_string()
}
impl Realm {
    fn new(c: &Rc<RefCell<Connection>>) -> DbResult<Self> {
        let rt = Runtime::new().map_err(DbError::invalid_arg)?;
        rt.set_memory_limit(64 * 1024 * 1024);
        rt.set_max_stack_size(2 * 1024 * 1024);
        let context = Context::full(&rt).map_err(DbError::invalid_arg)?;
        let db = Rc::downgrade(c);
        let personal_db = db.clone();
        let rhine_db = db.clone();
        context
            .with(|ctx| -> rquickjs::Result<()> {
                let g = ctx.globals();
                g.set("__metadataUtf8Length", Function::new(ctx.clone(), |value: String| value.len())?)?;
                g.set("__metadataAlbumId", Function::new(ctx.clone(), |value: String| crate::rhine_library::album_id(&value))?)?;
                g.set("__metadataRhineCollections", Function::new(ctx.clone(), move || {
                    let result = rhine_db.upgrade().ok_or(DbError::ChannelClosed)
                        .and_then(|c| crate::rhine_library::collection_bindings(&c.borrow()));
                    response(result)
                })?)?;
                g.set(
                    "__metadataUuid",
                    Function::new(ctx.clone(), || uuid::Uuid::new_v4().to_string())?,
                )?;
                g.set(
                    "__metadataSql",
                    Function::new(ctx.clone(), move |mode: String, q: String, args: String| {
                        response(
                            db.upgrade()
                                .ok_or(DbError::ChannelClosed)
                                .and_then(|c| sql(&c.borrow(), &mode, &q, &args)),
                        )
                    })?,
                )?;
                g.set(
                    "__metadataPersonal",
                    Function::new(ctx.clone(), move |d: String, op: String, a: String| {
                        response(
                            personal_db
                                .upgrade()
                                .ok_or(DbError::ChannelClosed)
                                .and_then(|c| personal(&c.borrow(), &d, &op, &a)),
                        )
                    })?,
                )?;
                ctx.eval::<(), _>(OWNER)
            })
            .map_err(DbError::invalid_arg)?;
        Ok(Self { context, _rt: rt })
    }
    fn run(&self, op: &str, args: &str) -> DbResult<Value> {
        let result: String = self
            .context
            .with(|ctx| {
                let f: Function = ctx.globals().get("__metadataDispatch")?;
                f.call((op, args))
            })
            .map_err(DbError::invalid_arg)?;
        let mut v: Value = serde_json::from_str(&result)?;
        if let Some(e) = v["error"].as_str() {
            if op == "explorationPerformance" && v["code"]=="STALE_REVISION" {return Err(DbError::ExplorationChanged);}
            if v["code"]=="STALE_REVISION" {return Err(DbError::StaleRevision{expected:0,actual:1});}
            return Err(DbError::invalid_arg(e));
        }
        Ok(v["result"].take())
    }
}
type ArchiveRequest = (String, crossbeam_channel::Sender<DbResult<Value>>);

/// A connection-bound QuickJS program is not Send. Keep one lazy read-only realm for the
/// archive, so a long scanner write never queues a foreground read behind that writer.
pub(crate) struct ArchiveReader {
    tx: Option<crossbeam_channel::Sender<ArchiveRequest>>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl ArchiveReader {
    pub(crate) fn start(connection: Connection) -> DbResult<Self> {
        let (tx, rx) = crossbeam_channel::bounded::<ArchiveRequest>(16);
        let (ready, init) = crossbeam_channel::bounded(1);
        let handle = std::thread::Builder::new()
            .name("twilight-task-reader".into())
            .spawn(move || {
                let owner = Rc::new(RefCell::new(connection));
                let realm = match Realm::new(&owner) {
                    Ok(realm) => realm,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                for (input, reply) in rx {
                    let result = (|| {
                        let conn = owner.borrow();
                        let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Deferred)?;
                        let result = realm.run("archive", &input)?;
                        tx.commit()?;
                        Ok(result)
                    })();
                    let _ = reply.send(result);
                }
            })?;
        init.recv().map_err(|_| DbError::ChannelClosed)??;
        Ok(Self {
            tx: Some(tx),
            handle: Some(handle),
        })
    }
    pub(crate) fn sender(&self) -> &crossbeam_channel::Sender<ArchiveRequest> {
        self.tx.as_ref().expect("archive reader is open")
    }
}
impl Drop for ArchiveReader {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Closed commands accepted by the bundled metadata database owner.
#[derive(Clone, Copy)]
pub enum Command {
    HealthRead, HealthEdit,
    LegacyBegin,LegacyStage,LegacyPublish,LegacyStatus,LegacyCancel,
    RhineDocument,
    TrackMetadataRead,
    ExplorationPeople, ExplorationCard, ExplorationDetailRead, ExplorationPerformance,
    ArtistProfile, ArtistProfileEdit, ArtistProfileChoice, ArtistProfileShelf,
    Input,
    Identity,
    Archive,
    Schedule,
    ScheduleStatus,
    LibraryRecover,
    LibraryClaim,
    LibraryDue,
    LibraryFinish,
    /// Local-only, bounded repair of retained display/evidence; never schedules provider work.
    RefreshCandidateNames,
    EnqueueIdentify,
    EnqueueEnrich,
    Recover,
    Claim,
    Finish,
    Due,
    Jobs,
    Cancel,
    Sources,
    Requery,
}
impl Command {
    pub fn from_port(name: &str) -> DbResult<Self> {
        use Command::*;
        [
            HealthRead, HealthEdit,
            LegacyBegin,LegacyStage,LegacyPublish,LegacyStatus,LegacyCancel,
            Input,
            Identity,
            Archive,
            Schedule,
            ScheduleStatus,
            LibraryRecover,
            LibraryClaim,
            LibraryDue,
            LibraryFinish,
            EnqueueIdentify,
            EnqueueEnrich,
            Recover,
            Claim,
            Finish,
            Due,
            Jobs,
            Cancel,
            Sources,
            Requery,
        ]
        .into_iter()
        .find(|cmd| cmd.name() == name)
        .ok_or_else(|| DbError::invalid_arg("未知资料库操作"))
    }
    fn name(self) -> &'static str {
        match self {
            Self::HealthRead => "healthRead", Self::HealthEdit => "healthEdit",
            Self::LegacyBegin=>"legacyBegin",Self::LegacyStage=>"legacyStage",Self::LegacyPublish=>"legacyPublish",Self::LegacyStatus=>"legacyStatus",Self::LegacyCancel=>"legacyCancel",
            Self::RhineDocument => "rhineDocument",
            Self::TrackMetadataRead => "trackMetadataRead",
            Self::ExplorationDetailRead=>"explorationDetailRead", Self::ExplorationPerformance=>"explorationPerformance",
            Self::ExplorationPeople=>"explorationPeople",Self::ExplorationCard=>"explorationCard",
            Self::ArtistProfile=>"artistProfile",Self::ArtistProfileEdit=>"artistProfileEdit",Self::ArtistProfileChoice=>"artistProfileChoice",Self::ArtistProfileShelf=>"artistProfileShelf",
            Self::Archive => "archive",
            Self::Schedule => "schedule",
            Self::ScheduleStatus => "scheduleStatus",
            Self::LibraryRecover => "libraryRecover",
            Self::LibraryClaim => "libraryClaim",
            Self::LibraryDue => "libraryDue",
            Self::LibraryFinish => "libraryFinish",
            Self::Input => "input",
            Self::Identity => "identity",
            Self::EnqueueIdentify => "enqueueIdentify",
            Self::EnqueueEnrich => "enqueueEnrich",
            Self::Recover => "recover",
            Self::Claim => "claim",
            Self::Finish => "finish",
            Self::Due => "due",
            Self::Jobs => "jobs",
            Self::Cancel => "cancel",
            Self::Sources => "sources",
            Self::Requery => "requery",
            Self::RefreshCandidateNames => "refreshCandidateNames",
        }
    }
}
/// Apply the native catalog publication fence only to supervised background operations.
pub fn execute_for_library(
    db: &TwilightDb,
    cmd: Command,
    mut args: Value,
    ready: bool,
) -> DbResult<Value> {
    if matches!(
        cmd,
        Command::Schedule | Command::LibraryClaim | Command::LibraryFinish | Command::LibraryDue
    ) {
        args.as_array_mut()
            .ok_or_else(|| DbError::invalid_arg("资料库参数有误"))?
            .push(json!(ready));
    }
    execute(db, cmd, args)
}
pub fn execute(db: &TwilightDb, op: Command, args: Value) -> DbResult<Value> {
    let input = serde_json::to_string(&args)?;
    if matches!(op, Command::Archive)
        && let Some(path) = db.path()
    {
        return db.read_archive(path, input);
    }
    db.on_writer(|c| {
        REALM.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                *slot = Some(Realm::new(c)?);
            }
            let conn = c.borrow();
            let behavior = if matches!(
                op,
                Command::HealthRead | Command::Archive | Command::ExplorationPeople | Command::ExplorationCard | Command::ExplorationDetailRead
                    | Command::Input
                    | Command::Identity
                    | Command::Jobs
                    | Command::ScheduleStatus
                    | Command::LibraryDue
                    | Command::Sources
                    | Command::Due
            ) {
                TransactionBehavior::Deferred
            } else {
                TransactionBehavior::Immediate
            };
            let tx = Transaction::new_unchecked(&conn, behavior)?;
            let before = tx.total_changes();
            let result = slot.as_ref().unwrap().run(op.name(), &input)?;
            if tx.total_changes() != before && matches!(op, Command::RhineDocument) {
                crate::library::bump_browse_revision_tx(&tx, "metadata", crate::library::now_epoch_ms())?;
            }
            if tx.total_changes() != before
                && matches!(
                    op,
                    Command::Schedule
                        | Command::LegacyBegin | Command::LegacyStage | Command::LegacyPublish | Command::LegacyCancel
                        | Command::LibraryRecover
                        | Command::LibraryClaim
                        | Command::LibraryFinish
                        | Command::Finish
                        | Command::EnqueueIdentify
                        | Command::EnqueueEnrich
                        | Command::Requery
                        | Command::Cancel
                        | Command::Claim
                        | Command::Recover
                )
            {
                let now = crate::library::now_epoch_ms();
                crate::library::bump_browse_revision_tx(&tx, "metadataTasks", now)?;
                if matches!(op, Command::Finish | Command::LibraryFinish)
                    && result == true
                    && matches!(
                        args[1]["state"].as_str(),
                        Some("identified" | "completed" | "needs_review" | "legacy_result")
                    )
                {
                    crate::library::bump_browse_revision_tx(&tx, "metadata", now)?;
                }
            }
            if matches!(op, Command::RefreshCandidateNames) && result == true {
                crate::library::bump_browse_revision_tx(&tx, "metadata", crate::library::now_epoch_ms())?;
            }
            tx.commit()?;
            Ok(result)
        })
    })
}

/// Startup probe: imported automatic-only and legacy jobs belong to their own scheduler.
pub fn pending(db: &TwilightDb) -> DbResult<bool> {
    db.read(|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM metadata_jobs j WHERE state IN ('queued','retry_wait','running') AND json_extract(j.payload,'$.type') IN ('identify','enrich','resolve') AND EXISTS(SELECT 1 FROM metadata_demands d WHERE d.job_id=j.id AND NOT EXISTS(SELECT 1 FROM metadata_identification_schedule a WHERE a.demand_id=d.batch_id)))",[],|r|r.get(0))?))
}

/// Start the full library owner on restart even when the last remaining demand
/// is automatic or an opt-out must withdraw previously saved consumers.
pub fn library_work_pending(db: &TwilightDb) -> DbResult<bool> {
    db.read(|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM metadata_jobs WHERE state IN ('queued','retry_wait','running') AND json_extract(payload,'$.type') IN ('identify','enrich','resolve','legacy')) OR EXISTS(SELECT 1 FROM metadata_demands d JOIN metadata_identification_schedule a ON a.demand_id=d.batch_id)",[],|r|r.get(0))?))
}

/// Every domain that can change a visible archive row, a selected source or an identity preview.
pub fn archive_stamp(db: &TwilightDb) -> DbResult<[i64; 6]> {
    db.read(|c|Ok(c.query_row("SELECT max(CASE WHEN scope='metadataTasks' THEN revision ELSE 0 END),max(CASE WHEN scope='catalog' THEN revision ELSE 0 END),max(CASE WHEN scope='library' THEN revision ELSE 0 END),max(CASE WHEN scope='metadata' THEN revision ELSE 0 END),max(CASE WHEN scope='ratings' THEN revision ELSE 0 END),max(CASE WHEN scope='preferences' THEN revision ELSE 0 END) FROM browse_revisions WHERE scope IN ('metadataTasks','catalog','library','metadata','ratings','preferences')",[],|r|Ok([r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?]))?))
}

const ACTIVE_METADATA_JOB_STATES_SQL: &str =
    "('queued', 'running', 'retry_wait', 'retrying', 'waiting_rate_limit')";

/// Lists `(job_id, demand_id)` pairs for all demands attached to active/non-terminal metadata jobs.
pub fn list_cancellable_demands(db: &TwilightDb) -> DbResult<Vec<(String, String)>> {
    db.read(|conn| {
        let sql = format!(
            "SELECT d.job_id, d.batch_id
             FROM metadata_demands d
             JOIN metadata_jobs j ON j.id = d.job_id
             WHERE j.state IN {ACTIVE_METADATA_JOB_STATES_SQL}
             ORDER BY d.job_id ASC, d.batch_id ASC"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

/// Counts active/non-terminal metadata enrichment and identification jobs.
pub fn count_active_enrichment_jobs(db: &TwilightDb) -> DbResult<usize> {
    db.read(|conn| {
        let sql = format!(
            "SELECT COUNT(*) FROM metadata_jobs WHERE state IN {ACTIVE_METADATA_JOB_STATES_SQL}"
        );
        let count: i64 = conn.query_row(&sql, [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    })
}
