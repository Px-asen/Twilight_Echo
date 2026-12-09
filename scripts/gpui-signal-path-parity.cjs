// Paired, real signal consoles. Changes go through each client's controls on disposable profiles.
'use strict'
const { execFileSync } = require('node:child_process'),
  { join } = require('node:path'),
  fs = require('node:fs'),
  assert = require('node:assert/strict')
const { evaluate } = require('./theme-visual-regression.cjs')
module.exports = async ({
  output,
  cdp,
  capture,
  candidateWindow: nw,
  referenceWindow: sw,
  readCandidateState: ui,
  env,
  captureOne,
  until
}) => {
  const sleep = (ms) => new Promise((done) => setTimeout(done, ms)),
    ref = (s) => evaluate(cdp, s)
  const save = (name, val) =>
    fs.writeFileSync(join(output, name + '.json'), JSON.stringify(val, null, 2))
  const owner = (cmd, ...args) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...args.map(String)], {
      env,
      windowsHide: true
    })
  const z = nw.dpi / 96
  const click = async (id) => {
    const loc = () => ui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
    let b = await until(loc, id, 7500)
    if (id.startsWith('signal-') || id === 'hifi-unity-cta') {
      for (
        let n = 0;
        n < 12 && (b[1] + b[3] / 2 < 174 || b[1] + b[3] / 2 > ui().height - 108);
        n++
      ) {
        owner(
          '--scroll',
          Math.round((ui().width - 140) * z),
          Math.round(ui().height * 0.57 * z),
          b[1] > ui().height - 108 ? -240 : 240
        )
        await sleep(100)
        b = loc() || b
      }
    }
    owner('--client-click', Math.round((b[0] + b[2] / 2) * z), Math.round((b[1] + b[3] / 2) * z))
  }
  const refClick = (sel) =>
    ref(
      '(()=>{const e=document.querySelector(' +
        JSON.stringify(sel) +
        ');if(!e)return false;e.click();return true})()'
    )
  const outputPanel = () =>
    ref(
      "(()=>{const stack=document.querySelector('.deck-stack');if(!stack)return null;return {text:stack.innerText,chips:[...stack.querySelectorAll('.deck-chip-row .deck-chip')].map(c=>({label:c.textContent.trim(),tone:c.dataset.tone})),chain:stack.querySelector('.deck-readout')?.innerText,meters:[...stack.querySelectorAll('.deck-meter strong')].map(e=>e.innerText),switches:[...stack.querySelectorAll('.deck-toggle')].map(e=>({key:e.querySelector('.deck-toggle-name').innerText,on:e.classList.contains('on'),disabled:e.disabled})),unity:!!stack.querySelector('.deck-unity')}})()"
    )
  const pair = async (name) => {
    if (process.env.TWILIGHT_GPUI_STREAM_INPUT_ONLY === '1') return
    await sleep(450)
    captureOne(sw, 'electron-' + name)
    captureOne(nw, 'gpui-' + name)
  }
  const state = () => ui()?.hifi
  try {
    await ref("document.querySelector('dialog.metadata-setup[open] button')?.click();true")
    if (ui()?.elements?.['consent-decline']) await click('consent-decline')
    await until(() => refClick('.hero-actions .transport-play'), 'reference plays fixture')
    await until(
      () => refClick('.player-bar .btn-play[aria-label=暂停]'),
      'reference pauses fixture'
    )
    await click('home-hero-play')
    await until(() => ui()?.elements?.['pb-hifi']?.length, 'native now playing')
    await click('pb-play-pause')
    await refClick('.hifi-toggle-button')
    await click('pb-hifi')
    const src = await until(async () => {
      const d = await outputPanel()
      return d?.meters.length === 2 && d.chain && d
    }, 'source signal path')
    const initial = await until(() => {
      const d = state()
      return (
        d?.signal?.present &&
        d.signal.capabilities_loaded &&
        d.output_chain_summary.includes(' -> ') &&
        d
      )
    }, 'native engine-backed signal')
    assert.deepEqual(
      initial.chips.map((c) => c.label),
      src.chips.map((c) => c.label)
    )
    assert.deepEqual(
      initial.chips.map((c) => c.tone.toLowerCase()),
      src.chips.map((c) => c.tone)
    )
    assert.equal(initial.output_chain_summary, src.chain)
    assert.match(initial.output_latency_text, /Buffer .+Driver .+Total /)
    assert.match(
      initial.signal.diagnostics,
      /Underrun \d+ · Drop \d+ · Restart \d+ · Lost \d+ · Recovery \d+/
    )
    // The source snapshots graph status on the audio-settings revision, while the native engine
    // reports live decoder changes. Compare counters and requested recipe separately at startup;
    // require the complete effective SRC readout to agree once the graph has been acknowledged.
    assert.equal(initial.signal.diagnostics.split(' · 实际')[0], src.meters[1].split(' · 实际')[0])
    if (!src.meters[1].endsWith('实际 SRC 未验证'))
      assert.equal(initial.signal.diagnostics, src.meters[1])
    assert.equal(
      initial.signal.exclusive_available,
      !src.switches.find((e) => e.key === 'Exclusive').disabled
    )
    save('signal-readouts', { source: src, native: initial })
    await pair('signal-path')
    if (src.unity) {
      await refClick('.deck-unity button')
      await click('hifi-unity-cta')
      await until(
        async () => !(await outputPanel()).unity && !ui().elements?.['hifi-unity-cta'],
        'unity acknowledged'
      )
    }
    const rs = (key) =>
      ref(
        "(()=>{const e=[...document.querySelectorAll('.deck-toggle')].find(e=>e.querySelector('.deck-toggle-name')?.textContent===" +
          JSON.stringify(key) +
          ");if(!e||e.disabled)return false;e.scrollIntoView({block:'center'});e.click();return true})()"
      )
    const receipts = []
    for (const [key, id, field] of [
      ['Gapless', 'signal-gapless', 'gapless'],
      ['Clip Guard', 'signal-clip', 'clip_guard'],
      ['Master DSP', 'signal-dsp', 'dsp']
    ]) {
      const old = state().signal[field]
      assert.equal((await outputPanel()).switches.find((e) => e.key === key).on, old)
      for (const target of [!old, old]) {
        assert.ok(await rs(key))
        await click(id)
        await until(
          async () =>
            !state().signal.pending &&
            state().signal[field] === target &&
            (await outputPanel()).switches.find((e) => e.key === key).on === target,
          'confirmed ' + key + ' ' + target,
          10000
        )
        assert.equal(state().signal.error, '')
        receipts.push({ key, target, native: state().signal[field] })
      }
    }
    await until(async () => {
      const original = await outputPanel()
      return state().signal.diagnostics === original.meters[1]
    }, 'same effective SRC after acknowledged processing changes')
    await pair('signal-switches')
    save('signal-controls', { receipts, source: await outputPanel(), native: state().signal })
  } catch (error) {
    save('signal-last', { native: ui(), source: await outputPanel().catch(() => null) })
    throw error
  }
}
