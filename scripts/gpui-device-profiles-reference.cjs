'use strict'
// Original profile panel/editor in an invisible Electron window. The core boundary
// uses a durable fixture store; it never opens an engine or a hardware device.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')

async function main() {
  const [sourceArg, fixtureArg, outputArg] = process.argv.slice(2)
  if (!sourceArg || !fixtureArg || !outputArg)
    throw new Error('Usage: node scripts/gpui-device-profiles-reference.cjs <Electron source> <native fixture.json> <new output>')
  const source = path.resolve(sourceArg)
  const output = path.resolve(outputArg)
  if (fs.existsSync(output)) throw new Error('Use a new reference output directory')
  const fixture = JSON.parse(fs.readFileSync(path.resolve(fixtureArg), 'utf8'))
  const nativeFrame = fs.readFileSync(path.join(path.dirname(path.resolve(fixtureArg)), 'gpui-initial.png'))
  const viewport = { width: nativeFrame.readUInt32BE(16), height: nativeFrame.readUInt32BE(20) }
  fs.mkdirSync(output, { recursive: true })
  fs.writeFileSync(path.join(output, 'fixture.json'), JSON.stringify(fixture, null, 2))
  const req = createRequire(path.join(source, 'package.json'))
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const root = path.join(source, 'src/renderer/src')
  const store = path.join(output, 'reference-store.mjs')
  fs.writeFileSync(store, `
import { ref } from 'vue'
import { normalizeAudioDeviceProfile } from ${JSON.stringify(path.join(source, 'src/shared/audioDeviceProfiles.ts'))}
const state = ref({ audioRevision:0 })
let snapshot = window.profileRead() || structuredClone(window.profileFixture)
let revision = 0
function unavailable() {
  snapshot.unavailable = {}
  for (const p of snapshot.profiles) {
    if (p.processing.dsdRoute.enabled && p.processing.dsdRoute.device &&
        !snapshot.devices.some(d=>d.id===p.processing.dsdRoute.device))
      snapshot.unavailable[p.id]='DSD 独立路由设备未连接'
  }
}
const core = {
  state,
  async query(name) {
    if(name!=='audio.profiles') throw Error('Unexpected query: '+name)
    return {revision,profiles:structuredClone(snapshot)}
  },
  async command(name,request) {
    if(name!=='audio.profiles.edit'||request.revision!==revision) throw Error('Invalid profile command/revision')
    const edit=request.edit
    if(edit.kind==='remove') snapshot.profiles=snapshot.profiles.filter(p=>p.id!==edit.id)
    else if(edit.kind==='save') {
      const p=normalizeAudioDeviceProfile(edit.profile)
      if(!p) throw Error('Original profile normalizer rejected draft')
      const index=snapshot.profiles.findIndex(v=>v.id===p.id)
      if(index<0)snapshot.profiles.push(p);else snapshot.profiles[index]=p
    } else throw Error('Only profile saves and removals are permitted by this fixture')
    unavailable();window.profileWrite(snapshot);revision++;state.value={audioRevision:revision}
  }
}
window.profileEvidence=()=>structuredClone(snapshot)
window.profileFixtureState=(kind)=>{
  if(kind==='disconnected')snapshot.devices=snapshot.devices.filter(d=>d.backend!=='asio')
  if(kind==='inherited'){
    snapshot.devices=structuredClone(window.profileFixture.devices)
    snapshot.current.processing.dsdRoute.backend=''
    snapshot.current.processing.dsdRoute.device=''
  }
  unavailable();revision++;state.value={audioRevision:revision}
}
export const useCoreConnection=()=>core
export const useAudioOutputDspStore=()=>({refreshAudioOutputState:async()=>{}})
`)
  const entry = path.join(output, 'reference-entry.mjs')
  fs.writeFileSync(entry, `
import {createApp,h} from 'vue'
import Panel from ${JSON.stringify(path.join(root, 'components/settings-page/AudioDeviceProfilesPanel.vue'))}
import ${JSON.stringify(path.join(root, 'assets/main.css'))}
createApp({render:()=>h(Panel)}).mount('#app')
`)
  await build({
    configFile: false,
    root: source,
    logLevel: 'error',
    plugins: [
      {
        name: 'isolated-profile-boundary',
        enforce: 'pre',
        resolveId(id) {
          if (/\/(coreConnection|useAudioOutputDspStore)(?:\.ts)?$/.test(id)) return store
          if (id.endsWith('/useLocale.ts')) return '\0profile-locale'
          return null
        },
        load(id) {
          if (id === '\0profile-locale') return "export const currentLocale=()=> 'zh-CN'"
          return null
        }
      },
      vue()
    ],
    resolve: { alias: { '@renderer': root, vue: req.resolve('vue/dist/vue.esm-bundler.js') } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(output, 'bundle'), emptyOutDir: false, minify: false,
      lib: { entry, name: 'DeviceProfilesReference', formats: ['iife'], fileName: 'reference' }
    }
  })
  const files = fs.readdirSync(path.join(output, 'bundle'))
  fs.writeFileSync(path.join(output, 'index.html'), `<!doctype html>
<html data-theme="dark" data-te-motion="off"><head><meta charset="utf-8">
${files.filter(f=>f.endsWith('.css')).map(f=>`<link rel="stylesheet" href="bundle/${f}">`).join('')}
<style>html,body{margin:0;height:100%;background:#121212;color:#f3f3f3;font:14px "Segoe UI",sans-serif}*{box-sizing:border-box}body{overflow:auto}#app{padding:24px}</style>
</head><body><div id="app"></div><script>
const fs=require('node:fs'),path=require('node:path');
const root=${JSON.stringify(output).replaceAll('<','\\u003c')};
window.profileFixture=${JSON.stringify(fixture).replaceAll('<','\\u003c')};
window.profileRead=()=>{const file=path.join(root,'profiles.json');return fs.existsSync(file)?JSON.parse(fs.readFileSync(file,'utf8')):null};
window.profileWrite=value=>fs.writeFileSync(path.join(root,'profiles.json'),JSON.stringify(value,null,2));
</script><script src="bundle/${files.find(f=>f.endsWith('.js'))}"></script></body></html>`)
  const runner = path.join(output, 'capture.cjs')
  fs.writeFileSync(runner, `
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict'),{pathToFileURL}=require('node:url')
app.on('window-all-closed',()=>{})
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration()
app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-renderer-backgrounding');app.commandLine.appendSwitch('disable-background-timer-throttling')
app.whenReady().then(async()=>{
  let win
  const records=[]
  const wait=()=>new Promise(r=>setTimeout(r,250))
  const open=async()=>{
    win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,...${JSON.stringify(viewport)},useContentSize:true,webPreferences:{offscreen:true,contextIsolation:false,nodeIntegration:true,backgroundThrottling:false}})
    win.webContents.setAudioMuted(true)
    win.webContents.on('console-message',e=>{if(e.level==='error')console.error(e.message)})
    await win.loadURL(pathToFileURL(path.join(__dirname,'index.html')).href);await win.webContents.executeJavaScript('document.fonts.ready');await wait()
  }
  const js=s=>win.webContents.executeJavaScript(s)
  const click=async text=>{await js('(()=>{const button=[...document.querySelectorAll("button")].find(b=>b.textContent.trim()==='+JSON.stringify(text)+');if(!button)throw Error("Button missing");button.scrollIntoView({block:"center"});button.click()})()');await wait()}
  const footer=async()=>{await js('(()=>{const hint=[...document.querySelectorAll(".profile-editor .hint")].find(e=>e.textContent.includes("DSD 独立路由"));if(!hint)throw Error("DSD route hint missing");hint.scrollIntoView({block:"center"})})()');await wait()}
  const snap=async name=>{
    await wait();assert(!win.isVisible()&&!win.isFocused())
    fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG())
    records.push({name,hidden:true,snapshot:await js('profileEvidence()'),text:await js('document.body.innerText')})
  }
  await open();await snap('initial')
  await click('从当前配置创建')
  const checkbox=async index=>{await js('document.querySelectorAll(".profile-editor input[type=checkbox]")['+index+'].click()');await wait()}
  await checkbox(1);assert.deepEqual(await js('[...document.querySelectorAll(".profile-editor input[type=checkbox]")].slice(1,3).map(i=>i.checked)'),[false,true])
  await checkbox(2);await checkbox(1);assert.deepEqual(await js('[...document.querySelectorAll(".profile-editor input[type=checkbox]")].slice(1,3).map(i=>i.checked)'),[true,false])
  await checkbox(2);await footer();await snap('create-route')
  await click('保存档案');await snap('saved')
  const before=await js('profileEvidence().profiles[0]')
  assert.equal(before.processing.dsdRoute.strictPassthrough,true);assert.equal(before.processing.dsdRoute.applyToPcmToDsd,false)
  await click('编辑')
  await js('(()=>{const input=document.querySelector(".profile-editor input");input.value="dsd2";input.dispatchEvent(new Event("input",{bubbles:true}))})()');await footer();await snap('edit-route')
  await click('保存档案');assert.equal((await js('profileEvidence().profiles[0]')).name,'dsd2')
  assert.deepEqual((await js('profileEvidence().profiles[0]')).processing.dsdRoute,before.processing.dsdRoute)
  win.destroy();await open();await snap('reopened')
  assert.equal((await js('profileEvidence().profiles[0]')).name,'dsd2')
  await click('编辑');await footer();await snap('reopened-route');await click('取消')
  await js('profileFixtureState("disconnected")');await wait();await snap('dsd-disconnected')
  assert.equal(await js('[...document.querySelectorAll("button")].find(b=>b.textContent.trim()==="应用").disabled'),true)
  await js('profileFixtureState("inherited")');await wait();await click('从当前配置创建');await footer();await snap('inherited-route')
  assert((await js('document.body.innerText')).includes('跟随主后端'));assert((await js('document.body.innerText')).includes('跟随主设备'))
  await click('取消');await click('编辑');await click('删除');await snap('delete-confirm')
  assert.equal(await js('!!document.querySelector(".profile-editor")'),true)
  await js('(()=>{const group=document.querySelector("[role=group]");[...group.querySelectorAll("button")].find(b=>b.textContent.trim()==="取消").click()})()');await wait()
  assert.equal((await js('profileEvidence().profiles')).length,1)
  assert.equal(await js('!!document.querySelector(".profile-editor")'),true)
  await click('删除');await click('确认删除');await footer();await snap('deleted-draft')
  assert.equal((await js('profileEvidence().profiles')).length,0)
  assert.equal(await js('!!document.querySelector(".profile-editor")'),true)
  await click('保存档案');assert.equal((await js('profileEvidence().profiles[0]')).name,'dsd2')
  fs.writeFileSync(path.join(__dirname,'reference.json'),JSON.stringify({hidden:true,inventoryFixture:true,viewport:${JSON.stringify(viewport)},persistence:'isolated fixture boundary store; original Vue panel and normalizer',records},null,2))
  win.destroy();app.exit(0)
}).catch(error=>{console.error(error);app.exit(1)})
`)
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: output, env, windowsHide: true, stdio: 'inherit', timeout: 60000
  })
  const receipt = JSON.parse(fs.readFileSync(path.join(output, 'reference.json'), 'utf8'))
  const expected = ['initial', 'create-route', 'saved', 'edit-route', 'reopened', 'reopened-route', 'dsd-disconnected', 'inherited-route', 'delete-confirm', 'deleted-draft']
  if (JSON.stringify(receipt.records.map(record => record.name)) !== JSON.stringify(expected))
    throw new Error('Reference capture did not complete all eight states')
  for (const name of expected) {
    if (!fs.statSync(path.join(output, `electron-${name}.png`)).size)
      throw new Error(`Missing captured frame: ${name}`)
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
