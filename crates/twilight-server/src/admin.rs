//! NDJSON Named-Pipe local administration server & client (`\\.\pipe\twilight-server-<uuid>`).
//!
//! Direct Rust parity with `src/main/server/admin.ts`.

use std::fs::{self, OpenOptions};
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
use uuid::Uuid;

use crate::error::{ServerError, ServerResult};
use crate::profile::SERVER_RUN_FILE;
use crate::runtime::{CoreRequestEnvelope, ServerRuntime};

const ADMIN_MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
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

/// Active local Named-Pipe administration endpoint bound by [`ServerRuntime`].
pub struct ServerAdminHandle {
    address: String,
    run_file: PathBuf,
    shutdown: Arc<AtomicBool>,
    stop_notify: Arc<Notify>,
    task: Option<JoinHandle<()>>,
}

impl ServerAdminHandle {
    /// Binds `\\.\pipe\twilight-server-<uuid>`, writes `<data>/server-run.json` with a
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
        let address = format!("\\\\.\\pipe\\twilight-server-{}", Uuid::new_v4());
        let run_file = root.join(SERVER_RUN_FILE);

        #[cfg(windows)]
        let initial_server = {
            use tokio::net::windows::named_pipe::ServerOptions;
            ServerOptions::new()
                .first_pipe_instance(true)
                .create(&address)?
        };
        #[cfg(not(windows))]
        return Err(ServerError::Runtime(
            "named pipe server requires Windows".into(),
        ));

        let info = AdminAddress {
            pid: std::process::id(),
            address: address.clone(),
            token: token.clone(),
        };
        if run_file.exists() {
            let _ = fs::remove_file(&run_file);
        }
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&run_file)?;
        f.write_all(&serde_json::to_vec(&info)?)?;
        f.sync_all()?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);
        let stop_bg = Arc::clone(&stop_signal);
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
                let run_c = run_file.clone();
                tokio::spawn(async move {
                    handle_pipe_client(connected_pipe, &tok_c, &rt_c, &stop_c, &run_c).await;
                });

                pipe = match ServerOptions::new().create(&addr_bg) {
                    Ok(next) => next,
                    Err(_) => break,
                };
            }
        });

        Ok(Self {
            address,
            run_file: root.join(SERVER_RUN_FILE),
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
        self.shutdown.store(true, Ordering::Release);
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if self.run_file.exists() {
            let _ = fs::remove_file(&self.run_file);
        }
    }
}

impl Drop for ServerAdminHandle {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(t) = self.task.take() {
            t.abort();
        }
        if self.run_file.exists() {
            let _ = fs::remove_file(&self.run_file);
        }
    }
}

#[cfg(windows)]
async fn handle_pipe_client(
    pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    expected_token_hex: &str,
    runtime: &Arc<ServerRuntime>,
    stop_signal: &Arc<Notify>,
    run_file: &Path,
) {
    let (rd, mut wr) = tokio::io::split(pipe);
    let mut reader = BufReader::new(rd);
    let mut line = String::new();
    let read_res = tokio::time::timeout(
        Duration::from_secs(ADMIN_TIMEOUT_SECS),
        reader.read_line(&mut line),
    )
    .await;

    let reply = match read_res {
        Ok(Ok(n)) if n > 0 && line.len() <= ADMIN_MAX_LINE_BYTES => {
            dispatch_admin_line(&line, expected_token_hex, runtime, stop_signal, run_file).await
        }
        Ok(Ok(_)) => AdminWireReply {
            ok: false,
            value: None,
            error: Some("empty or oversized admin request".into()),
            code: None,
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
            code: None,
        },
    };

    if let Ok(mut encoded) = serde_json::to_vec(&reply) {
        encoded.push(b'\n');
        let _ = wr.write_all(&encoded).await;
        let _ = wr.flush().await;
    }
}

async fn dispatch_admin_line(
    line: &str,
    expected_token_hex: &str,
    runtime: &Arc<ServerRuntime>,
    stop_signal: &Arc<Notify>,
    run_file: &Path,
) -> AdminWireReply {
    let env: AdminWireEnvelope = match serde_json::from_str(line.trim()) {
        Ok(v) => v,
        Err(e) => {
            return AdminWireReply {
                ok: false,
                value: None,
                error: Some(format!("invalid admin JSON: {e}")),
                code: None,
            };
        }
    };

    let Ok(supplied) = hex::decode(env.token.trim()) else {
        return AdminWireReply {
            ok: false,
            value: None,
            error: Some("invalid admin credentials".into()),
            code: None,
        };
    };
    let Ok(expected) = hex::decode(expected_token_hex) else {
        return AdminWireReply {
            ok: false,
            value: None,
            error: Some("corrupt server credentials".into()),
            code: None,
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
            let _ = runtime.stop(force).await;
            if run_file.exists() {
                let _ = fs::remove_file(run_file);
            }
            stop_signal.notify_waiters();
            serde_json::to_value(runtime.health()).map_err(ServerError::from)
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
            error: Some(err.to_string()),
            code: None,
        },
    }
}

/// Sends one authenticated NDJSON request to the running server via `<data>/server-run.json`.
pub async fn request_server_admin(
    root: &Path,
    request: AdminRequest,
) -> ServerResult<serde_json::Value> {
    let run_path = root.join(SERVER_RUN_FILE);
    if !run_path.exists() {
        return Err(ServerError::NotFound(format!(
            "server is not running (missing {})",
            run_path.display()
        )));
    }
    let raw = fs::read_to_string(&run_path)?;
    let target: AdminAddress = serde_json::from_str(&raw)?;

    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        const ERROR_PIPE_BUSY: i32 = 231;

        let client = loop {
            match ClientOptions::new().open(&target.address) {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => return Err(ServerError::Io(e)),
            }
        };

        let env = AdminWireEnvelope {
            token: target.token,
            request,
        };
        let mut msg = serde_json::to_vec(&env)?;
        msg.push(b'\n');

        let (rd, mut wr) = tokio::io::split(client);
        wr.write_all(&msg).await?;
        wr.flush().await?;

        let mut reader = BufReader::new(rd);
        let mut line = String::new();
        tokio::time::timeout(
            Duration::from_secs(ADMIN_TIMEOUT_SECS),
            reader.read_line(&mut line),
        )
        .await
        .map_err(|_| ServerError::Runtime("server admin IPC timeout".into()))??;

        let reply: AdminWireReply = serde_json::from_str(line.trim())?;
        if reply.ok {
            Ok(reply.value.unwrap_or(serde_json::Value::Null))
        } else {
            Err(ServerError::Runtime(
                reply.error.unwrap_or_else(|| "unknown admin error".into()),
            ))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (target, request);
        Err(ServerError::Runtime(
            "Windows Named Pipe IPC requires Windows".into(),
        ))
    }
}
