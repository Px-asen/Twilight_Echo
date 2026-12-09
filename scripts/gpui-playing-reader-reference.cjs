// Render the unmodified Electron PlayingMusic component with its own real CoreLyricsService
// test host. Only the provider adapter is held/rejected: the source loader owns status & retry.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
const {pathToFileURL}=require('node:url'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
async function run(){
 const [refDir,outDir]=process.argv.slice(2,4).map(x=>path.resolve(x))
 const plain=process.argv.includes('--plain-provider')
 const req=createRequire(path.join(refDir,'package.json')),root=path.join(refDir,'src/renderer/src')
 const orig=fs.readFileSync(path.join(root,'components/PlayingMusic.lyrics.behavior.test.ts'),'utf8')
 const fixture=orig.match(/return `(<!doctype html><html><head><meta charset="utf-8">\$\{stylesheet\}[\s\S]*?bundle\/\$\{bundleName\}"><\/script><\/body><\/html>)`/)
 assert(fixture,'source HTML host changed');fs.mkdirSync(outDir,{recursive:true})
 const stub='resolveProviderLyrics: async () => ({ lyrics: null, translatedLyrics: null })'
 const {build}=await import(pathToFileURL(req.resolve('vite')).href),vue=(await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
 const entry=path.join(outDir,'reader.ts'),bundle=path.join(outDir,'bundle')
 fs.writeFileSync(entry,`
 import '@renderer/assets/main.css'
 import {createApp,h} from 'vue'
 import {createPinia,setActivePinia} from 'pinia'
 import PlayingMusic from '@renderer/components/PlayingMusic.vue'
 import {installPlayingMusicCoreFixture} from '@renderer/components/playingMusicCore.fixture.mjs'
 import {useCoreConnection} from '@renderer/stores/coreConnection.ts'
 import {useSettingsStore} from '@renderer/stores/useSettingsStore.ts'
 window.startReader=async()=>{
  document.documentElement.dataset.theme='dark';const pinia=createPinia();setActivePinia(pinia);await installPlayingMusicCoreFixture()
  window.__settingsFixture.settings.nowPlayingBackground='solid';await useCoreConnection().attach();await useSettingsStore().loadSettings()
  let attempt=0
  window.providerRead=()=>++attempt===1?new Promise((_,reject)=>{window.failReader=()=>reject(new Error('disposable provider unavailable'))}):Promise.resolve({lyrics:null,translatedLyrics:null})
  if(${plain})window.providerRead=async()=>({lyrics:'潮汐写在沙面\\n夜色落在船沿',translatedLyrics:null})
  window.__coreFixture.select({id:'fixture-provider:reader',title:'Night Bloom',artist:'Echo Quartet',album:'Night Garden',
     duration:40,filePath:'',fileName:'',cover:null,lyrics:'',lyricsSource:null,source:'fixture-provider'})
  createApp({render:()=>h(PlayingMusic)}).use(pinia).mount('#app')
 }
 `)
 await build({configFile:false,logLevel:'error',root:refDir,plugins:[{name:'controlled-source-lyric-provider',enforce:'pre',transform(code,id){
  if(!id.endsWith('playingMusicCore.fixture.mjs'))return null;assert(code.includes(stub),'source provider fixture changed');return code.replace(stub,'resolveProviderLyrics: (...args) => window.providerRead(...args)')
 }},vue.default?vue.default():vue()],resolve:{alias:{'@renderer':root,vue:req.resolve('vue/dist/vue.esm-bundler.js'),pinia:path.join(path.dirname(req.resolve('pinia/package.json')),'dist/pinia.mjs')}},
 build:{outDir:bundle,emptyOutDir:false,minify:false,lib:{entry,formats:['iife'],name:'ReaderFixture',fileName:'reader'}}})
 const assets=fs.readdirSync(bundle);const js=assets.find(n=>n.endsWith('.iife.js')),css=assets.find(n=>n.endsWith('.css'));assert(js&&css)
 fs.writeFileSync(path.join(outDir,'reader.html'),fixture[1].replace('${stylesheet}','<link rel="stylesheet" href="bundle/'+css+'">').replace('${bundleName}',js))
 const runner=path.join(outDir,'capture.cjs')
 fs.writeFileSync(runner,`
 const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path')
 app.setPath('userData',path.join(__dirname,'source-test-profile'))
 app.whenReady().then(async()=>{
  const win=new BrowserWindow({width:1495,height:883,useContentSize:true,frame:false,show:false,webPreferences:{nodeIntegration:false,contextIsolation:false,offscreen:true,backgroundThrottling:false}})
  const js=s=>win.webContents.executeJavaScript(s);let facts={}
  const snap=async(key,check)=>{
   for(let i=0;i<150;i++){
    const s=await js("(()=>{const q=s=>document.querySelector(s),r=e=>e?[e.offsetWidth,e.offsetHeight]:null;return {text:q('.lyrics-pending')?.textContent.trim(),single:!!q('.layout--single'),cover:r(q('.cover-frame')),title:q('.track-title')?.textContent.trim(),backdrop:q('.playing-music')?.className,pendingY:q('.lyrics-pending')?.getBoundingClientRect().y}})()")
    if(check(s)){await js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');facts[key]=s;fs.writeFileSync(path.join(__dirname,'electron-'+key+'.png'),(await win.webContents.capturePage()).toPNG());return}
    await new Promise(r=>setTimeout(r,40))
   }
   throw Error(key+' timed out: '+await js('document.body.innerText') )
  }
  await win.loadURL(require('node:url').pathToFileURL(path.join(__dirname,'reader.html')).href);await js('window.startReader()')
  if(${plain}){
    const deadline=Date.now()+12000
    for(;;){
      const rows=await js("Array.from(document.querySelectorAll('.is-plain'),e=>({text:e.innerText,opacity:getComputedStyle(e).opacity,filter:getComputedStyle(e).filter,disabled:e.disabled,y:e.getBoundingClientRect().top}))")
      if(rows.some(r=>r.text.includes('潮汐写在沙面'))&&rows.some(r=>r.text.includes('夜色落在船沿'))){
        await new Promise(r=>setTimeout(r,500));fs.writeFileSync(path.join(__dirname,'plain-rows.json'),JSON.stringify(await js("Array.from(document.querySelectorAll('.is-plain'),e=>({text:e.innerText,opacity:getComputedStyle(e).opacity,filter:getComputedStyle(e).filter,disabled:e.disabled,y:e.getBoundingClientRect().top}))"),null,2))
        fs.writeFileSync(path.join(__dirname,'electron-plain.png'),(await win.webContents.capturePage()).toPNG());app.exit();return
      }
      if(Date.now()>deadline) throw Error('No plain lines: '+await js('document.body.innerText'));await new Promise(r=>setTimeout(r,80))
    }
  }
  await snap('loading',s=>s.text==='加载歌词…'&&!s.single);await js('window.failReader()')
  await snap('failed',s=>s.text==='歌词加载失败'&&!s.single);await snap('empty',s=>s.title==='Night Bloom'&&s.single)
  fs.writeFileSync(path.join(__dirname,'source-states.json'),JSON.stringify(facts,null,2));app.exit()
 }).catch(e=>{console.error(e);app.exit(1)})`)
 const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;execFileSync(req('electron'),['--no-sandbox',runner],{cwd:outDir,stdio:'inherit',windowsHide:true,env,timeout:40000})
}
run().catch(e=>{console.error(e);process.exitCode=1})
