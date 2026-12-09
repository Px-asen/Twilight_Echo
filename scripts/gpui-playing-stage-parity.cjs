// Two real desktops, one six-track silent library. Only track 2 has lyric sidecars.
const assert=require('node:assert/strict'),{execFileSync}=require('node:child_process')
const {readFileSync,writeFileSync}=require('node:fs'),{join}=require('node:path'),{evaluate}=require('./theme-visual-regression.cjs')
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
module.exports=async({cdp,referenceProfile,referenceWindow:sw,candidateWindow:nw,nativeProfile,readCandidateState:ui,env,capture,captureOne,until,output})=>{
 const record=(n,v)=>writeFileSync(join(output,n+'.json'),JSON.stringify(v,null,2))
 const call=(...a)=>execFileSync(capture,a.map(String),{env,windowsHide:true,encoding:'utf8',timeout:12000})
 const ref=e=>evaluate(cdp,e)
 const sclick=async(s)=>{await until(()=>ref("!!document.querySelector("+JSON.stringify(s)+")"),s,6000);await ref("document.querySelector("+JSON.stringify(s)+").click()")}
 const source=()=>ref(`(()=>{const root=document.querySelector('.playing-music'),q=s=>root?.querySelector(s),r=e=>e?[e.getBoundingClientRect().x,e.getBoundingClientRect().y,e.getBoundingClientRect().width,e.getBoundingClientRect().height]:null;const rows=[...root?.querySelectorAll('.lyric-row')||[]];return {title:q('.track-title')?.textContent.trim(),single:!!q('.layout--single'),cover:r(q('.cover-frame')),meta:r(q('.cover-meta')),lyrics:r(q('.lyrics-column')),status:q('.lyrics-pending')?.textContent.trim(),rows:rows.map(e=>({text:e.innerText.trim(),css:e.className,rect:r(e),height:e.offsetHeight,styles:['paddingTop','paddingBottom','gap','opacity','transform','filter','lineHeight'].map(k=>getComputedStyle(e)[k]),children:[...e.querySelectorAll('*')].filter(x=>x.children.length===0&&x.textContent.trim()).slice(0,6).map(x=>({css:x.className,text:x.textContent.trim(),rect:r(x),style:['fontFamily','fontSize','fontWeight','lineHeight','opacity'].map(k=>getComputedStyle(x)[k])}))})),time:q('.playback-time')?.textContent.trim(),playing:!!document.querySelector('.app-shell-player [aria-label=暂停]')}})()`)
 const layers=()=>ref("(()=>{let p=document.querySelector('.playing-music');return {theme:document.documentElement.dataset.theme,mode:p.className,accent:getComputedStyle(p).getPropertyValue('--accent-color'),layers:Object.fromEntries(['.playing-music','.backdrop','.backdrop-cover','.backdrop-cover-wrap img','.backdrop-solid','.backdrop-scrim','.backdrop-accent'].map(s=>[s,document.querySelector(s)]).filter(([,e])=>e).map(([k,e])=>[k,Object.fromEntries(['backgroundColor','backgroundImage','filter','backdropFilter','opacity','transform'].map(p=>[p,getComputedStyle(e)[p]]))]))}})()")
 const engine=()=>{try{return JSON.parse(readFileSync(join(nativeProfile,'audit-state.session.json'),'utf8'))}catch{return {}}}
 const el=id=>ui()?.elements?.[id]?.find(b=>b[2]>0&&b[3]>0)
 async function hit(id){const b=await until(()=>el(id),id,6000),z=nw.dpi/96;call('--client-click',nw.hwnd,nw.pid,Math.round((b[0]+b[2]/2)*z),Math.round((b[1]+b[3]/2)*z));await sleep(120)}
 async function scene(tag,title,single){
    await until(async()=>{const s=await source(),n=ui()?.playingStage;return s.title===title&&s.single===single&&n?.title===title&&n.read==='Ready'&&(n.backdrop==='fluid'?n.mastered:(n.staticReady&&n.backdrop===process.env.TWILIGHT_GPUI_STAGE_BACKDROP))&&n.lineCount===(single?0:6)},tag+' ready',14000)
    await sleep(1200)
    const s=await source(),n=ui(),art=el('playing-cover-frame'),meta=el('playing-cover-meta')
    record(tag,{source:s,native:n.playingStage,cover:art,meta,nativeRows:Object.fromEntries(Object.entries(n.elements).filter(([id])=>id.startsWith('pm-lrc-row-')))})
    captureOne(sw,'electron-'+tag);captureOne(nw,'gpui-'+tag)
    if(process.env.TWILIGHT_GPUI_LYRIC_EDITOR_INPUT_ONLY==='1')return
    assert(art,'native cover bounds');assert(Math.abs(art[0]-s.cover[0])<4&&Math.abs(art[2]-s.cover[2])<3,tag+' cover geometry: '+art+' / '+s.cover)
    if(!single){for(const i of [0,1,2]){const [x,y,w,h]=el('pm-lrc-row-'+i),r=s.rows[i].rect;assert(Math.max(Math.abs(y-r[1]),Math.abs(h-r[3]))<3&&Math.abs(x-r[0])<2&&Math.abs(w-r[2])<2,tag+' line '+i+': '+[x,y,w,h]+' vs '+r)}}
    if(single){assert(!s.lyrics);assert(Math.abs(art[1]-s.cover[1])<8,tag+' center alignment')}
 }
 await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
 const {DatabaseSync}=require('node:sqlite'),db=new DatabaseSync(join(nativeProfile,'data/twilight.sqlite'),{readOnly:true})
 const published=db.prepare("SELECT 1 FROM catalog_memberships m JOIN catalog_native_bindings b ON b.id=m.source_id JOIN catalog_entities e ON e.id=b.recording WHERE e.kind='recording' LIMIT 1").get();db.close()
 if(published)await hit('consent-decline')
 await sclick('.hero-actions .transport-play');await sclick('.app-shell-player [aria-label=暂停]');await sclick('.app-shell-player [title=打开播放页面]')
 await hit('home-hero-play');await until(()=>engine().transport==='Playing','native playing');await hit('pb-play-pause');await until(()=>engine().transport==='Paused','native paused');await hit('pb-cover')
 await scene('playing-single','Night Bloom',true)
 if(process.env.TWILIGHT_GPUI_STAGE_BACKDROP){
   const l=await layers(),mode=process.env.TWILIGHT_GPUI_STAGE_BACKDROP
   const {PNG}=require('pngjs'),frames=['electron','gpui'].map(k=>PNG.sync.read(readFileSync(join(output,k+'-playing-single.png'))))
   const samples=[[.08,.18],[.92,.18],[.08,.5],[.92,.5],[.12,.78],[.9,.78],[.35,.08],[.7,.08]].map(([x,y])=>{
     const colors=frames.map(p=>{const i=4*(Math.round(y*p.height)*p.width+Math.round(x*p.width));return [...p.data.subarray(i,i+3)]})
     return {x,y,colors,maxChannelDelta:Math.max(...colors[0].map((v,i)=>Math.abs(v-colors[1][i])))}
   })
   if(process.env.TWILIGHT_GPUI_STAGE_NO_ART==='1'){
     const css=await ref("(()=>{const e=document.querySelector('.playing-music .cover-frame img');return {theme:document.documentElement.dataset.theme,classes:e.className,content:getComputedStyle(e).content.slice(0,70)}})()")
     assert(css.theme==='dark'&&css.classes.includes('default-track-cover'),'original fallback sleeve: '+JSON.stringify(css));assert(!ui().playingStage.cover,'native fallback sleeve')
     const b=el('playing-cover-frame'),vw=await ref('innerWidth'),vh=await ref('innerHeight')
     const sleeve=[[.2,.2],[.8,.8],[.5,.62]].map(([rx,ry])=>frames.map(p=>{
       const i=4*(Math.round((b[1]+ry*b[3])*p.height/vh)*p.width+Math.round((b[0]+rx*b[2])*p.width/vw))
       return [...p.data.subarray(i,i+3)]
     }))
     record('fallback-cover',{css,sleeve})
     assert(sleeve.every(([a,b])=>a.every((v,i)=>Math.abs(v-b[i])<9)),'dark fallback artwork pixels')
   }
   record('material',{...l,samples});assert(l.mode.includes('bg-'+mode))
   assert(samples.every(p=>p.maxChannelDelta<=(mode==='blur'?8:4)),mode+' backdrop RGB drift: '+JSON.stringify(samples));return
 }
 async function next(title){
   await sclick('.app-shell-player [aria-label=下一首]');await until(async()=>(await source()).title===title,'source next '+title);if((await source()).playing)await sclick('.app-shell-player [aria-label=暂停]')
   await hit('pb-next');await until(()=>engine().track?.title===title,'native next '+title);if(engine().transport==='Playing')await hit('pb-play-pause')
 }
 await next('Night Rain');await scene('playing-timed','Night Rain',false)
 const tags=ui().playingStage.firstLines
 assert.equal(tags[2].text,'从这一行再听');assert.equal(tags[2].translation,'Listen from here')
 const z=nw.dpi/96
 if(process.env.TWILIGHT_GPUI_VERIFY_LYRIC_EDITOR!=='1'){
 const pausedEngine=()=>{const e=engine();return e.transport==='Paused'&&Number.isFinite(e.position)?e:null}
 const startEngine=await until(pausedEngine,'valid paused engine snapshot before browsing')
 const before={source:(await source()).rows[0].rect[1],native:el('pm-lrc-row-0')[1]}
 await ref("document.querySelector('.lyrics-scroll').dispatchEvent(new WheelEvent('wheel',{deltaY:96,bubbles:true}))")
 const r=el('pm-lrc-row-1')
 call('--scroll',nw.hwnd,nw.pid,Math.round((r[0]+r[2]/2)*z),Math.round((r[1]+r[3]/2)*z),-120)
 await until(async()=>(await source()).rows[0].rect[1]<before.source-8&&el('pm-lrc-row-0')?.[1]<before.native-8,'browse independently of playback',2200)
 const browsed={source:(await source()).rows[0].rect[1],native:el('pm-lrc-row-0')[1]}
 await until(async()=>Math.abs((await source()).rows[0].rect[1]-before.source)<3&&Math.abs(el('pm-lrc-row-0')?.[1]-before.native)<3,'automatic lyric follow resumes',8500)
 const endEngine=await until(pausedEngine,'valid paused engine snapshot after browsing');assert(Math.abs(endEngine.position-startEngine.position)<0.05,'browsing changed paused position: '+startEngine.position+' → '+endEngine.position)
 record('manual-browse',{before,browsed,after:{source:(await source()).rows[0].rect[1],native:el('pm-lrc-row-0')[1]},engineBefore:startEngine.position,engineAfter:endEngine.position})
 }
 const sr=await source();const idx=sr.rows.findIndex(r=>r.text.includes('从这一行再听'));assert(idx>=0)
 await ref("document.querySelectorAll('.playing-music .lyric-row')["+idx+"].click()");await hit('pm-lrc-row-2')
 await until(async()=>{const s=await source(),n=ui().playingStage; return s.time?.startsWith('0:09')&&Math.abs(engine().position-9)<1&&n.active===2},'click a lyric and seek the actual engine',7000)
 record('lyric-seek',{time:(await source()).time,engine:engine().native,active:ui().playingStage.active})
 // The time chip is a label. Editing starts from the page context menu.
 await ref("document.querySelector('.playing-music').dispatchEvent(new MouseEvent('contextmenu',{bubbles:true,clientX:240,clientY:145}))")
 await until(()=>ref("[...document.querySelectorAll('.player-appearance-menu button')].some(x=>x.textContent.includes('个性化歌词'))"),'source stage context menu')
 call('--client-right-click',nw.hwnd,nw.pid,Math.round(240*z),Math.round(145*z))
 await require('./gpui-lyric-editor-parity.cjs')({ref,sclick,hit,el,call,nw,sw,ui,source,record,until,captureOne,output,nativeProfile,referenceProfile,sleep})
 await next('Night Crossing');await scene('playing-second-art','Night Crossing',true)
 await sclick('.playing-music .track-album [role=button]');await hit('playing-cover-album')
 await until(()=>!el('playing-cover-frame')&&ui()?.detailSection==='albumDetail'&&ui()?.searchLibraryDetail?.id?.includes('night harbor'),'opened native album from currently playing track',7000)
 await until(()=>ref("!document.querySelector('.playing-music .track-title')&&document.body.innerText.includes('Night Harbor')"),'source release opened');
 record('playing-opened-album',{native:ui().searchLibraryDetail,source:await ref("document.body.innerText.slice(0,700)")})
}
