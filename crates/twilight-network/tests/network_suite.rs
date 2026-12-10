//! Comprehensive unit & loopback integration tests for `twilight-network`.

use std::collections::HashSet;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use lofty::id3::v2::{Frame, Id3v2Tag, TextInformationFrame};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::ItemKey;
use tempfile::tempdir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, watch};
use twilight_media::audio_formats::dump_id3v2_blob;

use twilight_network::adapters::dlna::DlnaAdapter;
use twilight_network::adapters::ftp::FtpAdapter;
use twilight_network::adapters::sftp::SshAdapter;
use twilight_network::adapters::smb_nfs::{MountBackend, MountHandle, NfsAdapter, SmbAdapter};
use twilight_network::adapters::webdav::WebdavAdapter;
use twilight_network::adapters::{
    AdapterRegistry, BoxFuture, NetworkByteStream, NetworkSourceAdapter, NetworkSourceSession,
};
use twilight_network::cache::NetworkCache;
use twilight_network::error::{NetworkError, NetworkResult, NetworkSourceErrorCode};
use twilight_network::manager::NetworkSourcesManager;
use twilight_network::metadata::{
    NETWORK_METADATA_HEAD_BYTES, NETWORK_METADATA_TAIL_BYTES, enrich_network_entry,
};
use twilight_network::podcasts::{
    PODCAST_REFRESH_CONCURRENCY, PodcastService, build_podcast_track_id, parse_podcast_duration,
    parse_podcast_feed, spawn_refresh_scheduler,
};
use twilight_network::radio::{
    RadioBrowserClient, RadioService, RadioStationInput, parse_radio_playlist,
};
use twilight_network::store::{NetworkLibraryStore, NetworkProfileStore};
use twilight_network::types::{
    NetworkAuth, NetworkCredentialKind, NetworkEntry, NetworkEntryKind, NetworkPlaybackMode,
    NetworkProtocol, NetworkSourceOptions, NetworkSourceProfile, NetworkSourceProfileInput,
    WebdavScheme, build_network_entry_id, normalize_remote_path, redact_profile,
};
use twilight_network::vault::{
    CredentialCodec, DefaultVaultCodec, InMemoryVaultCodec, MachineKeyIdentity,
    SecureStorageBackend, SecureValueEnvelope, is_sensitive_storage_key,
};

fn make_profile(
    id: &str,
    protocol: NetworkProtocol,
    host: &str,
    port: Option<u16>,
) -> NetworkSourceProfile {
    NetworkSourceProfile {
        id: id.to_owned(),
        name: format!("Test {protocol}"),
        protocol,
        host: host.to_owned(),
        port,
        base_path: "/".to_owned(),
        share_name: None,
        export_path: None,
        device_url: None,
        webdav_scheme: (protocol == NetworkProtocol::Webdav).then_some(WebdavScheme::Http),
        options: NetworkSourceOptions::default(),
        bookmarks: Vec::new(),
        credential: Default::default(),
        created_at: "2026-11-18T00:00:00Z".to_owned(),
        updated_at: "2026-11-18T00:00:00Z".to_owned(),
    }
}

#[test]
fn path_normalization_entry_ids_and_redaction() {
    assert_eq!(
        normalize_remote_path(r"\music\.\flac//01.flac").unwrap(),
        "/music/flac/01.flac"
    );
    assert_eq!(normalize_remote_path("  /  ").unwrap(), "/");
    assert!(normalize_remote_path("/music/../secret").is_err());
    assert!(normalize_remote_path("/bad\0path").is_err());
    assert!(normalize_remote_path(&format!("/{}", "a".repeat(4100))).is_err());

    let id1 =
        build_network_entry_id(NetworkProtocol::Webdav, "prof-1", r"\Artist\Track.flac").unwrap();
    let id2 =
        build_network_entry_id(NetworkProtocol::Webdav, "prof-1", "/Artist/./Track.flac").unwrap();
    assert_eq!(id1, id2);
    assert_eq!(id1.len(), 64);

    let mut profile = make_profile("prof-1", NetworkProtocol::Webdav, "example.com", Some(8080));
    profile.credential.kind = NetworkCredentialKind::Password;
    profile.credential.username = Some("alice".to_owned());
    profile.credential.password_encrypted = Some(SecureValueEnvelope {
        twilight_secure: true,
        version: 1,
        backend: SecureStorageBackend::Aes256GcmMachine,
        ciphertext: "abc".to_owned(),
        iv: Some("iv".to_owned()),
        tag: Some("tag".to_owned()),
    });
    let redacted = redact_profile(&profile);
    assert!(redacted.credential.has_password);
    assert!(redacted.credential.password_encrypted.is_none());
    assert_eq!(redacted.credential.username.as_deref(), Some("alice"));
}

#[test]
fn vault_machine_scrypt_windows_dpapi_and_v10_decrypt() {
    assert!(is_sensitive_storage_key("passwordEncrypted"));
    assert!(is_sensitive_storage_key("apiKey"));
    assert!(!is_sensitive_storage_key("displayName"));

    let identity = MachineKeyIdentity {
        platform: "win32".to_owned(),
        arch: "x64".to_owned(),
        hostname: "test-host".to_owned(),
        username: "test-user".to_owned(),
        homedir: r"C:\Users\test-user".to_owned(),
    };
    let scrypt_codec = DefaultVaultCodec::machine_scrypt(identity.clone());
    let env = scrypt_codec
        .seal("network-sources:p1", "s3cr3t-pw!")
        .unwrap();
    assert!(env.twilight_secure);
    assert_eq!(env.version, 1);
    assert_eq!(env.backend, SecureStorageBackend::Aes256GcmMachine);
    assert_eq!(BASE64.decode(env.iv.as_ref().unwrap()).unwrap().len(), 12);
    assert_eq!(BASE64.decode(env.tag.as_ref().unwrap()).unwrap().len(), 16);
    assert_eq!(
        scrypt_codec.unseal("network-sources:p1", &env).unwrap(),
        "s3cr3t-pw!"
    );
    assert!(scrypt_codec.unseal("network-sources:wrong", &env).is_err());

    #[cfg(windows)]
    {
        let dpapi_codec = DefaultVaultCodec::new(identity.clone());
        let dpapi_env = dpapi_codec
            .seal("network-sources:dpapi", "win-secret-99")
            .unwrap();
        assert_eq!(dpapi_env.backend, SecureStorageBackend::WindowsDpapi);
        assert_eq!(
            dpapi_codec
                .unseal("network-sources:dpapi", &dpapi_env)
                .unwrap(),
            "win-secret-99"
        );
    }

    // Chromium v10 + master_key Electron safeStorage compatibility
    let master_key = [0x42u8; 32];
    let nonce_bytes = [0x11u8; 12];
    let cipher = Aes256Gcm::new_from_slice(&master_key).unwrap();
    let mut raw_blob = Vec::from(&b"v10"[..]);
    raw_blob.extend_from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(&Nonce::from(nonce_bytes), b"electron-secret".as_ref())
        .unwrap();
    raw_blob.extend_from_slice(&ct);

    let electron_env = SecureValueEnvelope {
        twilight_secure: true,
        version: 1,
        backend: SecureStorageBackend::ElectronSafeStorage,
        ciphertext: BASE64.encode(&raw_blob),
        iv: None,
        tag: None,
    };
    let v10_codec =
        DefaultVaultCodec::machine_scrypt(identity).with_electron_master_key(master_key.to_vec());
    assert_eq!(
        v10_codec.unseal("scope", &electron_env).unwrap(),
        "electron-secret"
    );
}

#[tokio::test]
async fn profile_store_and_library_store_round_trip() {
    let dir = tempdir().unwrap();
    let profiles = NetworkProfileStore::new(
        dir.path().join("profiles.json"),
        Arc::new(InMemoryVaultCodec::default()),
    );
    let created = profiles
        .create_profile(NetworkSourceProfileInput {
            id: Some("nas-1".to_owned()),
            name: "Home NAS".to_owned(),
            protocol: NetworkProtocol::Webdav,
            host: "192.168.1.10".to_owned(),
            port: Some(5005),
            base_path: Some("/music".to_owned()),
            share_name: None,
            export_path: None,
            device_url: None,
            webdav_scheme: Some(WebdavScheme::Http),
            options: None,
            bookmarks: Some(vec!["/music/Jazz".to_owned(), "/music/Jazz/".to_owned()]),
            credential_kind: NetworkCredentialKind::Password,
            username: Some("musicuser".to_owned()),
            password: Some("hunter2".to_owned()),
            private_key_path: None,
            passphrase: None,
        })
        .await
        .unwrap();

    assert!(created.credential.has_password);
    assert!(created.credential.password_encrypted.is_none());
    assert_eq!(created.bookmarks, vec!["/music/Jazz"]);

    // Update omitting password preserves existing encrypted secret
    profiles
        .update_profile(
            "nas-1",
            NetworkSourceProfileInput {
                id: None,
                name: "Home NAS Renamed".to_owned(),
                protocol: NetworkProtocol::Webdav,
                host: "192.168.1.10".to_owned(),
                port: Some(5005),
                base_path: Some("/music".to_owned()),
                share_name: None,
                export_path: None,
                device_url: None,
                webdav_scheme: Some(WebdavScheme::Http),
                options: None,
                bookmarks: None,
                credential_kind: NetworkCredentialKind::Password,
                username: Some("musicuser".to_owned()),
                password: None,
                private_key_path: None,
                passphrase: None,
            },
        )
        .await
        .unwrap();

    let full = profiles.get_full("nas-1").await.unwrap().unwrap();
    assert_eq!(
        profiles.resolve_auth(&full).unwrap(),
        NetworkAuth::Password {
            username: "musicuser".to_owned(),
            password: "hunter2".to_owned(),
        }
    );

    let library = NetworkLibraryStore::new(dir.path().join("library.json"));
    let rock_entry = NetworkEntry {
        id: build_network_entry_id(NetworkProtocol::Webdav, "nas-1", "/music/Rock/01.flac")
            .unwrap(),
        profile_id: "nas-1".to_owned(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/music/Rock/01.flac".to_owned(),
        parent_path: "/music/Rock".to_owned(),
        name: "01.flac".to_owned(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(1234),
        mtime_ms: None,
        mime_type: Some("audio/flac".to_owned()),
        metadata: None,
        playback_url: None,
    };
    let jazz_entry = NetworkEntry {
        id: build_network_entry_id(NetworkProtocol::Webdav, "nas-1", "/music/Jazz/Miles.flac")
            .unwrap(),
        profile_id: "nas-1".to_owned(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/music/Jazz/Miles.flac".to_owned(),
        parent_path: "/music/Jazz".to_owned(),
        name: "Miles.flac".to_owned(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(2000),
        mtime_ms: None,
        mime_type: Some("audio/flac".to_owned()),
        metadata: None,
        playback_url: None,
    };
    library
        .replace_scan_root("nas-1", "/music/Rock", vec![rock_entry.clone()])
        .await
        .unwrap();
    library
        .replace_scan_root("nas-1", "/music/Jazz", vec![jazz_entry])
        .await
        .unwrap();

    let hits = library.search(Some("nas-1"), "miles", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].remote_path, "/music/Jazz/Miles.flac");

    // Re-scanning /music/Jazz retains /music/Rock!
    library
        .replace_scan_root("nas-1", "/music/Jazz", vec![])
        .await
        .unwrap();
    let remaining = library.search(Some("nas-1"), "", 10).await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, rock_entry.id);
}

#[tokio::test]
async fn revoked_nas_credentials_and_index_do_not_resurrect_after_primary_corruption() {
    let temp=tempdir().unwrap();
    let profile=temp.path().join("profiles.json");
    let index=temp.path().join("library.json");
    let profiles=NetworkProfileStore::new(profile.clone(),Arc::new(InMemoryVaultCodec::default()));
    let library=NetworkLibraryStore::new(index.clone());
    for id in ["removed","kept"] {
        let input=serde_json::from_value(serde_json::json!({"id":id,"name":id,"protocol":"webdav","host":"127.0.0.1","basePath":"/","credentialKind":"password","username":"local-test","password":"test-only"})).unwrap();
        profiles.create_profile(input).await.unwrap();
        let entry=NetworkEntry{id:build_network_entry_id(NetworkProtocol::Webdav,id,"/test.wav").unwrap(),protocol:NetworkProtocol::Webdav,profile_id:id.into(),remote_path:"/test.wav".into(),parent_path:"/".into(),name:"test.wav".into(),kind:NetworkEntryKind::Audio,size_bytes:Some(50),mtime_ms:None,mime_type:None,metadata:None,playback_url:None};
        library.replace_scan_root(id,"/",vec![entry]).await.unwrap();
    }
    profiles.delete_profile("removed").await.unwrap();library.remove_profile("removed").await.unwrap();
    std::fs::write(&profile,b"torn").unwrap();std::fs::write(&index,b"torn").unwrap();
    assert!(profiles.get_full("removed").await.unwrap().is_none());
    assert!(matches!(profiles.resolve_auth(&profiles.get_full("kept").await.unwrap().unwrap()).unwrap(),NetworkAuth::Password{..}));
    assert!(library.search(Some("removed"),"",10).await.unwrap().is_empty());assert_eq!(library.search(Some("kept"),"",10).await.unwrap().len(),1);
}

#[tokio::test]
async fn webdav_propfind_redirect_auth_strip_digest_401_and_range_checks() {
    let seen_second_host_auth = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let seen_second_host_auth_srv = seen_second_host_auth.clone();

    let secondary_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let secondary_port = secondary_listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = secondary_listener.accept().await {
            let log = seen_second_host_auth_srv.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let (_method, _target, headers) =
                    read_http_request_head(&mut reader).await.unwrap();
                log.lock().await.push(headers.get("authorization").cloned());
                let body = b"redirected-bytes";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let mut s = reader.into_inner();
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.write_all(body).await;
            });
        }
    });

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let payload = b"0123456789ABCDEF".to_vec();
    let payload_srv = payload.clone();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let data = payload_srv.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let Ok((method, target, headers)) = read_http_request_head(&mut reader).await
                else {
                    return;
                };
                let mut s = reader.into_inner();
                if target == "/digest" {
                    let resp = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"nas\", nonce=\"abc\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = s.write_all(resp.as_bytes()).await;
                    return;
                }
                if target == "/redirect.mp3" {
                    let loc = format!("http://localhost:{secondary_port}/final.mp3");
                    let resp = format!(
                        "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    return;
                }
                if method == "PROPFIND" {
                    let depth = headers.get("depth").map(String::as_str).unwrap_or("1");
                    let xml = if depth == "0" && target.starts_with("/bad-range.flac") {
                        format!(
                            r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/bad-range.flac</D:href>
    <D:propstat><D:prop><D:getcontentlength>{}</D:getcontentlength></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>"#,
                            data.len()
                        )
                    } else if depth == "0" {
                        r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>"#.to_owned()
                    } else {
                        format!(
                            r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/SubFolder/</D:href>
    <D:propstat><D:prop><D:displayname>SubFolder</D:displayname><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
  </D:response>
  <D:response>
    <D:href>/Track%20One.flac</D:href>
    <D:propstat><D:prop><D:getcontentlength>{}</D:getcontentlength><D:getcontenttype>audio/flac</D:getcontenttype></D:prop></D:propstat>
  </D:response>
</D:multistatus>"#,
                            data.len()
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        xml.len(),
                        xml
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    return;
                }

                if target == "/bad-range.flac" {
                    // Intentionally ignores Range header and returns 200 OK
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.write_all(&data).await;
                    return;
                }

                if let Some(range_hdr) = headers.get("range")
                    && let Some(start_str) = range_hdr
                        .strip_prefix("bytes=")
                        .and_then(|r| r.strip_suffix('-'))
                    && let Ok(start) = start_str.parse::<usize>()
                {
                    let slice = &data[start.min(data.len())..];
                    let end = data.len().saturating_sub(1);
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        start,
                        end,
                        data.len(),
                        slice.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.write_all(slice).await;
                    return;
                }

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.write_all(&data).await;
            });
        }
    });

    let adapter = WebdavAdapter;
    let profile = make_profile("dav-1", NetworkProtocol::Webdav, "127.0.0.1", Some(port));

    // Digest auth error check
    let mut digest_prof = profile.clone();
    digest_prof.base_path = "/digest".to_owned();
    let digest_err = adapter
        .connect(
            &digest_prof,
            &NetworkAuth::Password {
                username: "u".to_owned(),
                password: "p".to_owned(),
            },
        )
        .await
        .err()
        .unwrap();
    assert_eq!(digest_err.source_code(), NetworkSourceErrorCode::Auth);
    assert!(digest_err.to_string().contains("Digest"));

    // Authenticated session: direct playback URL MUST be None, and cross-host redirect strips auth!
    let auth_session = adapter
        .connect(
            &profile,
            &NetworkAuth::Password {
                username: "u".to_owned(),
                password: "p".to_owned(),
            },
        )
        .await
        .unwrap();
    let entries = auth_session.list("/").await.unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].kind, NetworkEntryKind::Folder);
    assert_eq!(entries[1].name, "Track One.flac");
    assert_eq!(entries[1].kind, NetworkEntryKind::Audio);
    assert!(
        auth_session
            .resolve_playback_url(&entries[1])
            .await
            .unwrap()
            .is_none()
    );

    let mut redirected_stream = auth_session.read_stream("/redirect.mp3", 0).await.unwrap();
    let mut redirected_buf = Vec::new();
    redirected_stream
        .read_to_end(&mut redirected_buf)
        .await
        .unwrap();
    assert_eq!(redirected_buf, b"redirected-bytes");
    assert_eq!(seen_second_host_auth.lock().await.as_slice(), &[None]);

    // Ranged read succeeds from byte 6
    let mut partial = auth_session
        .read_stream("/Track One.flac", 6)
        .await
        .unwrap();
    let mut partial_buf = Vec::new();
    partial.read_to_end(&mut partial_buf).await.unwrap();
    assert_eq!(partial_buf, &payload[6..]);

    // Non-206 response on Range request yields ResumeUnsupported!
    let range_err = auth_session
        .read_stream("/bad-range.flac", 4)
        .await
        .err()
        .unwrap();
    assert!(matches!(
        range_err,
        NetworkError::ResumeUnsupported {
            requested_offset: 4,
            ..
        }
    ));

    // Anonymous session exposes direct URL
    let anon_session = adapter
        .connect(&profile, &NetworkAuth::Anonymous)
        .await
        .unwrap();
    let direct = anon_session
        .resolve_playback_url(&entries[1])
        .await
        .unwrap();
    assert!(direct.as_deref().unwrap().contains("Track%20One.flac"));
}

#[tokio::test]
async fn dlna_soap_browse_and_direct_res_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let (_method, target, headers) = read_http_request_head(&mut reader).await.unwrap();
                let mut s = reader.into_inner();
                if target == "/description.xml" {
                    let body = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <device>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <controlURL>/ctl/ContentDir</controlURL>
      </service>
    </serviceList>
  </device>
</root>"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    return;
                }
                if target == "/ctl/ContentDir" {
                    let _len: usize = headers
                        .get("content-length")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    let didl = format!(
                        "&lt;DIDL-Lite xmlns=&quot;urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/&quot; xmlns:dc=&quot;http://purl.org/dc/elements/1.1/&quot; xmlns:upnp=&quot;urn:schemas-upnp-org:metadata-1-0/upnp/&quot;&gt;\
&lt;container id=&quot;folder-1&quot;&gt;&lt;dc:title&gt;Albums&lt;/dc:title&gt;&lt;upnp:class&gt;object.container.storageFolder&lt;/upnp:class&gt;&lt;/container&gt;\
&lt;item id=&quot;track-1&quot;&gt;&lt;dc:title&gt;Blue Train&lt;/dc:title&gt;&lt;upnp:artist&gt;John Coltrane&lt;/upnp:artist&gt;&lt;upnp:album&gt;Blue Train&lt;/upnp:album&gt;&lt;upnp:class&gt;object.item.audioItem.musicTrack&lt;/upnp:class&gt;&lt;res size=&quot;9&quot; duration=&quot;0:03:45&quot; protocolInfo=&quot;http-get:*:audio/flac:*&quot;&gt;http://127.0.0.1:{port}/media/1.flac&lt;/res&gt;&lt;/item&gt;\
&lt;/DIDL-Lite&gt;"
                    );
                    let soap = format!(
                        r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/">
  <s:Body><u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><Result>{didl}</Result><NumberReturned>2</NumberReturned><TotalMatches>2</TotalMatches></u:BrowseResponse></s:Body>
</s:Envelope>"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        soap.len(),
                        soap
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    return;
                }
                if target == "/media/1.flac" {
                    let body = b"FLACBYTES";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.write_all(body).await;
                }
            });
        }
    });

    let mut profile = make_profile("dlna-1", NetworkProtocol::Dlna, "127.0.0.1", Some(port));
    profile.device_url = Some(format!("http://127.0.0.1:{port}/description.xml"));
    let session = DlnaAdapter
        .connect(&profile, &NetworkAuth::Anonymous)
        .await
        .unwrap();
    let items = session.list("/").await.unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].kind, NetworkEntryKind::Folder);
    let track = &items[1];
    assert_eq!(track.kind, NetworkEntryKind::Audio);
    assert_eq!(track.name, "Blue Train");
    assert_eq!(track.metadata.as_ref().unwrap().duration_secs, Some(225.0));
    let url = session.resolve_playback_url(track).await.unwrap().unwrap();
    assert!(url.ends_with("/media/1.flac"));
    let mut stream = session.read_stream(&track.remote_path, 0).await.unwrap();
    let mut got = Vec::new();
    stream.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, b"FLACBYTES");
}

#[tokio::test]
async fn ftp_loopback_list_stat_binary_and_rest_resume() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let file_bytes = b"FTP-HEADER-AUDIO-PAYLOAD".to_vec();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let bytes = file_bytes.clone();
            tokio::spawn(async move {
                let (read_half, mut write_half) = stream.into_split();
                let mut reader = BufReader::new(read_half);
                let _ = write_half.write_all(b"220 Mock FTP ready\r\n").await;
                let mut pending_data: Option<TcpListener> = None;
                let mut restart_offset = 0usize;
                let mut line = String::new();
                while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let cmd = line.trim();
                    let upper = cmd.to_ascii_uppercase();
                    if upper.starts_with("USER ") {
                        let _ = write_half.write_all(b"331 Password required\r\n").await;
                    } else if upper.starts_with("PASS ") {
                        let _ = write_half.write_all(b"230 Logged in\r\n").await;
                    } else if upper.starts_with("TYPE ") {
                        let _ = write_half.write_all(b"200 Type set\r\n").await;
                    } else if upper == "PASV" {
                        let data_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                        let dport = data_listener.local_addr().unwrap().port();
                        pending_data = Some(data_listener);
                        let msg = format!(
                            "227 Entering Passive Mode (127,0,0,1,{},{})\r\n",
                            dport >> 8,
                            dport & 0xFF
                        );
                        let _ = write_half.write_all(msg.as_bytes()).await;
                    } else if upper.starts_with("LIST") {
                        let data_l = pending_data.take().unwrap();
                        let _ = write_half
                            .write_all(b"150 Opening data connection\r\n")
                            .await;
                        let (mut ds, _) = data_l.accept().await.unwrap();
                        let row = format!(
                            "-rw-r--r-- 1 user group {} Nov 18 10:00 song.flac\r\ndrwxr-xr-x 2 user group 4096 Nov 18 10:00 Disc1\r\n",
                            bytes.len()
                        );
                        let _ = ds.write_all(row.as_bytes()).await;
                        drop(ds);
                        let _ = write_half.write_all(b"226 Transfer complete\r\n").await;
                    } else if upper.starts_with("SIZE ") {
                        let arg = cmd[5..].trim();
                        if arg == "/song.flac" {
                            let msg = format!("213 {}\r\n", bytes.len());
                            let _ = write_half.write_all(msg.as_bytes()).await;
                        } else {
                            let _ = write_half.write_all(b"550 Not found\r\n").await;
                        }
                    } else if upper.starts_with("MDTM ") {
                        let _ = write_half.write_all(b"213 20261118100000\r\n").await;
                    } else if upper.starts_with("REST ") {
                        restart_offset = cmd[5..].trim().parse().unwrap_or(0);
                        let _ = write_half.write_all(b"350 Restarting\r\n").await;
                    } else if upper.starts_with("RETR ") {
                        let offset = std::mem::take(&mut restart_offset);
                        let data_l = pending_data.take().unwrap();
                        let _ = write_half.write_all(b"150 Opening binary mode\r\n").await;
                        let (mut ds, _) = data_l.accept().await.unwrap();
                        let _ = ds.write_all(&bytes[offset.min(bytes.len())..]).await;
                        drop(ds);
                        let _ = write_half.write_all(b"226 Transfer complete\r\n").await;
                    } else if upper == "QUIT" {
                        let _ = write_half.write_all(b"221 Bye\r\n").await;
                        break;
                    } else {
                        let _ = write_half.write_all(b"502 Not implemented\r\n").await;
                    }
                    line.clear();
                }
            });
        }
    });

    let adapter = FtpAdapter::new(false);
    let profile = make_profile("ftp-1", NetworkProtocol::Ftp, "127.0.0.1", Some(port));
    let session = adapter
        .connect(
            &profile,
            &NetworkAuth::Password {
                username: "ftp".to_owned(),
                password: "pw".to_owned(),
            },
        )
        .await
        .unwrap();

    let listed = session.list("/").await.unwrap();
    assert_eq!(listed.len(), 2);
    let song = session.stat("/song.flac").await.unwrap();
    assert_eq!(song.size_bytes, Some(24));

    let mut s = session.read_stream("/song.flac", 11).await.unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.unwrap();
    assert_eq!(buf, b"AUDIO-PAYLOAD");
    session.close().await.unwrap();
}

struct MockMountHandle {
    root: PathBuf,
    unmounted: Arc<AtomicUsize>,
}

impl MountHandle for MockMountHandle {
    fn local_root(&self) -> &Path {
        &self.root
    }

    fn unmount<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async move {
            self.unmounted.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

struct MockMountBackend {
    root: PathBuf,
    unmounted: Arc<AtomicUsize>,
}

impl MountBackend for MockMountBackend {
    fn mount<'a>(
        &'a self,
        _profile: &'a NetworkSourceProfile,
        _auth: &'a NetworkAuth,
    ) -> BoxFuture<'a, NetworkResult<Box<dyn MountHandle>>> {
        Box::pin(async move {
            Ok(Box::new(MockMountHandle {
                root: self.root.clone(),
                unmounted: self.unmounted.clone(),
            }) as Box<dyn MountHandle>)
        })
    }
}

#[tokio::test]
async fn smb_and_nfs_adapters_lifecycle_and_default_platform_behavior() {
    let dir = tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Lossless")).unwrap();
    std::fs::write(dir.path().join("Lossless/demo.wav"), b"RIFFWAVE1234").unwrap();

    let unmounted = Arc::new(AtomicUsize::new(0));
    let smb = SmbAdapter::with_backend(Arc::new(MockMountBackend {
        root: dir.path().to_path_buf(),
        unmounted: unmounted.clone(),
    }));
    let mut prof = make_profile("smb-1", NetworkProtocol::Smb, "nas.local", None);
    prof.share_name = Some("music".to_owned());

    let session = smb.connect(&prof, &NetworkAuth::Anonymous).await.unwrap();
    let list = session.list("/Lossless").await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].kind, NetworkEntryKind::Audio);
    let mut r = session.read_stream("/Lossless/demo.wav", 4).await.unwrap();
    let mut slice = Vec::new();
    r.read_to_end(&mut slice).await.unwrap();
    assert_eq!(slice, b"WAVE1234");
    assert!(
        session
            .resolve_playback_url(&list[0])
            .await
            .unwrap()
            .is_none()
    );
    session.close().await.unwrap();
    assert_eq!(unmounted.load(Ordering::SeqCst), 1);

    // Default NFS on Windows fails cleanly with UnsupportedProtocol
    #[cfg(windows)]
    {
        let mut nfs_prof = make_profile("nfs-1", NetworkProtocol::Nfs, "nas.local", None);
        nfs_prof.export_path = Some("/export/music".to_owned());
        let err = NfsAdapter::default()
            .connect(&nfs_prof, &NetworkAuth::Anonymous)
            .await
            .err()
            .unwrap();
        assert_eq!(
            err.source_code(),
            NetworkSourceErrorCode::UnsupportedProtocol
        );
    }
}

struct MockRangeSession {
    data: Vec<u8>,
    reject_resume: bool,
    ignore_range: bool,
    reads_log: Mutex<Vec<(u64, usize)>>,
}

impl NetworkSourceSession for MockRangeSession {
    fn list<'a>(
        &'a self,
        _remote_path: &'a str,
    ) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn stat<'a>(&'a self, remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async move {
            Ok(NetworkEntry {
                id: build_network_entry_id(NetworkProtocol::Webdav, "p1", remote_path)?,
                profile_id: "p1".to_owned(),
                protocol: NetworkProtocol::Webdav,
                remote_path: remote_path.to_owned(),
                parent_path: "/".to_owned(),
                name: "track.dsf".to_owned(),
                kind: NetworkEntryKind::Audio,
                size_bytes: Some(self.data.len() as u64),
                mtime_ms: None,
                mime_type: Some("audio/dsd".to_owned()),
                metadata: None,
                playback_url: None,
            })
        })
    }

    fn read_stream<'a>(
        &'a self,
        _remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        Box::pin(async move {
            if start_byte > 0 && self.reject_resume {
                return Err(NetworkError::ResumeUnsupported {
                    requested_offset: start_byte,
                    detail: "mock rejected resume".to_owned(),
                });
            }
            let effective_start = if self.ignore_range {
                0
            } else {
                start_byte as usize
            };
            let slice = self.data[effective_start.min(self.data.len())..].to_vec();
            self.reads_log.lock().await.push((start_byte, slice.len()));
            Ok(Box::pin(Cursor::new(slice)) as NetworkByteStream)
        })
    }

    fn resolve_playback_url<'a>(
        &'a self,
        _entry: &'a NetworkEntry,
    ) -> BoxFuture<'a, NetworkResult<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn cache_part_resume_range_recovery_and_unpinned_cleanup() {
    let dir = tempdir().unwrap();
    let cache = NetworkCache::new(dir.path().join("cache"));
    let payload: Vec<u8> = (0..1024).map(|i| (i % 251) as u8).collect();
    let entry_id = build_network_entry_id(NetworkProtocol::Webdav, "p1", "/song.flac").unwrap();
    let entry = NetworkEntry {
        id: entry_id.clone(),
        profile_id: "p1".to_owned(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/song.flac".to_owned(),
        parent_path: "/".to_owned(),
        name: "song.flac".to_owned(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(payload.len() as u64),
        mtime_ms: None,
        mime_type: Some("audio/flac".to_owned()),
        metadata: None,
        playback_url: None,
    };

    // Pre-seed partial .part file (first 300 bytes)
    let target = cache.cache_path_for_entry(&entry).unwrap();
    let part = PathBuf::from(format!("{}.part", target.display()));
    std::fs::create_dir_all(cache.cache_root()).unwrap();
    std::fs::write(&part, &payload[..300]).unwrap();

    let resume_session = MockRangeSession {
        data: payload.clone(),
        reject_resume: false,
        ignore_range: false,
        reads_log: Mutex::new(Vec::new()),
    };
    let final_path = cache
        .download_entry_to_cache(&resume_session, &entry)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&final_path).unwrap(), payload);
    assert_eq!(resume_session.reads_log.lock().await[0].0, 300);

    // Now test reject_resume automatic recovery on a second entry
    let entry2_id = build_network_entry_id(NetworkProtocol::Webdav, "p1", "/song2.flac").unwrap();
    let mut entry2 = entry.clone();
    entry2.id = entry2_id.clone();
    entry2.remote_path = "/song2.flac".to_owned();
    let target2 = cache.cache_path_for_entry(&entry2).unwrap();
    std::fs::write(format!("{}.part", target2.display()), &payload[..128]).unwrap();

    let reject_session = MockRangeSession {
        data: payload.clone(),
        reject_resume: true,
        ignore_range: false,
        reads_log: Mutex::new(Vec::new()),
    };
    let final2 = cache
        .download_entry_to_cache(&reject_session, &entry2)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&final2).unwrap(), payload);
    let log = reject_session.reads_log.lock().await;
    assert_eq!(log.as_slice(), &[(0, payload.len())]);

    // Unpinned cache eviction retains entry.id and removes entry2.id
    assert_eq!(
        cache.get_directory_size(cache.cache_root()).await.unwrap(),
        2048
    );
    let pinned = HashSet::from([entry_id]);
    let freed = cache
        .clear_unpinned_cache(cache.cache_root(), &pinned)
        .await
        .unwrap();
    assert_eq!(freed, 1024);
    assert!(target.exists());
    assert!(!target2.exists());
}

struct TrackingHeadTailSession {
    data: Vec<u8>,
    bytes_fetched: Arc<AtomicUsize>,
}

impl NetworkSourceSession for TrackingHeadTailSession {
    fn list<'a>(
        &'a self,
        _remote_path: &'a str,
    ) -> BoxFuture<'a, NetworkResult<Vec<NetworkEntry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn stat<'a>(&'a self, _remote_path: &'a str) -> BoxFuture<'a, NetworkResult<NetworkEntry>> {
        Box::pin(async { Err(NetworkError::InvalidInput("unused".to_owned())) })
    }

    fn read_stream<'a>(
        &'a self,
        _remote_path: &'a str,
        start_byte: u64,
    ) -> BoxFuture<'a, NetworkResult<NetworkByteStream>> {
        let start = start_byte as usize;
        // Return bounded slice wrapper counting only actually read bytes!
        let counter = self.bytes_fetched.clone();
        let slice = self.data[start.min(self.data.len())..].to_vec();
        struct CountingReader {
            inner: Cursor<Vec<u8>>,
            counter: Arc<AtomicUsize>,
        }
        impl tokio::io::AsyncRead for CountingReader {
            fn poll_read(
                mut self: std::pin::Pin<&mut Self>,
                _cx: &mut std::task::Context<'_>,
                buf: &mut tokio::io::ReadBuf<'_>,
            ) -> std::task::Poll<io::Result<()>> {
                let before = buf.filled().len();
                let mut temp = vec![0u8; buf.remaining()];
                let n = std::io::Read::read(&mut self.inner, &mut temp)?;
                buf.put_slice(&temp[..n]);
                self.counter
                    .fetch_add(buf.filled().len() - before, Ordering::SeqCst);
                std::task::Poll::Ready(Ok(()))
            }
        }
        Box::pin(async move {
            Ok(Box::pin(CountingReader {
                inner: Cursor::new(slice),
                counter,
            }) as NetworkByteStream)
        })
    }

    fn resolve_playback_url<'a>(
        &'a self,
        _entry: &'a NetworkEntry,
    ) -> BoxFuture<'a, NetworkResult<Option<String>>> {
        Box::pin(async { Ok(None) })
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, NetworkResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn metadata_enrichment_dsf_offset_and_tail_apev2_id3v1_without_full_download() {
    let dir = tempdir().unwrap();
    let cover_dir = dir.path().join("cover-cache");

    // 1. Construct a 3 MiB DSF file with metadata_offset @20 pointing near EOF
    let total_dsf_size = 3 * 1024 * 1024;
    let meta_offset: u64 = (total_dsf_size - 4096) as u64;
    let mut dsf = vec![0u8; total_dsf_size];
    dsf[0..4].copy_from_slice(b"DSD ");
    dsf[4..12].copy_from_slice(&28u64.to_le_bytes());
    dsf[12..20].copy_from_slice(&(total_dsf_size as u64).to_le_bytes());
    dsf[20..28].copy_from_slice(&meta_offset.to_le_bytes());
    // fmt chunk @28
    dsf[28..32].copy_from_slice(b"fmt ");
    dsf[32..40].copy_from_slice(&52u64.to_le_bytes());
    dsf[52..56].copy_from_slice(&2u32.to_le_bytes()); // channels
    dsf[56..60].copy_from_slice(&2_822_400u32.to_le_bytes()); // DSD64 sample rate
    dsf[60..64].copy_from_slice(&1u32.to_le_bytes()); // 1 bit
    dsf[64..72].copy_from_slice(&(2_822_400u64 * 12).to_le_bytes()); // 12 seconds

    let mut id3 = Id3v2Tag::default();
    id3.insert(Frame::Text(TextInformationFrame::new(
        lofty::id3::v2::FrameId::Valid(std::borrow::Cow::Borrowed("TIT2")),
        lofty::TextEncoding::UTF8,
        "DSD Waltzing".to_owned(),
    )));
    id3.insert(Frame::Text(TextInformationFrame::new(
        lofty::id3::v2::FrameId::Valid(std::borrow::Cow::Borrowed("TPE1")),
        lofty::TextEncoding::UTF8,
        "Echo Quartet".to_owned(),
    )));
    let tiny_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
    let pic = Picture::unchecked(tiny_png.clone())
        .pic_type(PictureType::CoverFront)
        .mime_type(MimeType::Png)
        .build();
    id3.insert_picture(pic);
    let id3_bytes = dump_id3v2_blob(&id3).unwrap();
    dsf[meta_offset as usize..meta_offset as usize + id3_bytes.len()].copy_from_slice(&id3_bytes);

    let dsf_reads = Arc::new(AtomicUsize::new(0));
    let dsf_session = TrackingHeadTailSession {
        data: dsf,
        bytes_fetched: dsf_reads.clone(),
    };
    let dsf_id = build_network_entry_id(NetworkProtocol::Webdav, "p1", "/HiRes/01.dsf").unwrap();
    let dsf_entry = NetworkEntry {
        id: dsf_id.clone(),
        profile_id: "p1".to_owned(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/HiRes/01.dsf".to_owned(),
        parent_path: "/HiRes".to_owned(),
        name: "01.dsf".to_owned(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(total_dsf_size as u64),
        mtime_ms: None,
        mime_type: Some("audio/dsd".to_owned()),
        metadata: None,
        playback_url: None,
    };

    let dsf_meta = enrich_network_entry(&dsf_session, &dsf_entry, &cover_dir)
        .await
        .unwrap();
    assert_eq!(dsf_meta.title.as_deref(), Some("DSD Waltzing"));
    assert_eq!(dsf_meta.artist.as_deref(), Some("Echo Quartet"));
    assert_eq!(dsf_meta.sample_rate, Some(2_822_400));
    assert_eq!(dsf_meta.bit_depth, Some(1));
    assert_eq!(dsf_meta.duration_secs, Some(12.0));
    assert!(dsf_meta.has_cover);
    assert!(dsf_reads.load(Ordering::SeqCst) < NETWORK_METADATA_HEAD_BYTES + 32_768);

    // 2. Construct a 512 KiB track with APEv2 + Cover Art + ID3v1 at EOF (empty head)
    let ape_items = build_apev2_items_and_footer(&[
        ("Title", false, b"Tail Song"),
        ("Artist", false, b"Tail Artist"),
        ("Album", false, b"Tail Album"),
        (
            "Cover Art (Front)",
            true,
            &[b"front.png\0".as_slice(), tiny_png.as_slice()].concat(),
        ),
    ]);
    let total_tail_file = 512 * 1024;
    let mut tail_file = vec![0u8; total_tail_file];
    let ape_start = total_tail_file - 128 - ape_items.len();
    tail_file[ape_start..ape_start + ape_items.len()].copy_from_slice(&ape_items);
    let id3v1_start = total_tail_file - 128;
    tail_file[id3v1_start..id3v1_start + 3].copy_from_slice(b"TAG");
    tail_file[id3v1_start + 93..id3v1_start + 97].copy_from_slice(b"2025");

    let tail_reads = Arc::new(AtomicUsize::new(0));
    let tail_session = TrackingHeadTailSession {
        data: tail_file,
        bytes_fetched: tail_reads.clone(),
    };
    let tail_id = build_network_entry_id(NetworkProtocol::Webdav, "p1", "/Legacy/01.mp3").unwrap();
    let tail_entry = NetworkEntry {
        id: tail_id.clone(),
        profile_id: "p1".to_owned(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/Legacy/01.mp3".to_owned(),
        parent_path: "/Legacy".to_owned(),
        name: "01.mp3".to_owned(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(total_tail_file as u64),
        mtime_ms: None,
        mime_type: Some("audio/mpeg".to_owned()),
        metadata: None,
        playback_url: None,
    };

    let tail_meta = enrich_network_entry(&tail_session, &tail_entry, &cover_dir)
        .await
        .unwrap();
    assert_eq!(tail_meta.title.as_deref(), Some("Tail Song"));
    assert_eq!(tail_meta.artist.as_deref(), Some("Tail Artist"));
    assert_eq!(tail_meta.album.as_deref(), Some("Tail Album"));
    assert_eq!(tail_meta.year, Some(2025));
    assert!(tail_meta.has_cover);
    assert_eq!(
        tail_reads.load(Ordering::SeqCst),
        NETWORK_METADATA_HEAD_BYTES + NETWORK_METADATA_TAIL_BYTES
    );

    // Ensure unused ItemKey import warning doesn't happen: check one ItemKey conversion
    let _ = ItemKey::TrackTitle;
}

#[tokio::test]
async fn radio_browser_failover_playlist_import_and_persistence() {
    let bad_mirror = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bad_port = bad_mirror.local_addr().unwrap().port();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = bad_mirror.accept().await {
            let _ = s
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
        }
    });

    let good_mirror = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let good_port = good_mirror.local_addr().unwrap().port();
    let seen_ua = Arc::new(Mutex::new(Option::<String>::None));
    let seen_ua_srv = seen_ua.clone();
    tokio::spawn(async move {
        if let Ok((stream, _)) = good_mirror.accept().await {
            let mut reader = BufReader::new(stream);
            let (_method, target, headers) = read_http_request_head(&mut reader).await.unwrap();
            *seen_ua_srv.lock().await = headers.get("user-agent").cloned();
            assert!(target.contains("/json/stations/byname/jazz%20fm"));
            let json = serde_json::json!([
                {
                    "stationuuid": "uuid-1",
                    "name": "Smooth Jazz FM",
                    "url_resolved": "https://stream.example.com/jazz.aac",
                    "homepage": "https://example.com",
                    "favicon": "https://example.com/logo.png",
                    "country": "Germany",
                    "language": "english",
                    "codec": "AAC",
                    "bitrate": 128,
                    "votes": 450,
                    "tags": "jazz, chill"
                },
                {
                    "stationuuid": "uuid-bad",
                    "name": "Leaky Station",
                    "url_resolved": "https://user:pass@bad.example.com/live",
                    "votes": 10
                }
            ])
            .to_string();
            let mut s = reader.into_inner();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                json.len(),
                json
            );
            let _ = s.write_all(resp.as_bytes()).await;
        }
    });

    let client = RadioBrowserClient::with_mirrors(vec![
        format!("http://127.0.0.1:{bad_port}"),
        format!("http://127.0.0.1:{good_port}"),
    ])
    .unwrap();
    let hits = client.search("jazz fm", 20, 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].name, "Smooth Jazz FM");
    assert!(
        seen_ua
            .lock()
            .await
            .as_deref()
            .unwrap()
            .contains("TwilightEcho/1.0")
    );

    // M3U8 + PLS parser & RadioService persistence
    let m3u = "\u{feff}#EXTM3U\n#EXTINF:-1,Ambient Radio\nhttps://radio.example.com/ambient\nhttps://user:pw@skip.example.com/x\n";
    let pls = "[playlist]\nNumberOfEntries=2\nFile1=http://radio.example.com/pls1.mp3\nTitle1=PLS Chill\nFile2=ftp://invalid.example.com/skip\n";
    let m3u_entries = parse_radio_playlist(m3u, Some("list.m3u8"), false).unwrap();
    assert_eq!(m3u_entries.len(), 1);
    let pls_entries = parse_radio_playlist(pls, None, true).unwrap();
    assert_eq!(pls_entries.len(), 1);
    assert_eq!(pls_entries[0].name, "PLS Chill");

    let dir = tempdir().unwrap();
    let svc = RadioService::new(dir.path().join("radio-stations.json"));
    let added = svc
        .add_station(RadioStationInput {
            name: "Classical".to_owned(),
            url: "https://classical.example.com/stream".to_owned(),
            homepage_url: None,
            favicon_url: None,
            country: None,
            language: None,
            codec: Some("FLAC".to_owned()),
            bitrate: Some(900),
            tags: vec!["classical".to_owned()],
            source_station_uuid: None,
            allow_insecure_http: false,
        })
        .await
        .unwrap();
    let imported = svc
        .import_playlist(m3u, Some("test.m3u8"), false)
        .await
        .unwrap();
    assert_eq!(imported.len(), 1);
    assert_eq!(svc.list_stations().await.unwrap().len(), 2);
    assert!(svc.remove_station(&added.id).await.unwrap());
    assert_eq!(svc.list_stations().await.unwrap().len(), 1);
}

#[tokio::test]
async fn podcast_rss_atom_conditional_304_progress_preservation_and_scheduler() {
    assert_eq!(parse_podcast_duration("01:02:03"), Some(3723));
    assert_eq!(parse_podcast_duration("15:30"), Some(930));
    assert_eq!(parse_podcast_duration("185"), Some(185));
    assert_eq!(parse_podcast_duration("2000000"), None);

    let atom_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Atom Show</title>
  <author><name>Host A</name></author>
  <entry>
    <id>ep-atom-1</id>
    <title>Episode One</title>
    <link rel="enclosure" href="https://cdn.example.com/e1.mp3" type="audio/mpeg" length="54321"/>
  </entry>
</feed>"#;
    let parsed_atom = parse_podcast_feed(atom_xml, false).unwrap();
    assert_eq!(parsed_atom.title, "Atom Show");
    assert_eq!(parsed_atom.episodes.len(), 1);
    assert_eq!(parsed_atom.episodes[0].guid, "ep-atom-1");

    // Loopback feed server with ETag / 304 and live concurrency gauge
    let server_stage = Arc::new(AtomicUsize::new(1));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak_in_flight = Arc::new(AtomicUsize::new(0));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let stage_srv = server_stage.clone();
    let in_flight_srv = in_flight.clone();
    let peak_srv = peak_in_flight.clone();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let stage = stage_srv.clone();
            let cur = in_flight_srv.clone();
            let peak = peak_srv.clone();
            tokio::spawn(async move {
                let now_running = cur.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now_running, Ordering::SeqCst);

                let mut reader = BufReader::new(stream);
                let (_m, target, headers) = read_http_request_head(&mut reader).await.unwrap();
                let mut s = reader.into_inner();
                tokio::time::sleep(Duration::from_millis(20)).await;

                let st = stage.load(Ordering::SeqCst);
                let if_none = headers.get("if-none-match").map(String::as_str);
                if st == 2 && if_none == Some("\"v1\"") {
                    let _ = s
                        .write_all(b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                } else {
                    let (etag, title_suffix) = if st >= 3 {
                        ("\"v2\"", "Updated")
                    } else {
                        ("\"v1\"", "Initial")
                    };
                    let rss = format!(
                        r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Feed {target} {title_suffix}</title>
    <item>
      <guid>g-1</guid>
      <title><![CDATA[Episode & One]]></title>
      <enclosure url="http://127.0.0.1:{port}/audio/1.mp3" type="audio/mpeg" length="1024"/>
      <itunes:duration>12:30</itunes:duration>
    </item>
  </channel>
</rss>"#
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nETag: {etag}\r\nLast-Modified: Wed, 18 Nov 2026 00:00:00 GMT\r\nContent-Type: application/rss+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        rss.len(),
                        rss
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                }
                cur.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });

    let dir = tempdir().unwrap();
    let svc = PodcastService::new(dir.path().join("podcast-subscriptions.json")).unwrap();
    let sub1 = svc
        .subscribe(&format!("http://127.0.0.1:{port}/feed1.xml"), true)
        .await
        .unwrap();
    assert_eq!(sub1.etag.as_deref(), Some("\"v1\""));
    assert_eq!(sub1.episodes[0].id, build_podcast_track_id(&sub1.id, "g-1"));
    assert_eq!(sub1.episodes[0].title, "Episode & One");

    svc.set_episode_progress(&sub1.id, "g-1", 145.5, false)
        .await
        .unwrap();

    // Stage 2 -> HTTP 304 Not Modified preserves ETag & progress
    server_stage.store(2, Ordering::SeqCst);
    let after_304 = svc.refresh_subscription(&sub1.id).await.unwrap();
    assert_eq!(after_304.episodes[0].progress_secs, 145.5);

    // Stage 3 -> updated feed preserves episode playback progress
    server_stage.store(3, Ordering::SeqCst);
    let after_v2 = svc.refresh_subscription(&sub1.id).await.unwrap();
    assert_eq!(after_v2.etag.as_deref(), Some("\"v2\""));
    assert_eq!(after_v2.episodes[0].progress_secs, 145.5);

    // Subscribe 4 more feeds to exercise concurrency-3 cap in refresh_all
    for idx in 2..=5 {
        svc.subscribe(&format!("http://127.0.0.1:{port}/feed{idx}.xml"), true)
            .await
            .unwrap();
    }
    peak_in_flight.store(0, Ordering::SeqCst);
    server_stage.store(4, Ordering::SeqCst);
    let report = svc.refresh_all().await.unwrap();
    assert_eq!(report.refreshed, 5);
    assert!(peak_in_flight.load(Ordering::SeqCst) <= PODCAST_REFRESH_CONCURRENCY);

    // Background scheduler smoke test + clean shutdown
    let (tx, rx) = watch::channel(false);
    let handle = spawn_refresh_scheduler(svc, Some(Duration::from_millis(30)), rx);
    tokio::time::sleep(Duration::from_millis(80)).await;
    let _ = tx.send(true);
    handle.await.unwrap();
}

#[tokio::test]
async fn manager_scan_and_resolve_playback_end_to_end() {
    let dir = tempdir().unwrap();
    let media_dir = dir.path().join("smb-share");
    std::fs::create_dir_all(media_dir.join("Album")).unwrap();
    std::fs::write(media_dir.join("Album/01.wav"), b"RIFF0000WAVE").unwrap();

    let mut reg = AdapterRegistry::with_defaults();
    let unmounted = Arc::new(AtomicUsize::new(0));
    reg.register(Arc::new(SmbAdapter::with_backend(Arc::new(
        MockMountBackend {
            root: media_dir,
            unmounted,
        },
    ))));

    let mgr = NetworkSourcesManager::new(
        dir.path().join("profiles.json"),
        dir.path().join("library.json"),
        dir.path().join("cache"),
        dir.path().join("cover-cache"),
        Arc::new(InMemoryVaultCodec::default()),
        reg,
    );

    let prof = mgr
        .create_profile(NetworkSourceProfileInput {
            id: Some("smb-mgr".to_owned()),
            name: "SMB Library".to_owned(),
            protocol: NetworkProtocol::Smb,
            host: "127.0.0.1".to_owned(),
            port: None,
            base_path: Some("/".to_owned()),
            share_name: Some("share".to_owned()),
            export_path: None,
            device_url: None,
            webdav_scheme: None,
            options: None,
            bookmarks: None,
            credential_kind: NetworkCredentialKind::Anonymous,
            username: None,
            password: None,
            private_key_path: None,
            passphrase: None,
        })
        .await
        .unwrap();

    mgr.test_connection(&prof.id).await.unwrap();
    let report = mgr.scan_directory(&prof.id, None, None).await.unwrap();
    assert_eq!(report.audio_entries, 1);

    let results = mgr
        .search_library(Some(&prof.id), "01.wav", 10)
        .await
        .unwrap();
    assert_eq!(results.len(), 1);

    let plan = mgr.resolve_playback(&results[0], false).await.unwrap();
    assert_eq!(plan.mode, NetworkPlaybackMode::CachedFile);
    assert_eq!(
        std::fs::read(plan.local_path.unwrap()).unwrap(),
        b"RIFF0000WAVE"
    );
}

async fn read_http_request_head(
    reader: &mut BufReader<TcpStream>,
) -> io::Result<(String, String, std::collections::HashMap<String, String>)> {
    let mut request_line = String::new();
    let n = reader.read_line(&mut request_line).await?;
    if n == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or("/").to_owned();

    let mut headers = std::collections::HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    Ok((method, target, headers))
}

fn build_apev2_items_and_footer(items: &[(&str, bool, &[u8])]) -> Vec<u8> {
    let mut item_bytes = Vec::new();
    for (key, binary, val) in items {
        item_bytes.extend_from_slice(&(val.len() as u32).to_le_bytes());
        let flags: u32 = if *binary { 0x02 } else { 0x00 };
        item_bytes.extend_from_slice(&flags.to_le_bytes());
        item_bytes.extend_from_slice(key.as_bytes());
        item_bytes.push(0);
        item_bytes.extend_from_slice(val);
    }
    let tag_size = (item_bytes.len() + 32) as u32;
    let mut footer = Vec::with_capacity(32);
    footer.extend_from_slice(b"APETAGEX");
    footer.extend_from_slice(&2000u32.to_le_bytes());
    footer.extend_from_slice(&tag_size.to_le_bytes());
    footer.extend_from_slice(&(items.len() as u32).to_le_bytes());
    footer.extend_from_slice(&0u32.to_le_bytes()); // flags
    footer.extend_from_slice(&0u64.to_le_bytes()); // reserved

    let mut all = Vec::with_capacity(item_bytes.len() + 32);
    all.extend_from_slice(&item_bytes);
    all.extend_from_slice(&footer);
    all
}

#[tokio::test]
async fn ssh_sftp_and_scp_validation_and_error_classification() {
    let sftp = SshAdapter::new(NetworkProtocol::Sftp);
    let scp = SshAdapter::new(NetworkProtocol::Scp);
    assert_eq!(sftp.protocol(), NetworkProtocol::Sftp);
    assert_eq!(scp.protocol(), NetworkProtocol::Scp);

    let invalid_prof = make_profile("ssh-0", NetworkProtocol::Sftp, "   ", Some(22));
    let err = sftp
        .connect(&invalid_prof, &NetworkAuth::Anonymous)
        .await
        .err()
        .unwrap();
    assert_eq!(err.source_code(), NetworkSourceErrorCode::InvalidProfile);

    // Connect against a local listener that hangs up cleanly during handshake -> Network error
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        if let Ok((mut s, _)) = listener.accept().await {
            let _ = s.write_all(b"SSH-2.0-MockSSH\r\n").await;
            let _ = s.shutdown().await;
        }
    });

    let scp_prof = make_profile("scp-1", NetworkProtocol::Scp, "127.0.0.1", Some(port));
    let conn_err = scp
        .connect(
            &scp_prof,
            &NetworkAuth::Password {
                username: "u".to_owned(),
                password: "p".to_owned(),
            },
        )
        .await
        .err()
        .unwrap();
    assert_eq!(conn_err.source_code(), NetworkSourceErrorCode::Network);
}

#[tokio::test]
async fn cache_recovers_when_server_ignores_range_and_overflows_part() {
    let dir = tempdir().unwrap();
    let cache = NetworkCache::new(dir.path().join("cache"));
    let payload: Vec<u8> = (0..512).map(|i| (i * 7 % 256) as u8).collect();
    let entry_id = build_network_entry_id(NetworkProtocol::Webdav, "p1", "/overflow.flac").unwrap();
    let entry = NetworkEntry {
        id: entry_id,
        profile_id: "p1".to_owned(),
        protocol: NetworkProtocol::Webdav,
        remote_path: "/overflow.flac".to_owned(),
        parent_path: "/".to_owned(),
        name: "overflow.flac".to_owned(),
        kind: NetworkEntryKind::Audio,
        size_bytes: Some(payload.len() as u64),
        mtime_ms: None,
        mime_type: Some("audio/flac".to_owned()),
        metadata: None,
        playback_url: None,
    };

    let target = cache.cache_path_for_entry(&entry).unwrap();
    std::fs::create_dir_all(cache.cache_root()).unwrap();
    std::fs::write(format!("{}.part", target.display()), &payload[..200]).unwrap();

    // Simulates server ignoring start_byte and always returning full 512B from offset 0
    let session = MockRangeSession {
        data: payload.clone(),
        reject_resume: false,
        ignore_range: true,
        reads_log: Mutex::new(Vec::new()),
    };
    let final_path = cache
        .download_entry_to_cache(&session, &entry)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&final_path).unwrap(), payload);
    let reads = session.reads_log.lock().await;
    assert_eq!(reads.as_slice(), &[(200, 512), (0, 512)]);
}
