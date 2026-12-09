use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::Write;

fn fixture(enabled: bool) -> (tempfile::TempDir, std::sync::Arc<TwilightRuntime>) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = crate::TwilightRuntimeConfig::isolated(dir.path(), None);
    cfg.auto_activate_bundled_providers = false;
    cfg.bundled_plugins_dir = Some(dir.path().join("empty"));
    cfg.remote_plugin_management = enabled;
    (dir, TwilightRuntime::new(cfg).unwrap())
}
fn package(version: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("plugin.json", options).unwrap();
    write!(zip,"{}",json!({"id":"com.example.remote-management","name":"Remote fixture","version":version,"description":"isolated test","author":"Tests","license":"MIT","type":["tool"],"main":"index.mjs","engines":{"twilightEcho":"*"},"apiVersion":4,"permissions":[]})).unwrap();
    zip.start_file("index.mjs", options).unwrap();
    zip.write_all(b"export function activate() {}").unwrap();
    zip.finish().unwrap().into_inner()
}
async fn call(rt: &TwilightRuntime, owner: &str, name: &str, payload: Value) -> Value {
    let epoch = rt.remote_rpc.lock().epoch.clone();
    rt.handle_remote_protocol(
        super::super::tests::request(
            &epoch,
            if QUERIES.contains(&name) {
                "query"
            } else {
                "command"
            },
            name,
            payload,
            &uuid::Uuid::new_v4().to_string(),
        ),
        Some(owner),
        true,
    )
    .await
}
async fn preview(rt: &TwilightRuntime, owner: &str, bytes: &[u8]) -> Value {
    let r = call(
        rt,
        owner,
        "plugins.management.upload.begin",
        json!({"fileName":"fixture.tep","byteSize":bytes.len()}),
    )
    .await;
    assert_eq!(r["ok"], true, "{r}");
    let id = &r["value"]["result"]["uploadId"];
    let other = call(
        rt,
        "other",
        "plugins.management.upload.chunk",
        json!({"uploadId":id,"offset":0,"data":STANDARD.encode(bytes)}),
    )
    .await;
    assert_eq!(other["error"]["code"], "NOT_FOUND");
    let r = call(
        rt,
        owner,
        "plugins.management.upload.chunk",
        json!({"uploadId":id,"offset":0,"data":STANDARD.encode(bytes)}),
    )
    .await;
    assert_eq!(r["ok"], true, "{r}");
    let r = call(
        rt,
        owner,
        "plugins.management.preview",
        json!({"uploadId":id}),
    )
    .await;
    assert_eq!(r["ok"], true, "{r}");
    r["value"]["result"].clone()
}
#[tokio::test]
async fn package_preview_owner_confirmation_and_lifecycle_tokens() {
    let (_dir, rt) = fixture(true);
    let p = preview(&rt, "phone", &package("1.0.0")).await;
    assert_eq!(p["plugin"]["version"], "1.0.0");
    assert_eq!(p["previousVersion"], Value::Null);
    assert!(rt.plugin_manager().list_descriptors().await.is_empty());
    let wrong = call(
        &rt,
        "other",
        "plugins.management.install",
        json!({"previewId":p["previewId"]}),
    )
    .await;
    assert_eq!(wrong["error"]["code"], "NOT_FOUND");
    let r = call(
        &rt,
        "phone",
        "plugins.management.install",
        json!({"previewId":p["previewId"]}),
    )
    .await;
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["value"]["result"]["enabled"], false);
    let list = call(&rt, "phone", "plugins.management.list", json!({})).await;
    let d = &list["value"]["items"][0];
    assert_eq!(d["version"], "1.0.0");
    assert!(!d.to_string().contains("paths"));
    let future = preview(&rt, "phone", &package("2.0.0")).await;
    rt.plugin_manager()
        .set_plugin_enabled(d["id"].as_str().unwrap(), false)
        .await
        .unwrap();
    let stale = call(
        &rt,
        "phone",
        "plugins.management.edit",
        json!({"id":d["id"],"token":d["token"],"action":"uninstall"}),
    )
    .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let stale = call(
        &rt,
        "phone",
        "plugins.management.install",
        json!({"previewId":future["previewId"]}),
    )
    .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let list = call(&rt, "phone", "plugins.management.list", json!({})).await;
    let d = &list["value"]["items"][0];
    assert_eq!(d["version"], "1.0.0");
    let done = call(
        &rt,
        "phone",
        "plugins.management.edit",
        json!({"id":d["id"],"token":d["token"],"action":"uninstall","removeData":false}),
    )
    .await;
    assert_eq!(done["ok"], true, "{done}");
    assert!(rt.plugin_manager().list_descriptors().await.is_empty());
    rt.shutdown_async().await.unwrap();
}
#[tokio::test]
async fn host_policy_tls_and_cancelled_preview_are_enforced() {
    let (_dir, rt) = fixture(false);
    let list = call(&rt, "phone", "plugins.management.list", json!({})).await;
    assert_eq!(list["value"]["canManage"], false);
    let r = call(
        &rt,
        "phone",
        "plugins.management.upload.begin",
        json!({"fileName":"x.tep","byteSize":1}),
    )
    .await;
    assert_eq!(r["error"]["code"], "FORBIDDEN");
    let req = super::super::tests::request(
        &rt.remote_rpc.lock().epoch,
        "query",
        "plugins.management.list",
        json!({}),
        "plain",
    );
    assert_eq!(
        rt.handle_remote_protocol(req, Some("phone"), false).await["error"]["code"],
        "FORBIDDEN"
    );
    rt.shutdown_async().await.unwrap();
    let (_dir, rt) = fixture(true);
    let p = preview(&rt, "phone", &package("1.0.0")).await;
    let cancelled = call(
        &rt,
        "phone",
        "plugins.management.cancel",
        json!({"previewId":p["previewId"]}),
    )
    .await;
    assert_eq!(cancelled["ok"], true);
    assert_eq!(
        call(
            &rt,
            "phone",
            "plugins.management.install",
            json!({"previewId":p["previewId"]})
        )
        .await["error"]["code"],
        "NOT_FOUND"
    );
    rt.shutdown_async().await.unwrap();
}

#[cfg(feature = "visual-tests")]
#[tokio::test]
async fn tls_device_revocation_releases_reviewed_packages_and_dsp_uploads() {
    let (_dir, rt) = fixture(true);
    let mut client = crate::remote_acceptance::Client::connect(&rt)
        .await
        .unwrap();
    let upload = client
        .upload(
            "plugins.management",
            None,
            None,
            "review.tep",
            &package("1.0.0"),
        )
        .await
        .unwrap();
    client
        .command("plugins.management.preview", json!({"uploadId":upload}))
        .await
        .unwrap();
    let path = rt
        .remote_plugins
        .lock()
        .await
        .pending
        .values()
        .next()
        .unwrap()
        .upload
        .path
        .clone();
    let upload = client
        .upload(
            "zones.dsp",
            Some("local"),
            Some("correctionProfile"),
            "room.apo",
            b"Preamp: -2 dB\n",
        )
        .await
        .unwrap();
    let id = rt.remote_listener_snapshot().await.unwrap().trusted[0]
        .id
        .clone();
    rt.revoke_remote_device(&id).await.unwrap();
    for _ in 0..100 {
        if !path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !path.exists(),
        "revoked preview retained its exact staged bytes"
    );
    assert!(
        client
            .query("plugins.management.list", json!({}))
            .await
            .is_err()
    );
    assert_eq!(
        call(
            &rt,
            &id,
            "zones.dsp.upload.cancel",
            json!({"zoneId":"local","uploadId":upload})
        )
        .await["error"]["code"],
        "NOT_FOUND"
    );
    rt.shutdown_async().await.unwrap();
}
