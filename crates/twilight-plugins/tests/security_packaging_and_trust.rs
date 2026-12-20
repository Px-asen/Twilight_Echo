use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::{Signer, SigningKey};
use pkcs8::EncodePublicKey;
use pkcs8::LineEnding;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use twilight_plugins::experience::{
    AxisAlign, AxisJustify, ExperienceLaunch, ExperienceRateLimiter, ExperienceUiSchema,
    ExperienceWidget, PluginSettingFieldType, SelectWidgetOption, WidgetTone,
    assert_experience_method, extract_settings_schema, normalize_experiences,
    normalize_plugin_settings_values,
};
use twilight_plugins::manifest::{canonicalize_plugin_manifest_paths, validate_plugin_manifest};
use twilight_plugins::package::{
    MAX_PLUGIN_PACKAGE_FILES, PluginSettingsRepository, PluginStatePersistence,
    SecureStorageBackend, decrypt_machine_aes256_gcm, decrypt_secure_value,
    encrypt_machine_aes256_gcm, encrypt_secure_value, extract_tep_package,
    trial_staged_plugin_candidate, validate_tep_entry_path,
};
use twilight_plugins::proxy::{ProxyAwareHttpClient, ProxyConfig, ProxyMode};
use twilight_plugins::trust::{
    PluginIndexService, TrustedPluginPublisherRegistry, TrustedPublisherKeyRecord,
    TrustedPublishersConfig, build_signed_entry_payload, canonical_json_stringify,
    compute_index_entry_fingerprint,
};
use twilight_plugins::types::{
    TwilightPluginPermission, TwilightPluginSignatureStatus, TwilightPluginSource,
    TwilightPluginStateRecord, TwilightPluginStatus, TwilightPluginType,
    TwilightPluginVerificationLevel,
};
use twilight_plugins::version::{
    PluginDependencyRecord, compare_semver, is_compatible_version_range, is_supported_semver_range,
    is_valid_semver, plan_plugin_startup,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn remote_url_policy_describes_loopback_without_widening_http_access() {
    use twilight_plugins::error::PluginError;
    use twilight_plugins::proxy::validate_remote_url;

    for host in ["127.0.0.1", "127.0.0.7", "localhost", "[::1]"] {
        let raw = format!("http://{host}:31415/service?private=fixture");
        let Err(PluginError::Security(reason)) = validate_remote_url(&raw, false) else {
            panic!("default HTTP policy must deny {host}");
        };
        assert_eq!(
            reason,
            format!("plain HTTP is disabled for loopback host `{host}`; HTTPS is required")
        );
        assert!(validate_remote_url(&raw, true).is_ok());
        assert!(validate_remote_url(&format!("https://{host}/service"), false).is_ok());
    }
    for allow_loopback_http in [false, true] {
        let Err(PluginError::Security(reason)) =
            validate_remote_url("http://example.invalid/", allow_loopback_http)
        else {
            panic!("unencrypted remote HTTP must always be denied");
        };
        assert_eq!(
            reason,
            "insecure HTTP is blocked for non-loopback host `example.invalid`"
        );
    }
}

#[test]
fn semver_ranges_and_real_ncm_manifest_validate() {
    assert!(is_valid_semver("1.2.3"));
    assert!(is_valid_semver("1.2.3-beta.1"));
    assert!(!is_valid_semver("v1.2.3"));
    assert!(!is_valid_semver("1.2"));

    assert_eq!(
        compare_semver("1.2.3-alpha.1", "1.2.3").unwrap(),
        std::cmp::Ordering::Less
    );
    assert!(is_supported_semver_range("^1.2.0"));
    assert!(is_supported_semver_range("~0.4.2"));
    assert!(is_compatible_version_range("^1.2.0", "1.5.0", false));
    assert!(!is_compatible_version_range("^1.2.0", "2.0.0", false));
    assert!(is_compatible_version_range("~0.4.2", "0.4.9", false));
    assert!(!is_compatible_version_range("~0.4.2", "0.5.0", false));
    assert!(!is_compatible_version_range("^1.2.0", "1.3.0-rc.1", false));

    let ncm_manifest_path = workspace_root()
        .join("resources")
        .join("plugins")
        .join("ncm-provider")
        .join("plugin.json");
    let raw: Value = serde_json::from_str(&fs::read_to_string(ncm_manifest_path).unwrap()).unwrap();
    let parsed =
        validate_plugin_manifest(&raw).expect("bundled ncm-provider manifest must validate");
    assert_eq!(parsed.id, "com.twilightecho.provider.ncm");
    assert!(parsed.plugin_type.contains(&TwilightPluginType::Provider));
    assert!(
        parsed
            .permissions
            .contains(&TwilightPluginPermission::Network)
    );
}

#[test]
fn dependency_dag_orders_and_propagates_cycles_and_failures() {
    let mut app_deps = BTreeMap::new();
    app_deps.insert("com.example.core".into(), "^1.0.0".into());

    let mut cyc_a = BTreeMap::new();
    cyc_a.insert("com.example.cycb".into(), "^1.0.0".into());
    let mut cyc_b = BTreeMap::new();
    cyc_b.insert("com.example.cyca".into(), "^1.0.0".into());

    let mut down_missing = BTreeMap::new();
    down_missing.insert("com.example.missing".into(), "^1.0.0".into());

    let records = vec![
        PluginDependencyRecord {
            id: "com.example.app".into(),
            name: "App".into(),
            version: "1.0.0".into(),
            enabled: true,
            status: TwilightPluginStatus::Enabled,
            dependencies: app_deps,
        },
        PluginDependencyRecord {
            id: "com.example.core".into(),
            name: "Core".into(),
            version: "1.2.0".into(),
            enabled: true,
            status: TwilightPluginStatus::Enabled,
            dependencies: BTreeMap::new(),
        },
        PluginDependencyRecord {
            id: "com.example.cyca".into(),
            name: "CycA".into(),
            version: "1.0.0".into(),
            enabled: true,
            status: TwilightPluginStatus::Enabled,
            dependencies: cyc_a,
        },
        PluginDependencyRecord {
            id: "com.example.cycb".into(),
            name: "CycB".into(),
            version: "1.0.0".into(),
            enabled: true,
            status: TwilightPluginStatus::Enabled,
            dependencies: cyc_b,
        },
        PluginDependencyRecord {
            id: "com.example.broken".into(),
            name: "Broken".into(),
            version: "1.0.0".into(),
            enabled: true,
            status: TwilightPluginStatus::Enabled,
            dependencies: down_missing,
        },
    ];

    let plan = plan_plugin_startup(&records);
    assert_eq!(
        plan.ordered_ids,
        vec!["com.example.core", "com.example.app"]
    );
    assert!(plan.failures.contains_key("com.example.cyca"));
    assert!(plan.failures.contains_key("com.example.cycb"));
    assert!(plan.failures.contains_key("com.example.broken"));
}

#[test]
fn tep_archive_rejects_traversal_symlinks_bombs_and_extracts_valid() {
    assert!(validate_tep_entry_path("../evil.js").is_err());
    assert!(validate_tep_entry_path("a\\b.js").is_err());
    assert!(validate_tep_entry_path("C:evil.js").is_err());
    assert!(validate_tep_entry_path("/abs.js").is_err());
    assert!(validate_tep_entry_path("~/home.js").is_err());

    let tmp = TempDir::new().unwrap();

    // 1. Symlink rejection
    let sym_tep = tmp.path().join("symlink.tep");
    {
        let mut zw = ZipWriter::new(File::create(&sym_tep).unwrap());
        zw.add_symlink("escape", "/etc/passwd", SimpleFileOptions::default())
            .unwrap();
        zw.finish().unwrap();
    }
    let sym_err = extract_tep_package(&sym_tep, &tmp.path().join("out_sym")).unwrap_err();
    assert!(sym_err.to_string().contains("symlink"));

    // 2. Zip-slip traversal rejection
    let slip_tep = tmp.path().join("slip.tep");
    {
        let mut zw = ZipWriter::new(File::create(&slip_tep).unwrap());
        zw.start_file("../outside.txt", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"pwn").unwrap();
        zw.finish().unwrap();
    }
    assert!(extract_tep_package(&slip_tep, &tmp.path().join("out_slip")).is_err());

    // 3. Too many files bomb protection
    let many_tep = tmp.path().join("many.tep");
    {
        let mut zw = ZipWriter::new(File::create(&many_tep).unwrap());
        let opts = SimpleFileOptions::default();
        for i in 0..=MAX_PLUGIN_PACKAGE_FILES {
            zw.start_file(format!("f_{i}.txt"), opts).unwrap();
        }
        zw.finish().unwrap();
    }
    assert!(extract_tep_package(&many_tep, &tmp.path().join("out_many")).is_err());

    // 4. Valid `.tep` with top-level directory
    let ok_tep = tmp.path().join("ok.tep");
    {
        let mut zw = ZipWriter::new(File::create(&ok_tep).unwrap());
        let opts = SimpleFileOptions::default();
        let manifest_json = json!({
            "id": "com.example.valid",
            "name": "Valid",
            "version": "1.0.0",
            "description": "ok",
            "author": "tester",
            "license": "MIT",
            "type": ["tool"],
            "main": "index.js",
            "engines": { "twilightEcho": "^0.1.0" },
            "apiVersion": 4,
            "permissions": ["settings"]
        });
        zw.start_file("pkg/plugin.json", opts).unwrap();
        zw.write_all(manifest_json.to_string().as_bytes()).unwrap();
        zw.start_file("pkg/index.js", opts).unwrap();
        zw.write_all(b"module.exports = { activate() {} };")
            .unwrap();
        zw.finish().unwrap();
    }
    let extracted = extract_tep_package(&ok_tep, &tmp.path().join("out_ok")).unwrap();
    assert_eq!(extracted.manifest.id, "com.example.valid");
    assert_eq!(extracted.file_count, 2);
    assert!(extracted.package_root.join("index.js").is_file());
}

#[test]
fn state_persistence_backup_and_transactional_rollback_work() {
    let tmp = TempDir::new().unwrap();
    let state_file = tmp.path().join("plugin-states.json");
    let store = PluginStatePersistence::new(&state_file);

    let mut initial = BTreeMap::new();
    initial.insert(
        "com.example.one".into(),
        TwilightPluginStateRecord {
            enabled: true,
            installed_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            source: TwilightPluginSource::Directory,
            active_version: Some("1.0.0".into()),
            last_error: None,
            native_dsp_parameters: None,
        },
    );
    store.save(&initial).unwrap();
    // Save twice so .bak exists
    let mut updated = initial.clone();
    updated.get_mut("com.example.one").unwrap().active_version = Some("1.1.0".into());
    store.save(&updated).unwrap();

    // Corrupt primary file
    fs::write(&state_file, "{not-valid-json").unwrap();
    let recovered = store.load().unwrap();
    assert_eq!(
        recovered["com.example.one"].active_version.as_deref(),
        Some("1.0.0")
    );
    let corrupt_kept = fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(std::result::Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains(".corrupt-"));
    assert!(corrupt_kept);

    // Transactional rollback
    let live = tmp.path().join("plugins/com.example.one");
    let staged_bad = tmp.path().join("staging/bad");
    fs::create_dir_all(&live).unwrap();
    fs::create_dir_all(&staged_bad).unwrap();
    fs::write(live.join("marker.txt"), "v1").unwrap();
    fs::write(staged_bad.join("marker.txt"), "v2-broken").unwrap();

    let res: twilight_plugins::Result<()> =
        trial_staged_plugin_candidate(&staged_bad, &live, |_| {
            Err(twilight_plugins::PluginError::Runtime(
                "broken candidate".into(),
            ))
        });
    assert!(res.is_err());
    assert_eq!(fs::read_to_string(live.join("marker.txt")).unwrap(), "v1");
}

#[test]
fn secure_value_dpapi_and_aes_gcm_repository_isolate_secrets() {
    let scope = "plugin:com.example.secret:setting:apiToken";
    let env_aes = encrypt_machine_aes256_gcm(scope, "super-secret-value-42").unwrap();
    assert_eq!(env_aes.backend, SecureStorageBackend::Aes256GcmMachine);
    assert_ne!(env_aes.ciphertext, "super-secret-value-42");
    assert_eq!(
        decrypt_machine_aes256_gcm(scope, &env_aes).unwrap(),
        "super-secret-value-42"
    );

    let mut tampered = env_aes.clone();
    tampered.ciphertext = "AAAA".into();
    assert!(decrypt_machine_aes256_gcm(scope, &tampered).is_err());

    let env_platform = encrypt_secure_value(scope, "dpapi-token-xyz").unwrap();
    #[cfg(target_os = "windows")]
    assert_eq!(env_platform.backend, SecureStorageBackend::WindowsDpapi);
    assert_eq!(
        decrypt_secure_value(scope, &env_platform).unwrap(),
        "dpapi-token-xyz"
    );

    let tmp = TempDir::new().unwrap();
    let repo = PluginSettingsRepository::new(tmp.path().join("settings"));
    repo.set("com.example.secret", "apiToken", json!("top-secret"), true)
        .unwrap();
    repo.set("com.example.secret", "quality", json!("lossless"), false)
        .unwrap();

    let raw_plain =
        fs::read_to_string(tmp.path().join("settings/com.example.secret/settings.json")).unwrap();
    assert!(!raw_plain.contains("top-secret"));
    let raw_sec =
        fs::read_to_string(tmp.path().join("settings/com.example.secret/secrets.json")).unwrap();
    assert!(!raw_sec.contains("top-secret"));
    assert!(raw_sec.contains("__twilightSecure"));

    let redacted = repo.export_redacted("com.example.secret").unwrap();
    assert_eq!(redacted["apiToken"], "[REDACTED]");
    assert_eq!(redacted["quality"], "lossless");
    assert_eq!(
        repo.get("com.example.secret", "apiToken").unwrap(),
        Some(json!("top-secret"))
    );
}

#[test]
fn canonical_json_and_ed25519_publisher_trust_verify_and_reject_tampering() {
    let signing_key = SigningKey::from_bytes(&[7u8; 32]);
    let verifying_key = signing_key.verifying_key();
    let pub_pem = verifying_key.to_public_key_pem(LineEnding::LF).unwrap();
    let key_id = "test-key-ed25519".to_string();

    let origin = "https://plugins.aaapi.fun";
    let mut raw_entry = json!({
        "id": "com.example.signed",
        "name": "Signed Plugin",
        "version": "1.2.3",
        "description": "demo",
        "author": "Echo",
        "license": "MIT",
        "type": ["tool"],
        "main": ".\\dist\\index.js",
        "engines": { "twilightEcho": "^0.1.0" },
        "apiVersion": 4,
        "permissions": ["network"],
        "sourceUrl": "https://cdn.example.com/signed.tep",
        "checksumSha256": "deadbeef",
        "verified": true
    });

    // Ensure path canonicalization normalizes `.\dist\index.js` -> `dist/index.js`
    let payload = build_signed_entry_payload(&raw_entry, origin).unwrap();
    assert!(payload.contains("\"main\":\"dist/index.js\""));
    let sig = signing_key.sign(payload.as_bytes());
    let sig_b64 =
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, sig.to_bytes());
    raw_entry["publisherSignature"] = json!({
        "schemaVersion": 1,
        "algorithm": "ed25519",
        "keyId": key_id,
        "value": sig_b64
    });

    let cfg = TrustedPublishersConfig {
        schema_version: 1,
        keys: vec![TrustedPublisherKeyRecord {
            key_id: key_id.clone(),
            publisher_name: "Twilight Official".into(),
            public_key_pem: pub_pem.clone(),
            not_before: Some((Utc::now() - ChronoDuration::days(1)).to_rfc3339()),
            not_after: Some((Utc::now() + ChronoDuration::days(30)).to_rfc3339()),
        }],
        revoked_key_ids: Vec::new(),
    };
    let registry = TrustedPluginPublisherRegistry::from_config(cfg.clone()).unwrap();
    let ver = registry.verify_raw_entry(&raw_entry, origin, Utc::now());
    assert_eq!(ver.level, TwilightPluginVerificationLevel::Official);
    assert_eq!(ver.signature_status, TwilightPluginSignatureStatus::Valid);
    assert!(ver.official);

    // Tampered checksum
    let mut tampered = raw_entry.clone();
    tampered["checksumSha256"] = json!("tamperedhash");
    let ver_tampered = registry.verify_raw_entry(&tampered, origin, Utc::now());
    assert_eq!(
        ver_tampered.signature_status,
        TwilightPluginSignatureStatus::Invalid
    );

    // Revoked key
    let mut revoked_cfg = cfg.clone();
    revoked_cfg.revoked_key_ids.push(key_id.clone());
    let rev_reg = TrustedPluginPublisherRegistry::from_config(revoked_cfg).unwrap();
    assert_eq!(
        rev_reg
            .verify_raw_entry(&raw_entry, origin, Utc::now())
            .signature_status,
        TwilightPluginSignatureStatus::RevokedKey
    );

    // Expired window
    assert_eq!(
        registry
            .verify_raw_entry(&raw_entry, origin, Utc::now() + ChronoDuration::days(40))
            .signature_status,
        TwilightPluginSignatureStatus::KeyExpired
    );

    // Canonical object key sorting test
    let unsorted = json!({"b": 1, "a": {"d": 4, "c": 3}});
    assert_eq!(
        canonical_json_stringify(&unsorted),
        r#"{"a":{"c":3,"d":4},"b":1}"#
    );
    assert_ne!(
        canonicalize_plugin_manifest_paths(raw_entry.as_object().unwrap()).unwrap()["main"],
        ".\\dist\\index.js"
    );

    // Bundled plugin-index loads cleanly
    let idx_path = workspace_root().join("resources/plugin-index/plugins.json");
    let pub_path = workspace_root().join("resources/plugin-index/trusted-publishers.json");
    let bundled_reg =
        TrustedPluginPublisherRegistry::from_json_str(&fs::read_to_string(pub_path).unwrap())
            .unwrap();
    let idx_svc = PluginIndexService::new(
        TempDir::new().unwrap().path().join("cache.json"),
        Some(idx_path),
        bundled_reg,
    );
    let (_, entries) = idx_svc.load_cached_or_bundled().unwrap();
    assert!(entries.len() >= 10);
}

#[tokio::test]
async fn index_service_etag_cache_redirect_guard_and_fingerprint_pinning_work() {
    let tmp = TempDir::new().unwrap();
    let signing_key = SigningKey::from_bytes(&[9u8; 32]);
    let pub_pem = signing_key
        .verifying_key()
        .to_public_key_pem(LineEnding::LF)
        .unwrap();

    // Build real signed `.tep` bytes
    let tep_path = tmp.path().join("signed.tep");
    {
        let mut zw = ZipWriter::new(File::create(&tep_path).unwrap());
        let opts = SimpleFileOptions::default();
        zw.start_file("plugin.json", opts).unwrap();
        zw.write_all(
            json!({
                "id": "com.example.remote",
                "name": "Remote",
                "version": "1.0.0",
                "description": "remote",
                "author": "Echo",
                "license": "MIT",
                "type": ["tool"],
                "main": "index.js",
                "engines": { "twilightEcho": "^0.1.0" },
                "apiVersion": 4,
                "permissions": ["network"]
            })
            .to_string()
            .as_bytes(),
        )
        .unwrap();
        zw.start_file("index.js", opts).unwrap();
        zw.write_all(b"module.exports = {};").unwrap();
        zw.finish().unwrap();
    }
    let tep_bytes = fs::read(&tep_path).unwrap();
    let tep_sha = sha256_hex(&tep_bytes);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://{addr}");

    let mut entry = json!({
        "id": "com.example.remote",
        "name": "Remote",
        "version": "1.0.0",
        "description": "remote",
        "author": "Echo",
        "license": "MIT",
        "type": ["tool"],
        "main": "index.js",
        "engines": { "twilightEcho": "^0.1.0" },
        "apiVersion": 4,
        "permissions": ["network"],
        "sourceUrl": "packages/abc123/%E7%81%B5%E5%8A%A8%E5%B2%9B%20Demo-1.0.0.tep",
        "checksumSha256": tep_sha,
        "verified": true
    });
    let payload = build_signed_entry_payload(&entry, &origin).unwrap();
    let sig_b64 = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        signing_key.sign(payload.as_bytes()).to_bytes(),
    );
    entry["publisherSignature"] = json!({
        "schemaVersion": 1,
        "algorithm": "ed25519",
        "keyId": "remote-key",
        "value": sig_b64
    });
    let index_json = json!({ "schemaVersion": 1, "plugins": [entry.clone()] }).to_string();
    let hit_count = Arc::new(AtomicUsize::new(0));
    let hit_clone = hit_count.clone();
    let tep_clone = tep_bytes.clone();

    let server = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let idx_body = index_json.clone();
            let pkg_body = tep_clone.clone();
            let hits = hit_clone.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                if first_line.starts_with("GET /catalog/plugins.json") {
                    hits.fetch_add(1, Ordering::SeqCst);
                    if req.to_ascii_lowercase().contains("if-none-match: \"v1-etag\"") {
                        let _ = sock
                            .write_all(b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nETag: \"v1-etag\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                            idx_body.len(),
                            idx_body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                } else if first_line.starts_with("GET /catalog/packages/abc123/%E7%81%B5%E5%8A%A8%E5%B2%9B%20Demo-1.0.0.tep") {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
                        pkg_body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&pkg_body).await;
                }
            });
        }
    });

    let registry = TrustedPluginPublisherRegistry::from_config(TrustedPublishersConfig {
        schema_version: 1,
        keys: vec![TrustedPublisherKeyRecord {
            key_id: "remote-key".into(),
            publisher_name: "Test".into(),
            public_key_pem: pub_pem,
            not_before: None,
            not_after: None,
        }],
        revoked_key_ids: Vec::new(),
    })
    .unwrap();

    let svc = PluginIndexService::new(tmp.path().join("idx-cache.json"), None, registry)
        .with_allow_loopback_http(true);
    let http = ProxyAwareHttpClient::new(ProxyConfig {
        mode: ProxyMode::Off,
        ..Default::default()
    })
    .unwrap();

    let first = svc
        .fetch_remote_index(&http, &format!("{origin}/catalog/plugins.json"))
        .await
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(
        first[0].verification.signature_status,
        TwilightPluginSignatureStatus::Valid
    );

    // Second fetch sends If-None-Match & recovers from cache on 304
    let second = svc
        .fetch_remote_index(&http, &format!("{origin}/catalog/plugins.json"))
        .await
        .unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(hit_count.load(Ordering::SeqCst), 2);

    // Pin entry fingerprint cleanly
    let expected_fp = compute_index_entry_fingerprint(&entry).unwrap();
    let bad_fp_res = svc
        .download_verified_package(
            &http,
            &entry,
            &origin,
            Some("wrong-fingerprint"),
            false,
            &tmp.path().join("dl.tep"),
        )
        .await;
    assert!(bad_fp_res.is_err());

    let (base, cached_entry) = svc.find_entry_with_index_url("com.example.remote").unwrap().unwrap();
    assert_eq!(cached_entry, entry);
    assert_eq!(base, format!("{origin}/catalog/plugins.json"));
    let receipt = svc
        .download_verified_package(
            &http,
            &cached_entry,
            &base,
            Some(&expected_fp),
            false,
            &tmp.path().join("dl.tep"),
        )
        .await
        .unwrap();
    assert_eq!(receipt.sha256, tep_sha);
    assert!(receipt.evidence.checksum_verified);
    assert!(receipt.evidence.manifest_verified);

    server.abort();
}

#[test]
fn declarative_gpui_experience_schema_settings_and_rate_limiter_work() {
    let schema = ExperienceUiSchema {
        version: 1,
        title: Some("Lyrics Visualizer".into()),
        state: BTreeMap::from([("gain".into(), json!(1.0))]),
        root: ExperienceWidget::Column {
            id: Some("root".into()),
            gap: Some(12),
            padding: Some(16),
            align: Some(AxisAlign::Stretch),
            justify: Some(AxisJustify::Start),
            children: vec![ExperienceWidget::Card {
                id: None,
                title: Some("Preset".into()),
                subtitle: None,
                padding: Some(8),
                tone: Some(WidgetTone::Accent),
                children: vec![
                    ExperienceWidget::Row {
                        id: None,
                        gap: Some(8),
                        padding: None,
                        align: Some(AxisAlign::Center),
                        justify: Some(AxisJustify::SpaceBetween),
                        wrap: false,
                        children: vec![
                            ExperienceWidget::Text {
                                id: None,
                                value: "Preset A".into(),
                                bind_key: None,
                                size: Some(14),
                                bold: true,
                                tone: None,
                                truncate: true,
                            },
                            ExperienceWidget::Button {
                                id: None,
                                label: "Apply".into(),
                                action_id: "apply".into(),
                                icon: Some("sparkles".into()),
                                tone: Some(WidgetTone::Accent),
                                disabled: false,
                                payload: Some(json!({"id": "a"})),
                            },
                        ],
                    },
                    ExperienceWidget::Select {
                        id: None,
                        label: Some("Mode".into()),
                        bind_key: "mode".into(),
                        action_id: Some("modeChange".into()),
                        options: vec![SelectWidgetOption {
                            label: "Glow".into(),
                            value: "glow".into(),
                        }],
                        disabled: false,
                    },
                    ExperienceWidget::ShaderSlot {
                        id: Some("fx".into()),
                        effect_id: "aurora".into(),
                        width: Some(320),
                        height: Some(180),
                        uniforms: BTreeMap::from([("intensity".into(), 0.75)]),
                    },
                ],
            }],
        },
    };
    schema.validate().unwrap();

    let contributes = json!({
        "experiences": [{
            "id": "lyrics-viz",
            "name": "Lyrics Viz",
            "launch": "sidebar",
            "sidebar": { "height": 320 },
            "uiSchema": schema
        }],
        "settings": {
            "properties": {
                "token": { "type": "string", "format": "secret", "title": "Token" },
                "level": { "type": "select", "enum": ["low", "high"], "default": "high" },
                "gain": { "type": "number", "min": 0.0, "max": 2.0, "default": 1.0 }
            }
        }
    });

    let exps = normalize_experiences(
        4,
        &[TwilightPluginType::Ui],
        &[TwilightPluginPermission::UiInject],
        Some(&contributes),
    )
    .unwrap();
    assert_eq!(exps.len(), 1);
    assert_eq!(exps[0].launch, ExperienceLaunch::Sidebar);
    assert!(exps[0].ui_schema.is_some());

    // Reject API < 4
    assert!(
        normalize_experiences(
            3,
            &[TwilightPluginType::Ui],
            &[TwilightPluginPermission::UiInject],
            Some(&contributes),
        )
        .is_err()
    );

    // Settings schema normalization
    let fields = extract_settings_schema(Some(&contributes)).unwrap();
    assert_eq!(fields.len(), 3);
    let mut input = serde_json::Map::new();
    input.insert("token".into(), json!("abc"));
    let normalized = normalize_plugin_settings_values(&fields, &input).unwrap();
    assert_eq!(normalized["level"], "high");
    assert_eq!(normalized["gain"], 1.0);
    assert_eq!(
        fields.iter().find(|f| f.key == "token").unwrap().field_type,
        PluginSettingFieldType::Secret
    );

    // Experience permissions & rate limit
    assert!(
        assert_experience_method("library.search", &[TwilightPluginPermission::LibraryRead])
            .is_ok()
    );
    assert!(
        assert_experience_method("player.play", &[TwilightPluginPermission::PlayerObserve])
            .is_err()
    );

    let mut limiter = ExperienceRateLimiter::default();
    for i in 0..10 {
        limiter
            .check_and_record("p1", "library.search", 10_000 + i)
            .unwrap();
    }
    assert!(
        limiter
            .check_and_record("p1", "library.search", 10_020)
            .is_err()
    );
    let _ = HashMap::<String, String>::new();
}
