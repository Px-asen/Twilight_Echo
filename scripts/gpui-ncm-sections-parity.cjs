'use strict'
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{execFileSync}=require('node:child_process')
const {evaluate}=require('./theme-visual-regression.cjs'),playlists=require('./gpui-ncm-playlists-parity.cjs')
const sleep=ms=>new Promise(r=>setTimeout(r,ms))
function sectionResponses(other,base){
  let subscribed=true, followed=false
  const picture=i=>base+'/jacket/'+(i%3)+'.png'
  const artist={id:73,name:'水岸三重奏',picUrl:picture(1),musicSize:3,albumSize:2}
  const album=i=>({id:71+i,name:i===0?'雾港现场':'收藏专辑 '+i,type:i%2===0?'Single':'EP',picUrl:picture(i),artists:[artist],size:3})
  const song=id=>({id,name:'湖面录音 '+id,ar:[artist],al:{id:71,name:'雾港现场',picUrl:picture(0)},dt:40000})
  return async function request(p,...args){
    const uri=p.split('?')[0]
    const k=name=>+(p.match(new RegExp('[?&]'+name+'=([^&]*)'))||[])[1]
    if(uri==='/album/sublist')return {code:200,data:Array.from({length:45},(_,i)=>album(i)),count:45,hasMore:false}
    if(uri==='/artist/sublist')return {code:200,data:subscribed?[artist]:[],count:subscribed?1:0,hasMore:false}
    if(uri==='/user/followeds')return {code:200,followeds:[{userId:41,nickname:'南岸听众',avatarUrl:picture(2),userType:0,followed}]}
    if(uri==='/user/record')return {code:200,weekData:[{song:song(6),playCount:9},{song:song(8),playCount:3}]}
    if(uri==='/album')return {code:200,album:album(0),songs:[song(700),song(808)]}
    if(uri==='/artist/songs')return {code:200,songs:[song(22),song(37)],more:false}
    if(uri==='/artist/album')return {code:200,hotAlbums:[album(0)],more:false}
    if(uri==='/artist/detail')return {code:200,data:{artist:{id:73,accountId:1234}}}
    if(uri==='/artist/desc')return {code:200,briefDesc:'水岸，器乐三重奏。'}
    if(uri==='/artist/detail/dynamic')return {code:200,data:{followed:subscribed}}
    if(uri==='/artist/sub'){subscribed=k('t')===1;return {code:200}}
    if(uri==='/follow'){followed=k('t')===1;return {code:200}}
    return other(p,...args)
  }
}
exports.prepare=async function(inputs){
  const setup=await playlists.prepare(inputs)
  try{for(const dir of [setup.referenceCwd,path.dirname(setup.native)]){
    const file=path.join(dir,'resources/plugins/ncm-provider/index.mjs'),src=fs.readFileSync(file,'utf8'),anchor=')(ncmApi.request,context.settings)}'
    const base=dir===setup.referenceCwd?setup.audioOrigins.reference:setup.audioOrigins.native;assert(src.includes(JSON.stringify(base)),'fixture and isolated audio origin agree');assert(src.includes(anchor))
    fs.writeFileSync(file,src.replace(anchor,()=>anchor+'\n  ncmApi={...ncmApi,request:('+sectionResponses.toString()+')(ncmApi.request,'+JSON.stringify(base)+')}' ))
  }return setup}catch(e){setup.close();throw e}
}
exports.check=async function({cdp,output,capture,env,captureOne,until,readCandidateState:ui,referenceWindow:sw,candidateWindow:nw}){
  const re=expr=>evaluate(cdp,expr),state=()=>ui()?.providerLibrary, sec=()=>state()?.sections
  const run=(...args)=>execFileSync(capture,args.map(String),{env,windowsHide:true,encoding:'utf8'})
  const record=(key,data)=>fs.writeFileSync(path.join(output,'ncm-sections-'+key+'.json'),JSON.stringify(data,null,2))
  const click=async(sel,contains)=>until(()=>re('(()=>{const b=[...document.querySelectorAll('+JSON.stringify(sel)+')].find(e=>!e.disabled&&(!'+JSON.stringify(contains||'')+'||e.textContent.includes('+JSON.stringify(contains||'')+')));if(!b)return false;b.scrollIntoView({block:"center",behavior:"instant"});b.click();return true})()'),sel+' '+(contains||''),12000)
  const has=(sel,txt='')=>until(()=>re('[...document.querySelectorAll('+JSON.stringify(sel)+')].some(e=>e.innerText.includes('+JSON.stringify(txt)+'))'),sel+' '+txt,16000)
  const z=nw.dpi/96
  const hit=async(id)=>{
    const fixed=id.startsWith('tb-')||id.startsWith('nav-')||id==='consent-decline'
    for(let step=0;step<38;step++){
      const v=ui(),b=v?.elements?.[id]?.[0]
      if(b&&b[2]>1&&b[3]>1){const y=b[1]+b[3]/2;if(fixed||y>=44&&y<v.height-86){run('--client-click',nw.hwnd,nw.pid,Math.round((b[0]+b[2]/2)*z),Math.round(y*z));return}
        run('--scroll',nw.hwnd,nw.pid,Math.round(700*z),Math.round(494*z),y>100?-600:600)
      } await sleep(220)
    } throw Error(id+' outside view: '+JSON.stringify(ui()?.elements?.[id]))
  }
  const back=async()=>{await click('.title-bar-back .back-btn');await hit('tb-back')}
  const pair=async(name)=>{await sleep(400);if(process.env.TWILIGHT_GPUI_NCM_LIST_INPUT_ONLY!=='1'){captureOne(sw,'electron-'+name);captureOne(nw,'gpui-'+name)}}
  let stage='open'
  try{
    await cdp.send('Page.enable')
    await re('if(globalThis.__twilightReferenceDate)globalThis.Date=globalThis.__twilightReferenceDate;window.api.core.onMessage(({message})=>{if(message.kind==="state"&&message.snapshot.queue){const {total,index}=message.snapshot.queue;window.__ncmSectionQueue={total,index}}});document.querySelector("dialog.metadata-setup[open] button")?.click();document.querySelector("[aria-label=展开导航]")?.click();document.querySelector(".menu-group-toggle[aria-label=流媒体音乐][aria-expanded=false]")?.click();true')
    await click('[data-page-id=library]')
    if(ui()?.elements?.['consent-decline'])await hit('consent-decline')
    if(!ui()?.menuOpen)await hit('tb-menu')
    if(!ui()?.expandedGroups?.includes('streaming'))await hit('nav-group-streaming')
    await hit('nav-child-library');if(ui()?.menuOpen)await hit('tb-menu')
    await has('.saved-grid button','雾港现场');await until(()=>sec()?.savedCount===45,'45 saved albums');await pair('ncm-personal-library')
    stage='saved albums'
    await click('.saved-music button','显示更多');await hit('ncm-saved-more')
    await until(()=>sec()?.savedVisible===80,'saved visible expansion');assert.equal(await re('document.querySelectorAll(".saved-grid button").length'),45)
    await click('.ncm-album-options label','单曲');await hit('ncm-release-Single')
    await until(()=>sec()?.filter==='Single','native release-type filter');await has('.ncm-album-count','23 / 45');await pair('ncm-saved-albums')
    await click('.saved-grid button','雾港现场');await hit('ncm-album-71');await has('.stage-title','雾港现场');await until(()=>state()?.count===2,'native saved album recordings')
    await pair('ncm-saved-album-detail');await back()
    stage='fans'
    await click('.stat-badge','粉丝');await hit('ncm-followeds');await has('.stage-person-card','南岸听众');await until(()=>sec()?.stage?.rows===1,'native fans');await pair('ncm-fans')
    await click('.stage-person-card','南岸听众');await hit('ncm-people-41');await has('.stage-collection-card','电台选曲');await until(()=>sec()?.stage?.id===41&&sec()?.stage?.rows>0,'fan playlists')
    await click('.stage-actions button','关注');await hit('ncm-stage-follow');await until(()=>sec()?.stage?.followed===true,'native follow receipt');await has('.stage-actions button','取消关注');await pair('ncm-fan-playlists')
    await click('.stage-collection-card','电台选曲');await hit('ncm-playlist-31');await has('.stage-title','电台选曲');await until(()=>state()?.count===3,'fan nested playlist')
    await back();await until(()=>sec()?.stage?.id===41&&state()?.detail==null,'back to fan')
    // The reference retains signed browse snapshots. Wait for its own return,
    // not the (often earlier) native one, before requesting the next back.
    await has('.social-stage[data-kind=user_playlists] .stage-title','南岸听众')
    const referenceReturn=async(sel,child)=>{
      let ready=true;try{await until(()=>re('document.querySelector('+JSON.stringify(sel+' '+child)+')!=null'),sel+' restored members',3000)}catch{ready=false}
      return {ready,display:await re('document.querySelector('+JSON.stringify(sel)+')?.innerText')}
    }
    const userReturn=await referenceReturn('.social-stage[data-kind=user_playlists]','button.stage-collection-card:not(.skeleton-card)')
    await back();await has('.social-stage[data-kind=user_list] .stage-title','粉丝')
    const fansReturn=await referenceReturn('.social-stage[data-kind=user_list]','button.stage-person-card:not(.skeleton-card)')
    await until(()=>sec()?.stage?.rows===1&&sec()?.frames?.at(-1)==='Followers','native restored fan list')
    record('nested-returns',{reference:{userReturn,fansReturn},native:sec()});await back();await has('.saved-music header','我收藏的')
    stage='artist'
    await click('.saved-music header button','歌手');await hit('ncm-saved-Artists');await has('.saved-grid button','水岸三重奏');await hit('ncm-artist-73');await click('.saved-grid button','水岸三重奏')
    await has('.stage-title','水岸三重奏');await until(()=>sec()?.stage?.followed===true&&state()?.count===2,'native artist tracks and state')
    await click('.stage-tab','专辑');await hit('ncm-artist-Albums');await has('.stage-collection-card','雾港现场');await pair('ncm-artist-albums');await back()
    stage='recent'
    await click('.recent-card');await hit('ncm-recent');await has('.recent-source-trigger');await until(()=>sec()?.songs?.startsWith('Recent(')&&!state()?.busy,'filtered native recent');await pair('ncm-personal-recent');await back()
    stage='ranking'
    await click('.ranking-card');await hit('ncm-ranking');await has('.stage-title','听歌排行');await until(()=>sec()?.songs==='Ranking'&&state()?.count===2,'provider week fallback')
    await click('.stage-actions button','播放全部');await hit('stream-play-all')
    await until(()=>ui()?.queue?.total===2&&ui()?.queue?.current_index===0,'native ranking playback');await until(()=>re('window.__ncmSectionQueue?.total===2&&window.__ncmSectionQueue.index===0'),'reference ranking playback');await pair('ncm-personal-ranking')
    record('opened',{state:state(),source:await re('document.body.innerText.slice(-1400)')})
  }catch(e){record('failure',{stage,error:String(e),native:ui(),source:await re('document.body.innerText.slice(0,3800)').catch(String)});throw e}
}
