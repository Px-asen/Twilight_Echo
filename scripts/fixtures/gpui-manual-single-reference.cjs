'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict')
exports.create=async({s,tracks,db,snap,window,profile})=>{
  const workshop=new s.WorkshopRepository(require('node:path').join(profile,'workshop'))
  const local={...tracks[0],album:'Unknown',lyrics:'[00:00] Embedded line',lyricsSource:'embedded',custom:'keep'},remote={id:'old:tide',source:'old',title:'Tide',artist:'Nils Mori',album:'Selected memories',duration:183,filePath:'',fileName:'',format:'FLAC',sampleRate:48000,bitDepth:24,cover:null,lyrics:null,size:0,addedAt:1764057600000}
  if(!process.env.TWILIGHT_GPUI_PLAYLIST_SHELF)db.patchTracks([{id:local.id,expectedVersion:db.getTracksByIds([local.id]).versions[local.id],patch:{album:local.album,lyrics:local.lyrics,lyricsSource:local.lyricsSource}}])
  const all=[remote,local],seed=process.env.TWILIGHT_GPUI_PLAYLIST_SHELF?require('./shelf-library.cjs').seed(tracks,profile):['source','target'].map((id,i)=>({id,name:i?'Other references':'Track actions',trackIds:all.map(t=>t.id),trackSnapshots:Object.fromEntries(all.map(t=>[t.id,t])),createdAt:i?'2026-11-23T00:00:00.000Z':'2026-11-24T00:00:00.000Z'}))
  const api=Object.fromEntries(['preferencesPlaylistsLoad','preferencesPlaylistsMigrate','preferencesPlaylistsSave','getTracksByIds','lookupTracksByPaths','getMetadata','queryTracks','queryCollections','syncPlaylistView','patchTracks'].map(n=>[n,async(...a)=>db[n](...a)]))
  const repository=s.createPreferencesPlaylistRepository({legacy:{load:async()=>({version:2,revision:1,savedAt:'2026-11-25T00:00:00Z',data:seed})},database:api,now:()=>1795564800000})
  let next=0,pendingMenu;const trace=[],host={seq:1,playlistRevision:()=>playlists.getRevision()}
  const publish=async()=>{host.seq++;const w=window();if(w&&!w.isDestroyed())await w.webContents.executeJavaScript('window.compactFixture.publish('+JSON.stringify(snap())+')')}
  let versionEntries=null
  const versionSnapshot=()=>versionEntries?.versions.snapshot()??{version:1,tracks:{versions:[],families:[]},albums:{versions:[],families:[]}}
  const versionRevision=()=>versionEntries?.versions.getRevision()??0
  const playlists=new s.CorePlaylistService({runtime:{repository,now:()=>1795564800000,newId:()=>`single-${++next}`,clone:structuredClone,notify(){ /* Original renderer owns notices. */ },identity:s.createLogicalTrackModel(key=>versionSnapshot().tracks.versions.find(version=>version.sources.includes(key))),versions:{ensure(){ /* The shared version service is initialized before renderer queries. */ },revision:versionRevision}},database:api,preferencesTrackStates:async(t)=>db.preferencesTrackStates(t),versions:{getRevision:versionRevision,snapshot:versionSnapshot},changed(){if(window())void publish()}})
  await playlists.initialize()
  const info=process.env.TWILIGHT_GPUI_TRACK_INFO?require('./track-info.cjs').install(db,publish):null
  const files=process.env.TWILIGHT_GPUI_INBOX_FILES?await require('./inbox-files.cjs').install({s,db,publish,profile,tracks}):null
  versionEntries=process.env.TWILIGHT_GPUI_VERSION_ENTRIES?await require('./version-entries.cjs').install({s,db,playlists,publish,profile}):null
  const search=async(query)=>{const isLocal=query.includes('Daybreak'),title=isLocal?'01 · Daybreak':'Tide',artist=isLocal?'Mira Chen':'Nils Mori';return{items:[{id:'fixture:wrong',source:'fixture',title,artist:'Other artist',album:'Wrong edition',duration:183,filePath:'fixture:wrong'},{id:isLocal?'fixture:daybreak':'fixture:tide',source:'fixture',title,artist,album:'Matched album',genre:'Jazz',duration:183,filePath:isLocal?'fixture:daybreak':'fixture:tide',fileName:'',size:0,cover:null,lyrics:'[00:00] Provider line',format:'FLAC',sampleRate:48000,bitDepth:24}]}}
  const metadata=new s.CoreMetadataService({database:api,provider:{searchSongs:search},available:()=>true,policy:()=>({cover:true,lyrics:true,metadata:true}),now:Date.now,newId:()=>`metadata-${++next}`,changed(){ /* Host publishes after the original command completes. */ },libraryChanged(){ /* SQLite queries read the committed row directly. */ },failed:e=>{throw e}})
  const sources=new s.CorePlaylistSourceEdits({resolve:async(inputs)=>inputs.map(i=>i.kind==='provider'?i.track:db.getTracksByIds([i.id]).tracks[0]),search:async(q)=>({items:(await search(q)).items.map(track=>({track}))}),replace:(old,track,revision,signal)=>playlists.replaceTrackReference(old,track,revision,signal)})
  const saved=()=>db.preferencesPlaylistsLoad()
  Object.assign(host,{
    domainSnapshot:()=>({...info?.snapshot(),...versionEntries?.snapshot()}),
    handlesHost:n=>['window.popupContextMenu','window.closeContextMenu','themeWorkshop.list'].includes(n),
    host(n,a){if(n==='themeWorkshop.list')return workshop.list();if(n==='window.closeContextMenu'){pendingMenu?.resolve(null);pendingMenu=null;return true}return new Promise(resolve=>{pendingMenu={request:a[0],resolve};trace.push({command:n,request:a[0]})})},
    handles:n=>files?.handles(n)||versionEntries?.handles(n)||info?.handles(n)||n.startsWith('playlists.')||['metadata.candidates','metadata.apply','metadata.clear'].includes(n),
    async command(n,p){if(files?.handles(n))return files.command(n,p);if(versionEntries?.handles(n))return versionEntries.command(n,p);if(info?.handles(n))return info.command(n,p);let out;const signal=new AbortController().signal;switch(n){
      case 'playlists.edit':out=await playlists.edit(p.revision,p.edit);break;case 'playlists.state':return playlists.state();case 'playlists.catalog':return playlists.catalog(p.offset,p.limit,p.revision);case 'playlists.collection':return playlists.collection(p);case 'playlists.members':return playlists.members(p);case 'playlists.membership':return playlists.membership(p.id,p.revision,p.ids);case 'playlists.view':return playlists.view(p);case 'playlists.favorites':return playlists.favorites(p.revision,p.tracks);
      case 'playlists.rematch':out=await sources.rematch(p.revision,p.input,signal);break;
      case 'metadata.candidates':out=await metadata.find(p.id,p.version,signal);break;
      case 'metadata.apply':out=await metadata.apply(p.token,p.index,signal);break;
      case 'metadata.clear':out=await metadata.clear(p.id,p.version,signal);break;
      default:throw Error('unexpected '+n)
    }trace.push({command:n,payload:p,result:out});await publish();return out},
    async exercise({win,js,wait,sleep,file}){
      win.webContents.debugger.attach('1.3')
      const click=async(selector)=>{const b=await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error(${JSON.stringify(selector)});e.scrollIntoView({block:'nearest'});const b=e.getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`);for(const type of ['mouseMoved','mousePressed','mouseReleased'])await win.webContents.debugger.sendCommand('Input.dispatchMouseEvent',{type,...b,button:type==='mouseMoved'?'none':'left',clickCount:type==='mouseMoved'?0:1});await sleep(400)}
      const label=async(text)=>{await js(`(()=>{const e=[...document.querySelectorAll('button,.nav-item')].find(e=>e.textContent.trim()===${JSON.stringify(text)});if(!e)throw Error('missing label: '+${JSON.stringify(text)});e.setAttribute('data-fixture-target','true')})()`);await click('[data-fixture-target]');await js('document.querySelector("[data-fixture-target]")?.removeAttribute("data-fixture-target")')}
      const shot=async(name)=>{await sleep(300);assert(!win.isVisible()&&!win.isFocused());fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file(name+'.json'),JSON.stringify({text:await js('document.body.innerText'),document:saved(),local:db.getTracksByIds(['a1']),trace,hidden:true},null,2))}
      const context=async(index)=>{await js(`(()=>{const e=document.querySelectorAll('.track-row')[${index}],b=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:b.x+150,clientY:b.y+25,button:2}))})()`);for(let i=0;i<30&&!pendingMenu;i++)await sleep(100);assert(pendingMenu)}
      const pick=async(label)=>{const visit=items=>{for(const x of items){if(x.label===label)return x;if(x.submenu){const r=visit(x.submenu);if(r)return r}}};const item=visit(pendingMenu.request.items);assert(item,'missing menu '+label);pendingMenu.resolve(item.id);pendingMenu=null;await sleep(800)}
      const open=async()=>{await click('.side-menu [aria-label="歌单"]');await wait('document.querySelector(\'[aria-label="打开Track actions"]\')');await click('[aria-label="打开Track actions"]');await wait('document.querySelectorAll(".track-row").length===2')}
      if(process.env.TWILIGHT_GPUI_PLAYLIST_SHELF){await require('./shelf-library.cjs').run({win,js,wait,sleep,file,saved,shot,click});return}
      if(files){
        // Operate the actual navigation controls without triggering a hover-open
        // between the expanded-state check and a mouse press on the group.
        await js(`(()=>{const b=document.querySelector('.menu-btn');if(b.getAttribute('aria-expanded')!=='true')b.click()})()`);
        await js(`(()=>{const b=document.querySelector('.side-menu button[title="音乐库"]');if(b.getAttribute('aria-expanded')!=='true')b.click()})()`);
        await wait(`document.querySelector('.side-menu button[title="音乐库"]').getAttribute('aria-expanded')==='true'`);
        await files.exercise({js,click,label,shot,wait,win,sleep,file});return
      }
      await click('.menu-btn');
      await label('音乐库');await open();await shot('manual-initial');
      if(info){await info.exercise({js,click,label,shot,wait,win,sleep,file});if(versionEntries)await versionEntries.exercise({js,click,label,shot,wait,win,sleep,file});return}
      await context(0);await shot('single-online-menu');await pick('重新匹配音源');assert(saved().data.filter(p=>['source','target'].includes(p.id)).every(p=>p.trackIds[0]==='fixture:tide'));await shot('single-rematched');
      await click('.track-row .track-title');await wait('document.querySelector(".track-info-dialog")');await shot('single-online-info');await click('[aria-label="关闭歌曲信息"]');
      await context(0);await pick('查看专辑');await shot('single-online-album');assert((await js('document.body.innerText')).includes('此歌曲已不在曲库中'));
      await context(0);await pick('查看歌手');await shot('single-online-artist');await open();
      await context(1);await shot('single-local-menu');await pick('重新匹配流媒体元数据');const before=db.getTracksByIds(['a1']).tracks[0];assert.equal(before.metadataMatch.trackId,'fixture:daybreak');assert.equal(before.lyrics,'[00:00] Embedded line');assert.equal(before.album,'Matched album');await shot('single-metadata-matched');
      await context(1);await shot('single-metadata-clear-menu');
      // Original projectCoreTrack omits metadataMatch, so the renderer cannot expose this
      // conditional command. Preserve that observation and exercise the real Core contract.
      const clearMenuAvailable=pendingMenu.request.items.some(x=>x.label==='取消流媒体匹配');
      if(clearMenuAvailable)await pick('取消流媒体匹配');else{pendingMenu.resolve(null);pendingMenu=null;await host.command('metadata.clear',{id:'a1',version:db.getTracksByIds(['a1']).versions.a1});await sleep(500)}
      const after=db.getTracksByIds(['a1']).tracks[0];assert.equal(after.metadataMatch,null);assert.equal(after.album,before.album);assert.equal(after.lyrics,before.lyrics);await shot('single-metadata-cleared');
      await js('document.querySelectorAll(".track-row")[1].querySelector(".track-title").setAttribute("data-fixture-local-title","true")');await click('[data-fixture-local-title]');await wait('document.querySelector(".track-info-dialog")?.innerText.includes("Daybreak")');await shot('single-local-info');await click('[aria-label="关闭歌曲信息"]');
      await js('document.querySelector(".track-row").focus()');for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2});await sleep(400);await shot('single-local-selection');await label('取消');
      await context(0);await pick('定制此区域外观');await shot('single-library-appearance');
      fs.writeFileSync(file('result.json'),JSON.stringify({hidden:true,productionSourceMatching:true,productionMetadataService:true,clearMenuAvailable,clearViaCore:!clearMenuAvailable,metadataBefore:before,metadataAfterClear:after,document:saved(),trace},null,2));await metadata.shutdown()
    }
  });return host
}
