'use strict'
// Hidden Electron window using the reference checkout's settings component and shipping styles.
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const assert = require('node:assert/strict')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')

async function prepare(reference, out) {
  const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
  const req = await buildReference(reference, out, { about: true })
  stageDefaultTheme(reference, out)
  const renderer = path.join(reference, 'out/renderer')
  const html = path.join(out, 'index.html')
  const cases = require('../crates/twilight-app/tests/fixtures/device_cards.json')
  const { deriveDopSupportState, deriveNativeDsdSupportState } = await import(
    pathToFileURL(path.join(reference, 'src/shared/audioDeviceCapabilities.ts')).href
  )
  fs.writeFileSync(
    path.join(out, 'devices.json'),
    JSON.stringify(
      cases.map((d) => ({
        ...d,
        dopSupportState: deriveDopSupportState(d),
        nativeDsdSupportState: deriveNativeDsdSupportState(d)
      }))
    )
  )
  // Only the IPC service is replaced. Mount the original AppUpdatePanel and store,
  // with the reference core's own idle snapshot and no updater network traffic.
  const { createInitialAppUpdateSnapshot } = await import(
    pathToFileURL(path.join(reference, 'src/shared/appUpdate.ts')).href
  )
  fs.writeFileSync(path.join(out, 'updater.json'), JSON.stringify(createInitialAppUpdateSnapshot()))
  const serviceSetup =
    '<script>const originalApi=window.api, initialUpdate=' +
    fs.readFileSync(path.join(out, 'updater.json'), 'utf8') +
    ';const updateApi=new Proxy({}, {get:(_,k)=>k==="getUpdateState"?async()=>initialUpdate:k==="onUpdateState"?()=>()=>{}:originalApi.app[k]});window.api=new Proxy(originalApi,{get:(old,k)=>k==="app"?updateApi:old[k]})</script>'
  fs.writeFileSync(
    html,
    fs
      .readFileSync(html, 'utf8')
      .replace('<script src="bundle/', serviceSetup + '<script src="bundle/')
  )
  const sourceIcon = path.join(renderer, 'sponsor')
  fs.cpSync(sourceIcon, path.join(out, 'sponsor'), { recursive: true })
  fs.copyFileSync(path.join(renderer, 'qq-group-qrcode.jpg'), path.join(out, 'qq-group-qrcode.jpg'))
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--capture', out], {
    env,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 90000
  })
}
async function capture(out) {
  const { app, BrowserWindow } = require('electron')
  app.setPath('userData', path.join(out, 'profile'))
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  app.commandLine.appendSwitch('disable-background-timer-throttling')
  app.on('window-all-closed', () => {})
  await app.whenReady()
  const records = []
  for (const [name, width, height] of [
    ['compact', 820, 720],
    ['desktop', 1264, 727],
    ['wide', 1480, 820]
  ]) {
    const general = !!process.env.TWILIGHT_GPUI_GENERAL_KEYS
    if (general && name !== 'desktop') continue
    const win = new BrowserWindow({
      width,
      height,
      frame: false,
      useContentSize: true,
      show: false,
      focusable: false,
      skipTaskbar: true,
      webPreferences: { offscreen: true, backgroundThrottling: false }
    })
    win.webContents.setAudioMuted(true)
    const js = (s) => win.webContents.executeJavaScript(s)
    await win.loadFile(path.join(out, 'index.html'))
    await js("prepareSettingsEvidence('dark','playback','solid')")
    await js(applyDefaultTheme(out))
    const snap = async (label) => {
      await new Promise((r) => setTimeout(r, 220))
      assert(!win.isVisible() && !win.isFocused())
      const state = await js(
        `(()=>{const q=s=>document.querySelector(s);const rect=s=>{const e=q(s),b=e.getBoundingClientRect();return [b.x,b.y,b.width,b.height]};return {section:q('[aria-current=page]').dataset.settingsCategory,nav:rect('.settings-preview-nav'),strip:rect('.settings-nav-categories'),search:rect('.settings-search-box'),select:rect('.settings-category-select'),active:rect('[aria-current=page]'),header:rect('.settings-page-header'),card:rect('.preview-section:not([style*="display: none"])'),scrollTop:q('.settings-preview-page').scrollTop,scroll:q('.settings-nav-categories').scrollTop,viewport:[innerWidth,innerHeight]}})()`
      )
      fs.writeFileSync(
        path.join(out, 'electron-' + label + '.png'),
        (await win.webContents.capturePage()).toPNG()
      )
      records.push({ name: label, ...state })
      return state
    }
    if (general) {
      await require('./gpui-settings-general-reference.cjs')({ win, js, out, snap })
      win.destroy()
      break
    }
    await snap(name)
    if (name === 'compact') {
      await js(
        "document.querySelector('.settings-preview-page').scrollTo({top:180,behavior:'instant'})"
      )
      await snap('compact-scrolled')
      await js(
        "const s=document.querySelector('.settings-category-select');s.value='updates';s.dispatchEvent(new Event('change',{bubbles:true}))"
      )
    } else {
      await js(
        "document.querySelector('[aria-current=page]').dispatchEvent(new KeyboardEvent('keydown',{key:'End',bubbles:true}))"
      )
    }
    assert.equal((await snap(name + '-updates')).section, 'updates')
    assert.equal(
      await js("document.querySelector('.app-update-panel .update-copy strong').textContent"),
      '软件更新'
    )
    assert(await js("document.querySelector('.logo-icon').naturalWidth>0"))
    if (name === 'desktop') {
      await js("document.querySelector('.sponsor-card-actions button:last-child').click()")
      await new Promise((r) => setTimeout(r, 220))
      assert(await js("!!document.querySelector('[role=dialog]')"))
      fs.writeFileSync(
        path.join(out, 'electron-desktop-sponsors.png'),
        (await win.webContents.capturePage()).toPNG()
      )
      await js("window.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))")
      await new Promise((r) => setTimeout(r, 220))
      assert(
        !(await js("!!document.querySelector('[role=dialog]')")),
        'Escape did not close the reference list'
      )
      for (const [button, scene] of [
        ['.sponsor-card-actions button:first-child', 'desktop-sponsor-options'],
        ['#setting-project-links button:last-child', 'desktop-qq']
      ]) {
        await js('document.querySelector(' + JSON.stringify(button) + ').click()')
        await new Promise((r) => setTimeout(r, 220))
        assert(await js("!!document.querySelector('[role=dialog]')"))
        fs.writeFileSync(
          path.join(out, 'electron-' + scene + '.png'),
          (await win.webContents.capturePage()).toPNG()
        )
        await js("document.querySelector('[role=dialog] .sponsor-dialog-close').click()")
        await new Promise((r) => setTimeout(r, 200))
      }
      await js("prepareSettingsEvidence('dark','playback','solid')")
      await js(applyDefaultTheme(out))
      await js(
        `const audio=document.querySelector('#app').__vue_app__.config.globalProperties.$pinia._s.get('settings-organization-dsp');audio.audioOutputDeviceOptions=${fs.readFileSync(path.join(out, 'devices.json'), 'utf8')};audio.audioDevice='auto';if(document.querySelector('#output-advanced > button').getAttribute('aria-expanded')!=='true')document.querySelector('#output-advanced > button').click()`
      )
      await new Promise((r) => setTimeout(r, 250))
      await js("document.querySelector('input[aria-controls=audio-output-device-panel]').click()")
      await new Promise((r) => setTimeout(r, 250))
      await js(
        "document.querySelector('.device-panel').scrollIntoView({block:'center',behavior:'instant'})"
      )
      await new Promise((r) => setTimeout(r, 220))
      const evidence = await js(
        `(()=>{const e=document.querySelector('.device-panel');const r=e.getBoundingClientRect();return {panel:[r.x,r.y,r.width,r.height],cards:[...e.querySelectorAll('.device-card')].map(c=>({name:c.querySelector('span').textContent,spec:c.querySelector('small').textContent,chips:[...c.querySelectorAll('.device-capability-chip')].map(n=>n.textContent.trim()),active:c.classList.contains('active')}))}})()`
      )
      assert.equal(evidence.cards.length, 4)
      const img = await win.webContents.capturePage()
      fs.writeFileSync(path.join(out, 'electron-device-panel-full.png'), img.toPNG())
      const [x, y, width, height] = evidence.panel.map(Math.round)
      fs.writeFileSync(
        path.join(out, 'electron-device-panel.png'),
        img.crop({ x, y, width, height }).toPNG()
      )
      fs.writeFileSync(path.join(out, 'device-panel.json'), JSON.stringify(evidence, null, 2))
    }
    win.destroy()
  }
  fs.writeFileSync(
    path.join(out, 'reference.json'),
    JSON.stringify({ hidden: true, records }, null, 2)
  )
  app.quit()
}
const args = process.argv.slice(process.versions.electron ? 1 : 2)
const runner = process.versions.electron
  ? capture(args.at(-1))
  : prepare(path.resolve(args[0]), path.resolve(args[1]))
runner.catch((e) => {
  console.error(e)
  if (process.versions.electron) require('electron').app.exit(1)
  else process.exitCode = 1
})
