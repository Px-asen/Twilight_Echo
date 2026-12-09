'use strict'
// Render the unmodified distributed SDK page and its actual MessagePort client.
// The isolated parent supplies the same 27-album fixture as the native test.
const fs=require('node:fs'),path=require('node:path'),{app,BrowserWindow,protocol}=require('electron')
const out=path.resolve(process.argv.at(-2)),src=path.resolve(process.argv.at(-1),'sdk/examples/full-interface/ui')
fs.mkdirSync(out,{recursive:true});app.setPath('userData',fs.mkdtempSync(path.join(out,'profile-')))
protocol.registerSchemesAsPrivileged([{scheme:'sample',privileges:{standard:true,secure:true,supportFetchAPI:true,corsEnabled:true}}])
const host=(cover)=>{
 const arr=Array.from({length:27},(_,i)=>({id:'album-'+i,title:'Harbor '+String(i+1).padStart(2,'0'),artist:'Mira Chen',trackCount:2,coverUrl:i===0?cover:null,tracks:[0,1].map((n)=>({id:'wave-'+i+'-'+n,title:'Tide '+String(i+1).padStart(2,'0')+' / '+(n+1),artist:'Mira Chen',duration:31+n}))}))
 let count=0, port,queue=[],player={volume:.7,playing:false,loading:false,currentTime:0,duration:0,currentTrack:null},pref={}
 window.addEventListener('message',e=>{if(e.source!==document.querySelector('iframe').contentWindow)return;if(e.data?.type==='twilight-experience-tone'){document.querySelector('.experience-window').dataset.tone=e.data.tone==='night'?'night':'day';return}if(e.data?.type!=='twilight-experience-ready')return
 const channel=new MessageChannel();port=channel.port1;port.onmessage=async({data:{id,method,args}})=>{let value
 try{switch(method){case 'host.capabilities':value={methods:['library.list','library.album','library.search','player.state','player.queue','player.play','player.playQueue','player.toggle','player.previous','player.next','player.seek','player.volume','preferences.read','preferences.write','host.environment','host.exit','host.panel']};break
 case 'library.list':value={albums:arr.slice(args.offset,Math.min(count,args.offset+args.limit)),total:count};break
 case 'library.album':value=arr.find(a=>a.id===args.id);break
 case 'library.search':value={albums:arr.filter(a=>a.title.includes(args.query)),tracks:arr.flatMap(a=>a.tracks).filter(t=>t.title.includes(args.query))};break
 case 'player.queue':value=queue;break
 case 'player.state':value=player;break
 case 'player.play':{const tracks=args.albumId?arr.find(a=>a.id===args.albumId).tracks:arr.flatMap(a=>a.tracks).filter(t=>args.ids.includes(t.id));queue=tracks.map((t,i)=>({...t,queueEntryId:'q'+i}));player={...player,playing:true,currentTrack:queue.find(t=>t.id===args.id),duration:31};value=player;port.postMessage({event:'queue',value:{}});break}
 case 'preferences.read':value=pref;break
 case 'preferences.write':value=pref=args.value;break
 case 'host.environment':value={reducedMotion:false};break
 default:value=null}port.postMessage({id,value})}catch(e){port.postMessage({id,error:String(e)})}};port.start();e.source.postMessage({type:'twilight-experience-connect',bridgeVersion:2},'sample://collection',[channel.port2]);})
 window.seed=()=>{count=27;port.postMessage({event:'library',value:{}})}
}
const reference=path.resolve(process.argv.at(-1))
const hostStyle=fs.readFileSync(path.join(reference,'src/renderer/src/components/experience/ExperienceView.vue'),'utf8').split('<style scoped>')[1].split('</style>')[0]
const prime=fs.readFileSync(path.join(reference,'src/renderer/src/assets/primeicons.css'),'utf8').replace(/@font-face\s*\{[^}]+}/,"@font-face{font-family:primeicons;src:url(data:font/ttf;base64,"+fs.readFileSync(path.join(reference,'node_modules/primeicons/fonts/primeicons.ttf')).toString('base64')+") format('truetype')}")
const header='<header class="experience-chrome"><button aria-label="返回 Twilight Echo"><i class="pi pi-arrow-left"></i></button><span>完整界面开发示例</span><div class="experience-drag"></div><button aria-label="最小化"><i class="pi pi-minus"></i></button><button aria-label="最大化 / 还原"><i class="pi pi-window-maximize"></i></button><button aria-label="关闭"><i class="pi pi-times"></i></button></header>'
const html='<!doctype html><html><head><meta charset="utf-8"><style>*{box-sizing:border-box}body{margin:0}'+prime+hostStyle+'</style></head><body><section class="experience-window" data-tone="day" data-bridge="2">'+header+'<script>('+host.toString()+')('+JSON.stringify('data:image/svg+xml;base64,'+fs.readFileSync(path.join(__dirname,'sdk-collection-cover.svg')).toString('base64'))+')</script><iframe src="sample://collection/index.html"></iframe></section></body></html>'

app.whenReady().then(async()=>{
 protocol.handle('sample',req=>{const u=new URL(req.url),name=u.pathname.slice(1);if(u.host==='parent')return new Response(html,{headers:{'content-type':'text/html;charset=utf-8'}});if(!['index.html','app.js','bridge.js','app.css'].includes(name))return new Response('',{status:404});return new Response(fs.readFileSync(path.join(src,name)),{headers:{'content-type':name.endsWith('js')?'text/javascript':name.endsWith('css')?'text/css':'text/html;charset=utf-8'}})})
 const w=new BrowserWindow({width:1040,height:720,useContentSize:true,show:false,frame:false,webPreferences:{offscreen:true,backgroundThrottling:false,sandbox:true,contextIsolation:true,nodeIntegration:false}}),nap=ms=>new Promise(r=>setTimeout(r,ms));await w.loadURL('sample://parent/index.html')
 const page=()=>w.webContents.mainFrame.frames.find(f=>f.url.startsWith('sample://collection/')),js=t=>page().executeJavaScript(t),wait=async t=>{for(let i=0;i<100;i++){if(page()&&await js(t))return;await nap(45)}throw Error(t)}
 const shot=async id=>{await nap(100);await w.webContents.capturePage();await nap(80);fs.writeFileSync(path.join(out,id+'.png'),(await w.webContents.capturePage()).toPNG())}
 const click=async sel=>{await js('(()=>{const e=document.querySelector('+JSON.stringify(sel)+');e.scrollIntoView({block:"nearest"});e.click()})()');await nap(60)}

 await wait("document.querySelector('#status')?.innerText.startsWith('曲库为空')");await shot('00-empty');await w.webContents.executeJavaScript('window.seed()');await click('#refresh');await wait("document.querySelector('#status').innerText.includes('24 / 27')");await shot('01-library')
 await click('#more');await wait("document.querySelector('#status').innerText.includes('27 / 27')");await js('window.scrollTo(0,0)');await click('.album');await wait("!document.querySelector('#detail').hidden");await shot('02-detail')
 await js('window.scrollTo(0,0)');await click('#query');await js('document.querySelector("#query").value="Tide 01"');await click('#search');await wait("document.querySelector('#detail-title').textContent==='歌曲搜索结果'");await shot('03-search')
 await click('#tracks button');await wait("document.querySelector('#now-title').innerText.startsWith('Tide')");await shot('04-queue')
 await click('#theme');await wait('document.documentElement.dataset.tone==="night"');await shot('05-night');w.setContentSize(560,720);await shot('06-compact')
 fs.writeFileSync(path.join(out,'status.json'),JSON.stringify(await js('({status:document.querySelector("#status").innerText,title:document.querySelector("#now-title").innerText,tone:document.documentElement.dataset.tone})')));w.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})
