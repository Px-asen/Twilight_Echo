//! Per-user, per-profile activation. The advisory lock also protects stale socket cleanup.
use crate::{Win32Error, Win32Result, launch::*};
use crossbeam_channel::Receiver;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::{fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt}, net::{UnixListener, UnixStream}},
    path::Path,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    thread::{self, JoinHandle},
    time::Duration,
};

pub enum SingleInstanceAcquisition {
    Primary(SingleInstanceLock),
    Secondary { pipe_name: String },
}
pub struct SingleInstanceLock {
    _lock: File,
    socket: String,
}

impl SingleInstanceLock {
    pub fn acquire_for_env() -> Win32Result<SingleInstanceAcquisition> {
        Self::acquire(std::env::var("TWILIGHT_GPUI_PROFILE").ok().as_deref())
    }

    pub fn acquire(scope: Option<&str>) -> Win32Result<SingleInstanceAcquisition> {
        let uid = unsafe { libc::geteuid() };
        // Keep the path short enough for sockaddr_un even with macOS's long TMPDIR.
        let dir = Path::new("/tmp").join(format!("twilight-echo-{uid}"));
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
            && e.kind() != io::ErrorKind::AlreadyExists { return Err(e.into()); }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return Err(Win32Error::InvalidState("unsafe activation directory".into()));
        }
        let stem = dir.join(fnv1a_hex(scope.unwrap_or_default()));
        let socket = stem.with_extension("sock").to_string_lossy().into_owned();
        let file = File::options().create(true).read(true).write(true).truncate(false)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW).open(stem.with_extension("lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(SingleInstanceAcquisition::Primary(Self{_lock:file, socket})),
            Err(fs::TryLockError::WouldBlock) => Ok(SingleInstanceAcquisition::Secondary{pipe_name:socket}),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
    pub fn pipe_name(&self) -> &str { &self.socket }
}

pub struct SingleInstanceServer {
    path: String,
    events: Receiver<SingleInstanceMessage>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl SingleInstanceServer {
    pub fn start(path: impl Into<String>) -> Win32Result<Self> {
        let path = path.into();
        if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket()) {
            fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        let (tx, events) = crossbeam_channel::bounded(32);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let worker = thread::Builder::new().name("twilight-activation".into()).spawn(move || {
            for client in listener.incoming() {
                if stop.load(Ordering::Acquire) { break; }
                let Ok(mut stream) = client else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut bytes = Vec::new();
                if let Ok(len) = (&mut stream).take((SINGLE_INSTANCE_MAX_PAYLOAD_BYTES+1) as u64).read_to_end(&mut bytes)
                    && len <= SINGLE_INSTANCE_MAX_PAYLOAD_BYTES
                    && let Ok(msg) = serde_json::from_slice(&bytes)
                    && tx.try_send(msg).is_ok() {
                    let _ = stream.write_all(&[1]);
                }
            }
        })?;
        Ok(Self {path, events, stopping, worker:Some(worker)})
    }
    pub fn events(&self) -> &Receiver<SingleInstanceMessage> { &self.events }
    pub fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.stopping.store(true, Ordering::Release);
            let _ = UnixStream::connect(&self.path);
            let _ = worker.join();
            let _ = fs::remove_file(&self.path);
        }
    }
}
impl Drop for SingleInstanceServer { fn drop(&mut self){ self.stop(); } }

pub fn send_single_instance_message(path: &str, msg: &SingleInstanceMessage) -> Win32Result<()> {
    let bytes = serde_json::to_vec(msg)?;
    if bytes.len() > SINGLE_INSTANCE_MAX_PAYLOAD_BYTES {
        return Err(Win32Error::InvalidArgument("launch arguments too long".into()));
    }
    let mut remaining = 40;
    let mut stream = loop {
        match UnixStream::connect(path) {
            Ok(stream) => break stream,
            Err(e) if remaining > 0 && matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => {
                remaining -= 1;
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(e.into()),
        }
    };
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(&bytes)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut ack = [0];
    stream.read_exact(&mut ack)?;
    if ack != [1] { return Err(Win32Error::Message("launch request rejected".into())); }
    Ok(())
}

pub fn open_external_url(url: &str) -> Win32Result<()> {
    let parsed = url::Url::parse(validate_external_http_url(url)?)?;
    if !parsed.has_host() {return Err(Win32Error::InvalidArgument("no URL host".into()));}
    open_item(Path::new(parsed.as_str()),false)
}
pub fn open_directory_in_explorer(path:&Path) -> Win32Result<()> {open_item(&path.canonicalize()?, false)}
pub fn reveal_file_in_explorer(path:&Path) -> Win32Result<()> { open_item(&path.canonicalize()?,true) }
fn open_item(path:&Path,reveal:bool)->Win32Result<()> {
    #[cfg(target_os="macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os="macos")]
    if reveal {command.arg("-R");}
    #[cfg(target_os="linux")]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(target_os="linux")]
    let path = if reveal {path.parent().unwrap_or(path)} else {path};
    let mut child = command.arg(path).spawn()?;
    thread::spawn(move || {let _ = child.wait();});
    Ok(())
}

#[test]
fn second_launch_forwards_relative_media_and_releases_socket() {
    let dir = tempfile::tempdir().unwrap();
    let scope = dir.path().to_str();
    let SingleInstanceAcquisition::Primary(lock) = SingleInstanceLock::acquire(scope).unwrap() else { panic!() };
    let server = SingleInstanceServer::start(lock.pipe_name()).unwrap();
    let SingleInstanceAcquisition::Secondary{pipe_name} = SingleInstanceLock::acquire(scope).unwrap() else { panic!() };
    let msg = SingleInstanceMessage {cwd:scope.unwrap().into(), argv:vec!["te".into(),"01 Track.flac".into(),"01 Track.flac".into(),"--help".into(),"cover.png".into()]};
    send_single_instance_message(&pipe_name,&msg).unwrap();
    assert_eq!(server.events().try_recv().unwrap(),msg);
    let files = extract_associated_file_paths(&msg.argv,dir.path(),|_|true);
    assert_eq!(files.len(),1);
    assert_eq!(files[0].path,dir.path().join("01 Track.flac"));
    drop(server);
    assert!(!Path::new(&pipe_name).exists());
    drop(lock);
    assert!(matches!(SingleInstanceLock::acquire(scope).unwrap(),SingleInstanceAcquisition::Primary(_)));
}
