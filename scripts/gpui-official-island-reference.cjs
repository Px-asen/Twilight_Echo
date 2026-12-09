'use strict'
// Render the original Vue DynamicIslandApp with its original normalization, layout and empty
// player bootstrap, in a hidden Electron OSR window (no user profile, sound or system input).
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
async function main() {
  const [source, output] = process.argv.slice(2).map((p) => path.resolve(p))
  fs.mkdirSync(output, { recursive: true })
  const req = createRequire(path.join(source, 'package.json'))
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const src = path.join(source, 'src')
  const file = (p) => JSON.stringify(path.join(src, p).replaceAll('\\', '/'))
  const entry = path.join(output, 'original.mjs')
  fs.writeFileSync(
    entry,
    `
import {createApp} from 'vue'
import Island from ${file('renderer/src/dynamic-island/DynamicIslandApp.vue')}
import {DEFAULT_DYNAMIC_ISLAND_CONFIG,normalizeDynamicIslandConfig,resolveDynamicIslandLayout} from ${file('shared/dynamicIsland.ts')}
import {EMPTY_MINI_PLAYER_STATE} from ${file('shared/miniPlayer.ts')}
let setup=normalizeDynamicIslandConfig(DEFAULT_DYNAMIC_ISLAND_CONFIG); const on={};
window.api={dynamicIsland:{onState:f=>(on.state=f,()=>{}),onLyrics:f=>(on.lyrics=f,()=>{}),onConfig:f=>(on.config=f,()=>{}),onExpanded:f=>(on.expanded=f,()=>{}),getBootstrap:async()=>({config:setup,layout:resolveDynamicIslandLayout(setup),expanded:false,state:{...EMPTY_MINI_PLAYER_STATE},lyrics:{lines:[]}}),setExpanded:async value=>{on.expanded(value)},command:()=>{} }}
window.setCase=(custom,expanded)=>{setup=normalizeDynamicIslandConfig(custom?{appearance:{backgroundColor:'#234567'},layout:{collapsedWidth:320},behavior:{motion:'off'}}:{});on.config({config:setup,layout:resolveDynamicIslandLayout(setup)});on.expanded(expanded);return resolveDynamicIslandLayout(setup)}
createApp(Island).mount('#app')`
  )
  await build({
    configFile: false,
    root: source,
    plugins: [
      {
        name: 'isolated-source-core',
        enforce: 'pre',
        resolveId(s) {
          if (/\/stores\/coreConnection(?:\.ts)?$/.test(s)) return '\0island-core'
        },
        load(id) {
          if (id === '\0island-core')
            return "import {ref} from 'vue';export const useCoreConnection=()=>({state:ref(null),status:ref(null),subscribe:()=>()=>{},attach:async()=>{},command:async()=>{}})"
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        '@renderer': path.join(src, 'renderer/src')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(output, 'bundle'),
      emptyOutDir: false,
      minify: false,
      lib: { entry, name: 'IslandReference', formats: ['iife'], fileName: 'original' }
    }
  })
  const names = fs.readdirSync(path.join(output, 'bundle'))
  fs.writeFileSync(
    path.join(output, 'reference.html'),
    `<!doctype html><html class="dynamic-island-document"><meta charset="utf-8"><link rel="stylesheet" href="bundle/${names.find((n) => n.endsWith('.css'))}"><style>html,body,#app{margin:0;width:100%;height:100%;background:transparent}</style><body class="dynamic-island-document"><div id="app"></div><script src="bundle/${names.find((n) => /\.js$|\.cjs$/.test(n))}"></script></body></html>`
  )
  fs.writeFileSync(
    path.join(output, 'capture.cjs'),
    `const {app,BrowserWindow}=require('electron'),path=require('node:path'),fs=require('node:fs');
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-renderer-backgrounding');app.whenReady().then(async()=>{
 const w=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,transparent:true,width:430,height:230,useContentSize:true,webPreferences:{offscreen:true,backgroundThrottling:false}});w.webContents.setAudioMuted(true);w.webContents.on('render-process-gone',(_,x)=>console.error('renderer gone',x));w.webContents.on('console-message',(_,x)=>console.log(x.message));
 await w.loadURL(require('node:url').pathToFileURL(path.join(__dirname,'reference.html')).href);const wait=ms=>new Promise(r=>setTimeout(r,ms));await wait(350);
 const rows=[];for(const [name,c,e] of [['collapsed',false,false],['custom',true,false],['expanded',true,true]]){
 const layout=await w.webContents.executeJavaScript('setCase('+c+','+e+')');w.setContentSize(layout.width,layout.height);await wait(500);
 if(w.isVisible()||w.isFocused())throw Error('source window became visible'); const im=await w.webContents.capturePage(undefined,{stayHidden:true});
 fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),im.toPNG());rows.push({name,layout,visible:w.isVisible()});}
 fs.writeFileSync(path.join(__dirname,'source.json'),JSON.stringify(rows,null,2));w.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})`
  )
  execFileSync(req('electron'), ['--no-sandbox', path.join(output, 'capture.cjs')], {
    windowsHide: true,
    timeout: 45000,
    stdio: 'inherit'
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
