'use strict'
// Render the original Vue component and the fixed package's own form and save command.
// Only a catalog fixture is linked. No wallpaper scripts, disks, registry, Node plugin
// APIs, media services or user profile are exposed to the original renderer.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
const { pathToFileURL } = require('node:url')
async function main() {
  const [source, plugin, out] = process.argv.slice(2).map((p) => path.resolve(p))
  const raw = fs.readFileSync(path.join(plugin, 'index.mjs'))
  assert.equal(
    createHash('sha256').update(raw).digest('hex'),
    'fe050d088733f42287fcf61524480fa5ebfe0355017f0f94545dcd0a39db37e7'
  )
  const s = raw.toString('utf8')
  const part = (a, b) => {
    const start = s.indexOf(a),
      end = s.indexOf(b, start)
    assert(start >= 0 && end > start)
    return s.slice(start, end)
  }
  fs.mkdirSync(out, { recursive: false })
  const req = createRequire(path.join(source, 'package.json'))
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const abs = (name) =>
    JSON.stringify(path.join(source, 'src/renderer/src', name).replaceAll('\\', '/'))
  const component = path.join(out, 'original.mjs')
  fs.writeFileSync(
    component,
    `
import { createApp, h, ref } from 'vue'
import Form from ${abs('components/settings-page/PluginSettingsFormView.vue')}
import { normalizePluginSettingsForm } from ${abs('components/settings-page/pluginSettingsForm.ts')}
import ${abs('assets/main.css')}
${part('const WE_APPID', 'const WWGL_DIR')}
${part('function filterWallpapers', '/* --------------------------- 本地媒体服务')}
const TYPE_LABEL={video:'视频',scene:'场景',web:'网页',application:'应用'}
const items=[], settings=new Map(), commands=new Map()
const findWeInstall=()=>null,ensureServer=()=>{},closeServer=()=>{},exists=()=>false
const scanWallpapers=()=>items,findWallpaper=id=>items.find(v=>v.id===id),notify=async()=>{},log=()=>{}
${part('async function persist()', 'export async function deactivate()')}
const ctx={settings:{get:async k=>settings.get(k),set:async(k,v)=>settings.set(k,v)},twilight:{ui:{register:async()=>{},onCommand:(k,v)=>commands.set(k,v)}}}
;(async()=>{await activate(ctx);const values=ref({}),form=ref(null)
 const update=async (result)=>{ const f=result.form||result;form.value=normalizePluginSettingsForm(f);values.value=Object.fromEntries(form.value.fields.map(i=>[i.key,i.value]));window.snapshot=f; }
 await update(await commands.get('we.settings')())
 const submit=async()=>update(await commands.get('we.settings.save')(values.value))
 createApp({setup:()=>()=>h('section',{class:'settings-page'},[h('h3','Wallpaper Engine 动态背景'),h(Form,{form:form.value,values:values.value,idPrefix:'we',busy:false,pending:false,onUpdate:(k,v)=>{values.value[k]=v},onSubmit:submit})])}).mount('#app')
 window.runCase=async(name)=>{ if(name==='no-selection')document.querySelector('.plugin-settings-submit').click()
 if(name==='scanned'){items.push({id:'clip',type:'video',title:'色彩练习',workshopid:''},{id:'web',type:'web',title:'网页样例',workshopid:''});await update(await commands.get('we.settings')())}}
})()
`
  )
  await build({
    configFile: false,
    root: source,
    plugins: [vue()],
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
      lib: { entry: component, name: 'WallpaperForm', formats: ['iife'], fileName: 'original' }
    }
  })
  const files = fs.readdirSync(path.join(out, 'bundle'))
  fs.writeFileSync(
    path.join(out, 'reference.html'),
    `<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><link rel="stylesheet" href="bundle/${files.find((n) => n.endsWith('.css'))}"><style>:root{color-scheme:dark;}body{margin:0;background:#17181b;color:#f3f3f4;padding:24px;font-family:Segoe UI,Microsoft YaHei,sans-serif}h3{margin:0 0 16px}input,select,button{font:inherit;color:inherit;background:#292a2e;border:1px solid #434448;border-radius:5px;padding:5px 8px}</style><body><div id="app"></div><script src="bundle/${files.find((n) => n.endsWith('.js') || n.endsWith('.cjs'))}"></script></body></html>`
  )
  fs.writeFileSync(
    path.join(out, 'capture.cjs'),
    `const {app,BrowserWindow,session}=require('electron'),path=require('node:path'),fs=require('node:fs');app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.whenReady().then(async()=>{session.defaultSession.webRequest.onBeforeRequest((request,cb)=>cb({cancel:/^https?:/.test(request.url)}));const w=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,width:900,height:540,useContentSize:true,webPreferences:{offscreen:true,backgroundThrottling:false,sandbox:true}});w.webContents.setAudioMuted(true);w.webContents.on('console-message',(_,m)=>console.log(m.message));await w.loadURL(require('node:url').pathToFileURL(path.join(__dirname,'reference.html')).href);for(const name of ['empty','no-selection','scanned']){await w.webContents.executeJavaScript('window.runCase('+JSON.stringify(name)+')');await new Promise(r=>setTimeout(r,300));if(w.isVisible()||w.isFocused())throw Error('visible');const pos=await w.webContents.executeJavaScript('({form:window.snapshot,elements:document.querySelectorAll("select,input").length})');if(pos.elements!==5)throw Error('missing controls');const im=await w.webContents.capturePage(undefined,{stayHidden:true});fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),im.toPNG());fs.writeFileSync(path.join(__dirname,name+'.json'),JSON.stringify(pos,null,2))}w.destroy();app.quit()}).catch(e=>{console.error(e);app.exit(1)})`
  )
  execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], {
    windowsHide: true,
    timeout: 45000,
    stdio: 'inherit'
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
