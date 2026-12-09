'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.install=(db,publish)=>{
  while(db.catalogStatus().localPending)db.catalogAdvance()
  const recording=db.catalogQuery({kind:'recording',context:{type:'track',provider:'local',id:'a1'}}).items[0]
  assert(recording,'local recording index missing')
  const seed=require('./track-info-data.json'),ref=seed.reference,at=1795564800000
  db.sql.prepare('INSERT INTO metadata_entities(id,provider,kind,external_id,name) VALUES(?,?,?,?,?)').run(seed.target,ref.provider,ref.kind,ref.value,'01 · Daybreak')
  db.sql.prepare('INSERT INTO metadata_identity_refs(provider,kind,id_type,value,target_id) VALUES(?,?,?,?,?)').run(ref.provider,ref.kind,ref.idType,ref.value,seed.target)
  db.sql.prepare("INSERT INTO metadata_identity_links(id,entity_id,kind,revision,target_id,state) VALUES(?,?,?,1,?,'confirmed') ON CONFLICT(entity_id,kind) DO UPDATE SET revision=1,target_id=excluded.target_id,state='confirmed'").run('track-info-link',recording.id,'recording',seed.target)
  db.sql.prepare('INSERT INTO metadata_credit_sets(target_id,provider,revision,truncated) VALUES(?,?,1,0)').run(seed.target,'musicbrainz')
  seed.credits.forEach((credit,i)=>db.sql.prepare('INSERT INTO metadata_credits(target_id,provider,position,payload) VALUES(?,?,?,?)').run(seed.target,'musicbrainz',i,JSON.stringify(credit)))
  const methods={
    'catalog.query':q=>db.catalogQuery(q),'catalog.sources':q=>db.catalogSources(q),
    'ratings.targets':q=>db.ratingsTargets(q),'ratings.detail':q=>db.ratingsDetail(q.entityId),'ratings.history':q=>db.ratingsHistory(q),'ratings.set':q=>db.ratingsSet(q,at),
    'preferences.detail':q=>db.preferencesDetail(q.entityId),'preferences.set':q=>db.preferencesSet(q,at),'preferences.history':q=>db.preferencesHistory(q),
    'tags.entity':q=>db.tagsEntity(q),'tags.list':q=>db.tagsList(q),'tags.create':q=>db.tagsCreate(q,at),'tags.member.set':q=>db.tagsMemberSet(q,at),
    'metadata.entity.detail':q=>db.metadataDetail(q.entityId,q.language,{sourceProvider:q.sourceProvider}),'metadata.entity.credits':q=>db.metadataCredits(q),
    'identification.detail':q=>db.identificationDetail(q.entityId),'identification.candidates':q=>db.identificationCandidates(q),'identification.history':q=>db.identificationHistory(q)
  }
  Object.assign(methods,{'exploration.detail':q=>db.explorationDetail(q),'exploration.lookup':q=>db.explorationLookup(q),'exploration.query':q=>db.explorationQuery(q),'exploration.relations':q=>db.explorationRelations(q),'exploration.participation':q=>db.explorationParticipation(q)})
  return {snapshot:()=>({ratingsRevision:db.getRatingsRevision(),preferencesRevision:db.getPreferencesRevision()}),handles:n=>n in methods,command:async(n,q)=>{const out=methods[n](q);if(['ratings.set','preferences.set'].includes(n))await publish();return out},async exercise({js,click,label,shot:capture,wait,win,sleep,file}){
    const shot=async(name)=>{await capture(name);const measured=await js(`Object.fromEntries(['.track-info-dialog','.track-info-hero','.track-info-title-row','.track-info-tabs','.personal-ratings','.star-interactive-row','.track-credits','.identity-review'].map(selector=>{const e=document.querySelector(selector);if(!e)return[selector,null];const r=e.getBoundingClientRect(),s=getComputedStyle(e);return[selector,{x:r.x,y:r.y,width:r.width,height:r.height,font:s.font,fontFamily:s.fontFamily,lineHeight:s.lineHeight,padding:s.padding,margin:s.margin,scrollTop:e.scrollTop}]}))`);fs.writeFileSync(file(name+'-geometry.json'),JSON.stringify(measured,null,2))}
    const local=async(expected='Nils Mori')=>{await js('document.querySelectorAll(".track-row")[1].querySelector(".track-title").setAttribute("data-fixture-info","true")');await click('[data-fixture-info]');await wait(`document.querySelector(".track-info-dialog")?.innerText.includes(${JSON.stringify(expected)})`)}
    await local();await shot('info-local-all');
    await label('评分 · 偏好 · 标签');await shot('info-local-rating');
    await js('document.querySelector(".star-interactive-row").focus()');for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'End',code:'End',windowsVirtualKeyCode:35});await sleep(200);await shot('info-rating-draft');
    await label('保存评分');assert.equal(db.ratingsDetail(recording.id).value.steps,10);await shot('info-rating-saved');await label('重新读取评分');await label('查看评分历史');await wait('document.querySelector(".rating-history")');await js('document.querySelector(".track-info-dialog").scrollTop=10000');await shot('info-rating-history');
    await label('参与人员 · 探索 · 身份');await shot('info-local-credits');await click('.track-credits > header button');await wait('document.querySelector(".track-credits")?.innerText.includes("Nils Mori")');await shot('info-credits-refreshed');
    await label('读取最新身份');await label('查看关联历史');await wait('document.querySelector(".identity-review")?.innerText.includes("暂无已保存的关联历史")');await js('document.querySelector(".track-info-dialog").scrollTop=10000');await shot('info-identity-history');
    const savedRating=db.ratingsDetail(recording.id)
    db.sql.prepare('DELETE FROM metadata_credits WHERE target_id=?').run(seed.target);await click('.track-credits > header button');await wait('document.querySelector(".track-credits")?.innerText.includes("暂无已保存的人员信息")');await shot('info-credits-empty');
    seed.credits.forEach((credit,i)=>db.sql.prepare('INSERT INTO metadata_credits(target_id,provider,position,payload) VALUES(?,?,?,?)').run(seed.target,'musicbrainz',i,JSON.stringify(credit)));await click('.track-credits > header button');await wait('document.querySelector(".track-credits")?.innerText.includes("Nils Mori")');await click('.credit-person button');await wait('document.querySelector(".track-credits")?.innerText.includes("尚无已缓存的关系资料")');await js(`document.querySelector('[aria-label="参与人物与作品探索"]').scrollIntoView({block:"end"})`);await shot('info-credit-exploration');await label('收起探索');
    await click('[aria-label="关闭歌曲信息"]');await wait('!document.querySelector(".track-info-dialog")');
    db.sql.prepare("UPDATE metadata_identity_links SET state='unresolved',target_id=NULL,revision=revision+1 WHERE entity_id=?").run(recording.id)
    await local('尚未确认录音身份');await shot('info-local-unconfirmed');
    await click('[aria-label="关闭歌曲信息"]');await click('.track-row .track-title');await wait('document.querySelector(".track-info-dialog")?.innerText.includes("录音资料引用")');await shot('info-online-empty');
    for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'Escape',code:'Escape',windowsVirtualKeyCode:27});await wait('!document.querySelector(".track-info-dialog")');
    fs.writeFileSync(file('track-info-result.json'),JSON.stringify({hidden:true,realCatalog:true,savedRating,realRating:db.ratingsDetail(recording.id),credits:seed.credits,keyboardDraftSaved:true,recording:recording.id},null,2));await publish()
  }}
}
