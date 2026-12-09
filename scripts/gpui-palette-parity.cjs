'use strict'
const { execFileSync } = require('node:child_process')
const { writeFileSync, readFileSync } = require('node:fs')
const { PNG } = require('pngjs')
const assert = require('node:assert/strict')
const { join } = require('node:path')
const { evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

module.exports = async function paletteParity(context) {
  const {
    cdp,
    capture,
    candidateWindow,
    referenceWindow,
    readCandidateState,
    captureOne,
    until,
    output,
    env
  } = context
  if (env.TWILIGHT_CAPTURE_KEEP_POINTER !== '1') throw Error('Pointer preservation is required')
  const native = (args) =>
    execFileSync(capture, args.map(String), { env, windowsHide: true, timeout: 15000 })
  await cdp.send('Input.dispatchKeyEvent', {
    type: 'keyDown',
    modifiers: 2,
    key: 'k',
    code: 'KeyK',
    windowsVirtualKeyCode: 75
  })
  await cdp.send('Input.dispatchKeyEvent', {
    type: 'keyUp',
    modifiers: 2,
    key: 'k',
    code: 'KeyK',
    windowsVirtualKeyCode: 75
  })
  native(['--client-hotkey', candidateWindow.hwnd, candidateWindow.pid, 'Ctrl+K'])
  await until(
    async () => evaluate(cdp, '!!document.querySelector(".command-palette[open]")'),
    'reference palette'
  )
  await until(() => readCandidateState()?.dialog === '命令面板', 'native palette')
  const scenes = []
  for (const [name, query] of [
    ['empty', ''],
    ['sessions', '>会话']
  ]) {
    if (query) {
      await evaluate(
        cdp,
        `(()=>{const input=document.querySelector('.palette-input input');input.focus();input.value=${JSON.stringify(query)};input.dispatchEvent(new Event('input',{bubbles:true}))})()`
      )
      const r = readCandidateState().elements['cmd-search'].find((r) => r[2] > 0 && r[3] > 0)
      native([
        '--client-click',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round(((r[0] + r[2] / 2) * candidateWindow.dpi) / 96),
        Math.round(((r[1] + r[3] / 2) * candidateWindow.dpi) / 96)
      ])
      native(['--text', candidateWindow.hwnd, candidateWindow.pid, query])
      await until(
        () =>
          readCandidateState()?.commandQuery === query &&
          !readCandidateState()?.commandPalette?.loading,
        'native query'
      )
    }
    // Both scenarios deliberately use an unfocused input. No image pixels or styles are altered.
    await evaluate(
      cdp,
      'document.activeElement?.blur();document.getAnimations().forEach(a=>{a.pause();a.currentTime=0})'
    )
    native(['--key', candidateWindow.hwnd, candidateWindow.pid, 'tab'])
    await sleep(600)
    const layout = await evaluate(
      cdp,
      `(()=>{const selectors=['.command-palette','header','header h2','header button','.palette-input','.palette-input input','.palette-hint','.palette-results','.palette-row','.palette-row-copy strong','.palette-row-copy small','footer','footer button'];const root=document.querySelector('.command-palette');return {query:root.querySelector('input').value,active:document.activeElement?.tagName,bodyText:root.innerText,scale:devicePixelRatio,elements:Object.fromEntries(selectors.map(selector=>{const e=selector==='.command-palette'?root:root.querySelector(selector);if(!e)return[selector,null];const s=getComputedStyle(e);return[selector,{rect:e.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['fontFamily','fontSize','fontWeight','lineHeight','color','backgroundColor','borderColor','borderWidth','borderRadius','padding','margin','gap','boxShadow'].map(k=>[k,s[k]]))}]}))}})()`
    )
    writeFileSync(join(output, name + '-layout.json'), JSON.stringify(layout, null, 2))
    writeFileSync(
      join(output, name + '-native.json'),
      JSON.stringify(readCandidateState(), null, 2)
    )
    const referenceCapture = captureOne(referenceWindow, 'electron-' + name)
    const candidateCapture = captureOne(candidateWindow, 'gpui-' + name)
    captureOne(referenceWindow, 'electron-' + name + '-repeat')
    captureOne(candidateWindow, 'gpui-' + name + '-repeat')
    const comparison = compareFiles(
      join(output, 'electron-' + name + '.png'),
      join(output, 'gpui-' + name + '.png'),
      join(output, name + '-comparison')
    )
    let opaquePanel
    if (name === 'sessions') {
      const panel = layout.elements['.command-palette']
      const footer = layout.elements.footer.rect
      const expected = panel.styles.backgroundColor.match(/\d+/g).map(Number).slice(0, 3)
      const rectangle = [panel.rect.x + 24, footer.y - 60, panel.rect.x + 120, footer.y - 20].map(
        (v) => Math.round(v * layout.scale)
      )
      opaquePanel = { rectangle, expected, mismatches: {} }
      for (const prefix of ['electron', 'gpui']) {
        const image = PNG.sync.read(readFileSync(join(output, prefix + '-' + name + '.png')))
        let mismatches = 0
        for (let y = rectangle[1]; y < rectangle[3]; y++)
          for (let x = rectangle[0]; x < rectangle[2]; x++) {
            const offset = (y * image.width + x) * 4
            if (expected.some((value, channel) => image.data[offset + channel] !== value))
              mismatches++
          }
        opaquePanel.mismatches[prefix] = mismatches
      }
    }
    scenes.push({
      name,
      query,
      referenceCapture,
      candidateCapture,
      comparison,
      opaquePanel,
      referenceStable: compareFiles(
        join(output, 'electron-' + name + '.png'),
        join(output, 'electron-' + name + '-repeat.png'),
        join(output, name + '-reference-stability')
      ).passed,
      candidateStable: compareFiles(
        join(output, 'gpui-' + name + '.png'),
        join(output, 'gpui-' + name + '-repeat.png'),
        join(output, name + '-candidate-stability')
      ).passed
    })
  }
  const valid = scenes.every((s) => s.referenceStable && s.candidateStable)
  const passed = valid && scenes.every((s) => s.comparison.passed)
  writeFileSync(
    join(output, 'palette-report.json'),
    JSON.stringify({ passed, valid, mouseRepositioned: false, scenes }, null, 2)
  )
  console.log(
    JSON.stringify({
      output,
      passed,
      valid,
      scenes: scenes.map((s) => ({ name: s.name, changedPixels: s.comparison.changedPixels }))
    })
  )
  assert.equal(
    scenes.find((s) => s.name === 'sessions').opaquePanel.mismatches.gpui,
    0,
    'GPU effect must remain behind the opaque dialog'
  )
  process.exitCode = valid ? (passed ? 0 : 1) : 2
}
