'use strict'
const { execFileSync } = require('node:child_process')
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { evaluate } = require('./theme-visual-regression.cjs')
module.exports = async ({
  output,
  cdp,
  capture,
  referenceWindow: sw,
  candidateWindow: nw,
  readCandidateState: ui,
  captureOne,
  until,
  env
}) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    ref = (s) => evaluate(cdp, s),
    box = (id) => ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0),
    deck = () => ui()?.dspDeck ?? ui()?.hifi?.dsp,
    z = nw.dpi / 96,
    changes = []
  const write = (name, v) =>
    fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify(v, null, 2))
  const send = (cmd, ...coords) =>
    execFileSync(capture, [cmd, nw.hwnd, nw.pid, ...coords].map(String), {
      env,
      windowsHide: true,
      timeout: 12000
    })
  const scroll = (n) => {
    let b = ui().elements['hifi-contents'][0]
    send(
      '--scroll',
      Math.round((b[0] + b[2] / 2) * z),
      Math.round((b[1] + Math.min(b[3] / 2, 240)) * z),
      n
    )
  }
  const visible = async (id) => {
    let b = await until(() => box(id), id, 12000)
    const inDrawer = id.startsWith('dsp-')
    if (inDrawer && !id.includes('-opt-')) {
      let span = box('hifi-contents')
      let lo = span[1] + 4,
        hi = Math.min(span[1] + span[3], ui().height) - 8
      for (let i = 0; i < 26; i++) {
        const y = b[1] + b[3] / 2
        if (y > lo && y < hi) break
        scroll(y > hi ? -240 : 240)
        await sleep(160)
        b = await until(() => box(id), id + ' scrolled')
      }
    }
    return b
  }
  const click = async (id) => {
    let b = await visible(id)
    send('--client-click', Math.round((b[0] + b[2] * 0.5) * z), Math.round((b[1] + b[3] * 0.5) * z))
    await sleep(100)
  }
  const gestures = []
  const drag = async (id, f0, f1) => {
    // In this fixture Loudnorm changes from measuring to unavailable. Its note above RG Preamp,
    // the select popup and the independent scroll container must all finish laying out first.
    if (id === 'dsp-preamp')
      await until(
        () =>
          deck().loudnorm &&
          !deck().loudnorm.includes('后台测量') &&
          !box('dsp-normalization-opt-3'),
        'Loudnorm meter settled after popup',
        18000
      )
    let b = await visible(id)
    send('--prepare-only', Math.round(ui().width * z), Math.round(ui().height * z))
    let stable = 0
    for (let i = 0; i < 12 && stable < 3; i++) {
      await sleep(110)
      const c = await visible(id)
      stable = c.every((v, j) => Math.abs(v - b[j]) < 0.5) ? stable + 1 : 0
      b = c
    }
    assert.ok(stable >= 3, 'moving slider ' + id)
    const Y = Math.round((b[1] + b[3] / 2) * z),
      from = Math.round((b[0] + b[2] * f0) * z),
      to = Math.round((b[0] + b[2] * f1) * z)
    const samples = [],
      timer = setInterval(() => {
        const d = deck()
        if (d)
          samples.push({
            pending: d.pending,
            value: [d.strength, d.preamp, d.balance, d.width],
            rect: box(id),
            error: d.error
          })
      }, 75)
    const gesture = { id, rect: b, from, to, Y, before: deck(), samples }
    gestures.push(gesture)
    try {
      send('--client-drag', from, Y, to, Y)
    } finally {
      clearInterval(timer)
      write('dsp-pointer-observations', gestures)
    }
  }
  const src = (js) =>
    ref(
      '(()=>{let d=document.querySelector(".deck-stack");if(!d)return null;let rows=[...d.querySelectorAll(".deck-module-row")];let row=s=>rows.find(r=>r.querySelector("strong")?.textContent.trim()===s);let button=(sel,n)=>[...d.querySelectorAll(sel)].find(b=>b.textContent.trim()===n);' +
        js +
        '})()'
    )
  const state = () =>
    src(
      'return {master:d.querySelector(".deck-master [role=switch]")?.getAttribute("aria-checked")==="true",switches:Object.fromEntries(rows.filter(r=>r.querySelector("[role=switch]")).map(r=>[r.querySelector("strong").textContent,r.querySelector("[role=switch]").getAttribute("aria-checked")==="true"])),ranges:[...d.querySelectorAll("input[type=range]")].map(e=>+e.value),mode:d.querySelector("select")?.value,clip:d.querySelector(".deck-inline-toggle")?.textContent.trim(),ir:row("Convolver")?.querySelector(".deck-module-copy span")?.textContent,phase:[...d.querySelectorAll(".deck-toggle em")].map(e=>e.textContent.trim()),note:[...d.querySelectorAll(".deck-note")].map(e=>e.innerText),actions:[...d.querySelectorAll(".deck-actions strong")].map(e=>e.innerText)}'
    )
  const ack = async (pred, label) => {
    const d = await until(
      () => {
        let v = deck()
        if (v?.error) throw Error(label + ': ' + v.error)
        return v && !v.pending && pred(v) && v
      },
      label,
      16000
    )
    changes.push({ label, native: d, source: await state() })
    return d
  }
  const pair = async (stem) => {
    await sleep(350)
    captureOne(sw, 'electron-' + stem)
    captureOne(nw, 'gpui-' + stem)
  }
  const rc = (s) =>
    ref(
      '(()=>{let b=document.querySelector(' +
        JSON.stringify(s) +
        ');if(!b)return false;b.click();return true})()'
    )
  const mode = async (key, idx) => {
    await src(
      'let s=d.querySelector("select");s.value=' +
        JSON.stringify(key) +
        ';s.dispatchEvent(new Event("change",{bubbles:true}));return true'
    )
    await click('dsp-normalization-trigger')
    await click('dsp-normalization-opt-' + idx)
    await ack((d) => d.mode === key, 'normalization ' + key)
    await until(async () => (await state()).mode === key, 'original ' + key)
  }
  const on = async (id, property, name, value) => {
    const s = await state(),
      actual = name === 'Master' ? s.master : s.switches[name]
    if (actual !== value)
      await src(
        (name === 'Master'
          ? 'd.querySelector(".deck-master [role=switch]")'
          : 'row(' + JSON.stringify(name) + ').querySelector("[role=switch]")') +
          '.click();return true'
      )
    if (deck()[property] !== value) await click(id)
    await ack((d) => d[property] === value, id + ' ' + value)
    await until(async () => {
      let s = await state()
      return (name === 'Master' ? s.master : s.switches[name]) === value
    }, 'original ' + name)
  }
  const slide = async (id, property, index, first, last, min, max, wire) => {
    await drag(id, first, last)
    const expected = min + (max - min) * last
    const val = (
      await ack((d) => Math.abs(d[property] - expected) < (max - min) * 0.02, id + ' final drag')
    )[property]
    const sourceVal = Number((val * wire).toFixed(1))
    await src(
      'let r=d.querySelectorAll("input[type=range]")[' +
        index +
        '];r.value=' +
        sourceVal +
        ';r.dispatchEvent(new Event("input",{bubbles:true}));return true'
    )
    await until(
      async () => Math.abs((await state()).ranges[index] - sourceVal) < 0.011,
      'original drag ' + id
    )
    return val
  }
  try {
    await ref("document.querySelector('dialog.metadata-setup[open] button')?.click();true")
    if (box('consent-decline')) await click('consent-decline')
    await until(() => rc('.hero-actions .transport-play'), 'source fixture play')
    await until(() => rc('.player-bar .btn-play[aria-label=暂停]'), 'source fixture pause')
    await click('home-hero-play')
    await until(() => box('pb-hifi'), 'native fixture selected')
    await click('pb-play-pause')
    await rc('.hifi-toggle-button')
    await until(
      () =>
        ref(
          "(()=>{const b=[...document.querySelectorAll('.deck-rail-btn')].find(b=>b.textContent.trim()==='DSP');if(!b)return false;b.click();return true})()"
        ),
      'original DSP tab'
    )
    await click('pb-hifi')
    await click('hifi-tab-dsp')
    await until(() => deck()?.loaded, 'native real rack')
    await until(async () => (await state())?.ranges?.length === 4, 'original DSP deck')
    await pair('dsp-default')
    await on('dsp-master', 'master', 'Master', false)
    const heldCrossfeed = deck().crossfeed
    assert.equal(
      await src("return getComputedStyle(d.querySelector('.deck-modules')).pointerEvents"),
      'none'
    )
    await click('dsp-crossfeed')
    assert.equal(deck().crossfeed, heldCrossfeed)
    await on('dsp-master', 'master', 'Master', true)
    await on('dsp-eq', 'eq', 'Equalizer', true)
    await on('dsp-crossfeed', 'crossfeed', 'Crossfeed', true)
    await slide('dsp-strength', 'strength', 0, 0.12, 0.73, 0, 1, 100)
    for (const [i, k] of ['off', 'track', 'album', 'loudnorm'].entries()) await mode(k, i)
    await slide('dsp-preamp', 'preamp', 1, 0.2, 0.67, -12, 12, 1)
    const clip = !deck().clip
    await src('d.querySelector(".deck-inline-toggle").click();return true')
    await click('dsp-clip')
    await ack((d) => d.clip === clip, 'clip guard')
    await slide('dsp-balance', 'balance', 2, 0.42, 0.68, -1, 1, 100)
    await slide('dsp-width', 'width', 3, 0.55, 0.79, 0, 2, 100)
    for (const [i, k] of ['left', 'right'].entries()) {
      await src('d.querySelectorAll(".deck-toggle")[' + i + '].click();return true')
      await click('dsp-' + k)
      await ack((d) => d[k] === true, k + ' phase')
    }
    await src(
      'd.querySelector(".deck-toggles").scrollIntoView({block:"center",behavior:"instant"});return true'
    )
    await pair('dsp-stereo')
    await src('row("Balance / Phase").querySelector("button").click();return true')
    await click('dsp-reset')
    await ack((d) => !d.left && !d.right && d.width === 1 && d.balance === 0, 'reset stereo')
    // Use the actual OS chooser. Source import may return a path without binding it;
    // retain that evidence rather than injecting a private setting into the renderer.
    const ir = path.join(output, 'audition-ir.wav'),
      pcm = Buffer.alloc(44 + 1024 * 2)
    pcm.write('RIFF')
    pcm.writeUInt32LE(pcm.length - 8, 4)
    pcm.write('WAVEfmt ', 8)
    pcm.writeUInt32LE(16, 16)
    pcm.writeUInt16LE(1, 20)
    pcm.writeUInt16LE(1, 22)
    pcm.writeUInt32LE(48000, 24)
    pcm.writeUInt32LE(96000, 28)
    pcm.writeUInt16LE(2, 32)
    pcm.writeUInt16LE(16, 34)
    pcm.write('data', 36)
    pcm.writeUInt32LE(2048, 40)
    pcm.writeInt16LE(30000, 44)
    fs.writeFileSync(ir, pcm)
    const choose = (pid) =>
      execFileSync(
        'powershell.exe',
        [
          '-NoProfile',
          '-ExecutionPolicy',
          'Bypass',
          '-File',
          path.join(__dirname, 'gpui-artwork-picker.ps1'),
          '-ProcessId',
          String(pid),
          '-Selection',
          ir
        ],
        { env, windowsHide: true, timeout: 22000 }
      )
    await click('dsp-ir-choose')
    choose(nw.pid)
    await ack((d) => d.ir.endsWith('audition-ir.wav') && d.convolver, 'decoded IR loaded')
    await src('row("Convolver").querySelector(".deck-btn").click();return true')
    choose(sw.pid)
    await sleep(400)
    const originalIr = (await state()).ir
    await click('dsp-ir-clear')
    await ack((d) => !d.ir && !d.convolver, 'IR cleared')
    if (originalIr?.endsWith('audition-ir.wav'))
      await src('button(".deck-btn","清除")?.click();return true')
    await src(
      'd.querySelector(".deck-master").scrollIntoView({block:"start",behavior:"instant"});return true'
    )
    scroll(2160)
    await sleep(350)
    await pair('dsp-edited')
    await src('button(".deck-btn","打开 EQ").click();return true')
    await click('dsp-eq-page')
    await until(
      () => ui()?.tool === 'Dsp' && ui()?.dspRack?.activeTab === 'equalizer',
      'native EQ navigation'
    )
    await until(() => ref("!!document.querySelector('.eq-page')"), 'original EQ navigation')
    const eq = { tool: ui().tool, tab: ui().dspRack.activeTab }
    await click('tb-back')
    if (!box('hifi-tab-dsp')) await click('pb-hifi')
    await click('hifi-tab-dsp')
    if (!(await ref("!!document.querySelector('.deck-master')"))) {
      if (await ref("!!document.querySelector('.eq-page')")) {
        await rc('.title-bar .back-btn')
        await until(() => rc('.hifi-toggle-button'), 'source exit EQ and reopen HiFi')
      } else {
        await until(() => rc('.hifi-toggle-button'), 'source reopen HiFi')
      }
      await until(
        () =>
          ref(
            "(()=>{let b=[...document.querySelectorAll('.deck-rail-btn')].find(e=>e.textContent.trim()==='DSP');if(!b)return false;b.click();return true})()"
          ),
        'source reopen DSP'
      )
      await until(() => ref("!!document.querySelector('.deck-master')"), 'source DSP deck mounted')
    }
    await until(
      () =>
        ref(
          '(()=>{let m=document.querySelector(".deck-master");let d=m?.closest(".deck-stack");let b=d&&[...d.querySelectorAll(".deck-actions button")].find(el=>el.textContent.includes("完整 DSP 设置"));if(!b)return false;b.click();return true})()'
        ),
      'source open full DSP settings'
    )
    await click('dsp-link-full')
    await until(
      () =>
        ui()?.tool === 'Settings' &&
        ui()?.settingsSection === 'playback' &&
        ui()?.settingsAnchor === 'dsp',
      'full DSP settings'
    )
    await until(
      () =>
        ref("!!document.querySelector('#dsp-master,#setting-dsp-master,.settings-preview-page')"),
      'original full DSP settings'
    )
    write('dsp-deck-receipt', {
      sourceIrAfterPicker: originalIr,
      nativeEQPage: eq,
      settings: [ui().tool, ui().settingsSection, ui().settingsAnchor],
      changes
    })
  } catch (err) {
    write('dsp-deck-failure', {
      message: String(err),
      native: ui(),
      source: await state().catch(() => null),
      changes
    })
    captureOne(nw, 'gpui-dsp-deck-failure')
    captureOne(sw, 'electron-dsp-deck-failure')
    throw err
  }
}
