'use strict'
// The original Vue page, podcast store, queue submission/relevance code, RSS service,
// and shipped native decoder. Only the Electron core-IPC and queue-storage boundary
// are fixture ports. Bridge is acknowledged before any playback.
const fs = require('node:fs'),
  path = require('node:path'),
  { createRequire } = require('node:module'),
  { pathToFileURL } = require('node:url'),
  { execFileSync } = require('node:child_process')
async function main() {
  const [source, input, out] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(out, { recursive: false })
  const req = createRequire(path.join(source, 'package.json')),
    abs = (p) => JSON.stringify(path.join(source, p).replaceAll('\\', '/'))
  const es = req('esbuild')
  await es.build({
    stdin: {
      contents: `import ${abs('src/adapters-node/index.ts')};export {CoreStreamsService} from ${abs('src/core/streams/service.ts')};export {RadioMediaService} from ${abs('src/core/streams/radioMediaService.ts')}`,
      resolveDir: source
    },
    platform: 'node',
    target: 'node22',
    format: 'esm',
    outfile: path.join(out, 'streams.mjs'),
    bundle: true,
    packages: 'external'
  })
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const entry = path.join(out, 'original.mjs')
  fs.writeFileSync(
    entry,
    `
import {createApp, h} from 'vue'
import NoticeHost from ${abs('src/renderer/src/components/AppNoticeHost.vue')}
import {useAppNoticeStore} from ${abs('src/renderer/src/stores/useAppNoticeStore.ts')}
import Page from ${abs('src/renderer/src/components/RadioPodcastPage.vue')}
import ${abs('src/renderer/src/assets/main.css')}
import {resolveAppAccentColor} from ${abs('src/shared/appAccent.ts')}
import {TWILIGHT_DEFAULT_THEME,themeTokensToCssVariables,createThemeAccentTokenOverrides} from ${abs('src/shared/theme.ts')}
import {useCoreConnection} from 'fixture-core'
window.setPodcastAccent=(key)=>{const base=TWILIGHT_DEFAULT_THEME.variants.dark.tokens;const overrides=createThemeAccentTokenOverrides(resolveAppAccentColor(key),'dark',base['surface.app']);for (const [k,v] of Object.entries(themeTokensToCssVariables({...base,...overrides}))) document.documentElement.style.setProperty(k,v)}
window.setPodcastAccent('blue')
window.noticeHistoryPanel=(open)=>useAppNoticeStore().setCenterOpen(open);const core=useCoreConnection();window.refreshCoreSnapshot=()=>core.attach();await core.attach();createApp({render:()=>h('div',[h(Page),h(NoticeHost)])}).mount('#app')
`.replace(
      "await core.attach();createApp({render:()=>h('div',[h(Page),h(NoticeHost)])}).mount('#app')",
      "core.attach().then(()=>createApp({render:()=>h('div',[h(Page),h(NoticeHost)])}).mount('#app'))"
    )
  )
  const virtual = {
    core: `import {ref} from 'vue';const state=ref(null);const call=async(method,name,p)=>{const r=await window.fixture.call(method,name,p); state.value={phase:'fixture',streams:r.status,queue:null};return r.value};export const useCoreConnection=()=>({state,attach:()=>call('snapshot','',{}),command:(n,p)=>call('command',n,p),query:(n,p)=>call('query',n,p),subscribe:()=>()=>{}})`,
    player: `import { ref } from 'vue';import { useCoreConnection } from 'fixture-core';import {createCorePlayerQueue} from ${abs('src/renderer/src/stores/player/corePlayerQueue.ts')};const track=ref(null);export function usePlayerStore(){return {...createCorePlayerQueue(useCoreConnection(),e=>console.error(e)),currentTrack:track};}`,
    radio: `import {ref} from 'vue';const stations=ref([]);export const useRadioStore=()=>({stations,busy:ref(false),error:ref(''),ensureLoaded:async()=>{}})`,
    downloads: `import {ref} from 'vue'; const tasks=ref([]); export const useDownloadTasks=()=>({tasks})`,
    emptyTasks: `export default {render:()=>null}`,
    loc: `export const useDomTrackLocator=()=>{}`
  }
  await build({
    configFile: false,
    root: source,
    plugins: [
      {
        name: 'isolated-podcast-host',
        enforce: 'pre',
        resolveId(id) {
          const x = id.replaceAll('\\\\', '/')
          if (
            x === 'fixture-core' ||
            /\/stores\/coreConnection(?:\.ts)?$/.test(x) ||
            /\.\/coreConnection\.ts$/.test(x)
          )
            return '\0core'
          if (x.includes('/stores/usePlayerStore')) return '\0player'
          if (x.includes('/stores/useRadioStore')) return '\0radio'
          if (x.includes('/stores/useDownloadTasks')) return '\0downloads'
          if (x.endsWith('/TaskCenter.vue') || x.endsWith('/DownloadResultActions.vue'))
            return '\0emptyTasks'
          if (x.includes('/composables/useDomTrackLocator')) return '\0loc'
        },
        load(id) {
          if (id.startsWith('\0') && virtual[id.slice(1)]) return virtual[id.slice(1)]
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        '@renderer': path.join(source, 'src/renderer/src')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(out, 'bundle'),
      emptyOutDir: false,
      lib: { entry, name: 'PodcastRef', formats: ['iife'], fileName: 'original' }
    }
  })
  const names = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'index.html'),
    `<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><link rel="stylesheet" href="bundle/${names.find((n) => n.endsWith('.css'))}"><style>body{margin:0;background:#18191b;color:#eee;font:14px/1.5 system-ui,Microsoft YaHei,sans-serif}#app{height:100vh;overflow:auto}</style><div id="app"></div><script src="bundle/${names.find((n) => n.endsWith('.js') || n.endsWith('.cjs'))}"></script></html>`
  )
  fs.writeFileSync(
    path.join(out, 'preload.cjs'),
    "const {ipcRenderer,contextBridge}=require('electron');contextBridge.exposeInMainWorld('fixture',{call:(m,n,p)=>ipcRenderer.invoke('podcast-fixture',m,n,p)})"
  )
  fs.writeFileSync(
    path.join(out, 'server.cjs'),
    `const {parentPort,workerData}=require('node:worker_threads'),fs=require('node:fs'),http=require('node:http');const wav=fs.readFileSync(workerData.wav),feed=fs.readFileSync(workerData.feed,'utf8');const s=http.createServer((q,r)=>{const base='http://127.0.0.1:'+s.address().port;
 if(q.url==='/feed.xml'){r.setHeader('content-type','application/rss+xml; charset=utf-8');return r.end(feed.replace(/http:\\/\\/127\\.0\\.0\\.1:\\d+/g,base))}
 if(!/^\\/(first|middle|last|broken)\\.wav$/.test(q.url)){r.writeHead(404);return r.end()}const data=q.url==='/broken.wav'?Buffer.from('unavailable'):wav,range=/^bytes=(\\d+)-(\\d*)$/.exec(q.headers.range||''),a=range?Number(range[1]):0,b=range&&range[2]?Math.min(Number(range[2]),data.length-1):data.length-1;
 if(a>b){r.writeHead(416);return r.end()}const h={'content-type':'audio/wav','content-length':b-a+1,'accept-ranges':'bytes'};if(range)h['content-range']='bytes '+a+'-'+b+'/'+data.length;r.writeHead(range?206:200,h);r.end(data.subarray(a,b+1));});s.listen(0,'127.0.0.1',()=>parentPort.postMessage('http://127.0.0.1:'+s.address().port));`
  )
  fs.writeFileSync(
    path.join(out, 'capture.cjs'),
    `
const {app,BrowserWindow,ipcMain}=require('electron'),fs=require('node:fs'),path=require('node:path'),{Worker}=require('node:worker_threads'),{pathToFileURL}=require('node:url'),assert=require('node:assert/strict'),crypto=require('node:crypto')
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');
app.whenReady().then(async()=>{const server=new Worker(path.join(__dirname,'server.cjs'),{workerData:{wav:${JSON.stringify(path.join(input, 'silent.wav'))},feed:${JSON.stringify(path.join(input, 'feed.xml'))}}});const base=await new Promise(r=>server.once('message',r));const dir=path.join(__dirname,'data');fs.mkdirSync(dir)
const {CoreStreamsService,RadioMediaService}=await import(pathToFileURL(path.join(__dirname,'streams.mjs')).href);const repo=new RadioMediaService({userDataPath:dir,fetchFeed:async u=>{assert.equal(u,base+'/feed.xml');return {status:200,body:await(await fetch(u)).text()}}});let seq=0,staged=null,queue=[]
const core=new CoreStreamsService({repository:repo,preferences:{coreStateRead:async()=>({revision:1,rows:[{key:'defaultPlaybackRate',value:1.25}]}),coreStateWrite:async()=>2},now:()=>Date.now(),newId:()=>crypto.randomUUID(),timers:{setInterval:()=>0,clearInterval:()=>{}},changed(){},failed(e){console.error(e)}});await core.initialize();await core.activate();
const engine=require(${abs('resources/audio-engine/twilight_audio_node.node')});engine.SetOutputBackend('bridge-pcm');engine.SetOutputDevice('48000/2');engine.SetPlaybackRate(1.25);const info=()=>JSON.parse(engine.GetPlaybackInfo());assert.equal(info().outputInfo.actualBackend,'bridge-pcm')
let receipts=[];const state=()=>core.state();const episodes=(id)=>core.episodes(id,{revision:state().podcastRevision}).items;
ipcMain.handle('podcast-fixture',async(_e,m,n,p)=>{let v=null;if(m==='query'){if(n==='podcasts.subscriptions')v=core.subscriptions(p);else if(n==='podcasts.episodes')v=core.episodes(p.id,p);else throw Error('Unexpected query '+n)}
if(m==='command'){if(n==='podcasts.subscribe'){v=await core.subscribe(p.feedUrl||p.url,p.revision);for(const [guid,position]of [['middle',7],['last',31]]){const {track}=core.playback({kind:'podcast',revision:state().podcastRevision,id:v.id,guid});core.observe(track,{state:'playing',position});await core.flush();core.observe(track,{state:'paused',position});await core.flush();}v={...v,state:state()}}
else if(n==='podcasts.edit')v=await core.podcastEdit(p);else if(n==='queue.submit'){
if(p.kind==='begin'){staged={index:p.selectedIndex,position:p.position||0,ids:[],id:'test-'+(++seq)};v={id:staged.id,sequence:0}}
else if(p.kind==='append'){staged.ids.push(...p.items.map(x=>{assert.equal(x.source,'podcast');return x.id}));v={id:staged.id,sequence:p.sequence}}
else if(p.kind==='commit'){const tracks=core.savedStreams();const native=staged.ids.map((id,i)=>{const tr=tracks.get("podcast:"+id);if(!tr)throw Error('unknown id '+id);return {trackId:id,queueEntryId:id,source:tr.streamUrl,durationSeconds:tr.duration,title:tr.title}});assert(native.every(x=>x.source.startsWith(base+'/')));engine.LoadQueue(JSON.stringify(native),staged.index);engine.Play(native[staged.index].source,staged.position);engine.SetPlaybackRate(1.25);queue=native;const fact=info();assert.equal(fact.outputInfo.actualBackend,'bridge-pcm');const pcm=engine.PullBridgeAudio(1024);assert.equal(pcm.sampleRate,48000);assert.equal(pcm.channels,2);assert(pcm.frames>0&&pcm.audio.byteLength>0&&pcm.playing);receipts.push({ids:staged.ids,index:staged.index,position:staged.position,source:fact.source,rate:fact.playbackRate,codec:fact.codec,actualOutput:fact.outputInfo.actualBackend,playedFrames:pcm.frames,bytes:pcm.audio.byteLength});v={}}
else throw Error('unexpected submit '+p.kind)}
else throw Error('Unexpected command '+n)} return {value:v,status:state()}})
const w=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1300,height:840,useContentSize:true,webPreferences:{offscreen:true,backgroundThrottling:false,sandbox:true,preload:path.join(__dirname,'preload.cjs')}});w.webContents.setAudioMuted(true);w.webContents.on('console-message',(_,x)=>console.log(x.message));const js=s=>w.webContents.executeJavaScript(s);const sleep=t=>new Promise(r=>setTimeout(r,t));const wait=async(expr)=>{let t=Date.now()+13000;while(Date.now()<t){try{if(await js(expr))return}catch{}await sleep(100)}throw Error('renderer timed out '+expr+' '+await js('document.body.innerText.slice(-700)'))};const snap=async name=>{assert(!w.isVisible()&&!w.isFocused());await sleep(200);fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await w.webContents.capturePage(undefined,{stayHidden:true})).toPNG())}
await w.loadURL(pathToFileURL(path.join(__dirname,'index.html')).href);await wait('document.querySelector(".tabs button")');await js('document.querySelectorAll(".tabs button")[1].click()');await wait('document.querySelector("#podcast-feed-url")');await snap('empty-default');const defaultColor=await js('getComputedStyle(document.querySelector(".tabs .active")).backgroundColor');await js("window.setPodcastAccent('amber')");await snap('empty');await js('var e=document.querySelector("#podcast-feed-url");e.value='+JSON.stringify(base+'/feed.xml')+';e.dispatchEvent(new Event("input",{bubbles:true}));document.querySelector(".podcast-subscribe-form .primary").click()');await wait('document.querySelector(".subscription-open")');await js('document.querySelector(".subscription-open").click()');await wait('document.querySelectorAll(".episode-actions button").length===4');await snap('subscribed');
const geometry=()=>js(\`(()=>{let r={}; for (const [id,sel] of Object.entries({subscribe:'.podcast-subscribe-form .primary',refresh:'.podcast-subscribe-form button:last-child',open:'.subscription-open',episodeRefresh:'.episode-header button',episode:'.episode-list li',play:'.episode-actions button'})){const el=document.querySelector(sel);const b=el.getBoundingClientRect();r[id]=[b.x,b.y,b.width,b.height]}return {...r,badges:[...document.querySelectorAll('.badge.progress')].map(x=>x.textContent),color:getComputedStyle(document.querySelector('.tabs .active')).backgroundColor}})()\`);
const wide=await geometry();const playPoint=await js("(()=>{const r=document.querySelectorAll('.episode-actions button')[1].getBoundingClientRect();return {x:Math.round(r.x+10),y:Math.round(r.y+r.height/2)}})()");w.webContents.sendInputEvent({type:'mouseMove',...playPoint});await snap('hover');
assert(!w.isVisible()&&!w.isFocused());w.setContentSize(620,840);await wait('window.innerWidth===620');const narrow=await geometry();assert(narrow.refresh[1]>narrow.subscribe[1]&&narrow.episodeRefresh[1]>narrow.open[1]);await snap('narrow');
await js("document.querySelector('.radio-podcast-page').scrollTop=560");await snap('narrow-episodes');w.setContentSize(1300,840);await wait('window.innerWidth===1300');await js("document.querySelector('.radio-podcast-page').scrollTop=0");

await js('document.querySelectorAll(".episode-actions button")[1].click()');let until=Date.now()+5000;while(receipts.length<1&&Date.now()<until)await sleep(40);assert.equal(receipts[0].index,1);assert.equal(receipts[0].position,7);assert.equal(receipts[0].ids.length,4);await snap('middle-playing');
let played=0; const deadline=Date.now()+6500;while(info().position<12 && Date.now()<deadline){const packet=engine.PullBridgeAudio(2048);played+=packet.frames;await sleep(8)}
const observed=info();assert(observed.position>=12 && observed.outputInfo.actualBackend==='bridge-pcm');const selectedTrack=core.savedStreams().get('podcast:'+receipts[0].ids[1]);assert.equal(selectedTrack.source,'podcast');
core.observe(selectedTrack,{state:'playing',position:observed.position});await core.flush();await js('window.refreshCoreSnapshot()');await wait("document.querySelector('.badge.progress')?.textContent.trim() !== '进度 22%'");await snap('progress');
const badgeAfter=await js("document.querySelector('.badge.progress').textContent.trim()");engine.Next();const next=info();assert(next.source.endsWith('/last.wav'));await js('document.querySelectorAll(".episode-actions button")[2].click()');until=Date.now()+5000;while(receipts.length<2&&Date.now()<until)await sleep(40);assert.equal(receipts[1].position,0);engine.Stop();
await js('document.querySelector(".subscription-list .linkish").click()');await wait('!document.querySelector(".subscription-open") && !!document.querySelector(".app-notice .notice-action")');await snap('unsubscribed');
await js('document.querySelectorAll(".tabs button")[0].click();window.noticeHistoryPanel(true)');await wait('document.querySelector(".notice-records .notice-action")');await snap('notice-away');
await js('document.querySelector(".notice-records .notice-action").click()');await wait('document.querySelector(".notice-records")?.innerText.includes("已恢复订阅")');assert(await js('!!document.querySelector(".radio-workspace")'));await snap('notice-restored');
await js('window.noticeHistoryPanel(false);document.querySelectorAll(".tabs button")[1].click()');await wait('document.querySelector(".subscription-open")');await snap('restored-unselected');await js('document.querySelector(".subscription-open").click()');await wait('document.querySelectorAll(".episode-actions button").length===4');await snap('restored');
fs.writeFileSync(path.join(__dirname,'receipt.json'),JSON.stringify({queueSubmits:receipts,progress:{playedFrames:played,enginePosition:observed.position,badge:badgeAfter},layout:{wide,narrow,defaultColor},next:next.source,restored:episodes(core.subscriptions({revision:state().podcastRevision}).items[0].id),actualBackend:info().outputInfo.actualBackend},null,2));await core.shutdown();await server.terminate();w.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})
`
  )
  const native = path.join(source, 'resources/audio-engine')
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    windowsHide: true,
    stdio: 'inherit',
    timeout: 65000,
    env: { ...process.env, PATH: native + ';' + process.env.PATH, NO_PROXY: 'localhost,127.0.0.1' }
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
