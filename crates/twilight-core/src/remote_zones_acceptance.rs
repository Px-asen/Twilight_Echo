//! Real paired-TLS session operations followed by native owner readback. No playback is started.
use crate::{CoreError,CoreResult,TwilightRuntime,remote_acceptance::Client};
use serde_json::{Value,json};
use std::sync::Arc;
fn require(value:bool,message:&str)->CoreResult<()>{if value{Ok(())}else{Err(CoreError::invalid_arg(message))}}
async fn command(c:&mut Client,name:&str,p:Value)->CoreResult<Value>{let reply=c.raw("command",name,p).await?;require(reply["ok"]==true,&format!("{name}: {}",reply["error"]))?;Ok(reply["value"].clone())}
pub async fn run(rt:&Arc<TwilightRuntime>,c:&mut Client)->CoreResult<Value>{
    let a=rt.create_zone("书房 · 远程验收",None).await?.zone_id;let b=rt.create_zone("客厅 · 远程验收",None).await?.zone_id;
    let catalog=c.query("catalog.query",json!({"kind":"recording","limit":2})).await?;let mut sources=vec![];for row in catalog["items"].as_array().into_iter().flatten(){let rows=c.query("catalog.sources",json!({"entityId":row["id"],"revision":catalog["revision"],"limit":1})).await?;if let Some(id)=rows["items"][0]["id"].as_str(){sources.push(id.to_owned());}}
    require(!sources.is_empty(),"声区验收需要已有曲库来源")?;
    let zones=c.query("zones.list",json!({})).await?;let za=zones["zones"].as_array().unwrap().iter().find(|z|z["id"]==a).unwrap();
    command(c,"zones.queue.load",json!({"target":{"kind":"zone","id":a,"revision":za["revision"]},"queue":null,"selection":{"kind":"catalog","revision":catalog["revision"],"sourceIds":[sources[0],sources.last().unwrap(),sources[0]]},"play":false})).await?;
    let zones=c.query("zones.list",json!({})).await?;let za=zones["zones"].as_array().unwrap().iter().find(|z|z["id"]==a).unwrap();let target=json!({"kind":"zone","id":a,"revision":za["revision"]});let key=json!({"id":za["queue"]["id"],"revision":za["queue"]["revision"]});
    let page=c.query("zones.queue.page",json!({"target":target,"queue":key,"offset":0,"limit":10})).await?;require(page["items"][0]["queueEntryId"]!=page["items"][2]["queueEntryId"],"重复曲目必须保留独立 occurrence")?;
    command(c,"zones.queue.edit",json!({"target":target,"queue":key,"edit":{"kind":"remove","entryIds":[page["items"][0]["queueEntryId"]]}})).await?;
    let stale=c.raw("query","zones.queue.page",json!({"target":target,"queue":key,"offset":0})).await?;require(stale["error"]["code"]=="STALE_REVISION","旧声区队列修订必须失效")?;
    let zones=c.query("zones.list",json!({})).await?;let zs=zones["zones"].as_array().unwrap();let za=zs.iter().find(|z|z["id"]==a).unwrap();let zb=zs.iter().find(|z|z["id"]==b).unwrap();
    let create=json!({"revision":zones["revision"],"name":"双房 · 远程验收","members":[{"zoneId":a,"revision":za["revision"],"downstreamDelayMs":0},{"zoneId":b,"revision":zb["revision"],"downstreamDelayMs":8}],"source":{"zoneId":a,"queue":{"id":za["queue"]["id"],"revision":za["queue"]["revision"],"occurrenceId":za["queue"]["occurrenceId"]}}});
    let created=command(c,"groups.create",create).await?;let group=created["id"].as_str().ok_or_else(||CoreError::invalid_arg("组标识缺失"))?.to_owned();
    let groups=c.query("groups.list",json!({})).await?;let g=groups["groups"].as_array().unwrap().iter().find(|g|g["id"]==group).unwrap();
    command(c,"groups.settings.edit",json!({"groupId":group,"revision":g["revision"],"autoMixMode":"natural"})).await?;
    command(c,"groups.transport",json!({"groupId":group,"revision":null,"action":{"kind":"stop"}})).await?;
    let groups=c.query("groups.list",json!({})).await?;let g=groups["groups"].as_array().unwrap().iter().find(|g|g["id"]==group).unwrap();require(g["autoMixMode"]=="natural"&&g["queue"]["total"]==2,"同步组设置或队列未落到 native owner")?;
    command(c,"groups.remove",json!({"groupId":group,"revision":g["revision"]})).await?;require(rt.list_sync_groups_detailed().await.is_empty(),"解除同步组没有生效")?;
    let zones=c.query("zones.list",json!({})).await?;let zs=zones["zones"].as_array().unwrap();let za=zs.iter().find(|z|z["id"]==a).unwrap();let zb=zs.iter().find(|z|z["id"]==b).unwrap();
    let created=command(c,"groups.create",json!({"revision":zones["revision"],"name":"双房 · 远程验收","members":[{"zoneId":a,"revision":za["revision"],"downstreamDelayMs":0},{"zoneId":b,"revision":zb["revision"],"downstreamDelayMs":8}],"source":{"zoneId":a,"queue":{"id":za["queue"]["id"],"revision":za["queue"]["revision"],"occurrenceId":za["queue"]["occurrenceId"]}}})).await?;
    let groups=c.query("groups.list",json!({})).await?;let native=rt.list_sync_groups_detailed().await;require(native.len()==1&&!native[0].playing&&native[0].queue_total==2,"最终实机截图的同步组状态无效")?;
    Ok(json!({"zones":rt.list_zones().await,"groups":groups,"groupId":created["id"],"duplicateOccurrences":true,"staleRejected":true,"removeConfirmed":true,"paused":true}))
}
