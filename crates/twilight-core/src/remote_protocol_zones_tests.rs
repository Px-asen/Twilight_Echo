use super::super::tests::{fixture, request};
use super::*;
use std::{future::Future, task::Poll};

#[cfg(feature = "visual-tests")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_native_zone_queues_and_groups_use_default_worker_stacks() {
    tokio::spawn(async {
        let (_dir, rt) = fixture();
        twilight_db::library::upsert_tracks(
            rt.app.db(),
            &(0..2)
                .map(|i| twilight_db::library::TrackInput {
                    id: format!("tls-zone-{i}"),
                    file_key: format!("tls-zone-key-{i}"),
                    source: "local".into(),
                    title: format!("TLS Zone Song {i}"),
                    file_path: format!("C:/private/library/{i}.flac"),
                    duration: 30.,
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        while !twilight_db::local_catalog::backfill_batch(rt.app.db(), 200)
            .unwrap()
            .complete
        {}
        let app = rt.app.clone();
        tokio::task::spawn_blocking(move || {
            app.update_settings(|s| {
                s.audio_output = tae::OutputBackend::from_wire("bridge-pcm");
                s.audio_device = "48000/2".into();
                s.smtc_enabled = false;
                s.software_volume = 0.;
                s.audio_processing.direct_mode = false;
            })
            .unwrap();
            app.attach_native_engine(Arc::new(tae::Engine::new().unwrap()))
                .unwrap();
            app.playback()
                .apply_output_config(tae::OutputConfig {
                    output: tae::OutputBackend::from_wire("bridge-pcm"),
                    device_id: "48000/2".into(),
                    ..Default::default()
                })
                .unwrap();
        })
        .await
        .unwrap();
        // This traverses the production paired TLS listener, not just its RPC
        // dispatcher. No zone starts playback; all queues remain paused.
        let mut client = crate::remote_acceptance::Client::connect(&rt)
            .await
            .unwrap();
        let result = crate::remote_zones_acceptance::run(&rt, &mut client)
            .await
            .unwrap();
        for field in [
            "duplicateOccurrences",
            "staleRejected",
            "removeConfirmed",
            "paused",
        ] {
            assert_eq!(result[field], true, "{field}: {result}");
        }
        rt.shutdown_async().await.unwrap();
    })
    .await
    .unwrap();
}
async fn call(rt: &TwilightRuntime, epoch: &str, name: &str, p: Value, n: usize) -> Value {
    let kind = if COMMANDS.contains(&name) {
        "command"
    } else {
        "query"
    };
    let r = rt
        .handle_remote_core_rpc_v2(
            request(epoch, kind, name, p, &format!("zones-{n}")),
            Some("phone".into()),
            true,
        )
        .await
        .unwrap();
    assert_eq!(r["ok"], true, "{name}: {r}");
    r["value"].clone()
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn original_zones_queue_occurrences_fences_and_groups_share_native_owners() {
    // The paired listener polls requests on a Tokio worker, whose stack is
    // smaller than the test harness's entry thread.
    tokio::spawn(async {
    let (_dir, rt) = fixture();
    let epoch = rt.remote_rpc.lock().epoch.clone();
    twilight_db::library::upsert_tracks(
        rt.app.db(),
        &(0..3)
            .map(|i| twilight_db::library::TrackInput {
                id: format!("z{i}"),
                file_key: format!("k{i}"),
                source: "local".into(),
                title: format!("Zone Song {i}"),
                artist: "Mira".into(),
                file_path: format!("C:/private/library/{i}.flac"),
                duration: 30.,
                ..Default::default()
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    while !twilight_db::local_catalog::backfill_batch(rt.app.db(), 200)
        .unwrap()
        .complete
    {}
    let id = rt.create_zone("Study", None).await.unwrap().zone_id;
    let list = call(&rt, &epoch, "zones.list", json!({}), 1).await;
    assert_eq!(list["zones"].as_array().unwrap().len(), 2);
    let zone = list["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["id"] == id)
        .unwrap();
    assert!(zone["queue"].is_null());
    assert_eq!(zone["output"]["connected"], false);
    let catalog = twilight_db::catalog::query(
        rt.app.db(),
        &twilight_db::catalog::CatalogQuery::new(twilight_db::catalog::CatalogKind::Recording),
    )
    .unwrap();
    let mut sources = vec![];
    for item in catalog.items {
        sources.push(
            twilight_db::catalog::sources(rt.app.db(), &item.id, None, 0, 10)
                .unwrap()
                .items[0]
                .id
                .clone(),
        );
    }
    call(&rt,&epoch,"zones.queue.load",json!({"target":{"kind":"zone","id":id,"revision":zone["revision"]},"queue":null,"selection":{"kind":"catalog","revision":catalog.revision,"sourceIds":[sources[0],sources[1],sources[0]],"selectedIndex":0},"play":false}),2).await;
    let list = call(&rt, &epoch, "zones.list", json!({}), 3).await;
    let zone = list["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["id"] == id)
        .unwrap();
    let target = json!({"kind":"zone","id":id,"revision":zone["revision"]});
    let key = json!({"id":zone["queue"]["id"],"revision":zone["queue"]["revision"]});
    let page = call(
        &rt,
        &epoch,
        "zones.queue.page",
        json!({"target":target,"queue":key,"offset":0,"limit":10}),
        4,
    )
    .await;
    assert_eq!(page["total"], 3);
    assert_ne!(
        page["items"][0]["queueEntryId"],
        page["items"][2]["queueEntryId"]
    );
    assert!(!page.to_string().contains("C:/private"));
    assert_eq!(
        page["items"][0]["track"]["id"],
        page["items"][2]["track"]["id"]
    );
    call(&rt,&epoch,"zones.queue.edit",json!({"target":target,"queue":key,"edit":{"kind":"remove","entryIds":[page["items"][0]["queueEntryId"]]}}),5).await;
    let stale = rt
        .handle_remote_protocol(
            request(
                &epoch,
                "query",
                "zones.queue.page",
                json!({"target":target,"queue":key,"offset":0}),
                "zones-stale",
            ),
            Some("phone"),
            true,
        )
        .await;
    assert_eq!(stale["error"]["code"], "STALE_REVISION");
    let native = rt.list_zones().await;
    let zone = native.zones.iter().find(|z| z.id == id).unwrap();
    assert_eq!(zone.queue_total, 2);
    assert_eq!(zone.queue_items[0].track_id, "z1");
    let list = call(&rt, &epoch, "zones.list", json!({}), 6).await;
    let zone = list["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["id"] == id)
        .unwrap();
    let local = list["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["id"] == "local")
        .unwrap();
    let group=call(&rt,&epoch,"groups.create",json!({"revision":list["revision"],"name":"Rooms","members":[{"zoneId":id,"revision":zone["revision"],"downstreamDelayMs":0},{"zoneId":"local","revision":local["revision"],"downstreamDelayMs":0}],"source":{"zoneId":id,"queue":{"id":zone["queue"]["id"],"revision":zone["queue"]["revision"],"occurrenceId":zone["queue"]["occurrenceId"]}}}),7).await;
    let groups = call(&rt, &epoch, "groups.list", json!({}), 8).await;
    assert_eq!(groups["groups"][0]["id"], group["id"]);
    assert_eq!(groups["groups"][0]["queue"]["total"], 2);
    assert!(!groups.to_string().contains("C:/private"));
    call(&rt,&epoch,"groups.queueFromQuery",json!({"groupId":group["id"],"revision":groups["groups"][0]["revision"],"query":{"ids":["z2","z0","z2"],"sort":"playlist"},"selectedId":"z0"}),108).await;
    let native = rt.list_sync_groups_detailed().await;
    assert_eq!(native[0].queue_total, 3);
    assert_eq!(native[0].queue_index, Some(1));
    assert_eq!(native[0].queue_items[2].track_id, "z2");
    call(
        &rt,
        &epoch,
        "groups.transport",
        json!({"groupId":group["id"],"revision":null,"action":{"kind":"stop"}}),
        9,
    )
    .await;
    let groups = call(&rt, &epoch, "groups.list", json!({}), 10).await;
    call(
        &rt,
        &epoch,
        "groups.remove",
        json!({"groupId":group["id"],"revision":groups["groups"][0]["revision"]}),
        11,
    )
    .await;
    assert!(rt.list_sync_groups_detailed().await.is_empty());
    rt.shutdown_async().await.unwrap();
    }).await.unwrap();
}

// Enqueue the desktop mutation first, then let the remote request reach its
// owner lock. The phone has a valid revision at admission but loses the race.
async fn after_desktop_mutation(
    rt: &Arc<TwilightRuntime>,
    epoch: &str,
    name: &str,
    payload: Value,
    owner: &tokio::sync::Mutex<()>,
    native: impl Future<Output = CoreResult<()>>,
) {
    let owner_guard = owner.lock().await;
    tokio::pin!(native);
    std::future::poll_fn(|cx| {
        assert!(native.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    let rpc_lane = rt.remote_rpc.lock().zones.lane.clone();
    let input = request(epoch, "command", name, payload, &format!("race-{name}"));
    let remote = rt.clone();
    let pending = tokio::spawn(async move {
        remote
            .handle_remote_protocol(input, Some("phone"), true)
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if rpc_lane.try_lock().is_err() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("remote command did not reach its target owner");
    drop(owner_guard);
    let (native, remote) = tokio::join!(native, pending);
    native.unwrap();
    let reply = remote.unwrap();
    assert_eq!(reply["error"]["code"], "STALE_REVISION", "{name}: {reply}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_group_mutations_recheck_revisions_after_waiting_for_native_owners() {
    let (_dir, rt) = fixture();
    let epoch = rt.remote_rpc.lock().epoch.clone();
    twilight_db::library::upsert_tracks(
        rt.app.db(),
        &[twilight_db::library::TrackInput {
            id: "race".into(),
            file_key: "race-key".into(),
            source: "local".into(),
            title: "Race song".into(),
            file_path: "C:/private/race.flac".into(),
            duration: 60.,
            ..Default::default()
        }],
    )
    .unwrap();
    let source = rt.create_zone("Source", None).await.unwrap().zone_id;
    let target = rt.create_zone("Target", None).await.unwrap().zone_id;
    rt.zone_load_queue_from_query(&source, "").await.unwrap();
    let creation = |list: &Value| {
        let zones = list["zones"].as_array().unwrap();
        let a = zones.iter().find(|v| v["id"] == source).unwrap();
        let b = zones.iter().find(|v| v["id"] == target).unwrap();
        json!({"revision":list["revision"],"name":"Race group","members":[{"zoneId":source,"revision":a["revision"],"downstreamDelayMs":0},{"zoneId":target,"revision":b["revision"],"downstreamDelayMs":0}],"source":{"zoneId":source,"queue":{"id":a["queue"]["id"],"revision":a["queue"]["revision"],"occurrenceId":a["queue"]["occurrenceId"]}}})
    };
    let list = call(&rt, &epoch, "zones.list", json!({}), 201).await;
    after_desktop_mutation(
        &rt,
        &epoch,
        "groups.create",
        creation(&list),
        &rt.zones.independent_lane,
        rt.zone_transport(&source, ZoneTransportCommand::SetVolume(0.4)),
    )
    .await;
    assert!(rt.list_sync_groups_detailed().await.is_empty());
    let list = call(&rt, &epoch, "zones.list", json!({}), 202).await;
    let endpoint = |id: &str| {
        let z = list["zones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|z| z["id"] == id)
            .unwrap();
        json!({"zoneId":id,"revision":z["revision"],"queue":if z["queue"].is_null(){Value::Null}else{json!({"id":z["queue"]["id"],"revision":z["queue"]["revision"],"occurrenceId":z["queue"]["occurrenceId"]})}})
    };
    after_desktop_mutation(&rt,&epoch,"zones.handoff",json!({"source":endpoint(&source),"target":endpoint(&target),"replace":false,"resume":false}),&rt.zones.independent_lane,rt.zone_transport(&target,ZoneTransportCommand::SetVolume(0.3))).await;
    assert_eq!(
        rt.list_zones()
            .await
            .zones
            .iter()
            .find(|z| z.id == target)
            .unwrap()
            .queue_total,
        0
    );
    let list = call(&rt, &epoch, "zones.list", json!({}), 203).await;
    let group = call(&rt, &epoch, "groups.create", creation(&list), 204).await;
    let id = group["id"].as_str().unwrap();
    let groups = call(&rt, &epoch, "groups.list", json!({}), 205).await;
    after_desktop_mutation(
        &rt,
        &epoch,
        "groups.settings.edit",
        json!({"groupId":id,"revision":groups["groups"][0]["revision"],"autoMixMode":"dj"}),
        &rt.zones.group_lane,
        async {
            rt.set_group_automix(id, GroupAutoMixMode::Natural)
                .await
                .map(|_| ())
        },
    )
    .await;
    assert_eq!(
        rt.list_sync_groups_detailed().await[0].automix_mode,
        GroupAutoMixMode::Natural
    );
    let groups = call(&rt, &epoch, "groups.list", json!({}), 206).await;
    after_desktop_mutation(
        &rt,
        &epoch,
        "groups.remove",
        json!({"groupId":id,"revision":groups["groups"][0]["revision"]}),
        &rt.zones.group_lane,
        async {
            rt.set_group_automix(id, GroupAutoMixMode::Off)
                .await
                .map(|_| ())
        },
    )
    .await;
    assert_eq!(rt.list_sync_groups_detailed().await.len(), 1);
    rt.shutdown_async().await.unwrap();
}
