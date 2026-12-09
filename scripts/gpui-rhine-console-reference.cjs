'use strict'
// Original ExperienceConsole and its original SettingsPage, using the existing
// isolated settings service fixture. This captures the wrapper and settings only.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')

async function prepare(reference, output) {
  assert(!fs.existsSync(output), 'evidence directory must be new')
  const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
  const component = path.join(reference, 'src/renderer/src/components/experience/ExperienceConsole.vue')
  const entrySuffix = `
import {createApp,h,reactive,nextTick} from 'vue';
import Console from ${JSON.stringify(component)};
const old=document.querySelector('#app').__vue_app__,pinia=old.config.globalProperties.$pinia;
old.unmount();
window.consoleEvidence=reactive({panel:'settings',tone:'day',managePlugins:true,closed:false,events:[]});
const state=window.consoleEvidence;
createApp({render:()=>state.closed?null:h(Console,{panel:state.panel,tone:state.tone,managePlugins:state.managePlugins,onNavigate:name=>{state.events.push(name);state.panel=name},onClose:()=>{state.events.push('close');state.closed=true}})}).use(pinia).mount('#app');
window.prepareConsole=async(tone,managePlugins=true)=>{state.tone=tone;state.managePlugins=managePlugins;state.panel='settings';state.closed=false;await nextTick()};
`
  const req = await buildReference(reference, output, { entrySuffix, consoleSettingsOnly: true })
  const html = path.join(output, 'index.html')
  fs.writeFileSync(html, fs.readFileSync(html, 'utf8').replace(
    /<style>body\{margin:0;background:#121212;font:14px system-ui\}[\s\S]*?<\/style>/,
    '<style>html,body{margin:0;width:100%;height:100%}.settings-preview-page{scroll-behavior:auto}</style>'
  ))
  const { stageDefaultTheme } = require('./gpui-settings-source-theme.cjs')
  stageDefaultTheme(reference, output, 'pureWhite')
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--capture', output], {
    env, windowsHide: true, stdio: 'inherit', timeout: 90000
  })
}

async function capture(output) {
  const { app, BrowserWindow } = require('electron')
  const { applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
  app.setPath('userData', path.join(output, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.on('window-all-closed', () => {})
  await app.whenReady()
  const records = [], errors = []
  for (const [width, height] of [[1440, 960], [760, 820]]) {
    const win = new BrowserWindow({ width, height, frame: false, useContentSize: true,
      show: false, focusable: false, skipTaskbar: true,
      webPreferences: { offscreen: true, backgroundThrottling: false } })
    win.webContents.setAudioMuted(true)
    win.webContents.on('console-message', event => { if (event.level === 'error') errors.push(event.message) })
    const js = code => win.webContents.executeJavaScript(code)
    const settle = () => new Promise(resolve => setTimeout(resolve, 200))
    await win.loadFile(path.join(output, 'index.html'))
    await js("document.documentElement.dataset.theme='pureWhite'")
    await js('document.fonts.ready.then(()=>true)')
    await js(applyDefaultTheme(output))
    for (const tone of ['day', 'night']) {
      await js(`prepareConsole(${JSON.stringify(tone)})`)
      await settle()
      await js("document.querySelector('[data-settings-category=general]').click()")
      await settle()
      assert(!win.isVisible() && !win.isFocused())
      const state = await js(`(()=>{const rect=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]};const q=s=>document.querySelector(s);return {tone:q('.rhine-console').dataset.tone,viewport:[innerWidth,innerHeight],console:rect(q('.rhine-console')),heading:rect(q('.console-heading')),close:rect(q('.console-heading button')),navigation:rect(q('.console-navigation')),content:rect(q('.console-content')),navButtons:[...q('.console-navigation').children].map(e=>({text:e.textContent,rect:rect(e),pressed:e.getAttribute('aria-pressed')})),settingsNav:rect(q('.settings-preview-nav')),settingsLayout:rect(q('.settings-preview-layout')),title:rect(q('.settings-page-title')),font:getComputedStyle(q('.rhine-console')).font,headingFont:getComputedStyle(q('.console-heading strong')).font,headingLineHeight:getComputedStyle(q('.console-heading strong')).lineHeight,bg:getComputedStyle(q('.rhine-console')).backgroundColor}})()`)
      assert.equal(state.tone, tone)
      assert.equal(state.console[1], 30)
      assert.equal(state.navButtons.length, 4)
      const name = `${width}-${tone}`
      fs.writeFileSync(path.join(output, `${name}.png`), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
      records.push({ name, ...state })
    }
    await js("prepareConsole('night',false)")
    await settle()
    assert.equal(await js("document.querySelectorAll('.console-navigation button').length"), 3)
    await js("document.querySelector('.console-heading button').click()")
    await settle()
    assert.equal(await js('consoleEvidence.closed'), true)
    await js("prepareConsole('day')")
    await settle()
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Escape' })
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Escape' })
    await settle()
    assert.equal(await js('consoleEvidence.closed'), true)
    win.destroy()
  }
  assert.deepEqual(errors, [])
  fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({ hidden: true,
    scope: 'Original ExperienceConsole plus original General Settings; other panel content not exercised',
    permissionHidesPlugins: true, closeAndEscape: true, records, errors }, null, 2))
  app.quit()
}
const args = process.argv.slice(process.versions.electron ? 1 : 2)
;(process.versions.electron ? capture(path.resolve(args.at(-1))) : prepare(...args.map(p => path.resolve(p))))
  .catch(error => { console.error(error); if (process.versions.electron) require('electron').app.exit(1); else process.exitCode = 1 })
