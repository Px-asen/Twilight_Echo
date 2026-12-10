// Only loopback is bound. A freshly generated CA stays in this test task's verifier.
use super::*;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::{
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
const TRACK: &[u8] = b"local ftps audio recording";
#[derive(Default)]
struct Events {
    upgrades: AtomicUsize,
    users: AtomicUsize,
    data: AtomicUsize,
}
async fn control(
    mut sock: TcpStream,
    acceptor: tokio_rustls::TlsAcceptor,
    ev: Arc<Events>,
) -> std::io::Result<()> {
    sock.write_all(b"220 NAS fixture\r\n").await?;
    let mut reader = BufReader::new(sock);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    if !line.trim().eq_ignore_ascii_case("AUTH TLS") {
        return Ok(());
    }
    ev.upgrades.fetch_add(1, Ordering::SeqCst);
    let mut sock = reader.into_inner();
    sock.write_all(b"234 Proceed with TLS\r\n").await?;
    let ctrl = acceptor.accept(sock).await?;
    let (r, mut w) = tokio::io::split(ctrl);
    let mut r = BufReader::new(r);
    let mut port = None;
    let mut private = false;
    let mut offset = 0;
    loop {
        line.clear();
        if r.read_line(&mut line).await? == 0 {
            break;
        }
        let cmd = line.trim();
        let (verb, arg) = cmd.split_once(' ').unwrap_or((cmd, ""));
        let reply = match verb {
            "PBSZ" => "200 OK\r\n",
            "PROT" if arg == "P" => {
                private = true;
                "200 Protected data\r\n"
            }
            "USER" => {
                ev.users.fetch_add(1, Ordering::SeqCst);
                "331 Password required\r\n"
            }
            "PASS" => "230 Signed in\r\n",
            "TYPE" => "200 Binary\r\n",
            "PASV" | "EPSV" => {
                let ls = TcpListener::bind("127.0.0.1:0").await?;
                let p = ls.local_addr()?.port();
                port = Some(ls);
                let msg = if verb == "PASV" {
                    format!(
                        "227 Entering Passive Mode (127,0,0,1,{},{})\r\n",
                        p / 256,
                        p % 256
                    )
                } else {
                    format!("229 Entering Extended Passive Mode (|||{p}|)\r\n")
                };
                w.write_all(msg.as_bytes()).await?;
                continue;
            }
            "REST" => {
                offset = arg.parse::<usize>().unwrap();
                "350 Restart accepted\r\n"
            }
            "LIST" | "RETR" => {
                assert!(private, "client did not request protected data");
                w.write_all(b"150 Opening protected data\r\n").await?;
                let (data, _) = port.take().unwrap().accept().await?;
                let mut stream = acceptor.accept(data).await?;
                ev.data.fetch_add(1, Ordering::SeqCst);
                if verb == "LIST" {
                    stream
                        .write_all(b"-rw-r--r-- 1 qa qa 26 Jan 01 2026 recording.wav\r\n")
                        .await?
                } else {
                    stream.write_all(&TRACK[offset..]).await?
                }
                stream.shutdown().await?;
                drop(stream);
                w.write_all(b"226 Transfer complete\r\n").await?;
                continue;
            }
            "QUIT" => {
                w.write_all(b"221 Bye\r\n").await?;
                break;
            }
            _ => "502 Unsupported\r\n",
        };
        w.write_all(reply.as_bytes()).await?;
    }
    Ok(())
}
#[tokio::test]
async fn explicit_ftps_platform_trust_protects_control_and_media() {
    let temp = tempfile::tempdir().unwrap();
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/nas-ftps-cert.ps1");
    assert!(
        std::process::Command::new("pwsh")
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(script)
            .arg(temp.path())
            .status()
            .unwrap()
            .success()
    );
    let cert = |n: &str| std::fs::read(temp.path().join(n)).unwrap();
    let ca = CertificateDer::from(cert("ca.der"));
    let cfg = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(cert("leaf.der"))],
        PrivatePkcs8KeyDer::from(cert("key.der")).into(),
    )
    .unwrap();
    let tls = tokio_rustls::TlsAcceptor::from(Arc::new(cfg));
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = tcp.local_addr().unwrap().port();
    let events = Arc::new(Events::default());
    let ev = events.clone();
    let server = tokio::spawn(async move {
        while let Ok((sock, _)) = tcp.accept().await {
            let tls = tls.clone();
            let ev = ev.clone();
            tokio::spawn(async move {
                let _ = control(sock, tls, ev).await;
            });
        }
    });
    let p:NetworkSourceProfile=serde_json::from_value(serde_json::json!({"id":"qa","name":"NAS","protocol":"ftps","host":"127.0.0.1","port":port,"basePath":"/","createdAt":"","updatedAt":""})).unwrap();
    assert!(!p.options.allow_self_signed_tls);
    let auth = NetworkAuth::Password {
        username: "fixture".into(),
        password: "local-only".into(),
    };
    let a = FtpAdapter::new(true);
    assert!(
        a.connect(&p, &auth).await.is_err(),
        "untrusted certificate accepted"
    );
    assert_eq!(events.users.load(Ordering::SeqCst), 0);
    FTPS_TEST_ROOT
        .scope(ca, async {
            let s = a.connect(&p, &auth).await.unwrap();
            let rows = s.list("/").await.unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].name, "recording.wav");
            let mut stream = s.read_stream("/recording.wav", 7).await.unwrap();
            let mut got = Vec::new();
            stream.read_to_end(&mut got).await.unwrap();
            assert_eq!(got, &TRACK[7..]);
            drop(stream);
            s.close().await.unwrap();
        })
        .await;
    assert!(events.upgrades.load(Ordering::SeqCst) >= 3);
    assert_eq!(events.data.load(Ordering::SeqCst), 2);
    server.abort();
}
