'use strict'
// Original Vue settings-form surface rendered from the original package workflow receipts.
// The separate source baseline proves file operations and durability; this proves form rendering.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
const [source, receiptPath, output] = process.argv.slice(-3).map((value) => path.resolve(value))
function fixture() {
  const receipt = JSON.parse(fs.readFileSync(receiptPath, 'utf8'))
  return { receipt, title:receipt.presentation?.title ?? '歌单文件桥接',
    intro:receipt.presentation?.intro ?? '把任意播放器保存的歌单导入为本地歌单',
    action:receipt.presentation?.action ?? 'importNow',
    controls:receipt.presentation?.controls ?? 10 }
}

async function prepare() {
  fs.mkdirSync(output, { recursive: false })
  const requireSource = createRequire(path.join(source, 'package.json'))
  const { build } = await import(pathToFileURL(requireSource.resolve('vite')).href)
  const vue = (await import(pathToFileURL(requireSource.resolve('@vitejs/plugin-vue')).href)).default
  const abs = (name) => JSON.stringify(path.join(source, 'src/renderer/src', name).replaceAll('\\', '/'))
  const {receipt,title,intro}=fixture()
  const entry = path.join(output, 'original.mjs')
  fs.writeFileSync(entry, `
import {createApp,h,ref,nextTick} from 'vue';
import Form from ${abs('components/settings-page/PluginSettingsFormView.vue')};
import {normalizePluginSettingsForm} from ${abs('components/settings-page/pluginSettingsForm.ts')};
import ${abs('assets/main.css')};
import ${abs('components/settings-page/SettingsPage.css')};
const records=${JSON.stringify(receipt.forms)},form=ref(null),values=ref({});
window.events=[];window.precisionEdits=[];const busy=ref(false);window.precisionBusy=x=>busy.value=x;
window.setCase=async label=>{const row=records.find(r=>r.label===label);form.value=normalizePluginSettingsForm(row.form);values.value=Object.fromEntries(form.value.fields.map(f=>[f.key,f.value]));await nextTick();return row.form};
await window.setCase('empty');
createApp({setup:()=>()=>h('section',{class:'settings-preview-page'},[
 h('h3',${JSON.stringify(title)}),h('p',{class:'intro'},${JSON.stringify(intro)}),
 h(Form,{form:form.value,values:values.value,idPrefix:'bridge',busy:busy.value,pending:false,
 onUpdate:(key,value)=>{values.value[key]=value;window.precisionEdits.push([key,value])},onSubmit:()=>window.events.push({type:'save',values:values.value}),
 onReset:()=>window.events.push({type:'reset'}),onAction:key=>window.events.push({type:'action',key,values:values.value})})
])}).mount('#app');
`)
  // The source component's setup is asynchronous only for the supplied snapshot initialization.
  fs.writeFileSync(entry, fs.readFileSync(entry, 'utf8').replace("await window.setCase('empty');", "window.setCase('empty');"))
  await build({ configFile: false, root: source, plugins: [vue()],
    resolve: { alias: { vue: requireSource.resolve('vue/dist/vue.esm-bundler.js'), '@renderer': path.join(source, 'src/renderer/src') } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: { outDir: path.join(output, 'bundle'), emptyOutDir: false,
      lib: { entry, name: 'OriginalPlaylistBridgeForm', formats: ['iife'], fileName: 'original' } }
  })
  const files = fs.readdirSync(path.join(output, 'bundle'))
  const cssPath = path.join(output, 'bundle', files.find(name => name.endsWith('.css')))
  fs.writeFileSync(cssPath, fs.readFileSync(cssPath, 'utf8').replaceAll('/font/', pathToFileURL(path.join(source, 'resources/font')).href + '/'))
  fs.writeFileSync(path.join(output, 'index.html'), `<!doctype html><html lang="zh-CN" data-theme="dark"><meta charset="utf-8"><link rel="stylesheet" href="bundle/${files.find(name => name.endsWith('.css'))}"><style>html{color-scheme:dark}html,body{box-sizing:border-box}body{margin:0;padding:24px;background:#17181b;color:#f3f3f4;font-family:Segoe UI,Microsoft YaHei,sans-serif}.settings-preview-page{position:relative;inset:auto;padding:0;max-width:952px;margin:auto;overflow:visible}h3{font-size:18px;margin:0 0 4px}.intro{font-size:13px;color:#a1a3ab;margin:0 0 18px}</style><body><div id="app"></div><script src="bundle/${files.find(name => /\.(js|cjs)$/.test(name))}"></script></body></html>`)
  const html = path.join(output, 'index.html')
  fs.writeFileSync(html, fs.readFileSync(html, 'utf8').replace('<meta charset=', '<head><meta charset=').replace('<body>', '</head><body>'))
  stageDefaultTheme(source, output)
  const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE
  execFileSync(requireSource('electron'), ['--no-sandbox', __filename, '--electron', source, receiptPath, output], {
    env, windowsHide: true, stdio: 'inherit', timeout: 60000
  })
}

async function render() {
  const { app, BrowserWindow, session } = require('electron')
  app.setPath('userData', path.join(output, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  await app.whenReady()
  session.defaultSession.webRequest.onBeforeRequest((request, next) => next({ cancel: /^https?:/.test(request.url) }))
  const {receipt,action,controls}=fixture()
  const [width,height]=receipt.presentation?.viewport ?? [1000,960]
  const window = new BrowserWindow({ show: false, focusable: false, skipTaskbar: true, frame: false, width, height,
    useContentSize: true, webPreferences: { sandbox: true, offscreen: true, backgroundThrottling: false } })
  window.webContents.setAudioMuted(true)
  await window.loadURL(pathToFileURL(path.join(output, 'index.html')).href)
  await window.webContents.executeJavaScript(applyDefaultTheme(output) + '.then(()=>true)')
  await window.webContents.executeJavaScript('document.fonts.ready.then(()=>true)')
  if (receipt.presentation?.precision) {await require('./fixtures/gpui-plugin-precision-source.cjs').exercise(window,output);window.destroy();app.quit();return}
  const records = []
  for (const {label} of receipt.forms) {
    await window.webContents.executeJavaScript(`window.setCase(${JSON.stringify(label)})`)
    await new Promise(resolve => setTimeout(resolve, 160))
    if (window.isVisible() || window.isFocused()) throw Error('Reference window became visible')
    const observed = await window.webContents.executeJavaScript(`({
      text:document.querySelector('.plugin-settings-form').innerText,
      controls:[...document.querySelectorAll('.plugin-settings-form input,.plugin-settings-form select,.plugin-settings-form [role=switch],.plugin-settings-form button')].map(n=>{const r=n.getBoundingClientRect();return {id:n.id,text:n.textContent,value:n.value,role:n.getAttribute('role'),checked:n.getAttribute('aria-checked'),bounds:[r.x,r.y,r.width,r.height]}}),
      dimensions:{width:innerWidth,height:innerHeight,scrollHeight:document.documentElement.scrollHeight}
    })`)
    if (observed.controls.length !== controls) throw Error(`Expected ${controls} controls, got ${observed.controls.length}`)
    fs.writeFileSync(path.join(output, `observed-${label}.json`), JSON.stringify(observed, null, 2))
    fs.writeFileSync(path.join(output, `electron-${label}.png`), (await window.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    if (receipt.presentation?.scrollProbe) {
      await window.webContents.executeJavaScript('window.scrollTo({top:document.documentElement.scrollHeight,behavior:"instant"})')
      await new Promise(r=>setTimeout(r,140))
      const scrolled=await window.webContents.executeJavaScript('(()=>{const r=document.querySelector(".plugin-settings-submit").getBoundingClientRect();return{scrollY,save:[r.x,r.y,r.width,r.height],height:innerHeight}})()')
      if(!scrolled.scrollY||scrolled.save[1]<0||scrolled.save[1]+scrolled.save[3]>scrolled.height)throw Error('Save not reachable at the end of the original form')
      fs.writeFileSync(path.join(output,`electron-${label}-bottom.png`),(await window.webContents.capturePage(undefined,{stayHidden:true})).toPNG())
      observed.scrolled=scrolled
      await window.webContents.executeJavaScript('window.scrollTo({top:0,behavior:"instant"})')
    } else if (observed.controls.some(control => control.bounds[1] + control.bounds[3] > observed.dimensions.height)) throw Error('Form controls are clipped')
    records.push({ label, ...observed })
  }
  await window.webContents.executeJavaScript(`document.getElementById(${JSON.stringify('bridge-'+action)}).click();document.querySelector('.plugin-settings-submit').click()`)
  const events = JSON.parse(await window.webContents.executeJavaScript('JSON.stringify(window.events)'))
  if (events[0]?.key !== action || events[1]?.type !== 'save') throw Error('Original form actions were not emitted')
  fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({ hidden: true, scope: 'Original Vue form rendered from the supplied package command output.', sourceReceipt: receiptPath, records, events }, null, 2))
  window.destroy(); app.quit()
}
;(process.argv.includes('--electron') ? render() : prepare()).catch(error => {
  console.error(error); process.exitCode = 1
  if (process.argv.includes('--electron')) require('electron').app.exit(1)
})
