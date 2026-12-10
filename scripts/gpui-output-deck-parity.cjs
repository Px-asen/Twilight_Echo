// Use matching disposable profiles; never select ASIO or exclusive on a user's active DAC.
'use strict'
const { execFileSync } = require('node:child_process'),
  fs = require('node:fs'),
  path = require('node:path'),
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
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    ref = (s) => evaluate(cdp, s),
    z = nw.dpi / 96
  const send = (cmd, x, y, n) =>
    execFileSync(
      capture,
      [cmd, nw.hwnd, nw.pid, Math.round(x * z), Math.round(y * z), ...(n ? [n] : [])].map(String),
      { env, windowsHide: true }
    )
  const source = () =>
    ref(
      "(()=>{let s=document.querySelector('.deck-stack');return s?{fields:Object.fromEntries([...s.querySelectorAll('.deck-field select')].map(c=>[c.parentElement.querySelector('span').textContent.trim(),c.value])),devices:[...s.querySelectorAll('.deck-device strong')].map(e=>e.innerText),backends:[...s.querySelectorAll('.deck-segmented button')].map(e=>e.innerText),current:s.querySelector('.deck-segmented .active')?.innerText,stage:s.querySelector('.deck-readout')?.textContent?.trim()}:null})()"
    )
  const node = () => ui()?.hifi?.output,
    save = (k, v) => fs.writeFileSync(path.join(output, k + '.json'), JSON.stringify(v, null, 2))
  const click = async (id, range = false, fraction = 0.5) => {
    const get = () => ui()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
    let b = await until(get, id)
    if (range && !id.includes('-opt-')) {
      const top = ui().elements['hifi-contents'][0][1] + 12,
        bottom = ui().height - 130
      for (let i = 0; i < 22; i++) {
        const y = b[1] + b[3] / 2
        if (y >= top + 4 && y < bottom - 30) break
        send('--scroll', ui().width - 100, (top + bottom) / 2, y < top + 4 ? 240 : -240)
        await sleep(100)
        b = get() || b
      }
    }
    if (b[1] + b[3] / 2 >= ui().height || b[1] + b[3] / 2 < 0)
      throw Error('clipped ' + id + ': ' + JSON.stringify(b))
    send('--client-click', b[0] + b[2] * fraction, b[1] + b[3] / 2)
  }
  const rc = (s) =>
    ref(
      '(()=>{const x=document.querySelector(' +
        JSON.stringify(s) +
        ');if(!x)return false;x.click();return true})()'
    )
  const pair = (s) => {
    captureOne(sw, 'electron-' + s)
    captureOne(nw, 'gpui-' + s)
  }
  const changes = []
  try {
    await ref("document.querySelector('dialog.metadata-setup[open] button')?.click();true")
    if (ui().elements?.['consent-decline']) await click('consent-decline')
    await until(() => rc('.hero-actions .transport-play'), 'source silent fixture')
    await until(() => rc('.player-bar .btn-play[aria-label=暂停]'), 'pause source')
    await click('home-hero-play')
    await until(() => ui()?.elements?.['pb-hifi']?.length, 'selected native recording')
    await click('pb-play-pause')
    await rc('.hifi-toggle-button')
    await click('pb-hifi')
    await until(
      () =>
        ref(
          "(()=>{const b=[...document.querySelectorAll('.deck-rail button')].find(e=>e.innerText.trim()==='输出');if(!b)return false;b.click();return true})()"
        ),
      'original output tab'
    )
    await click('hifi-tab-output')
    const original = await until(async () => {
      const x = await source()
      return x?.backends?.length && x
    }, 'original backend and device results')
    const initial = await until(
      () => node()?.loaded && !node().busy && node(),
      'device enumeration'
    )
    assert.deepEqual(original.backends, ['系统音频输出', '专业声卡输出'])
    assert.equal(original.current, '系统音频输出')
    assert.deepEqual(
      initial.devices.map((d) => d.label || d.name || d.id),
      original.devices
    )
    save('output-inventory', { source: original, native: initial })
    pair('output-inventory')
    const select = async (label, id, field, val, idx) => {
      const choose =
        "(()=>{let s=[...document.querySelectorAll('.deck-field select')].find(e=>e.parentElement.querySelector('span').textContent.trim()===" +
        JSON.stringify(label) +
        ");if(!s)return false;s.scrollIntoView({block:'center'});s.value=" +
        JSON.stringify(val) +
        ";s.dispatchEvent(new Event('change',{bubbles:true}));return true})()"
      assert.ok(await ref(choose))
      await click(id + '-trigger', true)
      await click(id + '-opt-' + idx, true)
      await until(
        async () => {
          const d = node()
          return (
            d &&
            !d.busy &&
            (d.error
              ? (() => {
                  throw Error(d.error)
                })()
              : d[field] === val) &&
            (await source()).fields[label] === val
          )
        },
        'confirmed ' + label + ' ' + val,
        16000
      )
      changes.push({
        label,
        value: val,
        native: node()[field],
        original: (await source()).fields[label]
      })
    }
    for (const [label, id, field, v, n, orig, zero] of [
      ['Buffer', 'output-buffer', 'buffer', '128', 2, '0', 0],
      ['Routing', 'output-routing', 'routing', 'stereo', 1, 'auto', 0],
      ['PCM → DSD', 'output-pcm-dsd', 'pcm_to_dsd', 'dsd64', 1, 'off', 0],
      ['DSD Mode', 'output-dsd', 'dsd', 'pcm', 1, 'auto', 0],
      ['DSD Rate Policy', 'output-dsd-policy', 'policy', 'exact', 1, 'pcm-fallback', 0],
      ['Target Rate', 'output-target', 'target', '96000', 4, 'device', 0],
      ['Resampler', 'output-quality', 'quality', 'high', 1, 'native', 0],
      ['Dither', 'output-dither', 'dither', 'tpdf', 1, 'off', 0]
    ]) {
      assert.equal(initial[field], orig)
      assert.equal(original.fields[label], orig)
      await select(label, id, field, v, n)
      if (field === 'target') assert.equal(node().stage_active, true)
      await select(label, id, field, orig, zero)
    }
    await until(async()=>{const a=await source();return a.stage&&a.stage===node()?.stage_hint},'equal measured output-stage summary')
    pair('output-stage')
    // Change the real slider in both directions. No new track is started while changing routes.
    for (const sec of [6, 0]) {
      assert.ok(
        await ref(
          "(()=>{const s=document.querySelector('.deck-stack input[type=range]');if(!s)return false;s.value=" +
            sec +
            ";s.dispatchEvent(new Event('input',{bubbles:true}));return true})()"
        )
      )
      await click('output-crossfade-track', true, sec === 6 ? 0.5 : 0.001)
      await until(
        async () =>
          node().crossfade === sec &&
          !node().busy &&
          !node().error &&
          (await ref(
            "document.querySelector('.deck-control-head strong')?.textContent?.trim()"
          )) ===
            sec.toFixed(1) + ' s',
        'confirmed crossfade ' + sec
      )
      changes.push({ label: 'Crossfade', seconds: sec, native: node().crossfade })
    }
    const rev = node().read_revision
    await rc('.deck-link')
    await click('output-refresh', true)
    if (rev !== undefined)
      await until(
        () => node().read_revision > rev && !node().busy && !node().error,
        'confirmed refresh'
      )

    save('output-edits', { changes, source: await source(), native: node() })
  } catch (e) {
    save('output-failure', {
      source: await source().catch(() => null),
      native: node(),
      elements: Object.fromEntries(
        Object.entries(ui()?.elements || {}).filter(([k]) => k.startsWith('output-'))
      )
    })
    captureOne(nw, 'gpui-output-error')
    throw e
  }
}
