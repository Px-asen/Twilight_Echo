'use strict'
const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
module.exports.create = (context) => {
  Object.assign(context.playback, { position: 67.71, positionSec: 67.71, positionSeconds: 67.71 })
  const base = require('./standard-contract.cjs').create(context), initial = JSON.stringify(context.settings)
  function observe() {
    const describe = e => {
      if (!e) return null
      const c = getComputedStyle(e), r = e.getBoundingClientRect()
      return { rect: [r.x, r.y, r.width, r.height], classes: e.className,
        styles: Object.fromEntries(['display', 'visibility', 'opacity', 'background', 'backgroundColor', 'backgroundImage', 'backgroundSize',
          'backgroundPosition', 'backgroundRepeat', 'filter', 'backdropFilter', 'mixBlendMode', 'transform'].map(k => [k, c[k]])) }
    }
    const selectors = { page: '.playing-music', backdrop: '.playing-music .backdrop', fluid: '.playing-music .backdrop-fluid',
      scrim: '.playing-music .backdrop-scrim', accent: '.playing-music .backdrop-accent', canvas: '.playing-music canvas',
      cover: '.playing-music .cover-frame', bar: '.player-bar' }
    const root = document.querySelector('.playing-music'), css = getComputedStyle(root), canvas = root.querySelector('canvas')
    const gl = canvas?.getContext('webgl') || canvas?.getContext('experimental-webgl')
    const program = gl?.getParameter(gl.CURRENT_PROGRAM), uniforms = {}
    if (program) for (let i = 0; i < gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); i++) {
      const info = gl.getActiveUniform(program, i), value = gl.getUniform(program, gl.getUniformLocation(program, info.name))
      uniforms[info.name] = ArrayBuffer.isView(value) ? Array.from(value) : value
    }
    return { viewport: [innerWidth, innerHeight], theme: document.documentElement.dataset.theme,
      dpr: devicePixelRatio, documentHidden: document.hidden,
      nodes: Object.fromEntries(Object.entries(selectors).map(([k, s]) => [k, describe(document.querySelector(s))])),
      canvas: canvas && { width: canvas.width, height: canvas.height, context: gl && { attributes: gl.getContextAttributes(),
        renderer: gl.getParameter(gl.RENDERER), version: gl.getParameter(gl.VERSION), contextLost: gl.isContextLost(), uniforms } },
      tokens: Object.fromEntries(['--te-player-bg', '--te-player-bg-image', '--accent-color', '--te-playback-accent',
        '--te-playback-fluid-scrim', '--te-playback-backdrop-scrim', '--te-playback-backdrop-highlight', '--te-playback-fluid-bg',
        '--te-playback-fluid-tempo'].map(k => [k, css.getPropertyValue(k).trim()])),
      source: window.shellDiagnostics().store }
  }
  return { ...base, async run({ js, win, wait, dir, unknown, rendererErrors }) {
    const sleep = ms => new Promise(resolve => setTimeout(resolve, ms)), records = []
    const clear = async () => { win.webContents.sendInputEvent({ type: 'mouseMove', x: 20, y: 130 }); await sleep(160) }
    const tone = async value => {
      await js('window.shellWire("switchTone",' + JSON.stringify(value) + ').then(window.compactFixture.settings)')
      await sleep(1400); await clear()
    }
    const capture = async (name, diagnostic = null) => {
      await sleep(240); assert(!win.isVisible() && !win.isFocused())
      const state = await js('(' + observe.toString() + ')()')
      state.playback = { ...context.playback }; state.presentation = base.projection()
      state.diagnostic = diagnostic
      fs.writeFileSync(path.join(dir, name + '.json'), JSON.stringify(state, null, 2))
      fs.writeFileSync(path.join(dir, name + '.png'), (await win.webContents.capturePage()).toPNG())
      records.push({ name, state })
    }
    const layers = async (scrim, accent) => {
      await js('(()=>{const id="playing-background-diagnostic";document.getElementById(id)?.remove();' +
        'const css=' + JSON.stringify((scrim ? '' : '.playing-music .backdrop-scrim{visibility:hidden!important}') +
          (accent ? '' : '.playing-music .backdrop-accent{visibility:hidden!important}')) + ';' +
        'if(css){const e=document.createElement("style");e.id=id;e.textContent=css;document.head.append(e)}})()')
      await sleep(250)
    }
    await tone('pureWhite'); win.setContentSize(1264, 727); await sleep(400)
    const p = await js('(()=>{const r=document.querySelector(".player-cover-slot").getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()')
    win.webContents.sendInputEvent({ type: 'mouseMove', ...p })
    for (const type of ['mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1 })
    await wait('!!document.querySelector(".playing-music .layout--single")'); await sleep(1400); await clear()
    for (const [value, name] of [['pureWhite', 'light'], ['dark', 'dark']]) {
      await tone(value); await capture(name + '-wide')
      await layers(true, false); await capture(name + '-without-accent', 'Only accent visibility is disabled in the isolated renderer; not a product acceptance frame.')
      await layers(false, false); await capture(name + '-canvas-composite', 'Only scrim and accent visibility are disabled in the isolated renderer; actual WebGL canvas and page remain.')
      await layers(true, true)
      await capture(name + '-restored')
    }
    win.setContentSize(600, 900); await sleep(400)
    // Use the normal tone-refresh recovery already documented in Batch88.
    await tone('pureWhite'); await tone('dark'); await tone('pureWhite'); await capture('light-600-tone-refreshed')
    await tone('dark'); await capture('dark-600')
    await tone('pureWhite')
    assert.equal(await js('!!document.getElementById("playing-background-diagnostic")'), false)
    assert.equal(JSON.stringify(context.settings), initial); assert.equal(context.playback.position, 67.71)
    assert.deepEqual(unknown, []); assert.deepEqual(rendererErrors, [])
    fs.writeFileSync(path.join(dir, 'receipt.json'), JSON.stringify({ hidden: true, physicalAudio: false,
      originalRenderer: true, originalPresentationService: true, settingsUnchanged: true, records, unknown, rendererErrors,
      checks: { stateCount: 10, diagnosticStylesRemoved: true, retainedPosition: 67.71, layerIsolationIsDiagnosticOnly: true } }, null, 2))
  } }
}
