use serde_json::json;
use std::fs;
use twilight_core::{TwilightRuntime, TwilightRuntimeConfig, hub::{OpenedPluginExperience,rhine::PLUGIN_ID}};
use twilight_core::twilight_db::library::{TrackInput,upsert_tracks};
use twilight_core::twilight_plugins::TwilightPluginPermission;

#[tokio::test]
async fn generic_experiences_isolate_documents_without_a_rhine_installation() {
    let temp=tempfile::tempdir().unwrap();
    let plugins=temp.path().join("plugins");
    for id in ["com.example.first", "com.example.second"] {
        let package=plugins.join(id);fs::create_dir_all(package.join("ui")).unwrap();
        fs::write(package.join("ui/index.html"),"<!doctype html>").unwrap();
        fs::write(package.join("plugin.json"),json!({
            "id":id,"name":id,"version":"1.0.0","description":"Isolated metadata fixture",
            "author":"Test","license":"MIT","type":["ui"],"apiVersion":4,
            "engines":{"twilightEcho":">=1.3.1-preview"},"permissions":["ui:inject","library:read","library:write"],
            "contributes":{"experiences":[{"id":"main","name":"Main","entry":"ui/index.html","bridgeVersion":2}]}
        }).to_string()).unwrap();
    }
    let mut config=TwilightRuntimeConfig::isolated(temp.path().join("profile"),None);
    config.bundled_plugins_dir=Some(plugins);
    let runtime=TwilightRuntime::new(config.clone()).unwrap();
    runtime.plugin_manager().discover_plugins().await.unwrap();
    assert!(runtime.authorize_rhine(TwilightPluginPermission::LibraryRead).await.is_err());
    let first="com.example.first";let second="com.example.second";
    let original=runtime.experience_document(first,None,None,false).await.unwrap();
    let update=json!({"revision":original["revision"],"value":{"note":"first only"}});
    let (a,b)=tokio::join!(runtime.experience_document(first,Some(update.clone()),None,false),runtime.experience_document(first,Some(update),None,false));
    assert_ne!(a.is_ok(),b.is_ok(),"exactly one revision may commit");
    assert_eq!(runtime.experience_document(first,None,None,false).await.unwrap()["value"]["note"],"first only");
    assert_eq!(runtime.experience_document(second,None,None,false).await.unwrap()["value"],json!({}));
    assert!(runtime.experience_library_page(second,0,100,None).await.is_ok());
    let status=runtime.experience_music_operation(second,"status",json!({})).await.unwrap();
    assert!(status.is_object());
    assert!(runtime.experience_music_operation(second,"credits",json!({})).await.is_err(),"public lookup still requires network permission");
    runtime.set_plugin_enabled_and_sync(first,false).await.unwrap();
    assert!(runtime.experience_document(first,None,None,false).await.is_err());
    assert!(runtime.experience_document(second,None,None,false).await.is_ok());
    runtime.shutdown_async().await.unwrap();drop(runtime);
    let runtime=TwilightRuntime::new(config).unwrap();runtime.plugin_manager().discover_plugins().await.unwrap();
    runtime.set_plugin_enabled_and_sync(first,true).await.unwrap();
    assert_eq!(runtime.experience_document(first,None,None,false).await.unwrap()["value"]["note"],"first only");
    runtime.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn native_experience_requires_installed_enabled_declared_package_and_library_permission() {
    let temp=tempfile::tempdir().unwrap();
    let plugins=temp.path().join("plugins");
    let package=plugins.join("rhine");
    fs::create_dir_all(package.join("dist/assets")).unwrap();
    let mut config=TwilightRuntimeConfig::isolated(temp.path().join("profile"),None);
    config.bundled_plugins_dir=Some(plugins);
    let runtime=TwilightRuntime::new(config).unwrap();
    assert!(runtime.open_plugin_experience(PLUGIN_ID).await.is_err());
    assert!(runtime.open_plugin_experience("rhine-archive-ui").await.is_err());
    fs::write(package.join("plugin.json"),json!({
        "id":PLUGIN_ID,"name":"Rhine fixture","version":"0.2.9","description":"Native contract fixture",
        "author":"Test","license":"MIT","type":["ui"],"apiVersion":4,
        "engines":{"twilightEcho":">=1.3.1-preview"},
        "permissions":["ui:inject","library:read","player:observe","settings"],
        "contributes":{"experiences":[{"id":"rhine-lab","name":"Rhine","entry":"dist/index.html","bridgeVersion":2}]}
    }).to_string()).unwrap();
    fs::write(package.join("dist/index.html"),"<!doctype html>").unwrap();
    runtime.plugin_manager().discover_plugins().await.unwrap();
    assert!(runtime.open_plugin_experience(PLUGIN_ID).await.is_err(),"missing model must fail visibly");
    fs::write(package.join("dist/assets/music-case-v043.glb"),b"fixture-model").unwrap();
    assert!(matches!(runtime.open_plugin_experience("rhine-archive-ui").await.unwrap(),OpenedPluginExperience::RhineLab{plugin_id} if plugin_id==PLUGIN_ID));
    assert_eq!(runtime.rhine_package_root().await.unwrap(),package.canonicalize().unwrap());
    assert!(runtime.open_plugin_experience_selected(PLUGIN_ID,Some("removed-experience")).await.is_err());
    assert!(matches!(runtime.open_plugin_experience_selected(PLUGIN_ID,Some("rhine-lab")).await.unwrap(),OpenedPluginExperience::RhineLab{..}));
    upsert_tracks(runtime.app().db(),&[TrackInput{id:"track".into(),title:"First".into(),album:"Album".into(),artist:"Artist".into(),file_path:"D:/Fixture/01.flac".into(),source:"local".into(),..Default::default()}]).unwrap();
    let page=runtime.rhine_library_page(0,100,None).await.unwrap();
    assert_eq!(page.total,1);
    assert_eq!(page.albums[0].tracks[0].id,"track");
    assert!(runtime.authorize_rhine(TwilightPluginPermission::LibraryWrite).await.is_err());
    assert!(runtime.rhine_document(None,None,false).await.is_err());
    runtime.set_plugin_enabled_and_sync(PLUGIN_ID,false).await.unwrap();
    assert!(runtime.open_plugin_experience(PLUGIN_ID).await.is_err());
    assert!(runtime.rhine_library_page(0,100,None).await.is_err());
    runtime.set_plugin_enabled_and_sync(PLUGIN_ID,true).await.unwrap();
    assert!(runtime.rhine_library_page(0,100,None).await.is_ok());
    runtime.shutdown_async().await.unwrap();
}

#[tokio::test]
async fn metadata_import_keeps_original_backups_and_database_authority_after_restart() {
    let temp=tempfile::tempdir().unwrap();
    let plugins=temp.path().join("plugins");let package=plugins.join("rhine");
    fs::create_dir_all(package.join("dist/assets")).unwrap();
    fs::write(package.join("plugin.json"),json!({
        "id":PLUGIN_ID,"name":"Rhine fixture","version":"0.2.9","description":"Native contract fixture",
        "author":"Test","license":"MIT","type":["ui"],"apiVersion":4,
        "engines":{"twilightEcho":">=1.3.1-preview"},
        "permissions":["ui:inject","library:read","library:write","player:observe","settings"],
        "contributes":{"experiences":[{"id":"rhine-lab","name":"Rhine","entry":"dist/index.html","bridgeVersion":2}]}
    }).to_string()).unwrap();
    fs::write(package.join("dist/index.html"),"<!doctype html>").unwrap();
    fs::write(package.join("dist/assets/music-case-v043.glb"),b"fixture").unwrap();
    let mut config=TwilightRuntimeConfig::isolated(temp.path().join("profile"),None);
    config.bundled_plugins_dir=Some(plugins);
    let runtime=TwilightRuntime::new(config.clone()).unwrap();
    runtime.plugin_manager().discover_plugins().await.unwrap();
    let desc=runtime.authorize_rhine(TwilightPluginPermission::LibraryWrite).await.unwrap();
    let dir=desc.paths.data_dir;fs::create_dir_all(&dir).unwrap();
    let source=json!({"revision":3,"value":{"albums":{"orphan":{"description":"Retained source"}},"futureField":[1,2,3]}});
    fs::write(dir.join("music-metadata.json"),source.to_string()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10),async {
        loop {if matches!(runtime.app().catalog_index_status(),twilight_core::catalog_index::CatalogIndexStatus::Ready){break}
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;}
    }).await.unwrap();
    assert_eq!(runtime.rhine_document(None,None,false).await.unwrap(),source);
    let status=runtime.rhine_music_operation("status",json!({})).await.unwrap();
    assert_eq!(status["migration"]["migration"]["state"],"published");
    assert!(runtime.rhine_music_operation("credits",json!({})).await.is_err(),"query requires explicit network permission");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&fs::read_to_string(dir.join("music-metadata.before-main-library-3.json")).unwrap()).unwrap(),source);
    let mut updated=source.clone();updated["value"]["albums"]["orphan"]["description"]=json!("Native edit");
    let (a,b)=tokio::join!(runtime.rhine_document(Some(updated.clone()),None,false),runtime.rhine_document(Some(updated),None,false));
    assert!(a.is_ok()!=b.is_ok(),"exactly one concurrent CAS may publish");
    let saved=runtime.rhine_document(None,None,false).await.unwrap();assert_eq!(saved["revision"],4);
    assert_eq!(runtime.rhine_document_inspect("history",json!({})).await.unwrap()["revisions"],json!([3]));
    assert_eq!(fs::read_to_string(dir.join("music-metadata.json")).unwrap(),source.to_string());
    assert!(dir.join("music-metadata.backup-3.json").is_file());
    fs::write(dir.join("music-metadata.json"),"broken old file").unwrap();
    assert_eq!(runtime.rhine_document(None,None,false).await.unwrap(),saved);
    runtime.shutdown_async().await.unwrap();drop(runtime);
    let runtime=TwilightRuntime::new(config).unwrap();runtime.plugin_manager().discover_plugins().await.unwrap();
    assert_eq!(runtime.rhine_document(None,None,false).await.unwrap(),saved);
    let restored=runtime.rhine_document(Some(json!({"revision":4,"value":{}})),Some(3),false).await.unwrap();
    assert_eq!(restored["revision"],5);assert_eq!(restored["value"],source["value"]);
    assert_eq!(runtime.rhine_document_inspect("migrationStatus",json!({})).await.unwrap()["migration"]["state"],"published");
    upsert_tracks(runtime.app().db(),&[TrackInput{id:"research".into(),title:"Chapter one".into(),album:"Research album".into(),artist:"Artist".into(),source:"local".into(),file_path:"D:/Fixture/research.flac".into(),duration:120.,..Default::default()}]).unwrap();
    let task=runtime.rhine_music_operation("task",json!({"scope":"all"})).await.unwrap();
    assert_eq!(task["format"],"rhine-album-introductions-task");
    assert_eq!(task["albums"].as_array().unwrap().len(),1);
    let item=&task["albums"][0];
    let result=json!({"format":"rhine-album-introductions-result","version":1,"albums":[{"id":item["id"],"title":item["title"],"artist":item["artist"],"year":item["year"],"expectedRevision":item["expectedRevision"],"status":"matched","description":"A verified imported introduction.","sources":[{"name":"Test reference","url":"https://example.org/reference","kind":"reference"}]}]});
    let preview=runtime.rhine_music_operation("preview",json!({"result":result})).await.unwrap();
    assert_eq!(preview["canApply"],true);
    let imported=runtime.rhine_music_operation("import",json!({"result":result})).await.unwrap();
    assert_eq!(imported["imported"],1);
    let library=runtime.rhine_catalog().await.unwrap();
    assert_eq!(library.albums[0].description.as_deref(),Some("A verified imported introduction."));
    assert_eq!(library.albums[0].description_source.as_ref().unwrap()["method"],"external-ai");
    assert!(runtime.rhine_music_operation("preview",json!({"result":result})).await.unwrap()["canApply"]!=true,"stale import must not silently overwrite");
    runtime.set_plugin_enabled_and_sync(PLUGIN_ID,false).await.unwrap();
    assert!(runtime.rhine_document(None,None,false).await.is_err());
    runtime.shutdown_async().await.unwrap();
}
