'use strict'
const path=require('node:path'),fs=require('node:fs'),assert=require('node:assert/strict'),{execFile}=require('node:child_process'),{promisify}=require('node:util')
const {receiver,listen}=require('./gpui-cast-loopback.cjs')
exports.create=async({s,tracks,playback,queue,snap,profile})=>{
 const rc=await receiver(profile),dev={id:'uuid:qa-cast',usn:'uuid:qa-cast',protocol:'dlna',friendlyName:'Studio Renderer',manufacturer:'Twilight QA',modelName:'Loopback',avTransportUrl:rc.endpoint}
 const src=path.join(profile,'disc.wav'),wave=Buffer.alloc(44+44100*3*6);wave.write('RIFF');wave.writeUInt32LE(wave.length-8,4);wave.write('WAVEfmt ',8);wave.writeUInt32LE(16,16);wave.writeUInt16LE(1,20);wave.writeUInt16LE(2,22);wave.writeUInt32LE(44100,24);wave.writeUInt32LE(264600,28);wave.writeUInt16LE(6,32);wave.writeUInt16LE(24,34);wave.write('data',36);wave.writeUInt32LE(wave.length-44,40);fs.writeFileSync(src,wave)
 const track=tracks[0];Object.assign(track,{duration:1.7,filePath:src,cueRange:{startSeconds:1,endSeconds:2.5,virtualPregapSeconds:0.2,pregapSeconds:0.2,sourcePregapSeconds:0.1}})
 const wire=JSON.parse(fs.readFileSync(process.env.TWILIGHT_GPUI_SIGNAL_WIRE));Object.assign(playback,wire.playback,{state:'paused',duration:1.7,durationSeconds:1.7})
 const tokens=new Map();const http=await listen((req,res)=>{const f=tokens.get(req.url.split('/').pop());if(!f){res.writeHead(404);res.end();return}const bytes=fs.readFileSync(f),m=/^bytes=(\d+)-(\d+)$/.exec(req.headers.range||'');if(m){res.writeHead(206,{'Content-Range':`bytes ${m[1]}-${m[2]}/${bytes.length}`});res.end(bytes.subarray(+m[1],+m[2]+1))}else res.end(bytes)})
 const media={getStatus:()=>({running:true}),isMediaOnly:()=>false,getMediaGrants:()=>({revoke:k=>tokens.delete(k)}),issueMediaUrl:f=>{const k=require('node:crypto').randomUUID();tokens.set(k,f);return `http://127.0.0.1:${http.address().port}/media/${k}`}}
 const backend=s.createCastBackend({arm:async()=>undefined,disarm:async()=>undefined},async()=>[dev])
 // Keep discovery inside the fixture; real wire commands still use the original DLNA backend.
 backend.discover=async()=>[dev]
 const segments=s.createCastPcmSegments({root:path.join(profile,'cast-media'),render:async(input,r)=>{const code='require(process.argv[1]).RenderPcmSegment(process.argv[2],process.argv[3],+process.argv[4],+process.argv[5],+process.argv[6])';await promisify(execFile)(process.env.TWILIGHT_GPUI_CAST_NODE,['-e',code,process.env.TWILIGHT_GPUI_CAST_ADDON,input,r.outputPath,String(r.startSeconds),String(r.endSeconds),String(r.virtualPregapSeconds)],{windowsHide:true})}})
 let seq=1,publish
 const cast=new s.CoreCastService({backend,media,segments,resources:new s.SourceResources(),authorizeFile:async f=>{assert.equal(f,src);return f},changed:()=>undefined,observe:()=>undefined,failed:()=>undefined,schedule:()=>()=>undefined})
 const commands={'playback.diagnostics':()=>wire.playback.outputInfo,'audio.output':()=>({revision:1,config:wire.outputConfig,devices:[],capabilities:{}}),'bookmarks.state':()=>({revision:0,total:0,available:true,longTrackResumeSeconds:1200}),'bookmarks.page':()=>({revision:0,total:0,offset:0,items:[]}),
 'cast.devices':q=>cast.page(q.offset,q.limit),'cast.discover':()=>cast.discover(),'cast.start':async q=>{assert.equal(q.queue.occurrenceId,queue.occurrenceId);await cast.select(q.deviceId,q.revision);return cast.load(src,track,0.125,true,new AbortController().signal)},'cast.end':()=>cast.end()}
 return {handles:n=>n in commands,command:async(n,q)=>{try{return await commands[n](q)}finally{if(['cast.discover','cast.start','cast.end'].includes(n))await publish()}},snapshot:()=>({sequence:seq,cast:cast.state()}),async exercise({win,js,wait,sleep,file}){
  publish=async()=>{seq++;await js('compactFixture.publish('+JSON.stringify(snap())+')')};
  const click=sel=>js(`document.querySelector(${JSON.stringify(sel)}).click()`)
  const shot=async name=>{await js("document.querySelector('.deck-cast-item')?.scrollIntoView({block:'center'})");await sleep(275);assert(!win.isVisible()&&!win.isFocused());fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(name+'.json'),JSON.stringify({cast:cast.state(),text:await js("document.querySelector('.deck-cast-item')?.closest('section')?.innerText"),hidden:true},null,2))}
  try{await click('.hifi-toggle-button');await wait('[...document.querySelectorAll(".deck-rail-btn")].some(b=>b.textContent.trim()==="工具")');await js('[...document.querySelectorAll(".deck-rail-btn")].find(b=>b.textContent.trim()==="工具").click()');await wait('!!document.querySelector(\'[title="刷新设备列表"]\')');await click('[title="刷新设备列表"]');await wait('!!document.querySelector(".deck-cast-item")');await shot('cast-device');
    await click('.deck-cast-item');await wait('!!document.querySelector(\'[title="停止投送"]\')');await shot('cast-ready');assert.equal(rc.state().frames,74970)
    fs.writeFileSync(path.join(profile,'fail-stop'),'1');await click('[title="停止投送"]');await wait('document.querySelector(".deck-cast-item")?.closest("section")?.innerText.includes("500")');await shot('cast-stop-failed');assert.equal((await fetch(rc.state().url,{headers:{Range:'bytes=0-3'}})).status,206)
    await click('[title="停止投送"]');await wait('!document.querySelector(\'[title="停止投送"]\')');await shot('cast-stopped');assert.equal((await fetch(rc.state().url)).status,404);fs.writeFileSync(file('cast-receipt.json'),JSON.stringify(rc.state(),null,2))
  }finally{await cast.shutdown();await rc.close();http.closeAllConnections();await new Promise(ok=>http.close(ok))}
 }}
}
