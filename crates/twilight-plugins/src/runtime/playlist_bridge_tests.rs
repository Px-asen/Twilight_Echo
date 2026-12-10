//! Original 2.0.1 archive, real QuickJS commands and scan/parser lifecycle.
use super::*;
use crate::{
    ncm::gateway::{NcmGatewayConfig, PureRustNcmGateway},
    proxy::ProxyAwareHttpClient,
    runtime::{
        host_api::async_trait_shim::{BoxFuture, HostServices},
        manager::{PluginIsolationMode, PluginManager, PluginManagerConfig},
    },
    OverlayNotification, TwilightUiContribution,
};
use std::time::Duration;

#[derive(Default)]
struct Host {
    imports: Mutex<Vec<Value>>,
    contributions: Mutex<Vec<TwilightUiContribution>>,
    notifications: Mutex<Vec<OverlayNotification>>,
}
impl HostServices for Host {
    fn library_import_playlists(&self, value: Value) -> BoxFuture<'_, Result<Value>> {
        Box::pin(async move { self.imports.lock().unwrap().push(value); Ok(Value::Null) })
    }
    fn register_ui_contribution(&self, _: &str, contribution: TwilightUiContribution) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.contributions.lock().unwrap().push(contribution); Ok(()) })
    }
    fn register_overlay_notification(&self, notice: OverlayNotification) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.notifications.lock().unwrap().push(notice); Ok(()) })
    }
}

fn fixtures(root: &Path) -> Value {
    let music = root.join("Music");
    let lists = root.join("Playlists");
    fs::create_dir_all(&music).unwrap();
    fs::create_dir_all(lists.join("nested")).unwrap();
    let a = music.join("A.flac");
    let b = music.join("B.flac");
    for file in [&a, &b, &music.join("中文.flac")] { fs::write(file, "existence fixture; no playback").unwrap(); }
    let url = |path: &Path| url::Url::from_file_path(path).unwrap().to_string();
    let mut fpl = vec![0xe1,0xa0,0x9c,0x91,0xf8,0x3c,0x77,0x42,0x85,0x2c,0x3b,0xcc,0x14,0x01,0xd3,0xf2];
    let pool = format!("{}\0", a.display()).into_bytes();
    fpl.extend_from_slice(&(pool.len() as u32).to_le_bytes());
    fpl.extend_from_slice(&pool);
    for number in [1u32,0,0,0] { fpl.extend_from_slice(&number.to_le_bytes()); }
    let xml = |value: String| value.replace('&', "&amp;").replace('"', "&quot;");
    let files = [
        ("mix.m3u8", b"#EXTM3U\n../Music/A.flac\n../Music/B.flac\n../Music/missing.flac\n".to_vec()),
        ("radio.pls", format!("[playlist]\nFile1={}\nNumberOfEntries=1\nVersion=2\n", b.display()).into_bytes()),
        ("vlc.xspf", format!("<playlist><trackList><track><location>{}</location></track></trackList></playlist>", xml(url(&a))).into_bytes()),
        ("windows.wpl", format!("<smil><body><seq><media src=\"{}\"/></seq></body></smil>",xml(b.display().to_string())).into_bytes()),
        ("legacy.asx", format!("<asx><entry><ref href=\"{}\"/></entry></asx>",xml(a.display().to_string())).into_bytes()),
        ("foobar.fpl", fpl),
        ("playlist-7F9B1053-2F5A72E841C2.fplite", format!("\u{feff}file://{}\n", b.display()).into_bytes()),
        ("index.txt", b"7F9B1053-2F5A72E841C2:Foobar named list\n".to_vec()),
        ("ansi.m3u", [b"#EXTM3U\n../Music/".as_slice(), &[0xd6,0xd0,0xce,0xc4], b".flac\n"].concat()),
        ("nested/inner.m3u", b"../../Music/A.flac\n".to_vec()),
        ("repair.m3u", b"X:\\OldMusic\\B.flac\n".to_vec()),
        ("hls.m3u8", b"#EXTM3U\n#EXT-X-TARGETDURATION:10\nhttps://example.invalid/part.ts\n".to_vec()),
    ];
    for (name, bytes) in files { fs::write(lists.join(name), bytes).unwrap(); }
    json!({"playlistDirs":lists.to_string_lossy(),"searchRoots":music.to_string_lossy(),"recursive":true,"encoding":"auto","skipMissing":true,"splitArtistTitle":true})
}

fn value(form: &Value, key: &str) -> Value {
    form["fields"].as_array().unwrap().iter().find(|field|field["key"]==key).unwrap()["value"].clone()
}

async fn import_once(manager: &PluginManager, host: &Host, config: &Value) -> Value {
    let before = host.imports.lock().unwrap().len();
    let result = manager.invoke_command(ID,"plfile.settings",&[json!({"action":"importNow","values":config})]).await.unwrap();
    assert!(result["message"].as_str().unwrap().contains("后台扫描并导入"));
    for _ in 0..150 {
        if host.imports.lock().unwrap().len()>before {
            return host.imports.lock().unwrap().last().unwrap().clone();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("original plugin never imported: {:?}; notices {:?}",manager.read_plugin_logs(ID,None).await,host.notifications.lock().unwrap());
}

async fn exercise(mode: PluginIsolationMode, worker: Option<PathBuf>, archive_bytes: &[u8], version: &str) {
    let root = tempfile::tempdir().unwrap();
    let config = fixtures(root.path());
    let archive = root.path().join("original.tep");
    fs::write(&archive,archive_bytes).unwrap();
    let host = Arc::new(Host::default());
    let http = ProxyAwareHttpClient::new(Default::default()).unwrap();
    let manager = PluginManager::new(PluginManagerConfig {
        plugins_dir:root.path().join("installed"),bundled_plugins_dir:None,data_root:root.path().join("data"),
        state_file:root.path().join("installed.json"),host_version:"2.0.3".into(),allow_loopback_http:false,
        idle_hibernate_ms:300_000,official_ncm_login_available:false,
    },http.clone(),PureRustNcmGateway::new(http,NcmGatewayConfig::default()),Some(host.clone()))
        .with_isolation_mode(mode).with_worker_exe_override(worker);
    let installed=manager.install_tep_package(&archive,true).await.unwrap();
    assert_eq!(installed.version,version);
    let empty = manager.invoke_command(ID,"plfile.settings",&[json!({"source":"settingsPanel"})]).await.unwrap();
    assert_eq!(empty["fields"].as_array().unwrap().len(),8);
    assert_eq!(value(&empty,"playlistDirs"),"");
    assert!(host.contributions.lock().unwrap().iter().any(|item|item.kind==crate::TwilightUiContributionKind::SettingsPanel));
    let request = import_once(&manager,&host,&config).await;
    let rows = request["playlists"].as_array().unwrap();
    assert_eq!(rows.len(),10,"{request}");
    assert_eq!(rows.iter().map(|row|row["paths"].as_array().unwrap().len()).sum::<usize>(),11);
    let names: HashSet<_> = rows.iter().map(|row|row["name"].as_str().unwrap()).collect();
    assert_eq!(names,HashSet::from(["ansi","foobar","inner","legacy","mix","Foobar named list","radio","repair","vlc","windows"]));
    let ansi = rows.iter().find(|row|row["name"]=="ansi").unwrap();
    assert!(ansi["paths"][0].as_str().unwrap().ends_with("中文.flac"));
    let repeated = import_once(&manager,&host,&config).await;
    assert_eq!(request,repeated);
    let mut missing = config.clone();missing["skipMissing"]=false.into();
    let unmatched = import_once(&manager,&host,&missing).await;
    assert_eq!(unmatched["playlists"].as_array().unwrap().iter().map(|row|row["paths"].as_array().unwrap().len()).sum::<usize>(),12);
    let persisted = manager.settings_repository().get(ID,"config").unwrap().unwrap();
    assert_eq!(persisted["playlistDirs"].as_array().unwrap().len(),1);
    manager.deactivate_plugin(ID).await;
    let reopened = manager.invoke_command(ID,"plfile.settings",&[json!({"source":"settingsPanel"})]).await.unwrap();
    assert_eq!(value(&reopened,"playlistDirs"),config["playlistDirs"]);
    // Reactivation uses persisted configuration and renews parent-side scan authority.
    let restored = import_once(&manager,&host,&missing).await;
    assert_eq!(unmatched,restored);
    let reset = manager.invoke_command(ID,"plfile.settings",&[]).await.unwrap();
    assert_eq!(value(&reset["form"],"playlistDirs"),"");
    assert_eq!(manager.settings_repository().get(ID,"config").unwrap().unwrap()["playlistDirs"],json!([]));
    let sample = config["playlistDirs"].as_str().unwrap().to_owned()+"\\mix.m3u8";
    let denial = manager.eval_plugin_js(ID,&format!("globalThis.__playlist_bridge_call('read',{}).then(JSON.parse)",serde_json::to_string(&sample).unwrap()),None).await.unwrap();
    assert_eq!(denial["ok"],false);
    manager.shutdown_all().await;
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn original_archive_in_process_scan_import_and_restart() { exercise(PluginIsolationMode::InProcess,None,include_bytes!("../../tests/fixtures/playlist-bridge-2.0.1/plugin.tep"),"2.0.1").await; }

#[tokio::test(flavor="multi_thread",worker_threads=2)]
async fn fixed_archive_2_0_0_in_process_scan_import_and_restart() { exercise(PluginIsolationMode::InProcess,None,include_bytes!("../../tests/fixtures/playlist-bridge-2.0.0/plugin.tep"),"2.0.0").await; }

#[tokio::test(flavor="multi_thread",worker_threads=2)]
#[ignore = "requires an explicitly built twilight-plugin-host executable"]
async fn original_archive_worker_scan_import_and_restart() {
    let executable=std::env::var_os("TWILIGHT_TEST_PLUGIN_HOST").expect("TWILIGHT_TEST_PLUGIN_HOST must identify the freshly built worker");
    exercise(PluginIsolationMode::StrictWorker,Some(executable.into()),include_bytes!("../../tests/fixtures/playlist-bridge-2.0.1/plugin.tep"),"2.0.1").await;
}

#[tokio::test(flavor="multi_thread",worker_threads=2)]
#[ignore = "requires an explicitly built twilight-plugin-host executable"]
async fn fixed_archive_2_0_0_worker_scan_import_and_restart() {
    let executable=std::env::var_os("TWILIGHT_TEST_PLUGIN_HOST").expect("TWILIGHT_TEST_PLUGIN_HOST must identify the freshly built worker");
    exercise(PluginIsolationMode::StrictWorker,Some(executable.into()),include_bytes!("../../tests/fixtures/playlist-bridge-2.0.0/plugin.tep"),"2.0.0").await;
}
