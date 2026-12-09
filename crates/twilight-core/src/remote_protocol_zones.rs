//! Original remote zone targets address native owners and retain their queue occurrence fences.
use super::*;
use crate::hub::hub_zones::{
    GroupAutoMixMode, SyncGroupCreateMember, SyncGroupCreateRequest, ZoneHandoffRequest,
    ZoneTransportCommand,
};
use std::sync::Arc;
use twilight_db::queue;
#[path = "remote_protocol_zone_queue.rs"]
mod queues;
#[cfg(test)]
#[path = "remote_protocol_zones_tests.rs"]
mod tests;
pub(super) const QUERIES: &[&str] = &[
    "zones.state",
    "zones.list",
    "groups.list",
    "zones.queue.page",
    "audio.signalPath",
    "zones.signalPath",
    "groups.signalPath",
];
pub(super) const COMMANDS: &[&str] = &[
    "zones.select",
    "zones.transport",
    "zones.handoff",
    "zones.queue.load",
    "zones.queue.edit",
    "zones.queue.select",
    "groups.create",
    "groups.remove",
    "groups.transport",
    "groups.settings.edit",
    "groups.queueFromQuery",
];
pub(super) fn supports(name: &str) -> bool {
    QUERIES.contains(&name) || COMMANDS.contains(&name)
}
#[derive(Default)]
pub(super) struct State {
    pub lane: Arc<tokio::sync::Mutex<()>>,
    queues: HashMap<String, queues::Binding>,
}
fn same(actual: u64, expected: &Value) -> Result<()> {
    if expected.as_u64() == Some(actual) {
        Ok(())
    } else {
        Err(Failure("STALE_REVISION"))
    }
}
fn action(p: &Value) -> Result<ZoneTransportCommand> {
    Ok(match p["kind"].as_str() {
        Some("play") => ZoneTransportCommand::Play,
        Some("pause") => ZoneTransportCommand::Pause,
        Some("stop") => ZoneTransportCommand::Stop,
        Some("next") => ZoneTransportCommand::Next,
        Some("previous") => ZoneTransportCommand::Previous,
        Some("seek") => {
            ZoneTransportCommand::Seek(p["position"].as_f64().ok_or(Failure("INVALID_REQUEST"))?)
        }
        Some("volume") => ZoneTransportCommand::SetVolume(
            p["volume"].as_f64().ok_or(Failure("INVALID_REQUEST"))? as f32,
        ),
        _ => return Err(Failure("INVALID_REQUEST")),
    })
}
impl TwilightRuntime {
    pub(super) async fn remote_protocol_zones(&self, env: &Envelope) -> Result<Value> {
        let p = &env.payload;
        if self
            .remote_library_read("remote.validate", json!({"name":env.name,"payload":p}))
            .await?
            != true
        {
            return Err(Failure("INVALID_REQUEST"));
        }
        let lane = self.remote_rpc.lock().zones.lane.clone();
        let _serial = lane.lock().await;
        match env.name.as_str() {
            "zones.list" => return self.original_zones().await,
            "groups.list" => return self.original_groups().await,
            "zones.state" => return self.original_zone_state().await,
            "audio.signalPath" | "zones.signalPath" | "groups.signalPath" => {
                let id = if env.name == "audio.signalPath" {
                    "local"
                } else {
                    text(&p["zoneId"], 128)?
                };
                let path = if env.name == "groups.signalPath" {
                    self.group_signal_path(text(&p["groupId"], 128)?, Some(id))
                        .await?
                } else {
                    self.zone_signal_path(id).await?
                };
                let mut facts = path.facts;
                facts["zoneId"] = id.into();
                if facts["transport"]["format"]
                    .as_str()
                    .is_some_and(|f| f.starts_with("dsd-") || f == "dop-int24-le")
                {
                    facts["transport"]["kind"] = "tls-dsd".into();
                }
                let graph = &facts["dsp"];
                let mut public = json!({});
                for key in [
                    "revision",
                    "requestedRevision",
                    "appliedRevision",
                    "applyState",
                    "activeSceneId",
                    "compileState",
                    "totalLatencyFrames",
                    "latencySampleRate",
                    "totalTailFrames",
                ] {
                    public[key] = graph[key].clone();
                }
                public["nodes"] = json!(
                    graph["nodes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|n| {
                            let mut item = json!({});
                            for key in [
                                "id",
                                "type",
                                "enabled",
                                "active",
                                "bypassed",
                                "latencyFrames",
                                "format",
                            ] {
                                item[key] = n[key].clone()
                            }
                            item
                        })
                        .collect::<Vec<_>>()
                );
                public["outputStage"] = if graph["outputStage"].is_null() {
                    Value::Null
                } else {
                    let mut item = json!({});
                    for key in [
                        "actualSampleRate",
                        "effectiveResampler",
                        "resampled",
                        "headroomGainDb",
                        "active",
                    ] {
                        item[key] = graph["outputStage"][key].clone()
                    }
                    item
                };
                facts["dsp"] = public;
                return Ok(facts);
            }
            "zones.queue.page" | "zones.queue.edit" | "zones.queue.select" | "zones.queue.load" => {
                return self.original_zone_queue(env).await;
            }
            "groups.queueFromQuery" => return self.original_group_from_query(p).await,
            "zones.create" => {
                let created = self
                    .create_zone_checked(text(&p["name"], 80)?, None, Some(uint(&p["revision"])?))
                    .await?;
                return Ok(json!({"id":created.zone_id}));
            }
            "zones.remove" => {
                same(self.zones.zone_sessions.read().revision, &p["revision"])?;
                self.remove_zone(text(&p["zoneId"], 128)?).await?;
            }
            "zones.connect" => {
                let id = text(&p["zoneId"], 128)?;
                self.original_target(&json!({"kind":"zone","id":id,"revision":p["revision"]}))?;
                let peer: twilight_bridge::BridgeUri = serde_json::from_value(p["peer"].clone())?;
                self.connect_zone(id, &peer.to_uri_string()).await?;
            }
            "zones.select" => {
                self.select_main_session_output_checked(
                    p["outputId"] == "bridge",
                    Some(uint(&p["revision"])?),
                )
                .await?;
            }
            "zones.transport" => {
                let id = text(&p["zoneId"], 128)?;
                let revision = p["revision"].as_u64();
                let cmd = action(&p["action"])?;
                let runtime = self.weak.upgrade().ok_or(Failure("FAILED"))?;
                let owned = id.to_owned();
                // Native local transport is synchronous and can recurse through provider/native ACKs.
                tokio::task::spawn_blocking(move || {
                    tokio::runtime::Handle::current()
                        .block_on(runtime.zone_transport_checked(&owned, cmd, revision))
                })
                .await
                .map_err(|_| Failure("FAILED"))??;
            }
            "groups.transport" => {
                let id = text(&p["groupId"], 128)?;
                self.group_transport_checked(
                    id,
                    action(&p["action"])?,
                    None,
                    p["revision"].as_u64(),
                )
                .await?;
            }
            "groups.settings.edit" => {
                let id = text(&p["groupId"], 128)?;
                self.set_group_automix_checked(
                    id,
                    GroupAutoMixMode::parse_wire(text(&p["autoMixMode"], 16)?)?,
                    Some(uint(&p["revision"])?),
                )
                .await?;
            }
            "groups.remove" => {
                let id = text(&p["groupId"], 128)?;
                self.dissolve_sync_group_checked(id, Some(uint(&p["revision"])?))
                    .await?;
            }
            "groups.create" => {
                let mut members = vec![];
                for m in p["members"].as_array().ok_or(Failure("INVALID_REQUEST"))? {
                    let id = text(&m["zoneId"], 128)?;
                    members.push(SyncGroupCreateMember {
                        zone_id: id.into(),
                        downstream_delay_ms: m["downstreamDelayMs"]
                            .as_f64()
                            .ok_or(Failure("INVALID_REQUEST"))?,
                    });
                }
                let source = text(&p["source"]["zoneId"], 128)?;
                let check = || -> Result<()> {
                    same(self.zones.zone_sessions.read().revision, &p["revision"])?;
                    for m in p["members"].as_array().unwrap() {
                        self.original_target(
                            &json!({"kind":"zone","id":m["zoneId"],"revision":m["revision"]}),
                        )?;
                    }
                    queues::fence(
                        self.original_target_queue("zone", source)?.as_ref(),
                        &p["source"]["queue"],
                        true,
                    )
                };
                let created = self
                    .create_sync_group_checked(
                        SyncGroupCreateRequest {
                            name: text(&p["name"], 80)?.into(),
                            members,
                            source_zone_id: source.into(),
                        },
                        || check().map_err(|_| CoreError::Conflict("声区队列已变化".into())),
                    )
                    .await?;
                return Ok(json!({"id":created.id}));
            }
            "zones.handoff" => {
                let check = || -> Result<()> {
                    for endpoint in ["source", "target"] {
                        let e = &p[endpoint];
                        let id = text(&e["zoneId"], 128)?;
                        self.original_target(
                            &json!({"kind":"zone","id":id,"revision":e["revision"]}),
                        )?;
                        queues::fence(
                            self.original_target_queue("zone", id)?.as_ref(),
                            &e["queue"],
                            true,
                        )?;
                    }
                    Ok(())
                };
                self.handoff_zone_checked(
                    ZoneHandoffRequest {
                        source_zone_id: text(&p["source"]["zoneId"], 128)?.into(),
                        target_zone_id: text(&p["target"]["zoneId"], 128)?.into(),
                        replace_existing: p["replace"] == true,
                        resume_playback: p["resume"] == true,
                    },
                    || check().map_err(|_| CoreError::Conflict("声区队列已变化".into())),
                )
                .await?;
            }
            _ => return Err(Failure("UNSUPPORTED_CAPABILITY")),
        }
        Ok(Value::Null)
    }
    fn original_target(&self, target: &Value) -> Result<()> {
        let id = text(&target["id"], 128)?;
        let revision = if target["kind"] == "group" {
            self.zones
                .sync_group_runtime
                .read()
                .get(id)
                .ok_or(Failure("NOT_FOUND"))?
                .revision
        } else {
            if self
                .zones
                .list_sync_groups()
                .iter()
                .any(|g| g.members.iter().any(|m| m.zone_id == id))
            {
                return Err(Failure("BUSY"));
            }
            let s = self.zones.zone_sessions.read();
            if id == "local" {
                s.revision
            } else {
                s.zones
                    .iter()
                    .find(|z| z.id == id)
                    .ok_or(Failure("UNKNOWN_ZONE"))?
                    .revision
            }
        };
        same(revision, &target["revision"])
    }
    async fn original_zone_output(&self, id: &str) -> Value {
        if id == "local" {
            let h = self.bridge_host_snapshot().await;
            let guard = self.zones.bridge_host.lock().await;
            let facts = guard.main_sender.as_ref().map(|s| s.facts());
            json!({"supported":h.supported,"hosting":h.hosting,"receiving":h.receiving,"selected":h.main_output_id=="bridge","connected":h.main_output_connected,"peerName":h.paired_peer_name,"error":h.error.map(|_|"输出桥连接失败"),"receiver":facts,"timing":null})
        } else {
            let senders = self.zones.zone_senders.lock().await;
            let s = senders.get(id);
            json!({"supported":true,"hosting":false,"receiving":false,"selected":true,"connected":s.is_some_and(|s|s.is_connected()),"peerName":s.map(|s|s.peer_name()),"error":null,"receiver":s.map(|s|s.facts()),"timing":null})
        }
    }
    async fn original_zone_state(&self) -> Result<Value> {
        let mut v = self.original_zone_output("local").await;
        v["revision"] = self.zones.zone_sessions.read().revision.into();
        v["zoneId"] = "local".into();
        v["selectedOutputId"] = if v["selected"] == true {
            "bridge"
        } else {
            "local"
        }
        .into();
        v["groupId"] = json!(
            self.zones
                .list_sync_groups()
                .iter()
                .find(|g| g.members.iter().any(|m| m.zone_id == "local"))
                .map(|g| g.id.clone())
        );
        v["outputs"] = json!([{"id":"local","name":"此电脑","available":true},{"id":"bridge","name":"输出桥","available":v["connected"]}]);
        Ok(v)
    }
    async fn original_zones(&self) -> Result<Value> {
        let registry = self.list_zones_for_wall().await;
        let main = self.remote_protocol_snapshot_async().await?;
        let mut zones = vec![];
        for z in registry.zones {
            let q = self.original_target_queue("zone", &z.id)?;
            let track = if z.is_local {
                main["track"].clone()
            } else {
                q.as_ref()
                    .and_then(|q| {
                        queue::read_queue_page(self.app.db(), &q.id, z.queue_index.unwrap_or(0), 1)
                            .ok()
                    })
                    .and_then(|p| p.items.into_iter().next())
                    .map(|e| self.remote_protocol_track(&e))
                    .transpose()?
                    .unwrap_or(Value::Null)
            };
            let playback = if z.is_local {
                main["playback"].clone()
            } else {
                json!({"state":if z.playing{"playing"}else{"paused"},"position":z.position_secs,"duration":z.duration_secs,"volume":z.volume,"playbackRate":1,"playMode":"sequential","queueIndex":z.queue_index.map(|i|i as i64).unwrap_or(-1),"queueRevision":q.as_ref().map(|q|q.revision),"upcomingTrack":null})
            };
            zones.push(json!({"id":z.id,"name":z.name,"groupId":z.group_id,"revision":z.revision,"track":track,"playback":playback,"queue":q.as_ref().map(queue_reference),"output":self.original_zone_output(&z.id).await,"error":z.transport_error.map(|_|"声区播放失败，请检查桌面") }));
        }
        Ok(json!({"revision":registry.revision,"limit":registry.limit,"zones":zones,"error":null}))
    }
    async fn original_groups(&self) -> Result<Value> {
        let groups = self.list_sync_groups_for_wall().await;
        let mut out = vec![];
        for g in groups {
            let q = self.original_target_queue("group", &g.id)?;
            let track = q
                .as_ref()
                .and_then(|q| {
                    queue::read_queue_page(self.app.db(), &q.id, g.queue_index.unwrap_or(0), 1).ok()
                })
                .and_then(|p| p.items.into_iter().next())
                .map(|e| self.remote_protocol_track(&e))
                .transpose()?
                .unwrap_or(Value::Null);
            let meta = self.zones.sync_group_runtime.read().get(&g.id).cloned();
            let members = g
                .members
                .iter()
                .map(|m| json!({"zoneId":m.zone_id,"downstreamDelayMs":m.downstream_delay_ms}))
                .collect::<Vec<_>>();
            let coordination = json!({"phase":g.phase,"error":g.error.as_ref().map(|_|"同步播放失败，请检查桌面"),"epoch":meta.as_ref().map_or(0,|m|m.run_id),"audibleAtCoreMs":g.members.iter().filter_map(|m|m.start_at_core_ms).reduce(f64::max),"estimatedSkewMs":g.skew_ms,"observationRangeMs":g.observation_range_ms,"members":g.members.iter().map(|m|json!({"id":m.zone_id,"dspDelayMs":m.dsp_delay_ms.unwrap_or(0.),"downstreamDelayMs":m.downstream_delay_ms,"startAtCoreMs":m.start_at_core_ms})).collect::<Vec<_>>()});
            out.push(json!({"id":g.id,"name":g.name,"members":members,"autoMixMode":g.automix_mode.as_wire(),"autoMixAvailable":g.automix_available,"revision":g.revision,"track":track,"playback":{"state":if g.playing{"playing"}else{"paused"},"position":g.position_secs,"duration":g.current_track.as_ref().map_or(0.,|t|t.duration),"volume":g.volume,"playbackRate":1,"playMode":"sequential","queueIndex":g.queue_index.map(|i|i as i64).unwrap_or(-1),"queueRevision":q.as_ref().map(|q|q.revision),"upcomingTrack":null},"queue":q.as_ref().map(queue_reference),"coordination":coordination,"error":g.error.map(|_|"同步播放失败，请检查桌面")}));
        }
        Ok(json!({"revision":self.zones.zone_sessions.read().revision,"groups":out,"error":null}))
    }
}
