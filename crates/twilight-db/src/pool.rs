//! Connection architecture for `twilight.sqlite`: one dedicated serialized writer thread
//! (`BEGIN IMMEDIATE`) and a pool of `SQLITE_OPEN_READ_ONLY` WAL reader connections.

use std::cell::{OnceCell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

use crossbeam_channel::{Receiver, Sender, bounded};
use parking_lot::{Condvar, Mutex, ReentrantMutex};
use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::error::{DbError, DbResult};
use crate::schema::{apply_schema, configure_reader_connection};

/// Default maximum concurrent WAL readers per database handle, including its clones.
pub const DEFAULT_READER_POOL_SIZE: usize = 4;

type Writer = Rc<RefCell<Connection>>;
type WriteTask = Box<dyn FnOnce(&Writer) + Send>;

/// SQLite WAL checkpoint mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointMode {
    /// Non-blocking passive checkpoint.
    Passive,
    /// Waits for readers and checkpoints all frames.
    Full,
    /// Blocks new writers after finishing current readers.
    Restart,
    /// Checkpoints everything and truncates the WAL file back to zero bytes.
    Truncate,
}

/// Primary handle to `twilight.sqlite`, safe to clone and share across threads.
#[derive(Clone)]
pub struct TwilightDb {
    inner: Arc<TwilightDbInner>,
    pub(crate) version_session: Arc<Mutex<Option<crate::version_store::Snapshot>>>,
}

/// An opaque cache token scoped to a database connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadVersion {
    connection: u64,
    version: u64,
}

static NEXT_CONNECTION_ID: AtomicU64 = AtomicU64::new(0);

struct PooledReader {
    connection: Connection,
    id: u64,
}

impl PooledReader {
    fn open(path: &Path) -> DbResult<Self> {
        Ok(Self {
            connection: open_readonly_conn(path)?,
            id: NEXT_CONNECTION_ID.fetch_add(1, Ordering::Relaxed),
        })
    }
}

struct ReaderPool {
    slots: Vec<ReentrantMutex<OnceCell<PooledReader>>>,
    idle: Mutex<Vec<usize>>,
    returned: Condvar,
}

struct ReaderLease<'a> {
    pool: &'a ReaderPool,
    index: usize,
}

impl Drop for ReaderLease<'_> {
    fn drop(&mut self) {
        self.pool.idle.lock().push(self.index);
        self.pool.returned.notify_one();
    }
}

impl ReaderPool {
    fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity).map(|_| ReentrantMutex::default()).collect(),
            idle: Mutex::new((0..capacity).rev().collect()),
            returned: Condvar::new(),
        }
    }

    fn read<R>(&self, path: &Path, f: impl FnOnce(&PooledReader) -> DbResult<R>) -> DbResult<R> {
        // Nested lookups share their caller's WAL snapshot, even with a single slot.
        if let Some(slot) = self
            .slots
            .iter()
            .find(|slot| slot.is_owned_by_current_thread())
        {
            let reader = slot.lock();
            return f(reader.get().expect("active reader"));
        }
        let lease = {
            let mut idle = self.idle.lock();
            while idle.is_empty() {
                self.returned.wait(&mut idle);
            }
            ReaderLease {
                pool: self,
                index: idle.pop().unwrap(),
            }
        };
        // Unlock before returning the index, including on failed open or unwind.
        let slot = self.slots[lease.index].lock();
        if slot.get().is_none() {
            slot.set(PooledReader::open(path)?)
                .ok()
                .expect("vacant reader slot");
        }
        f(slot.get().unwrap())
    }
}

struct TwilightDbInner {
    db_path: Option<PathBuf>,
    writer_tx: Mutex<Option<Sender<WriteTask>>>,
    writer_handle: Mutex<Option<JoinHandle<()>>>,
    readers: ReaderPool,
    memory_connection_id: Option<u64>,
    archive: Mutex<Option<crate::metadata_work::ArchiveReader>>,
}

impl TwilightDb {
    /// Opens or creates a file-backed `twilight.sqlite` with WAL mode, 512 MiB `mmap`,
    /// a dedicated serialized writer thread, and a pool of `SQLITE_OPEN_READ_ONLY` readers.
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        Self::open_with_readers(path, DEFAULT_READER_POOL_SIZE)
    }

    /// Opens or creates a file-backed `twilight.sqlite` with a custom maximum reader pool size.
    pub fn open_with_readers(path: impl AsRef<Path>, max_readers: usize) -> DbResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let writer_conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        apply_schema(&writer_conn)?;

        let pool_cap = max_readers.max(1);
        let readers = ReaderPool::new(pool_cap);
        for slot in readers.slots.iter().take(2) {
            slot.lock()
                .set(PooledReader::open(&path)?)
                .ok()
                .expect("new reader slot");
        }

        let (tx, rx) = bounded::<WriteTask>(512);
        let handle = spawn_writer_thread(writer_conn, rx)?;

        Ok(Self {
            version_session: Default::default(),
            inner: Arc::new(TwilightDbInner {
                db_path: Some(path),
                writer_tx: Mutex::new(Some(tx)),
                writer_handle: Mutex::new(Some(handle)),
                archive: Mutex::default(),
                readers,
                memory_connection_id: None,
            }),
        })
    }

    /// Opens an in-memory `twilight.sqlite` instance initialized with the full `STRICT` schema.
    /// Useful for fast deterministic unit tests; all reads and writes share the dedicated owner thread.
    pub fn open_in_memory() -> DbResult<Self> {
        let writer_conn = Connection::open_in_memory()?;
        apply_schema(&writer_conn)?;

        let (tx, rx) = bounded::<WriteTask>(512);
        let handle = spawn_writer_thread(writer_conn, rx)?;

        Ok(Self {
            version_session: Default::default(),
            inner: Arc::new(TwilightDbInner {
                db_path: None,
                writer_tx: Mutex::new(Some(tx)),
                writer_handle: Mutex::new(Some(handle)),
                archive: Mutex::default(),
                readers: ReaderPool::new(0),
                memory_connection_id: Some(NEXT_CONNECTION_ID.fetch_add(1, Ordering::Relaxed)),
            }),
        })
    }

    /// Returns the filesystem path of a file-backed database, or `None` for in-memory instances.
    pub fn path(&self) -> Option<&Path> {
        self.inner.db_path.as_deref()
    }

    pub(crate) fn read_archive(&self, path: &Path, input: String) -> DbResult<serde_json::Value> {
        let sender = {
            let mut worker = self.inner.archive.lock();
            if worker.is_none() {
                *worker = Some(crate::metadata_work::ArchiveReader::start(
                    open_readonly_conn(path)?,
                )?);
            }
            worker.as_ref().unwrap().sender().clone()
        };
        let (done, result) = bounded(1);
        sender
            .send((input, done))
            .map_err(|_| DbError::ChannelClosed)?;
        result.recv().map_err(|_| DbError::ChannelClosed)?
    }

    /// Executes a read-only closure on a pooled `SQLITE_OPEN_READ_ONLY` WAL connection
    /// (or the owner connection when opened in-memory).
    pub fn read<F, R>(&self, f: F) -> DbResult<R>
    where
        F: FnOnce(&Connection) -> DbResult<R> + Send,
        R: Send,
    {
        let Some(path) = self.inner.db_path.as_deref() else {
            return self.write_raw(|conn| f(conn));
        };
        self.inner
            .readers
            .read(path, |reader| f(&reader.connection))
    }

    /// Samples the version before loading cached data. A different result requires reloading.
    /// A pool connection change also invalidates the token because SQLite versions are local
    /// to each reader. The read-only readers observe commits from every writer connection.
    pub fn read_version(&self) -> DbResult<ReadVersion> {
        let Some(path) = self.inner.db_path.as_deref() else {
            // An in-memory database has only the owner connection. Count its own changes.
            return self.read(|conn| {
                Ok(ReadVersion {
                    connection: self.inner.memory_connection_id.expect("in-memory owner"),
                    version: conn.total_changes(),
                })
            });
        };
        self.inner.readers.read(path, |reader| {
            let version = reader
                .connection
                .prepare_cached("PRAGMA main.data_version")?
                .query_row([], |row| row.get(0))?;
            Ok(ReadVersion {
                connection: reader.id,
                version,
            })
        })
    }

    /// Runs a serialized `BEGIN IMMEDIATE` write transaction on the dedicated writer thread.
    pub fn write<F, R>(&self, f: F) -> DbResult<R>
    where
        F: FnOnce(&Transaction<'_>) -> DbResult<R> + Send,
        R: Send,
    {
        self.write_raw(|conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let out = f(&tx)?;
            tx.commit()?;
            Ok(out)
        })
    }

    /// Runs a serialized closure directly with `&mut Connection` on the dedicated writer thread.
    /// Prefer [`Self::write`] for atomic transactional writes.
    pub fn write_raw<F, R>(&self, f: F) -> DbResult<R>
    where
        F: FnOnce(&mut Connection) -> DbResult<R> + Send,
        R: Send,
    {
        self.on_writer(|owner| f(&mut owner.borrow_mut()))
    }

    /// Runs on the existing writer thread. A fixed first-party metadata program can perform
    /// synchronous parameterized statements on this connection inside one native transaction.
    /// The handle is non-Send and never leaves its owner thread.
    pub(crate) fn on_writer<F, R>(&self, f: F) -> DbResult<R>
    where
        F: FnOnce(&Writer) -> DbResult<R> + Send,
        R: Send,
    {
        let tx_sender = {
            let guard = self.inner.writer_tx.lock();
            guard.clone().ok_or(DbError::ChannelClosed)?
        };
        let (done_tx, done_rx) = bounded::<DbResult<R>>(1);

        // SAFETY: We wait synchronously on `done_rx.recv()` before returning, so `f` and `R`
        // outlive the writer thread's execution of `job`. Using a scoped wrapper avoids
        // forcing `'static` bounds on callers that borrow stack state for a synchronous DB call.
        let wrapper: WriteTask = unsafe {
            let boxed: Box<dyn FnOnce(&Writer) + Send> = Box::new(move |conn| {
                let res = f(conn);
                let _ = done_tx.send(res);
            });
            std::mem::transmute::<
                Box<dyn FnOnce(&Writer) + Send>,
                Box<dyn FnOnce(&Writer) + Send + 'static>,
            >(boxed)
        };

        tx_sender
            .send(wrapper)
            .map_err(|_| DbError::ChannelClosed)?;
        done_rx.recv().map_err(|_| DbError::ChannelClosed)?
    }

    /// Triggers a WAL checkpoint on file-backed databases (no-op for in-memory databases).
    pub fn checkpoint_wal(&self, mode: CheckpointMode) -> DbResult<(i32, i32)> {
        if self.inner.db_path.is_none() {
            return Ok((0, 0));
        }
        let sql = match mode {
            CheckpointMode::Passive => "PRAGMA wal_checkpoint(PASSIVE);",
            CheckpointMode::Full => "PRAGMA wal_checkpoint(FULL);",
            CheckpointMode::Restart => "PRAGMA wal_checkpoint(RESTART);",
            CheckpointMode::Truncate => "PRAGMA wal_checkpoint(TRUNCATE);",
        };
        self.write_raw(|conn| {
            let (log, checkpointed): (i32, i32) =
                conn.query_row(sql, [], |r| Ok((r.get(1)?, r.get(2)?)))?;
            Ok((log, checkpointed))
        })
    }

    /// Runs SQLite's online backup API (`rusqlite::backup::Backup`) to safely snapshot the live
    /// database to `dest_path`, temporarily enforcing `PRAGMA synchronous = FULL` on destination.
    pub fn backup_to(&self, dest_path: impl AsRef<Path>) -> DbResult<()> {
        let dest_path = dest_path.as_ref().to_path_buf();
        if let Some(parent) = dest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        self.write_raw(move |src_conn| {
            let mut dst_conn = Connection::open_with_flags(
                &dest_path,
                OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_CREATE
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            dst_conn.execute_batch("PRAGMA synchronous = FULL;")?;
            let backup = Backup::new(src_conn, &mut dst_conn)?;
            backup.run_to_completion(256, std::time::Duration::from_millis(2), None)?;
            Ok(())
        })
    }

    /// Frees cached SQLite allocator pages on the writer and pooled reader connections.
    pub fn shrink_memory(&self) -> DbResult<()> {
        self.write_raw(|conn| {
            conn.execute_batch("PRAGMA shrink_memory;")?;
            Ok(())
        })?;
        for slot in &self.inner.readers.slots {
            if let Some(guard) = slot.try_lock()
                && let Some(reader) = guard.get()
            {
                let _ = reader.connection.execute_batch("PRAGMA shrink_memory;");
            }
        }
        Ok(())
    }
}

impl Drop for TwilightDbInner {
    fn drop(&mut self) {
        if let Some(tx) = self.writer_tx.lock().take() {
            drop(tx);
        }
        if let Some(handle) = self.writer_handle.lock().take() {
            let _ = handle.join();
        }
    }
}

fn open_readonly_conn(path: &Path) -> DbResult<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    configure_reader_connection(&conn)?;
    Ok(conn)
}

fn spawn_writer_thread(conn: Connection, rx: Receiver<WriteTask>) -> DbResult<JoinHandle<()>> {
    thread::Builder::new()
        .name("twilight-db-writer".to_string())
        .spawn(move || {
            let owner = Rc::new(RefCell::new(conn));
            while let Ok(task) = rx.recv() {
                task(&owner);
            }
        })
        .map_err(DbError::Io)
}
