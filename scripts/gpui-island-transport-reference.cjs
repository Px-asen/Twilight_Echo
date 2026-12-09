'use strict'
// Original DynamicIslandApp, isolated host snapshots and actual Electron input events.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const [source, output] = process.argv.slice(-2).map((p) => path.resolve(p))
const motion = process.argv.includes('--motion')
async function prepare() {
  fs.mkdirSync(output, { recursive: false })
  const req = createRequire(path.join(source, 'package.json'))
  const file = (p) => JSON.stringify(path.join(source, p).replaceAll('\\', '/'))
  const entry = path.join(output, 'original.mjs')
  fs.writeFileSync(entry, `
import ${file('src/renderer/src/assets/main.css')}
import {createApp} from 'vue'
import Island from ${file('src/renderer/src/dynamic-island/DynamicIslandApp.vue')}
import {normalizeDynamicIslandConfig,resolveDynamicIslandLayout} from ${file('src/shared/dynamicIsland.ts')}
import {EMPTY_MINI_PLAYER_STATE} from ${file('src/shared/miniPlayer.ts')}
const on={},commands=[];let config=normalizeDynamicIslandConfig({behavior:{motion:'off',expandTrigger:'click'}})
let state={...EMPTY_MINI_PLAYER_STATE,track:{id:'island-track',title:'Night Listening',artist:'Echo Quartet',album:'Sessions',cover:null},currentTime:30,duration:180,volume:.72,favoriteAvailable:true}
const lyrics={trackId:'island-track',lines:[{time:0,original:'Opening'},{time:20,original:'The city is quiet',translation:'城市已经安静'},{time:60,original:'Across the water',translation:'越过水面'}]}
window.api={dynamicIsland:{onState:f=>(on.state=f,()=>{}),onLyrics:f=>(on.lyrics=f,()=>{}),onConfig:f=>(on.config=f,()=>{}),onExpanded:f=>(on.expanded=f,()=>{}),getBootstrap:async()=>({config,layout:resolveDynamicIslandLayout(config),expanded:false,state,lyrics}),setExpanded:async value=>on.expanded(value),command:c=>commands.push(c)}}
window.islandFixture={commands,clear:()=>commands.splice(0),state:()=>state,push:patch=>{state={...state,...patch};on.state(state)},lyrics:lines=>on.lyrics({trackId:state.track?.id,lines}),config:patch=>{config=normalizeDynamicIslandConfig({...config,...patch});on.config({config,layout:resolveDynamicIslandLayout(config)});return resolveDynamicIslandLayout(config)},expand:value=>on.expanded(value)}
createApp(Island).mount('#app')`)
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  await build({
    configFile: false,
    root: source,
    plugins: [{
      name: 'island-transport-isolated-core', enforce: 'pre',
      resolveId(id) { if (/\/stores\/coreConnection(?:\.ts)?$/.test(id)) return '\0island-core' },
      load(id) { if (id === '\0island-core') return "import {ref} from 'vue';export const useCoreConnection=()=>({state:ref(null),status:ref(null),subscribe:()=>()=>{},attach:async()=>{},command:async()=>{}})" }
    }, vue()],
    resolve: { alias: { vue: req.resolve('vue/dist/vue.esm-bundler.js'), '@renderer': path.join(source, 'src/renderer/src') } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: { outDir: path.join(output, 'bundle'), emptyOutDir: false, minify: false, lib: { entry, name: 'IslandTransportReference', formats: ['iife'], fileName: 'original' } }
  })
  const names = fs.readdirSync(path.join(output, 'bundle'))
  const cssPath = path.join(output, 'bundle', names.find(n => n.endsWith('.css')))
  const fonts = pathToFileURL(path.join(source, 'resources/font/')).href
  fs.writeFileSync(cssPath, fs.readFileSync(cssPath, 'utf8').replace(/url\((['"]?)\/font\//g, (_, quote) => `url(${quote}${fonts}`))
  fs.writeFileSync(path.join(output, 'index.html'), `<!doctype html><html class="dynamic-island-document"><meta charset="utf-8"><link rel="stylesheet" href="${fonts}misans/misans.css"><link rel="stylesheet" href="bundle/${names.find(n => n.endsWith('.css'))}"><style>html,body,#app{margin:0;width:100%;height:100%;background:transparent}</style><body class="dynamic-island-document"><div id="app"></div><script src="bundle/${names.find(n => /\.js$|\.cjs$/.test(n))}"></script></body></html>`)
  const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', __filename, '--electron', ...(motion ? ['--motion'] : []), source, output], { env, windowsHide: true, stdio: 'inherit', timeout: 60000 })
}
async function capture() {
  const assert = require('node:assert/strict')
  const { app, BrowserWindow } = require('electron')
  app.setPath('userData', path.join(output, 'profile'))
  app.disableHardwareAcceleration()
  app.commandLine.appendSwitch('force-device-scale-factor', '1')
  app.commandLine.appendSwitch('disable-renderer-backgrounding')
  await app.whenReady()
  const win = new BrowserWindow({ width: 430, height: 223, useContentSize: true, show: false, focusable: false, skipTaskbar: true, frame: false, transparent: true, webPreferences: { offscreen: true, contextIsolation: true, sandbox: true, backgroundThrottling: false } })
  win.webContents.setAudioMuted(true)
  await win.loadURL(pathToFileURL(path.join(output, 'index.html')).href)
  const wait = ms => new Promise(r => setTimeout(r, ms))
  const run = script => win.webContents.executeJavaScript(script)
  const records = []
  await run('document.fonts.ready')
  await wait(350)
  async function snap(name) {
    await wait(100)
    assert(!win.isVisible() && !win.isFocused())
    const state = await run(`({snapshot:islandFixture.state(),commands:[...islandFixture.commands],text:document.body.innerText,rootFont:getComputedStyle(document.documentElement).fontSize,geometry:Object.fromEntries(['.island-summary','.island-player-copy','.island-player-timeline input','.island-player-toggle','.island-volume-menu','.island-volume-menu input'].map(s=>{const e=document.querySelector(s),b=e?.getBoundingClientRect();return[s,b?{bounds:[b.x,b.y,b.width,b.height],disabled:e.disabled,value:e.value,text:e.textContent,font:getComputedStyle(e).font}:null]}))})`)
    fs.writeFileSync(path.join(output, `electron-${name}.png`), (await win.webContents.capturePage()).toPNG())
    records.push({ name, ...state })
    return state
  }
  async function rect(selector) {
    return run(`(()=>{const b=document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();return {x:b.x,y:b.y,width:b.width,height:b.height}})()`)
  }
  async function click(selector) {
    const b = await rect(selector), x = Math.round(b.x + b.width / 2), y = Math.round(b.y + b.height / 2)
    win.webContents.sendInputEvent({ type: 'mouseMove', x, y })
    win.webContents.sendInputEvent({ type: 'mouseDown', x, y, button: 'left', clickCount: 1 })
    win.webContents.sendInputEvent({ type: 'mouseUp', x, y, button: 'left', clickCount: 1 })
    await wait(80)
  }
  if (motion) {
    // Freeze real Chromium CSS transitions at their elapsed times; rendering and CSS stay original.
    await run("islandFixture.config({behavior:{motion:'normal',expandTrigger:'click'},components:{collapsedContent:'track'}})")
    await wait(600)
    async function start(open) {
      await run(`islandFixture.expand(${open})`)
      await run('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))')
      await run('window.motionAnimations=document.getAnimations();motionAnimations.forEach(a=>a.pause())')
    }
    async function phase(name, ms) {
      await run(`motionAnimations.forEach(a=>a.currentTime=${ms})`)
      await snap(name)
      records.at(-1).motion = await run(`Object.fromEntries(['.island-surface','.island-summary','.island-player-panel','.island-player-art-shell'].map(selector=>{const e=document.querySelector(selector),s=getComputedStyle(e),b=e.getBoundingClientRect();return[selector,{opacity:s.opacity,transform:s.transform,clip:s.clipPath,bounds:[b.x,b.y,b.width,b.height]}]}))`)
    }
    await start(true)
    for (const ms of [0, 80, 160, 240, 320, 460, 520]) await phase(`expand-${ms}`, ms)
    await start(false)
    for (const ms of [0, 80, 160, 300, 440, 520]) await phase(`collapse-${ms}`, ms)
    await start(true)
    await phase('interrupt-open-160', 160)
    await start(false)
    await phase('interrupt-close-0', 0)
    await phase('interrupt-close-80', 80)
    await phase('interrupt-close-finished', 520)
    fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({hidden:true,audioEngine:false,scope:'Original CSS transitions paused at elapsed time in the actual hidden Chromium window; no replacement animation.',records},null,2))
    win.destroy(); app.quit()
    return
  }
  await snap('collapsed-artwork')
  await run("islandFixture.config({components:{collapsedContent:'track'}})")
  await snap('collapsed-track')
  await run("islandFixture.config({components:{collapsedContent:'lyric'}})")
  await snap('collapsed-lyric')
  await click('.island-summary')
  await snap('expanded-timed')
  await run("islandFixture.lyrics([{original:'Untimed text'}])")
  await snap('expanded-untimed')
  await run("islandFixture.push({isLoading:true});islandFixture.clear()")
  await click('.island-player-toggle')
  assert.equal((await run('islandFixture.commands')).length, 0)
  await snap('loading')
  await run("islandFixture.push({isLoading:false,currentTime:30});islandFixture.clear()")
  const seekSelector = '.island-player-timeline input'
  const rail = await rect(seekSelector)
  const y = Math.round(rail.y + rail.height / 2)
  const x1 = Math.round(rail.x + rail.width * .25), x2 = Math.round(rail.x + rail.width * .6)
  win.webContents.sendInputEvent({ type: 'mouseMove', x: x1, y })
  win.webContents.sendInputEvent({ type: 'mouseDown', x: x1, y, button: 'left', clickCount: 1 })
  win.webContents.sendInputEvent({ type: 'mouseMove', x: x2, y, movementX: x2 - x1, movementY: 0, button: 'left' })
  await wait(80)
  const held = await run(`({value:+document.querySelector('${seekSelector}').value,commands:[...islandFixture.commands]})`)
  assert(held.commands.filter(c => c.type === 'seek').length >= 2, 'source drag must seek before release')
  await run('islandFixture.push({currentTime:1})')
  await wait(60)
  assert.equal(await run(`+document.querySelector('${seekSelector}').value`), held.value)
  await snap('seek-held-stale-push')
  win.webContents.sendInputEvent({ type: 'mouseUp', x: x2, y, button: 'left', clickCount: 1 })
  await wait(40)
  const released = await run('islandFixture.commands.length')
  assert.equal(released, held.commands.length, 'release must not duplicate source seek')
  await run('islandFixture.push({currentTime:62})')
  await wait(60)
  assert.equal(await run(`+document.querySelector('${seekSelector}').value`), 62)
  await snap('seek-released')
  await click('.island-volume-button')
  await snap('volume-open')
  const volumeSelector = '.island-volume-menu input'
  const vb = await rect(volumeSelector), vy = Math.round(vb.y + vb.height / 2), vx = Math.round(vb.x + vb.width * .4)
  await run('islandFixture.clear()')
  win.webContents.sendInputEvent({ type: 'mouseDown', x: vx, y: vy, button: 'left', clickCount: 1 })
  await wait(60)
  const heldVolume = await run(`+document.querySelector('${volumeSelector}').value`)
  await run('islandFixture.push({volume:.9})')
  await wait(60)
  assert.equal(await run(`+document.querySelector('${volumeSelector}').value`), heldVolume)
  await snap('volume-held-stale-push')
  win.webContents.sendInputEvent({ type: 'mouseUp', x: vx, y: vy, button: 'left', clickCount: 1 })
  await wait(30)
  await run('islandFixture.push({volume:.72})')
  await click('.island-volume-mute')
  await snap('muted')
  await click('.island-volume-mute')
  assert.equal((await run('islandFixture.commands')).at(-1).value, .72)
  win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Escape' })
  win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Escape' })
  await snap('volume-closed')
  await click(seekSelector)
  await run('islandFixture.push({currentTime:62});islandFixture.clear()')
  win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Right' })
  await wait(60)
  const keyBeforePush = await run(`+document.querySelector('${seekSelector}').value`)
  assert.equal(keyBeforePush, 62.1)
  await run('islandFixture.push({currentTime:2})')
  await wait(60)
  const keyAfterPush = await run(`+document.querySelector('${seekSelector}').value`)
  win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Right' })
  await run('islandFixture.push({currentTime:64})')
  await wait(60)
  assert.equal(await run(`+document.querySelector('${seekSelector}').value`), 64)
  const keyboardCommands = await run('islandFixture.commands')
  await run('islandFixture.push({currentTime:62});islandFixture.config({components:{favorite:false,skip:false,volume:false}})')
  await snap('only-play-control')
  await run('islandFixture.config({components:{cover:false}})')
  await snap('without-cover')
  await run('islandFixture.config({components:{visualizer:false}})')
  await snap('without-visualizer')
  const loadedFonts = await run("[...new Set([...document.fonts].filter(f=>f.status==='loaded').map(f=>f.family))]")
  assert(loadedFonts.includes('Inter') && loadedFonts.includes('JetBrains Mono'), 'production font resources must load')
  assert.equal(keyAfterPush, 2, 'native range change ends the keyboard gesture before keyup')
  fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({ hidden: true, scope: 'Original component with production global CSS and fonts, rendering and actual input; host commands are recorded without audio.', loadedFonts, heldSeek: held, heldVolume, keyBeforePush, keyAfterPush, keyboardCommands, records }, null, 2))
  win.destroy(); app.quit()
}
;(process.argv.includes('--electron') ? capture() : prepare()).catch(error => {
  console.error(error)
  process.exitCode = 1
  if (process.argv.includes('--electron')) require('electron').app.exit(1)
})
