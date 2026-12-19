use std::sync::{
    Barrier,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use std::time::Duration;
use twilight_db::{DbError, TwilightDb};

#[test]
fn clones_share_a_hard_reader_limit_and_waiters_make_progress() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_with_readers(dir.path().join("library.sqlite"), 2).unwrap();
    let start = Barrier::new(8);
    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let (entered, arrivals) = crossbeam_channel::unbounded();
    let (release, gate) = crossbeam_channel::bounded(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let db = db.clone();
            let (start, active, peak, entered, gate) = (&start, &active, &peak, &entered, &gate);
            scope.spawn(move || {
                start.wait();
                db.read(|conn| {
                    peak.fetch_max(active.fetch_add(1, SeqCst) + 1, SeqCst);
                    entered.send(()).unwrap();
                    gate.recv_timeout(Duration::from_secs(5)).unwrap();
                    conn.query_row("SELECT 1", [], |_| Ok(()))?;
                    active.fetch_sub(1, SeqCst);
                    Ok(())
                })
                .unwrap();
            });
        }
        for _ in 0..2 {
            arrivals.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert!(arrivals.recv_timeout(Duration::from_millis(100)).is_err());
        for _ in 0..8 {
            release.send_timeout((), Duration::from_secs(5)).unwrap();
        }
    });
    assert_eq!(peak.load(SeqCst), 2);
}

#[test]
fn single_reader_reuses_nested_access_and_returns_after_failure() {
    let dir = tempfile::tempdir().unwrap();
    let db = TwilightDb::open_with_readers(dir.path().join("library.sqlite"), 1).unwrap();
    let result = db.read(|outer| {
        let ptr = outer as *const _ as usize;
        db.read(|inner| {
            assert_eq!(ptr, inner as *const _ as usize);
            Ok(())
        })?;
        db.read_version()?;
        Err::<(), _>(DbError::invalid_arg("test"))
    });
    assert!(matches!(result, Err(DbError::InvalidArgument(_))));
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        db.read::<_, ()>(|_| panic!("interrupted query"))
    }));
    assert!(panic.is_err());
    db.read_version().unwrap();
}
