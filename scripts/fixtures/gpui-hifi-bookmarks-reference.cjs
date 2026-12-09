'use strict'
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path')
exports.create=async ({s,tracks,playback,queue,snap,profile,settings,settingsSnapshot})=>{
  const store=path.join(profile,'bookmarks.json')
  const read=()=>fs.existsSync(store)?JSON.parse(fs.readFileSync(store,'utf8')):null
  const service=new s.CoreBookmarksService({now:Date.now,newId:require('node:crypto').randomUUID,changed:()=>undefined,failed(e){throw e},
    repository:{load:async()=>read(),save:async(data,revision)=>{
      assert.equal(read()?.revision??0,revision)
      const next={version:1,revision:revision+1,savedAt:new Date().toISOString(),data}
      fs.writeFileSync(store,JSON.stringify(next));return next
    }}})
  await service.initialize()
  let track=tracks[0]
  // The original player formats both source and decoded/output telemetry even in
  // the Tools tab. Supply the complete isolated Bridge receipt, not a partial mock.
  const wire=JSON.parse(fs.readFileSync(process.env.TWILIGHT_GPUI_SIGNAL_WIRE,'utf8'))
  Object.assign(playback,wire.playback,{state:'paused',duration:track.duration,durationSeconds:track.duration})
  let sequence=1,ab={revision:1,occurrenceId:queue.occurrenceId,a:null,b:null,mode:'off',error:null}
  const observe=(pos,state='paused')=>{
    playback.state=state
    playback.position=playback.positionSec=playback.positionSeconds=pos
    service.observe({...track,queueEntryId:queue.occurrenceId},{state,position:pos})
  }
  observe(0)
  let publish
  const commands={
    'playback.diagnostics':()=>wire.playback.outputInfo,
    'audio.output':()=>({revision:1,config:wire.outputConfig,devices:[],capabilities:{}}),
    'bookmarks.state':()=>service.state(),'bookmarks.page':q=>service.page(q),
    'bookmarks.edit':async q=>{const v=await service.edit(q);await publish();return v},
    'bookmarks.seek':async q=>{const pos=service.position(q.id,q.revision,q.current);observe(pos);await publish();return pos},
  }
  return {handles:n=>Object.hasOwn(commands,n),command:(n,p)=>commands[n](p),
    snapshot:()=>({sequence,abLoop:ab,bookmarksRevision:service.getRevision()}),
    async exercise({win,js,wait,sleep,file}){
      publish=async()=>{sequence++;await js('compactFixture.publish('+JSON.stringify(snap())+')')}
      const shot=async(name,selector)=>{
        await js('document.querySelector('+JSON.stringify(selector)+').scrollIntoView({block:"center",behavior:"instant"})')
        await sleep(250);assert(!win.isVisible()&&!win.isFocused())
        fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage(undefined,{stayHidden:true})).toPNG())
      }
      await js('document.querySelector(".hifi-toggle-button").click()')
      await wait('[...document.querySelectorAll(".deck-rail-btn")].some(b=>b.textContent.trim()==="工具")')
      await js('[...document.querySelectorAll(".deck-rail-btn")].find(b=>b.textContent.trim()==="工具").click()')
      const add='button[title="在当前时间添加书签"]'
      await wait('document.querySelector('+JSON.stringify(add)+')')
      // The interval is a host snapshot for visual comparison. Bookmark operations below
      // use the original Core service, including its occurrence and revision validation.
      ab={...ab,revision:2,a:20,b:40,mode:'native'};observe(40);await publish()
      await wait('document.querySelector(\'button[title="清除 A-B 循环（右键也可清除）"]\')')
      await shot('range','button[title="清除 A-B 循环"]')
      ab={...ab,revision:3,a:null,b:null,mode:'off'};observe(24);await publish()
      await js('document.querySelector('+JSON.stringify(add)+').click()')
      await wait('document.querySelector(".deck-bookmark-jump")')
      assert.equal(read().data.bookmarks[0].positionSeconds,24)
      await shot('bookmark','.deck-bookmark-jump')
      const first=queue.occurrenceId;queue.occurrenceId='occ-second-copy';queue.revision++
      ab={...ab,revision:4,occurrenceId:queue.occurrenceId};observe(0);await publish()
      await wait('document.querySelector(".deck-bookmark-jump")')
      await js('document.querySelector(".deck-bookmark-jump").click()')
      for(let i=0;i<30&&playback.position!==24;i++)await sleep(100)
      assert.equal(playback.position,24)
      await shot('jump-current-occurrence','.deck-bookmark-jump')
      fs.writeFileSync(file('bookmark-workflow.json'),JSON.stringify({first,second:queue.occurrenceId,rangePresentation:[20,40],
        bookmarks:read().data.bookmarks,jumpSeconds:playback.position,source:'original Vue and CoreBookmarksService; A–B uses a supplied host snapshot'},null,2))
      if(process.env.TWILIGHT_GPUI_BOOKMARK_IDENTITIES){
        const whole=track, keys=[];
        for(const [i,start,pos] of [[1,0,8],[2,12.25,16],[1,0,8]]){
          track={...whole,cueRange:{startSeconds:start,endSeconds:start+60},duration:60};queue.occurrenceId='identity-'+keys.length;queue.revision++;
          ab={...ab,revision:ab.revision+1,occurrenceId:queue.occurrenceId};observe(pos);await publish();
          if(keys.length<2){
            await wait('!document.querySelector(".deck-bookmark-jump")');await js('document.querySelector('+JSON.stringify(add)+').click()');
          }
          await wait('document.querySelector(".deck-bookmark-jump")');
          const b=read().data.bookmarks.find(b=>b.trackKey.endsWith('#cue:'+start));assert(b && b.positionSeconds===pos);
          await shot('identity-cue-'+(keys.length===2?'return':i),'.deck-bookmark-jump');keys.push(b.trackKey);
        }
        assert.deepEqual([keys[0]===keys[2],keys[0]!==keys[1]],[true,true]);
        fs.writeFileSync(file('identity-workflow.json'),JSON.stringify({keys,positions:[8,16,8],hidden:!win.isVisible()&&!win.isFocused()},null,2));
        track=whole;
      }
      if(process.env.TWILIGHT_GPUI_LONG_RESUME){
        await js('document.querySelector(".hifi-toggle-button").click()')
        track=tracks[1]; track.duration=1260; queue.index=1; queue.occurrenceId='long-first';queue.revision++
        playback.duration=playback.durationSeconds=1260
        observe(0);const initial=service.getRevision();observe(185,'playing');await service.flush();assert.equal(service.getRevision(),initial)
        observe(185);await service.flush();assert.equal(read().data.bookmarks.find(b=>b.kind==='resume').positionSeconds,185)
        const bannerAfterAction={}, layout={}
        for(const [name,accept] of [['resume-dismiss',false],['resume-accept',true]]){
          queue.occurrenceId=name;queue.revision++;observe(0);await publish();await wait('document.querySelector(".resume-offer__action")')
          observe(8);await publish();assert.equal(service.state().resumeOffer.positionSeconds,185)
          const mode=async value=>{Object.assign(settings.playerBar,{mode:value,modeSource:'user',visibility:'visible'});await js('compactFixture.settings('+JSON.stringify(settingsSnapshot())+')');await wait('document.querySelector("[data-te-playbar-mode='+value+']")')}
          if(!accept){await mode('mini');assert(!await js('!!document.querySelector(".resume-offer")'));await mode('compact');await wait('document.querySelector(".resume-offer__dismiss")')}
          else await mode('standard')
          await shot(name,'.resume-offer')
          layout[name]=await js(`(()=>{const rect=e=>{const r=e.getBoundingClientRect();return [r.left,r.top,r.width,r.height]};return {play:rect(document.querySelector('.player-bar button[aria-label="播放"],.player-bar button[aria-label="暂停"]')),resume:rect(document.querySelector('.resume-offer__action'))}})()`)
          const {play,resume}=layout[name];assert(accept? resume[1]>=play[1]+play[3]-1:resume[0]>play[0]+play[2] && Math.abs(resume[1]+resume[3]/2-play[1]-play[3]/2)<4,JSON.stringify(layout[name]))
          await js('document.querySelector(".resume-offer__'+(accept?'action':'dismiss')+'").click()')
          for(let i=0;i<40&&service.state().resumeOffer;i++)await sleep(50)
          assert.equal(service.state().resumeOffer,null);assert.equal(playback.position,accept?185:8)
          await publish();await sleep(250);bannerAfterAction[name]=await js('document.querySelector(".resume-offer")?.textContent?.trim()??null');await shot(name+'-result','.player-bar')
          if(!accept){observe(0);assert.equal(service.state().resumeOffer,null)}
        }
        fs.writeFileSync(file('long-resume.json'),JSON.stringify({duration:1260,savedOnPause:185,progressTicksDoNotWrite:true,dismissDidNotSeek:true,rewindDidNotRearm:true,acceptedOnThirdOccurrence:true,acceptedAfterFiveSeconds:true,bannerAfterAction,layout,source:'original PlayerBar + CoreBookmarksService; supplied transport observations'},null,2))
      }
      await service.shutdown()
    }}
}
