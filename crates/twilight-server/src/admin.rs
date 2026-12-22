//! Authenticated NDJSON over a Windows named pipe or a private Unix-domain socket.
//!
//! Direct Rust parity with `src/main/server/admin.ts`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
#[cfg(windows)]
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};
use crate::profile::SERVER_RUN_FILE;
use crate::runtime::{CoreRequestEnvelope, ServerRuntime};

/// Maximum NDJSON line size accepted over the admin pipe (`4 MiB`, matching `admin.ts:45`).
pub const ADMIN_MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
const ADMIN_TIMEOUT_SECS: u64 = 60;

/// Metadata written to `<data>/server-run.json` (`admin.ts:9-13`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminAddress {
    pub pid: u32,
    pub address: String,
    pub token: String,
}

/// NDJSON request payload routed over the admin named pipe.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AdminRequest {
    Status,
    Rpc {
        request: CoreRequestEnvelope,
    },
    Stop {
        #[serde(default)]
        force: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct AdminWireEnvelope {
    token: String,
    request: AdminRequest,
}

#[derive(Debug, Serialize, Deserialize)]
struct AdminWireReply {
    ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<String>,
}

/// Active local administration endpoint bound by [`ServerRuntime`].
pub struct ServerAdminHandle {
    address: String,
    run_file: PathBuf,
    shutdown: Arc<AtomicBool>,
    stop_notify: Arc<Notify>,
    task: Option<JoinHandle<()>>,
    #[cfg(unix)]
    socket_dir: Option<tempfile::TempDir>,
}

impl ServerAdminHandle {
    /// Binds a private endpoint, writes `<data>/server-run.json` with a
    /// 64-hex token, and notifies `stop_signal` whenever an authenticated `stop` command arrives.
    pub async fn start(
        runtime: Arc<ServerRuntime>,
        root: &Path,
        stop_signal: Arc<Notify>,
    ) -> ServerResult<Self> {
        let mut token_bytes = [0u8; 32];
        getrandom::fill(&mut token_bytes)
            .map_err(|e| ServerError::Runtime(format!("entropy error: {e}")))?;
        let token = hex::encode(token_bytes);
        #[cfg(windows)]
        let address = format!("\\\\.\\pipe\\twilight-server-{}", Uuid::new_v4());
        let run_file = root.join(SERVER_RUN_FILE);

        #[cfg(windows)]
        let initial_server = {
            use tokio::net::windows::named_pipe::ServerOptions;
            ServerOptions::new()
                .first_pipe_instance(true)
                .create(&address)?
        };
        #[cfg(unix)]
        let (socket_dir, address, listener) = {
            use std::os::unix::fs::PermissionsExt;
            // A long macOS TMPDIR or profile path need not fit in sockaddr_un.
            let dir = tempfile::Builder::new().prefix("twilight-admin-")
                .permissions(fs::Permissions::from_mode(0o700)).tempdir_in("/tmp")?;
            let path = dir.path().join("admin.sock");
            let listener = tokio::net::UnixListener::bind(&path)?;
            (dir, path.to_string_lossy().into_owned(), listener)
        };

        let info = AdminAddress {
            pid: std::process::id(),
            address: address.clone(),
            token: token.clone(),
        };
        let mut f = tempfile::NamedTempFile::new_in(root)?;
        f.write_all(&serde_json::to_vec(&info)?)?;
        f.as_file().sync_all()?;
        f.persist(&run_file).map_err(|e| e.error)?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);
        let stop_bg = Arc::clone(&stop_signal);
        #[cfg(windows)]
        let addr_bg = address.clone();

        #[cfg(windows)]
        let task = tokio::spawn(async move {
            use tokio::net::windows::named_pipe::ServerOptions;
            let mut pipe = initial_server;
            while !shutdown_bg.load(Ordering::Acquire) {
                let wait_res =
                    tokio::time::timeout(Duration::from_millis(200), pipe.connect()).await;
                let Ok(connect_res) = wait_res else {
                    continue;
                };
                if connect_res.is_err() {
                    break;
                }
                let connected_pipe = pipe;
                let rt_c = Arc::clone(&runtime);
                let tok_c = token.clone();
                let stop_c = Arc::clone(&stop_bg);
                tokio::spawn(async move {
                    handle_pipe_client(connected_pipe, &tok_c, &rt_c, &stop_c).await;
                });

                pipe = match ServerOptions::new().create(&addr_bg) {
                    Ok(next) => next,
                    Err(_) => break,
                };
            }
        });

        #[cfg(unix)]
        let task = tokio::spawn(async move {
            while !shutdown_bg.load(Ordering::Acquire) {
                let (client, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        tracing::error!(%e, "admin socket accept failed");
                        break;
                    }
                };
                let rt = runtime.clone();
                let token = token.clone();
                let stop = stop_bg.clone();
                tokio::spawn(async move {
                    handle_pipe_client(client, &token, &rt, &stop).await;
                });
            }
        });

        Ok(Self {
            address,
            run_file,
            #[cfg(unix)]
            socket_dir: Some(socket_dir),
            shutdown,
            stop_notify: stop_signal,
            task: Some(task),
        })
    }

    #[must_use]
    pub fn pipe_address(&self) -> &str {
        &self.address
    }

    #[must_use]
    pub fn stop_notifier(&self) -> Arc<Notify> {
        Arc::clone(&self.stop_notify)
    }

    /// Closes the pipe server and deletes `<data>/server-run.json`.
    pub async fn close(&mut self) {
        self.shutdown_endpoint();
    }

    fn shutdown_endpoint(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let Some(task) = self.task.take() else { return };
        task.abort();
        #[cfg(unix)]
        self.socket_dir.take();
        if fs::read(&self.run_file).ok().and_then(|b| serde_json::from_slice::<AdminAddress>(&b).ok())
            .is_some_and(|info| info.address == self.address) {
            let _ = fs::remove_file(&self.run_file);
        }
    }
}

impl Drop for ServerAdminHandle {
    fn drop(&mut self) {
        self.shutdown_endpoint();
    }
}

async fn handle_pipe_client(
    pipe: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    expected_token_hex: &str,
    runtime: &Arc<ServerRuntime>,
    stop_signal: &Arc<Notify>,
) {
    let (rd, mut wr) = tokio::io::split(pipe);
    let mut reader = BufReader::new(rd);
    let mut buf = Vec::new();
    let read_res = tokio::time::timeout(
        Duration::from_secs(ADMIN_TIMEOUT_SECS),
        read_bounded_line(&mut reader, &mut buf, ADMIN_MAX_LINE_BYTES),
    )
    .await;

    let mut stopped = false;
    let reply = match read_res {
        Ok(Ok(BoundedLine::Line)) => match std::str::from_utf8(&buf) {
            Ok(line) if !line.trim().is_empty() => {
                dispatch_admin_line(line, expected_token_hex, runtime, &mut stopped).await
            }
            _ => AdminWireReply {
                ok: false,
                value: None,
                error: Some("empty or invalid UTF-8 admin request".into()),
                code: Some("INVALID_ARGUMENT".into()),
            },
        },
        Ok(Ok(BoundedLine::Eof)) => AdminWireReply {
            ok: false,
            value: None,
            error: Some("empty admin request".into()),
            code: Some("INVALID_ARGUMENT".into()),
        },
        Ok(Ok(BoundedLine::TooLarge)) => AdminWireReply {
            ok: false,
            value: None,
            error: Some("admin request exceeds 4 MiB limit".into()),
            code: Some("INVALID_ARGUMENT".into()),
        },
        Ok(Err(e)) => AdminWireReply {
            ok: false,
            value: None,
            error: Some(e.to_string()),
            code: None,
        },
        Err(_) => AdminWireReply {
            ok: false,
            value: None,
            error: Some("admin request timed out".into()),
            code: Some("TIMEOUT".into()),
        },
    };

    if let Ok(mut encoded) = serde_json::to_vec(&reply) {
        encoded.push(b'\n');
        let _ = wr.write_all(&encoded).await;
        let _ = wr.flush().await;
    }
    if stopped {
        stop_signal.notify_one();
    }
}

enum BoundedLine {
    Line,
    Eof,
    TooLarge,
}

async fn read_bounded_line<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_bytes: usize,
) -> std::io::Result<BoundedLine> {
    out.clear();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(if out.is_empty() {
                BoundedLine::Eof
            } else {
                BoundedLine::Line
            });
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            if out.len() + take > max_bytes {
                reader.consume(take);
                return Ok(BoundedLine::TooLarge);
            }
            out.extend_from_slice(&available[..take]);
            reader.consume(take);
            return Ok(BoundedLine::Line);
        }
        let len = available.len();
        if out.len() + len > max_bytes {
            reader.consume(len);
            return Ok(BoundedLine::TooLarge);
        }
        out.extend_from_slice(available);
        reader.consume(len);
    }
}

async fn dispatch_admin_line(
    line: &str,
    expected_token_hex: &str,
    runtime: &Arc<ServerRuntime>,
    stopped: &mut bool,
) -> AdminWireReply {
    let env: AdminWireEnvelope = match serde_json::from_str(line.trim()) {
        Ok(v) => v,
        Err(e) => {
            return AdminWireReply {
                ok: false,
                value: None,
                error: Some(format!("invalid admin JSON: {e}")),
                code: Some("INVALID_ARGUMENT".into()),
            };
        }
    };

    let Ok(supplied) = hex::decode(env.token.trim()) else {
        return AdminWireReply {
            ok: false,
            value: None,
            error: Some("invalid admin credentials".into()),
            code: Some("unauthorized".into()),
        };
    };
    let Ok(expected) = hex::decode(expected_token_hex) else {
        return AdminWireReply {
            ok: false,
            value: None,
            error: Some("corrupt server credentials".into()),
            code: Some("unauthorized".into()),
        };
    };
    if supplied.len() != 32 || !bool::from(supplied.ct_eq(&expected)) {
        return AdminWireReply {
            ok: false,
            value: None,
            error: Some("invalid admin token".into()),
            code: Some("unauthorized".into()),
        };
    }

    let result: ServerResult<serde_json::Value> = match env.request {
        AdminRequest::Status => serde_json::to_value(runtime.health()).map_err(ServerError::from),
        AdminRequest::Rpc { request } => runtime.handle_rpc(&request).await,
        AdminRequest::Stop { force } => {
            match runtime.stop(force).await {
                Ok(()) => {
                    *stopped = true;
                    serde_json::to_value(runtime.health()).map_err(ServerError::from)
                }
                Err(error) => Err(error),
            }
        }
    };

    match result {
        Ok(value) => AdminWireReply {
            ok: true,
            value: Some(value),
            error: None,
            code: None,
        },
        Err(err) => AdminWireReply {
            ok: false,
            value: None,
            code: err.error_code().map(str::to_string),
            error: Some(err.to_string()),
        },
    }
}

/// Sends one authenticated NDJSON request to the running server via `<data>/server-run.json`.
pub async fn request_server_admin(
    root: &Path,
    request: AdminRequest,
) -> ServerResult<serde_json::Value> {
    request_server_admin_with_timeout(root, request, Duration::from_secs(ADMIN_TIMEOUT_SECS)).await
}

async fn request_server_admin_with_timeout(
    root: &Path,
    request: AdminRequest,
    timeout: Duration,
) -> ServerResult<serde_json::Value> {
    let run_path = root.join(SERVER_RUN_FILE);
    if !run_path.exists() {
        return Err(ServerError::NotFound(format!(
            "server is not running (missing {})",
            run_path.display()
        )));
    }
    let target: AdminAddress = serde_json::from_slice(&fs::read(run_path)?)?;
    tokio::time::timeout(timeout, exchange_admin_request(target, request))
        .await
        .map_err(|_| ServerError::Runtime("server admin IPC timeout".into()))?
}

async fn exchange_admin_request(
    target: AdminAddress,
    request: AdminRequest,
) -> ServerResult<serde_json::Value> {
    #[cfg(unix)]
    let mut pipe = tokio::net::UnixStream::connect(&target.address).await?;
    #[cfg(windows)]
    use tokio::net::windows::named_pipe::ClientOptions;
    #[cfg(windows)]
    const ERROR_PIPE_BUSY: i32 = 231;
    #[cfg(windows)]
    let mut pipe = loop {
        match ClientOptions::new().open(&target.address) {
            Ok(pipe) => break pipe,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(e) => return Err(e.into()),
        }
    };
    let mut msg = serde_json::to_vec(&AdminWireEnvelope { token: target.token, request })?;
    msg.push(b'\n');
    pipe.write_all(&msg).await?;
    pipe.flush().await?;
    let mut line = String::new();
    BufReader::new(pipe).read_line(&mut line).await?;
    let reply: AdminWireReply = serde_json::from_str(line.trim())?;
    if reply.ok {
        Ok(reply.value.unwrap_or(serde_json::Value::Null))
    } else {
        Err(ServerError::from_wire(
            reply.code.as_deref(),
            reply.error.unwrap_or_else(|| "unknown admin error".into()),
        ))
    }
}

/// Blocking upgrade callers may already be inside the CLI's Tokio runtime. Drive cancellable
/// named-pipe I/O on a separate thread and join it before the probe releases the candidate.
pub fn request_server_admin_sync(
    root: &Path,
    request: AdminRequest,
    timeout: Duration,
) -> ServerResult<serde_json::Value> {
    std::thread::scope(|scope| {
        scope.spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(request_server_admin_with_timeout(root, request, timeout))
        }).join().map_err(|_| ServerError::Runtime("admin IPC worker panicked".into()))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn private_socket_serves_status_then_stops_and_releases_profile() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("profile");
        crate::profile::initialize_server_profile(&root, &[]).unwrap();
        let mut opts = crate::runtime::ServerRuntimeOptions::for_profile(root.clone(), true);
        opts.enable_remote = false;
        let runtime = ServerRuntime::start(opts).await.unwrap();
        let signal = Arc::new(Notify::new());
        let mut admin = ServerAdminHandle::start(runtime, &root, signal.clone()).await.unwrap();
        let socket = PathBuf::from(admin.pipe_address());
        let descriptor = root.join(SERVER_RUN_FILE);
        for path in [socket.parent().unwrap(), &descriptor] {
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
        assert!(matches!(crate::profile::unlock_stopped_server_profile(&root), Err(ServerError::Locked(_))));
        let status = request_server_admin(&root, AdminRequest::Status).await.unwrap();
        assert_eq!(status["phase"], "ready");
        let stop = request_server_admin(&root, AdminRequest::Stop { force: false }).await.unwrap();
        assert_eq!(stop["phase"], "stopped");
        tokio::time::timeout(Duration::from_secs(1), signal.notified()).await.unwrap();
        admin.close().await;
        assert!(!socket.exists() && !descriptor.exists());
        assert!(!root.join(crate::profile::SERVER_LOCK_FILE).exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sync_admin_times_out_after_the_pipe_accepts() {
        let tmp = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let socket_dir = tempfile::tempdir_in("/tmp").unwrap();
        #[cfg(unix)]
        let address = socket_dir.path().join("admin.sock").to_string_lossy().into_owned();
        #[cfg(unix)]
        let listener = tokio::net::UnixListener::bind(&address).unwrap();
        #[cfg(windows)]
        let address = format!(r"\\.\pipe\twilight-admin-test-{}", Uuid::new_v4());
        #[cfg(windows)]
        let pipe = tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(true).create(&address).unwrap();
        fs::write(tmp.path().join(SERVER_RUN_FILE), serde_json::to_vec(&AdminAddress {
            pid: std::process::id(), address, token: "test".into(),
        }).unwrap()).unwrap();
        let (release, hold_open) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            #[cfg(windows)]
            pipe.connect().await.unwrap();
            #[cfg(unix)]
            let (pipe, _) = listener.accept().await.unwrap();
            let mut line = String::new();
            let mut reader = BufReader::new(pipe);
            reader.read_line(&mut line).await.unwrap();
            assert!(line.contains("status"));
            let _ = tokio::time::timeout(Duration::from_secs(5), hold_open).await;
        });
        let error = request_server_admin_sync(tmp.path(), AdminRequest::Status, Duration::from_millis(250))
            .unwrap_err();
        let _ = release.send(());
        server.await.unwrap();
        assert!(error.to_string().contains("IPC timeout"), "{error}");
    }
}
