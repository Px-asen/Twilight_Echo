'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
const original = require('./compiler.cjs')
const variants = {
  baseline: '',
  normal: '.album-detail-title{font-size:19px;color:#a22a63}.album-play-primary{background-color:#bd4d73}',
  authored: `.song-list.album-detail{background-color:#edf4f4!important}
.album-detail-header{--album-test-ink:#295f54;color:var(--album-test-ink)!important}
.album-detail-title{color:var(--album-test-ink)!important;font-size:33px!important}
.album-detail-artist{color:#925574!important}
.album-type-label,.album-detail-release{color:#866837!important}
.album-detail-stats{color:#4c7192!important}
.album-genre-pills .genre-pill{color:#476054!important;border-color:#84a89b!important;background-color:#e0ede6!important}
.album-detail-actions .album-play-primary{color:#ffffff!important;background-color:#326e61!important;border-radius:12px!important}
.album-detail-actions button:not(.album-play-primary){color:#635082!important}
.album-favorite-btn.is-favorited{color:#bf3d7a!important}
.album-more-menu{background-color:#f3e8ef!important;border-color:#bd8ca9!important}
.album-more-menu .album-versions-btn{color:#863e68!important}
.album-detail-page .album-tracks-heading h3{color:#3a6c62!important}
.album-detail-page .search-box{background-color:#e0ece6!important;border-color:#79a191!important}
.album-detail-page .track-row{background-color:#e0ece6!important}
.album-detail-page .track-title{color:#285e52!important}
.album-detail-page .track-row:hover{background-color:#c9dae8!important}
.album-detail-page .track-row.track-selected{background-color:#eac8d7!important}
.album-detail-page .track-row.track-playing{background-color:#d4c9ed!important}`,
  container: `.album-detail-header{background-color:#ecf3ef!important}@container te-song-list (max-width:1000px){.album-detail-header{background-color:#e9dae7!important}}@container te-song-list (max-width:640px){.album-detail-header{background-color:#d7e9ef!important}}`
}
exports.prepareProject = project => project
exports.importAsset = () => { throw Error('Album fixture has no asset import') }
exports.create = async ({s, tracks, db, snap, window, file}) => {
  while(db.catalogStatus().localPending)db.catalogAdvance()
  let serial = 0
  const trace = [], api = Object.fromEntries(['preferencesPlaylistsLoad','preferencesPlaylistsMigrate','preferencesPlaylistsSave','getTracksByIds','lookupTracksByPaths','getMetadata','queryTracks','queryCollections','syncPlaylistView'].map(n => [n, async (...args) => db[n](...args)]))
  const repository = s.createPreferencesPlaylistRepository({legacy:{load:async()=>({version:2,revision:1,savedAt:'2026-11-29T00:00:00Z',data:[]})},database:api,now:()=>1795910400000})
  const publish = async () => { const w = window(); if(w && !w.isDestroyed()) await w.webContents.executeJavaScript('window.compactFixture.publish(' + JSON.stringify(snap()) + ')') }
  const playlists = new s.CorePlaylistService({runtime:{repository,now:()=>1795910400000,newId:()=>`album-created-${++serial}`,clone:structuredClone,notify(){/* Original renderer owns action notices. */},identity:s.createLogicalTrackModel(()=>undefined),versions:{ensure(){/* Fixture has no version overrides. */},revision:()=>0}},database:api,preferencesTrackStates:async t=>db.preferencesTrackStates(t),versions:{getRevision:()=>0,snapshot:()=>({version:1,tracks:{versions:[],families:[]},albums:{versions:[],families:[]}})},changed(){if(window())void publish()}})
  await playlists.initialize()
  const submissions = new s.CorePlaylistSubmission({playlists,resolve:async inputs=>inputs.map(input=>{const t=tracks.find(t=>t.id===input.id);assert(t,'known local input');return t}),newId:()=>`album-submit-${++serial}`,schedule:(fn,ms)=>{const h=setTimeout(fn,ms);return()=>clearTimeout(h)}})
  const methods = {
    'catalog.query':q=>db.catalogQuery(q), 'catalog.sources':q=>db.catalogSources(q),
    'exploration.query':q=>db.explorationQuery(q),'exploration.detail':q=>db.explorationDetail(q),'exploration.lookup':q=>db.explorationLookup(q),'exploration.relations':q=>db.explorationRelations(q),'exploration.participation':q=>db.explorationParticipation(q),
    'albums.browse':q=>db.albumsBrowse(q), 'albums.sources':q=>db.albumsSources(q),
    'metadata.entity.detail':q=>db.metadataDetail(q.entityId,q.language,{sourceProvider:q.sourceProvider}),
    'metadata.entity.credits':q=>db.metadataCredits(q), 'identification.detail':q=>db.identificationDetail(q.entityId),
    'identification.candidates':q=>db.identificationCandidates(q),
    'ratings.targets':q=>db.ratingsTargets(q), 'ratings.detail':q=>db.ratingsDetail(q.entityId),
    'ratings.history':q=>db.ratingsHistory(q), 'preferences.detail':q=>db.preferencesDetail(q.entityId),
    'preferences.history':q=>db.preferencesHistory(q), 'tags.entity':q=>db.tagsEntity(q),
    'library.selection.open':q=>db.createTrackSelection(q),
    'library.selection.page':q=>{const r=db.readTrackSelection(q.id,q.cursor,q.projection);return {...r,tracks:r.tracks?.map(t=>s.projectCoreTrack(t))}},
    'library.selection.close':q=>{db.closeTrackSelection(q.id);while(db.needsQueryMaintenance)db.maintainQueryState();return true},
    'playlists.state':()=>playlists.state(), 'playlists.catalog':q=>playlists.catalog(q.offset,q.limit,q.revision),
    'playlists.favorites':q=>playlists.favorites(q.revision,q.items.map(input=>{const t=tracks.find(t=>t.id===input.id);assert(t,'known favorite input');return t})), 'playlists.submit':q=>submissions.submit('album-css',q)
  }
  return {playlistRevision:()=>playlists.getRevision(),handles:n=>n in methods,async command(n,q){const r=await methods[n](q);trace.push({name:n,request:q,result:r});fs.writeFileSync(file('album-service-trace.json'),JSON.stringify(trace,null,2));if(n==='playlists.submit')await publish();return r},favorites:()=>db.preferencesPlaylistsLoad(),trace}
}
exports.run = async ({win,js,wait,sleep,file,tracks,host,db,settings,snap}) => {
  const baseTracks = structuredClone(tracks)
  const baseSeparators = settings.genreSeparators
  const records = [], base = JSON.parse(fs.readFileSync(file('base-project.json'),'utf8'))
  const projects = Object.fromEntries(Object.entries(variants).map(([key,css])=>[key,{...structuredClone(base),css}]))
  const input = async (selector,value) => {await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing input');e.value=${JSON.stringify(value)};e.dispatchEvent(new Event('input',{bubbles:true}))})()`);await sleep(450)}
  const point = selector => js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
  const move = async selector => {win.webContents.sendInputEvent({type:'mouseMove',...(selector?await point(selector):{x:640,y:15})});await sleep(250)}
  const click = async (selector,modifiers=[]) => {const p=await point(selector);for(const type of ['mouseMove','mouseDown','mouseUp'])win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1,modifiers});await sleep(350)}
  const style = async key => {await js(`(()=>{let s=document.getElementById('album-css-original');if(!s){s=document.createElement('style');s.id='album-css-original';document.head.append(s)}s.textContent=${JSON.stringify(original.compileWorkshopTheme(projects[key]).css)}})()`);await sleep(350)}
  const describe = `(()=>{const desc=e=>{if(!e)return null;const c=getComputedStyle(e),r=e.getBoundingClientRect();return{tag:e.tagName.toLowerCase(),classes:e.className,text:e.textContent.trim(),rect:[r.x,r.y,r.width,r.height],color:c.color,background:c.backgroundColor,border:c.borderTopColor,borderWidth:c.borderTopWidth,radius:c.borderTopLeftRadius,font:c.fontSize,fontWeight:c.fontWeight,lineHeight:c.lineHeight,padding:[c.paddingTop,c.paddingRight,c.paddingBottom,c.paddingLeft],margin:[c.marginTop,c.marginRight,c.marginBottom,c.marginLeft],gap:c.gap,display:c.display,position:c.position,hover:e.matches(':hover'),disabled:e.disabled??null,pressed:e.getAttribute('aria-pressed')}};const selectors=['.song-list','.album-detail-page','.album-detail-header','.album-header-grid','.album-detail-artwork','.album-detail-information','.album-kicker-row','.album-type-label','.album-detail-release','.album-detail-title','.album-detail-artist','.album-meta-row','.album-detail-stats','.album-genre-pills','.genre-pill','.album-detail-actions','.album-play-primary','.album-play-secondary','.album-favorite-btn','.album-playlist-btn','.album-more','.album-more-trigger','.album-more-menu','.album-versions-btn','.album-detail-layout','.entity-metadata','.album-overview-body','.collection-tracks-main','.album-detail-toolbar','.album-tracks-heading','.album-tracks-heading h3','.header-right','.search-box','.search-input','.library-filter-trigger','.track-table-wrapper','.track-table','.track-table thead','.track-table th','.selection-toolbar','.track-row','.track-title','.track-artist','.duration-time','.duration-quality'];const list=document.querySelector('.song-list');return{viewport:[innerWidth,innerHeight],theme:document.documentElement.dataset.theme,rootFont:getComputedStyle(document.documentElement).fontSize,scrollTop:list?.scrollTop,scrollHeight:list?.scrollHeight,selectors:Object.fromEntries(selectors.map(s=>[s,[...document.querySelectorAll(s)].map(desc)])),text:document.querySelector('.album-detail-page')?.innerText}})()`
  const capture = async (name,key='baseline',extra={}) => {if(!extra.keepHover)await move(null);await sleep(350);assert(!win.isVisible()&&!win.isFocused());const computed=await js(describe);computed.artwork=await js(`(()=>{const e=document.querySelector('.album-detail-artwork'),i=e?.querySelector('img');return{tint:getComputedStyle(document.querySelector('.album-detail-header')).getPropertyValue('--album-tint').trim(),shadow:getComputedStyle(e).boxShadow,src:i?.currentSrc,naturalWidth:i?.naturalWidth,naturalHeight:i?.naturalHeight}})()`);assert(computed.selectors['.album-detail-header'].length===1,'real album header');const r={name,projectKey:key,computed,...extra};records.push(r);fs.writeFileSync(file(name+'.json'),JSON.stringify(r,null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG());fs.writeFileSync(file('album-css-cases.json'),JSON.stringify({variants,projects,tracks:baseTracks,records},null,2))}
  const contracts = async () => {
    for (const name of ['album-missing-cover','album-missing-cover-dark','album-broken-cover','album-custom-genres','album-various-ep','album-contract-restored']) {
      const rows=structuredClone(baseTracks), short=name==='album-various-ep', dark=name==='album-missing-cover-dark'
      if(name.includes('missing-cover'))for(const t of rows)t.cover=null
      if(name==='album-broken-cover')for(const t of rows)t.cover='data:image/png;base64,aW52YWxpZA=='
      if(name==='album-custom-genres')for(const [i,t] of rows.entries())t.genre=i===0?'AC/DC|Ambient|未知':i===1?'Ambient|Electronic|Jazz':'Jazz|Techno|Rock|Pop|Folk'
      if(short)for(const [i,t] of rows.entries()){if(i>1)t.album='Other Hours';else t.artist=i?'Guest Artist':'Mira Chen'}
      tracks.splice(0,tracks.length,...rows)
      db.replaceDocument({version:2,revision:db.getMetadata().revision,tracks,folders:['C:/Music'],exclusions:[]})
      while(db.catalogStatus().localPending)db.catalogAdvance()
      await js('window.compactFixture.publish('+JSON.stringify(snap())+')')
      const separators=name==='album-custom-genres'?'|':baseSeparators
      await js('window.shellWire("settings.update",{genreSeparators:'+JSON.stringify(separators)+'}).then(window.compactFixture.settings)')
      await js('window.shellWire("switchTone",'+JSON.stringify(dark?'dark':'pureWhite')+').then(window.compactFixture.settings)')
      if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
      await click('.side-menu [data-page-id=albums]');await wait('document.querySelector(".local-album-card")');await sleep(450)
      await js(`(()=>{const e=[...document.querySelectorAll('.local-album-card')].find(e=>!e.closest('[inert],[data-motion-snapshot]')&&e.textContent.includes('Glass Hours'));if(!e)throw Error('contract album absent');e.click()})()`)
      await wait('document.querySelector(".album-detail-title")?.textContent.includes("Glass Hours")')
      if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
      await sleep(600)
      await capture(name,'baseline',{contract:true,fixtureTracks:rows,separators,dark,expectedCount:short?2:12})
      const actual=records.at(-1).computed
      if(name.includes('missing-cover')||name==='album-broken-cover')assert.equal(actual.artwork.naturalWidth,512,'original default cover')
      if(name==='album-custom-genres')assert.deepEqual(actual.selectors['.genre-pill'].map(x=>x.text),['AC/DC','Ambient','Electronic','Jazz','Techno','Rock'])
      if(short){
        assert.equal(actual.selectors['.album-type-label'][0].text,'单曲 / EP');assert.equal(actual.selectors['.album-detail-artist'][0].text,'群星')
        if(process.env.TWILIGHT_GPUI_ALBUM_FOLLOWUPS==='1') {
          await click('.album-detail-artist');await wait('document.querySelector(".artist-detail-page")');await sleep(500)
          const result=await js(`(()=>{const e=document.querySelector('.artist-detail-page');return{title:document.querySelector('#local-artist-title')?.textContent,stats:e.querySelector('.artist-library-stats')?.textContent,text:e.innerText,playDisabled:e.querySelector('.artist-play-primary')?.disabled}})()`)
          fs.writeFileSync(file('album-various-artist.json'),JSON.stringify({actual:result,trigger:'real album-detail-artist click'},null,2))
          fs.writeFileSync(file('album-various-artist.png'),(await win.webContents.capturePage()).toPNG())
          assert.equal(result.title?.trim(),'群星')
        }
      }
    }
  }
  const longWindow = async () => {
    if(process.env.TWILIGHT_GPUI_ALBUM_LONG_WINDOW!=='1')return
    const rows=Array.from({length:402},(_,i)=>({...structuredClone(baseTracks[0]),id:'long-'+i,title:'Track '+String(i).padStart(3,'0'),
      album:'Long Album',filePath:'C:/Music/Long Album/'+i+'.wav',fileName:i+'.wav',track:i+1,duration:60,
      format:i<200?'wav':'flac',genre:i===0?'AC/DC|Ambient':i<200?'Electronic':'Jazz|Folk'}))
    tracks.splice(0,tracks.length,...rows)
    db.replaceDocument({version:2,revision:db.getMetadata().revision,tracks,folders:['C:/Music'],exclusions:[]})
    while(db.catalogStatus().localPending)db.catalogAdvance()
    await js('window.compactFixture.publish('+JSON.stringify(snap())+')')
    await js('window.shellWire("settings.update",{genreSeparators:"|"}).then(window.compactFixture.settings)')
    if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
    await click('.side-menu [data-page-id=albums]');await wait('document.querySelector(".local-album-card")');await sleep(450)
    await js(`(()=>{const e=[...document.querySelectorAll('.local-album-card')].find(e=>!e.closest('[inert],[data-motion-snapshot]')&&e.textContent.includes('Long Album'));if(!e)throw Error('long album absent');e.click()})()`)
    await wait('document.querySelector(".album-detail-title")?.textContent.includes("Long Album")')
    if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
    const states=[]
    for(const [name,index,genres] of [['album-long-top',0,['AC/DC','Ambient','Electronic']],['album-long-deep',220,['AC/DC','Ambient','Jazz','Folk']],['album-long-restored',0,['AC/DC','Ambient','Electronic']]]) {
      await js(`(()=>{const s=document.querySelector('.song-list'),t=document.querySelector('.track-table-wrapper');s.scrollTop=${index}?t.getBoundingClientRect().top-s.getBoundingClientRect().top+s.scrollTop+${index}*68-96:0})()`)
      await sleep(650);await wait('JSON.stringify([...document.querySelectorAll(".genre-pill")].map(e=>e.textContent.trim()))==='+JSON.stringify(JSON.stringify(genres)))
      const computed=await js(describe);states.push({name,index,computed})
      fs.writeFileSync(file(name+'.json'),JSON.stringify(states.at(-1),null,2));fs.writeFileSync(file(name+'.png'),(await win.webContents.capturePage()).toPNG())
    }
    fs.writeFileSync(file('album-long-window.json'),JSON.stringify({completed:true,tracks:rows,states},null,2))
  }
  try {
    // The reused shell freezes Date.now for date labels. SongList's grid has a
    // capture-phase reorder handler; Vue then rejects its child's click when
    // the event timestamp equals the permanently frozen listener attach time.
    // Keep the frozen date origin while letting event/debounce time advance.
    await js('(()=>{const fixed=Date.now(),start=performance.now();Date.now=()=>fixed+Math.floor(performance.now()-start)})()')
    if(!await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
    await js(`(()=>{const e=document.querySelector('.side-menu [data-page-id=albums]');const t=e?.closest('.menu-group')?.querySelector('.menu-group-toggle');if(t?.getAttribute('aria-expanded')==='false')t.click()})()`)
    await wait('document.querySelector(".side-menu [data-page-id=albums]")?.getClientRects().length');await click('.side-menu [data-page-id=albums]');await wait('document.querySelector(".local-album-card")');await sleep(700)
    const diagnosis=()=>js(`(()=>{const components=e=>{let v=e.__vueParentComponent,result=[];for(let i=0;v&&i<10;i++,v=v.parent)result.push({name:v.type?.__name??v.type?.name,props:Object.fromEntries(Object.entries(v.props??{}).filter(([k])=>['category','filter','name','snapshot','waitForEnter','album'].includes(k))),events:Object.keys(v.vnode?.props??{}).filter(k=>k.startsWith('on'))});return result};return{cards:[...document.querySelectorAll('.local-album-card')].map(e=>({label:e.getAttribute('aria-label'),inert:e.closest('[inert]')?.outerHTML.slice(0,200),snapshot:e.closest('[data-motion-snapshot]')?.dataset,components:components(e)})),lists:[...document.querySelectorAll('.song-list')].map(e=>({classes:e.className,components:components(e)}))}})()`)
    fs.writeFileSync(file('album-before-open.json'),JSON.stringify(await diagnosis(),null,2))
    await js(`(()=>{const e=[...document.querySelectorAll('.local-album-card')].find(e=>!e.closest('[inert],[data-motion-snapshot]'));if(!e)throw Error('no live album card');e.click()})()`)
    await sleep(700);fs.writeFileSync(file('album-after-open.json'),JSON.stringify(await diagnosis(),null,2));await wait('document.querySelector(".album-detail-title")?.textContent.includes("Glass Hours")')
    if(await js('document.querySelector(".side-menu")?.classList.contains("open")'))await click('.menu-btn')
    if(fs.existsSync(file('reuse-source.txt'))){
      const origin=fs.readFileSync(file('reuse-source.txt'),'utf8'),old=JSON.parse(fs.readFileSync(path.join(origin,'album-css-cases.json'),'utf8')),receipt=JSON.parse(fs.readFileSync(path.join(origin,'receipt.json'),'utf8'))
      assert.deepEqual(old.variants,variants);assert.equal(old.records.filter(r=>!r.contract).length,23)
      for(const record of old.records.filter(r=>!r.contract&&!['album-search','album-empty','album-restored'].includes(r.name))){records.push({...record,reusedFrom:origin});for(const ext of ['json','png'])fs.copyFileSync(path.join(origin,record.name+'.'+ext),file(record.name+'.'+ext))}
      win.setContentSize(1180,727);await sleep(450);await style('authored')
      await input('.search-input','Daybreak');await wait('document.querySelectorAll(".track-row").length===1');await capture('album-search','authored')
      await input('.search-input','no-such-album-track');await wait('document.querySelectorAll(".track-row").length===0');await capture('album-empty','authored')
      await input('.search-input','');await wait('document.querySelectorAll(".track-row").length>1');await style('baseline');await js('document.querySelector(".song-list").scrollTop=0');await capture('album-restored')
      await contracts()
      await longWindow()
      fs.writeFileSync(file('receipt.json'),JSON.stringify({...receipt,records:records.map(r=>({name:r.name,projectKey:r.projectKey,reusedFrom:r.reusedFrom})),reusedActionEvidence:origin,explorationService:true,contractFixtures:true},null,2));return
    }
    win.setContentSize(1180,727);await sleep(500);await capture('album-baseline')
    for(const key of ['normal','authored']){await style(key);await capture('album-'+key,key)}
    await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)');await sleep(350);await capture('album-dark','authored');await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');await sleep(350)
    await click('.album-favorite-btn');await wait('document.querySelector(".album-favorite-btn")?.getAttribute("aria-pressed")==="true"');await capture('album-favorited','authored',{favorites:host.favorites()})
    await click('.album-favorite-btn');await wait('document.querySelector(".album-favorite-btn")?.getAttribute("aria-pressed")==="false"')
    await click('.album-more-trigger');await wait('document.querySelector(".album-more-menu")');await capture('album-more','authored');for(const type of ['keyDown','keyUp'])win.webContents.sendInputEvent({type,keyCode:'Escape'});await wait('!document.querySelector(".album-more-menu")')
    await click('.album-play-primary');await sleep(450);const log=JSON.parse(fs.readFileSync(file('queue-log.json'),'utf8'));assert.equal(log.at(-1).ids.length,12);await capture('album-played','authored',{queue:log.at(-1)})
    await click('.album-play-secondary');await sleep(450);const shuffle=JSON.parse(fs.readFileSync(file('queue-log.json'),'utf8')).at(-1);assert.equal(shuffle.ids.length,12);await capture('album-shuffled','authored',{queue:shuffle})
    await click('.album-playlist-btn');await wait('document.querySelector(".create-playlist-dialog input")');await input('.create-playlist-dialog input','Glass Hours CSS');await capture('album-playlist-draft','authored');await click('.create-playlist-dialog .confirm');await wait('!document.querySelector(".create-playlist-dialog")');const saved=host.favorites().data.find(p=>p.name==='Glass Hours CSS');assert.equal(saved.trackIds.length,12);await capture('album-playlist-saved','authored',{playlist:saved})
    await style('container');for(const width of [640,760,1000,1180,1600]){win.setContentSize(width,727);await sleep(450);await capture('album-container-'+width,'container')}
    win.setContentSize(1180,727);await sleep(300);await click('.menu-btn');await capture('album-sidebar','container');await click('.menu-btn')
    await style('authored');await js('document.querySelector(".song-list").scrollTop=340');await sleep(350);await capture('album-scrolled','authored')
    await move('.track-row:nth-of-type(3)');await capture('album-row-hover','authored',{keepHover:true});await click('.track-row:nth-of-type(3)',['control']);await capture('album-row-selected','authored');await js('(()=>{const e=[...document.querySelectorAll(".selection-toolbar button")].find(e=>e.textContent.trim()==="取消");if(!e)throw Error("no selection cancel");e.click()})()');await sleep(350)
    await click('.library-filter-trigger');await wait('document.querySelector(".library-filter-panel")');await capture('album-filter','authored');await click('.library-filter-trigger')
    await input('.search-input','Daybreak');await wait('document.querySelectorAll(".track-row").length===1');await capture('album-search','authored')
    await input('.search-input','no-such-album-track');await wait('document.querySelectorAll(".track-row").length===0');await capture('album-empty','authored')
    await input('.search-input','');await wait('document.querySelectorAll(".track-row").length>1');await style('baseline');await js('document.querySelector(".song-list").scrollTop=0');await capture('album-restored')
    await contracts()
    await longWindow()
    fs.writeFileSync(file('receipt.json'),JSON.stringify({completed:true,hidden:true,component:'Original SongList.vue + AlbumDetailHeader.vue in full renderer',records:records.map(r=>({name:r.name,projectKey:r.projectKey})),realDatabase:true,realCatalog:true,realPlaylistService:true,playAllQueue:log.at(-1),shuffleQueue:shuffle,createdPlaylist:saved,favoriteReadback:true,menuEscape:true,contractFixtures:true,sourceInstallation:'compiled original Workshop CSS on mounted production component'},null,2))
  } catch(error) {fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:records.map(r=>r.name),text:await js('document.body.innerText')},null,2));fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG());throw error}
}
