'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
module.exports.create = (context) => {
  Object.assign(context.playback, { position: 67.71, positionSec: 67.71, positionSeconds: 67.71 })
  const base = require('./standard-contract.cjs').create(context)
  const initial = JSON.stringify(context.settings)
  function observe() {
    const describe = (e) => {
      if (!e) return null
      const c = getComputedStyle(e), r = e.getBoundingClientRect()
      return { rect: [r.x, r.y, r.width, r.height], text: e.textContent.trim(),
        label: e.getAttribute('aria-label') || e.title || '', classes: e.className,
        styles: Object.fromEntries(['display', 'visibility', 'opacity', 'color', 'background', 'boxShadow', 'backdropFilter',
          'fontFamily', 'fontSize', 'fontWeight', 'fontFeatureSettings', 'fontVariantNumeric', 'lineHeight', 'letterSpacing',
          'padding', 'margin', 'border', 'borderRadius', 'outline', 'transform'].map(k => [k, c[k]])) }
    }
    const selectors = { caption: '.title-bar', captionBackground: '.title-bar-background', back: '.title-bar .back-btn',
      menu: '.title-bar .menu-btn', stage: '.playing-music', layout: '.playing-music .layout',
      cover: '.playing-music .cover-frame', meta: '.playing-music .cover-meta',
      title: '.playing-music .track-title', artist: '.playing-music .track-artist', album: '.playing-music .track-album',
      time: '.playing-music .time-chip', bar: '.player-bar', smallCover: '.player-cover-slot' }
    const root = document.querySelector('.playing-music') || document.documentElement, css = getComputedStyle(root)
    return { viewport: [innerWidth, innerHeight], theme: document.documentElement.dataset.theme,
      playingPage: !!document.querySelector('.playing-music'), source: window.shellDiagnostics().store,
      nodes: Object.fromEntries(Object.entries(selectors).map(([k, selector]) => [k, describe(document.querySelector(selector))])),
      captionControls: [...document.querySelectorAll('.title-bar button')].map(describe),
      canvases: [...document.querySelectorAll('.playing-music canvas')].map(e => ({
        ...describe(e), width: e.width, height: e.height
      })),
      tokens: Object.fromEntries(['--te-playback-page-text', '--te-playback-control-text', '--te-playback-track-title',
        '--te-playback-track-artist', '--te-font-display', '--te-font-rounded', '--appearance-text', '--appearance-muted'].map(k => [k, css.getPropertyValue(k).trim()])) }
  }
  return { ...base, async run({ js, win, wait, dir, unknown, rendererErrors }) {
    const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))
    const records = []
    const pointer = async selector => js('(()=>{const e=document.querySelector(' + JSON.stringify(selector) + ');if(!e)throw Error("missing input target");const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()')
    const move = async selector => { win.webContents.sendInputEvent({ type: 'mouseMove', ...await pointer(selector) }); await sleep(240) }
    const clear = async () => { win.webContents.sendInputEvent({ type: 'mouseMove', x: 20, y: 130 }); await sleep(160) }
    const click = async selector => {
      const p = await pointer(selector)
      win.webContents.sendInputEvent({ type: 'mouseMove', ...p })
      for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1 })
      await sleep(250)
    }
    const capture = async name => {
      await sleep(240); assert(!win.isVisible() && !win.isFocused())
      const state = await js('(' + observe.toString() + ')()')
      state.playback = { ...context.playback }; state.presentation = base.projection()
      fs.writeFileSync(path.join(dir, name + '.json'), JSON.stringify(state, null, 2))
      fs.writeFileSync(path.join(dir, name + '.png'), (await win.webContents.capturePage()).toPNG())
      records.push({ name, state }); return state
    }
    const tone = async value => {
      await js('window.shellWire("switchTone",' + JSON.stringify(value) + ').then(window.compactFixture.settings)')
      await sleep(400)
    }
    const resize = async (w, h) => { win.setContentSize(w, h); await sleep(350) }
    await tone('pureWhite'); await resize(1264, 727)
    await click('.player-cover-slot'); await wait('!!document.querySelector(".playing-music .layout--single")')
    await sleep(1400); await clear()
    const light = await capture('light-wide')
    assert.equal(light.nodes.cover.rect[2], 440)
    await move('.title-bar .back-btn'); await capture('back-hover')
    await tone('dark'); await clear(); await capture('dark-wide')
    await tone('pureWhite'); await resize(760, 900); await clear(); await capture('light-760')
    await resize(600, 900); await clear(); await capture('light-600')
    if (process.env.TWILIGHT_GPUI_PLAYING_CHROME_DIAGNOSTIC === '1') {
      await sleep(2000); await capture('light-600-settled')
      await tone('dark'); await tone('pureWhite'); await sleep(1400)
      await clear(); await capture('light-600-tone-refreshed')
    }
    await tone('dark'); await clear(); await capture('dark-600')
    await tone('pureWhite'); await resize(1264, 727)
    const originalBackground = structuredClone(context.settings.appBackground)
    const custom = structuredClone(originalBackground)
    Object.assign(custom.pages.player, { inherit: false, customized: true, kind: 'color', light: '#f2eadc', dark: '#f2eadc' })
    // The original settings snapshot may omit effects; its own appearance
    // normalizer supplies numeric defaults for a partial per-tone override.
    const effects = custom.pages.player.effects
    custom.pages.player.effects = {
      light: { ...effects?.light, textTone: 'dark' },
      dark: { ...effects?.dark, textTone: 'dark' }
    }
    await js('window.shellWire("settings.update",{appBackground:' + JSON.stringify(custom) + '}).then(window.compactFixture.settings)')
    await sleep(1200); await clear(); await capture('custom-paper')
    await js('window.shellWire("settings.update",{appBackground:' + JSON.stringify(originalBackground) + '}).then(window.compactFixture.settings)')
    await sleep(400); await click('.title-bar .back-btn'); await wait('!document.querySelector(".playing-music")')
    await sleep(1200); await clear(); await capture('returned-home')
    assert.equal(JSON.stringify(context.settings), initial)
    assert.equal(context.playback.position, 67.71)
    assert.deepEqual(unknown, []); assert.deepEqual(rendererErrors, [])
    fs.writeFileSync(path.join(dir, 'receipt.json'), JSON.stringify({ hidden: true, physicalAudio: false,
      originalRenderer: true, originalPresentationService: true, settingsUnchanged: true, records,
      unknown, rendererErrors, checks: { stateCount: records.length, returnedHome: true, retainedPosition: 67.71,
        light600Diagnostic: process.env.TWILIGHT_GPUI_PLAYING_CHROME_DIAGNOSTIC === '1' } }, null, 2))
  } }
}
