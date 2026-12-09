// Loopback SFTP subsystem with one accessible recording. All keys and host files are temporary.
use super::*;
use russh::{
    Channel, ChannelId,
    server::{self, Auth, Msg, Session},
};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Status, StatusCode,
};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::io::AsyncReadExt as _;

const TRACK: &[u8] = b"public synthetic recording";
#[derive(Default)]
struct Share {
    sent: bool,
}
fn attributes(dir: bool) -> FileAttributes {
    let mut a = FileAttributes::default();
    a.permissions = Some(if dir { 0o40755 } else { 0o100644 });
    a.size = Some(if dir { 0 } else { TRACK.len() as u64 });
    a
}
impl russh_sftp::server::Handler for Share {
    type Error = StatusCode;
    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }
    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, StatusCode> {
        if path != "/" {
            return Err(StatusCode::NoSuchFile);
        }
        self.sent = false;
        Ok(Handle { id, handle: path })
    }
    async fn readdir(&mut self, id: u32, _handle: String) -> Result<Name, StatusCode> {
        if self.sent {
            return Err(StatusCode::Eof);
        }
        self.sent = true;
        Ok(Name {
            id,
            files: vec![File {
                filename: "sample.wav".into(),
                longname: "sample.wav".into(),
                attrs: attributes(false),
            }],
        })
    }
    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        if path != "/" && path != "/sample.wav" {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Attrs {
            id,
            attrs: attributes(path == "/"),
        })
    }
    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, StatusCode> {
        self.stat(id, path).await
    }
    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, StatusCode> {
        self.stat(id, handle).await
    }
    async fn open(
        &mut self,
        id: u32,
        path: String,
        _flags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        if path != "/sample.wav" {
            return Err(StatusCode::NoSuchFile);
        }
        Ok(Handle { id, handle: path })
    }
    async fn read(
        &mut self,
        id: u32,
        _handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let from = offset as usize;
        if from >= TRACK.len() {
            return Err(StatusCode::Eof);
        }
        Ok(Data {
            id,
            data: TRACK[from..(from + len as usize).min(TRACK.len())].into(),
        })
    }
    async fn close(&mut self, id: u32, _handle: String) -> Result<Status, StatusCode> {
        Ok(Status {
            id,
            status_code: StatusCode::Ok,
            error_message: String::new(),
            language_tag: String::new(),
        })
    }
}
struct Peer {
    channel: Option<Channel<Msg>>,
    auth_count: Arc<AtomicUsize>,
}
impl server::Handler for Peer {
    type Error = russh::Error;
    async fn auth_password(&mut self, user: &str, pass: &str) -> Result<Auth, russh::Error> {
        self.auth_count.fetch_add(1, Ordering::SeqCst);
        Ok(if user == "fixture" && pass == "loopback" {
            Auth::Accept
        } else {
            Auth::Reject{proceed_with_methods:None}
        })
    }
    async fn channel_open_session(
        &mut self,
        ch: Channel<Msg>,
        _: &mut Session,
    ) -> Result<bool, russh::Error> {
        self.channel = Some(ch);
        Ok(true)
    }
    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        s: &mut Session,
    ) -> Result<(), russh::Error> {
        if name == "sftp" {
            s.channel_success(id)?;
            let ch = self.channel.take().unwrap();
            tokio::spawn(russh_sftp::server::run(ch.into_stream(), Share::default()));
        } else {
            s.channel_failure(id)?
        }
        Ok(())
    }
}
fn server_key(n: u8) -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::new(
        ssh_key::private::Ed25519Keypair::from_seed(&[n; 32]).into(),
        "local QA",
    )
    .unwrap()
}
#[tokio::test]
async fn ssh_hosts_reject_untrusted_keys_before_auth_and_read_sftp_scp_share() {
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = tcp.local_addr().unwrap().port();
    let hostkey = server_key(41);
    let public = hostkey.public_key().to_openssh().unwrap();
    let other = server_key(42).public_key().to_openssh().unwrap();
    let cfg = Arc::new(server::Config {
        keys: vec![hostkey],
        auth_rejection_time: Duration::ZERO,
        ..Default::default()
    });
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let listener = tokio::spawn(async move {
        while let Ok((s, _)) = tcp.accept().await {
            let cfg = cfg.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                if let Ok(r) = server::run_stream(
                    cfg,
                    s,
                    Peer {
                        channel: None,
                        auth_count: seen,
                    },
                )
                .await
                {
                    let _ = r.await;
                }
            });
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("known_hosts");
    let auth = NetworkAuth::Password {
        username: "fixture".into(),
        password: "loopback".into(),
    };
    for protocol in [NetworkProtocol::Sftp, NetworkProtocol::Scp] {
        let adapter = SshAdapter::new(protocol);
        let profile:NetworkSourceProfile=serde_json::from_value(serde_json::json!({"id":"nas","name":"test","protocol":protocol,"host":"127.0.0.1","port":port,"basePath":"/","createdAt":"","updatedAt":""})).unwrap();
        let host = format!("[127.0.0.1]:{port}");
        for entries in [
            String::new(),
            format!("{host} {other}\n"),
            format!("{host} {public}\n@revoked {host} {public}\n"),
        ] {
            std::fs::write(&path, entries).unwrap();
            let before = count.load(Ordering::SeqCst);
            let err = adapter
                .connect_with_trust(&profile, &auth, vec![path.clone()])
                .await
                .err()
                .expect("rejected key");
            assert!(err.to_string().contains("known_hosts"), "{err}");
            assert_eq!(
                count.load(Ordering::SeqCst),
                before,
                "client authenticated before host was trusted"
            );
        }
        std::fs::write(&path, format!("{host} {public}\n")).unwrap();
        let share = adapter
            .connect_with_trust(&profile, &auth, vec![path.clone()])
            .await
            .unwrap();
        let rows = share.list("/").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "sample.wav");
        assert_eq!(rows[0].protocol, protocol);
        let mut stream = share.read_stream("/sample.wav", 7).await.unwrap();
        let mut got = Vec::new();
        stream.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, &TRACK[7..]);
        drop(stream);
        share.close().await.unwrap();
    }
    listener.abort();
}
