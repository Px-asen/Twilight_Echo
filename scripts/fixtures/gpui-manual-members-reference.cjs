'use strict'
const fs=require('node:fs'),assert=require('node:assert/strict'),path=require('node:path')
exports.create=async({s,tracks,db,snap,window,profile})=>{
  if(process.env.TWILIGHT_GPUI_MANUAL_SINGLE)return require('./manual-single.cjs').create({s,tracks,db,snap,window,profile})
  const trace=[], all=Array.from({length:408},(_,i)=>({id:'mock:'+i,title:`${String(i+1).padStart(3,'0')} · Tide`,artist:i===1?'Mira Chen':'Nils Mori',album:'Selected memories',duration:123,source:'mock',filePath:'',fileName:'',format:'flac',sampleRate:48000,bitDepth:24,cover:null,lyrics:null,size:0,addedAt:1764057600000+i}))
  all[2].title=all[1].title
  const seed=[{id:'source',name:'Manual selection',trackIds:all.map(t=>t.id),trackSnapshots:Object.fromEntries(all.map(t=>[t.id,t])),createdAt:'2026-11-25'},
    {id:'target',name:'Target playlist',trackIds:[],createdAt:'2026-11-25'},
    {id:'imported',name:'Imported target',trackIds:[],createdAt:'2026-11-25',imported:{version:1,generation:'initial',membershipRevision:0,importedAt:'2026-11-25',source:{kind:'platform',platform:'mock',playlistId:'fixture',label:'Mock'},complete:true,entries:[]}}]
  let id=0,failCreate=false,pendingMenu=null
  const api=Object.fromEntries(['preferencesPlaylistsLoad','preferencesPlaylistsMigrate','preferencesPlaylistsSave','getTracksByIds','lookupTracksByPaths','getMetadata','queryTracks','queryCollections','syncPlaylistView'].map(n=>[n,async(...a)=>db[n](...a)]))
  const repository=s.createPreferencesPlaylistRepository({legacy:{load:async()=>({version:2,revision:1,savedAt:'2026-11-25T00:00:00Z',data:structuredClone(seed)})},database:api,now:()=>1795564800000})
  const host={seq:1,playlistRevision:()=>playlists.getRevision()}
  const publish=async()=>{host.seq++;const w=window();if(w&&!w.isDestroyed())await w.webContents.executeJavaScript('window.compactFixture.publish('+JSON.stringify(snap())+')')}
  const playlists=new s.CorePlaylistService({runtime:{repository:{load:repository.load,save:async(next,revision)=>{if(failCreate&&next.some(p=>p.name==='Recovered selection'||p.name==='Collected selection')){throw Error('创建失败，请重试')}return repository.save(next,revision)}},now:()=>1795564800000,newId:()=>`created-${++id}`,clone:structuredClone,notify(){ /* Original renderer owns toast display. */ },identity:s.createLogicalTrackModel(()=>undefined),versions:{ensure(){ /* No version overrides in this fixture. */ },revision:()=>0}},database:api,preferencesTrackStates:async(t)=>db.preferencesTrackStates(t),versions:{getRevision:()=>0,snapshot:()=>({version:1,tracks:{versions:[],families:[]},albums:{versions:[],families:[]}})},changed(){ if(window()) void publish() }})
  await playlists.initialize()
  const submissions=new s.CorePlaylistSubmission({playlists,resolve:async(inputs)=>inputs.map(i=>{const id=i.kind==='provider'?i.track.id:i.id;const t=[...all,...tracks].find(t=>t.id===id);assert(t,'unknown source '+id);return t}),newId:()=>`submission-${++id}`,schedule:(fn,ms)=>{const h=setTimeout(fn,ms);return()=>clearTimeout(h)}})
  const saved=()=>db.preferencesPlaylistsLoad()
  const states=(database=db)=>[0,200,400].flatMap(i=>database.preferencesTrackStates(all.slice(i,i+200)))
  const historyFixture=process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE ? require('./history-disclosure.cjs') : null
  Object.assign(host,{
    handlesHost:n=>historyFixture?.ports.has(n)||['window.popupContextMenu','window.closeContextMenu'].includes(n),
    host(n,a){if(historyFixture?.ports.has(n))return historyFixture.ports.get(n)();if(n==='window.closeContextMenu'){pendingMenu?.resolve(null);pendingMenu=null;return true}return new Promise(resolve=>{pendingMenu={request:a[0],resolve};trace.push({command:n,request:a[0]})})},
    handles:n=>historyFixture?.queries.has(n)||n.startsWith('playlists.')||n.startsWith('library.selection.'),
    async command(n,p){
      if(historyFixture?.queries.has(n))return historyFixture.queries.get(n)()
      let result
      switch(n){
        case 'library.selection.open':return db.createTrackSelection(p)
        case 'library.selection.page':{const result=db.readTrackSelection(p.id,p.cursor,p.projection);return {...result,tracks:result.tracks?.map(t=>s.projectCoreTrack(t))}}
        case 'library.selection.close':db.closeTrackSelection(p.id);while(db.needsQueryMaintenance)db.maintainQueryState();return true
        case 'playlists.state':return playlists.state()
        case 'playlists.catalog':return playlists.catalog(p.offset,p.limit,p.revision)
        case 'playlists.collection':return playlists.collection(p)
        case 'playlists.members':return playlists.members(p)
        case 'playlists.membership':return playlists.membership(p.id,p.revision,p.ids)
        case 'playlists.favorites':return playlists.favorites(p.revision,p.tracks)
        case 'playlists.view':return playlists.view(p)
        case 'playlists.edit':result=await playlists.edit(p.revision,p.edit);break
        case 'playlists.submit':result=await submissions.submit('manual-fixture',p);break
        default:throw Error('unexpected '+n)
      }
      trace.push({command:n,payload:p,result,document:saved()});await publish();return result
    },
    async exercise({win,js,wait,sleep,file}){
      win.webContents.on('console-message',(_event,...args)=>console.error('manual renderer',...args))
      win.webContents.debugger.attach('1.3')
      const click=async(selector,button='left',modifiers=0)=>{const b=await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error(${JSON.stringify(selector)});e.scrollIntoView({block:'nearest'});const b=e.getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`);for(const type of ['mouseMoved','mousePressed','mouseReleased'])await win.webContents.debugger.sendCommand('Input.dispatchMouseEvent',{type,...b,button:type==='mouseMoved'?'none':button,clickCount:type==='mouseMoved'?0:1,modifiers});await sleep(300)}
      const label=async(text,selector='button')=>{await js(`(()=>{const e=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.textContent.trim()===${JSON.stringify(text)});if(!e)throw Error('missing '+${JSON.stringify(text)});e.setAttribute('data-fixture-target','true')})()`);await click('[data-fixture-target]');await js('document.querySelector("[data-fixture-target]")?.removeAttribute("data-fixture-target")')}
      const shot=async(name)=>{await sleep(300);assert(!win.isVisible()&&!win.isFocused());const ui=await js(`(()=>{const styles={};for(const selector of ['.playlist-detail-header','.selection-toolbar','.selection-actions','.selection-btn','.context-menu','.submenu','.track-table','.track-row','.dialog-content','.modal-content'])styles[selector]=[...document.querySelectorAll(selector)].map(e=>{const s=getComputedStyle(e);return{text:e.innerText,bounds:e.getBoundingClientRect().toJSON(),padding:s.padding,gap:s.gap,font:s.font}});return{text:document.body.innerText,styles,diagnostics:window.shellDiagnostics()}})()`);fs.writeFileSync(file(name+'.json'),JSON.stringify({...ui,document:saved(),trace,hidden:true},null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())}
      const context=async()=>{await js(`(()=>{const e=document.querySelector('.track-row'),b=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,cancelable:true,clientX:b.x+150,clientY:b.y+25,button:2}))})()`);for(let i=0;i<30&&!pendingMenu;i++)await sleep(100);assert(pendingMenu,'context request missing')}
      const pick=async(label)=>{const visit=items=>{for(const x of items){if(x.label===label)return x;if(x.submenu){const y=visit(x.submenu);if(y)return y}}};const chosen=visit(pendingMenu.request.items);assert(chosen,'missing menu '+label);pendingMenu.resolve(chosen.id);pendingMenu=null;await sleep(600)}
      await shot('manual-boot')
      await click('.menu-btn')
      await label('音乐库','button, .nav-item')
      await shot('manual-library')
      await click('.side-menu [aria-label="歌单"]')
      await wait(`document.querySelector(${JSON.stringify('[aria-label="打开Manual selection"]')})`)
      await click('[aria-label="打开Manual selection"]')
      await wait('document.querySelectorAll(".track-row").length>3')
      await shot('manual-initial')
      if(process.env.TWILIGHT_GPUI_HISTORY_DISCLOSURE){await require('./history-disclosure.cjs').exercise({win,js,wait,sleep,file});return}
      if(process.env.TWILIGHT_GPUI_NOTICE_MOTION){await require('./notice-motion.cjs').exercise({win,js,sleep,file});return}
      if(process.env.TWILIGHT_GPUI_DIALOG_MOTION){await require('./dialog-motion.cjs').exercise({win,js,wait,sleep,file});return}
      if (process.env.TWILIGHT_GPUI_MANUAL_CONTROLS) await require('./manual-controls.cjs').exercise({ js, click, wait, sleep, shot, saved })
      await js('document.querySelector(".track-row").focus()')
      for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2})
      await sleep(400);await shot('manual-selected')
      await context();await shot('manual-context');await pick('Imported target');
      await shot('manual-added');assert.equal(saved().data.find(p=>p.id==='imported').imported.entries.length,408)
      await js('document.querySelector(".track-row").focus()');for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2});await sleep(300)
      await context();await pick('创建新歌单');await wait('document.querySelector(".create-playlist-dialog")')
      await click('.dialog-input');await win.webContents.debugger.sendCommand('Input.insertText',{text:'Recovered selection'});await shot('manual-create')
      failCreate=true;await click('.dialog-btn.confirm');await sleep(500);await shot('manual-error')
      assert(!saved().data.some(p=>p.name==='Recovered selection'));assert(await js('!!document.querySelector(".create-playlist-dialog")'))
      failCreate=false;await click('.dialog-btn.cancel');await click('.side-menu [aria-label="歌单"]');await click('[aria-label="打开Manual selection"]');await wait('document.querySelectorAll(".track-row").length>3');await js('document.querySelector(".track-row").focus()');for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2});await sleep(500);await context();await pick('创建新歌单');await click('.dialog-input');await win.webContents.debugger.sendCommand('Input.insertText',{text:'Recovered selection'});await click('.dialog-btn.confirm');await wait('!document.querySelector(".create-playlist-dialog")');assert.equal(saved().data.find(p=>p.name==='Recovered selection').trackIds.length,408);await shot('manual-created')
      const selectAll=async()=>{await js('document.querySelector(".track-row").focus()');for(const type of ['keyDown','keyUp'])await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent',{type,key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:2});await sleep(400)}
      const open=async(name)=>{await click('.side-menu [aria-label="歌单"]');await click(`[aria-label="打开${name}"]`);await wait('document.querySelectorAll(".track-row").length>3')}
      if (process.env.TWILIGHT_GPUI_MANUAL_CONTROLS) {
        await open('Manual selection');await selectAll();await context();await pick('Manual selection');assert.equal(saved().data.find(p=>p.id==='source').trackIds.length,408)
        await selectAll();await context();await pick('新建聚合歌单…');await wait('document.querySelector(".create-aggregate-dialog")');await shot('manual-aggregate-cancel');await click('.create-aggregate-btn')
        await context();await pick('新建聚合歌单…');await click('.create-aggregate-input input');await win.webContents.debugger.sendCommand('Input.insertText',{text:'Collected selection'});await shot('manual-aggregate-create')
        failCreate=true;await click('.create-aggregate-btn-primary');await sleep(600);await shot('manual-aggregate-error');assert(!saved().data.some(p=>p.name==='Collected selection'))
        failCreate=false;await click('.create-aggregate-btn');await open('Manual selection');await selectAll();await context();await pick('新建聚合歌单…');await click('.create-aggregate-input input');await win.webContents.debugger.sendCommand('Input.insertText',{text:'Collected selection'});await click('.create-aggregate-btn-primary');await wait('!document.querySelector(".create-aggregate-dialog")')
        assert.equal(saved().data.find(p=>p.name==='Collected selection').trackIds.length,408);await shot('manual-aggregate-created')
        await open('Manual selection');await selectAll();await context();await pick('Collected selection');assert.equal(saved().data.find(p=>p.name==='Collected selection').trackIds.length,408);await shot('manual-aggregate-added')
      }
      await open('Manual selection');await selectAll();await context();await pick('我收藏的音乐');assert.equal(saved().data.find(p=>p.isDefault).trackIds.length,408);assert(states().every(x=>x==='favorite'));await shot('manual-favorited')
      await open('我收藏的音乐');await selectAll();await label('从歌单移除','.selection-btn');await sleep(1000);await shot('manual-remove-attempt');assert.equal(saved().data.find(p=>p.isDefault).trackIds.length,0);assert(states().every(x=>x==='none'));await shot('manual-unfavorited')
      await open('Manual selection');await selectAll();await label('移动到歌单','.selection-btn');await wait('document.querySelector("#playlist-action-value")');await js('(()=>{const e=document.querySelector("#playlist-action-value");e.value="target";e.dispatchEvent(new Event("change",{bubbles:true}))})()');await shot('manual-move-dialog');await click('.playlist-dialog-actions .primary');await wait('!document.querySelector(".playlist-action-dialog")');assert.equal(saved().data.find(p=>p.id==='source').trackIds.length,0);assert.equal(saved().data.find(p=>p.id==='target').trackIds.length,408);await shot('manual-moved')
      const reopened=new s.LibraryDatabase(path.join(profile,'manual.sqlite'));assert.deepEqual(reopened.preferencesPlaylistsLoad(),saved());assert(states(reopened).every(x=>x==='none'));reopened.close()
      fs.writeFileSync(file('manual-actions.json'),JSON.stringify({document:saved(),trace,hidden:true,productionRepository:true,reopened:true,favoriteStates:states()},null,2))
    }
  });return host
}
