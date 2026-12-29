// Record the real visualizer document, transport and analyzer. Only the disposable
// recording is generated: the host still opens the normal library and audio tap.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const live = process.env.TWILIGHT_GPUI_VIS_LIVE === '1'
const level = ['1', 'sine'].includes(process.env.TWILIGHT_GPUI_VIS_METER)
const plainSine = process.env.TWILIGHT_GPUI_VIS_METER === 'sine'
const { evaluate } = require('./theme-visual-regression.cjs')
// Count instrument ink in the plot proper, excluding the baseline, labels and
// playhead badge. A released tap must not leave the last painted FFT on screen.
function spectrumInk(file, rect, z) {
  const { PNG } = require('pngjs'),
    p = PNG.sync.read(fs.readFileSync(file)),
    [x, y, w, h] = rect
  let total = 0,
    cols = 0
  for (let i = Math.ceil(x * z) + 2; i < Math.floor((x + w) * z) - 2; i++) {
    let col = false
    for (let j = Math.ceil(y * z) + 2; j < Math.floor((y + h) * z) - 4; j += 2) {
      const k = (j * p.width + i) * 4
      if (p.data[k] < 130 && p.data[k + 1] < 130 && p.data[k + 2] < 140) {
        col = true
        total++
      }
    }
    if (col) cols++
  }
  return { columns: cols, pixels: total }
}
exports.prepare = (out) => {
  const file = path.join(out, 'fixture-music', 'Night Garden', 'Night Bloom.wav')
  const bytes = fs.readFileSync(file)
  assert.equal(bytes.toString('ascii', 0, 4), 'RIFF')
  let rate, step, start, len
  for (let i = 12; i + 8 <= bytes.length; ) {
    const tag = bytes.toString('ascii', i, i + 4),
      size = bytes.readUInt32LE(i + 4)
    if (tag === 'fmt ') {
      rate = bytes.readUInt32LE(i + 12)
      step = bytes.readUInt16LE(i + 20)
      assert.equal(bytes.readUInt16LE(i + 22), 24)
    }
    if (tag === 'data') {
      start = i + 8
      len = size
      break
    }
    i += 8 + size + (size % 2)
  }
  assert.equal(step, 3)
  assert.equal(rate, 96000)
  assert(start && len > rate * step * 35)
  const wave = Buffer.alloc(rate * step)
  for (let i = 0; i < rate; i++) {
    const t = i / rate,
      pulse = live
        ? 0.03 + 2.7 * Math.min(1, (t % 0.5) / 0.006) * Math.exp(-(t % 0.5) / 0.055)
        : 0.38 + 0.62 * (0.5 - 0.5 * Math.cos(4 * Math.PI * t))
    const a = plainSine
      ? 0.024 * Math.sin(2 * Math.PI * 3000 * t)
      : (level ? 0.024 : 0.0035 * pulse) *
        (Math.sin(2 * Math.PI * 220 * t) + 0.45 * Math.sin(2 * Math.PI * 880 * t))
    wave.writeIntLE(Math.round(a * 8388607), i * step, 3)
  }
  for (let i = 0; i < len; i += wave.length)
    wave.copy(bytes, start + i, 0, Math.min(len - i, wave.length))
  fs.writeFileSync(file, bytes)
}
exports.check = async ({
  cdp,
  until,
  output,
  referenceWindow,
  candidateWindow: nw,
  capture,
  captureOne,
  nativeProfile,
  readCandidateState: ui,
  env
}) => {
  const paired = process.env.TWILIGHT_GPUI_VERIFY_VISUALIZER === 'paired'
  const instrument = () => until(() => ui()?.instrument, 'current instrument snapshot', 2500)
  const z = nw.dpi / 96
  const engine = () => {
    try {
      return JSON.parse(fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json')))
    } catch {
      return {}
    }
  }
  const hit = async (id, ratio = 0.5) => {
    let b = await until(() => ui()?.elements?.[id]?.[0], id, 7500)
    require('node:child_process').execFileSync(
      capture,
      [
        '--client-click',
        String(nw.hwnd),
        String(nw.pid),
        String(Math.round(z * (b[0] + b[2] * ratio))),
        String(Math.round(z * (b[1] + b[3] / 2)))
      ],
      { env, windowsHide: true, timeout: 10000 }
    )
  }
  const inspectInk = async (tag, expected, src) => {
    const r = spectrumInk(
        path.join(output, 'electron-visualizer-' + tag + '.png'),
        src.areas['#spectrum-canvas'],
        z
      ),
      n = spectrumInk(
        path.join(output, 'gpui-visualizer-' + tag + '.png'),
        ui().elements['vis-spectrum'][0],
        z
      )
    record('spectrum-ink-' + tag, { source: r, native: n })
    for (const s of [r, n])
      if (expected) assert(s.pixels > 20 && s.columns > 2, tag + ' shows measured spectral energy')
      else assert.equal(s.pixels, 0, 'paused spectrum releases painted bars')
  }
  const ref = (x) => evaluate(cdp, x),
    record = (n, x) => fs.writeFileSync(path.join(output, n + '.json'), JSON.stringify(x, null, 2))
  const click = async (sel) => {
    await until(
      () => ref('!!document.querySelector(' + JSON.stringify(sel) + ')'),
      'source ' + sel,
      8000
    )
    await ref('document.querySelector(' + JSON.stringify(sel) + ').click()')
  }
  if (
    process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY === '1' &&
    process.env.TWILIGHT_GPUI_VIS_REFERENCE_VIEWPORT
  ) {
    const [width, height] = process.env.TWILIGHT_GPUI_VIS_REFERENCE_VIEWPORT.split(',').map(Number)
    await cdp.send('Emulation.setDeviceMetricsOverride', {
      width,
      height,
      deviceScaleFactor: referenceWindow.dpi / 96,
      mobile: false
    })
  }
  if (level)
    await ref(
      "window.api.core.onMessage(({message})=>{if(message.kind==='state' && message.snapshot.playback){window.__meterTransport=message.snapshot.playback}});true"
    )
  await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
  await click('.hero-actions .transport-play')
  await click('.app-shell-player [title=打开播放页面]')
  await click('.visualizer-toggle-button')
  if (paired) {
    if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
    await hit('home-hero-play')
    await hit('pb-cover')
    await hit('pm-vis-btn')
  }
  const frame = await until(async () => {
    const { frameTree } = await cdp.send('Page.getFrameTree')
    return frameTree.childFrames?.find((f) => f.frame.url.includes('audio-visualizer/index.html'))
      ?.frame
  }, 'source analyzer document')
  const { executionContextId: contextId } = await cdp.send('Page.createIsolatedWorld', {
    frameId: frame.id,
    worldName: 'visualizer-observation'
  })
  const probe = async (expression) => {
    const r = await cdp.send('Runtime.evaluate', {
      expression,
      contextId,
      awaitPromise: true,
      returnByValue: true
    })
    if (r.exceptionDetails) throw Error(r.exceptionDetails.exception?.description)
    return r.result.value
  }
  const read = () =>
    probe(
      "(()=>{const rect=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]}, ids=Object.fromEntries([...document.querySelectorAll('[id]')].filter(e=>!e.children.length && !['script','canvas','path'].includes(e.localName)).map(e=>[e.id,e.textContent.trim()])), areas=Object.fromEntries(['.app-viewport','.left-panel','.radar-container','.album-art-box','.controls-container','#btn-prev','#btn-play-pause','#btn-next','.right-panel','.header-section','.source-tag-row','.quality-container','.stats-grid-row','.stat-label','.stat-value','.spectrum-hz-labels','.metric-number','.meta-label','.meta-val','.controls-ring','#display-title','#display-artist','.spectrum-outer-container','#spectrum-canvas','#waveform-scrubber','#timeline-time-labels','.bottom-metrics-row','.metadata-table','.footer-row'].map(s=>[s,document.querySelector(s)]).filter(([,e])=>e).map(([s,e])=>[s,rect(e)]));return {ids,areas,width:innerWidth,height:innerHeight,body:document.body.innerText,bpmTitle:document.getElementById('display-bpm').title,cover:!!document.querySelector('#album-cover-img')?.naturalWidth,playing:getComputedStyle(document.querySelector('#svg-pause')).display!=='none'}})()"
    )
  await probe(
    "window.addEventListener('message',e=>{const s=e.data;if(s?.kind==='spectrum'&&s.active){window.__observedAnalyzer={bars:s.bars.length,max:Math.max(...s.bars),waveform:s.waveform.length,rate:s.sampleRate,peak:s.peakDb,rms:s.rmsDb,lufs:s.lufsMomentary};if(window.__captureSteady&&Number.isFinite(s.lufsMomentary)){window.__captureSteady.min=Math.min(window.__captureSteady.min,s.lufsMomentary);window.__captureSteady.max=Math.max(window.__captureSteady.max,s.lufsMomentary)}}});true"
  )
  const first = await until(
    async () => {
      const s = await read()
      return s.ids['display-title'] === 'Night Bloom' && s.cover && s.playing && s
    },
    'loaded reference recording',
    12000
  )
  record('visualizer-reference-playing', first)
  if (paired) {
    const native = await until(
      () => {
        const v = ui()?.instrument
        return v?.title === 'Night Bloom' && v?.active && v.fields[2][1] === 'Mono' && v
      },
      'native PCM analyzer',
      12000
    )
    const src = await until(() => probe('window.__observedAnalyzer'), 'source PCM analyzer', 5500)
    record('visualizer-playing', { native, source: src })
    assert.equal(native.hasBar, false)
    assert.equal(native.quality, first.ids['display-quality'])
    assert(src.bars === 140 && src.waveform === 256 && src.max > 0)
    const fields = [
      'meta-samplerate',
      'meta-bitdepth',
      'meta-channels',
      'meta-bitrate',
      'meta-filesize',
      'meta-format'
    ]
    for (const [i, k] of fields.entries()) assert.equal(native.fields[i][1], first.ids[k], k)
    if (level) {
      await until(
        () => engine().transport === 'Playing' && engine().position > 4,
        'steady native tone'
      )
      const q = await read(),
        meter = (await instrument()).readout.slice(2),
        source = [Number(q.ids['val-dynamic-range']), Number(q.ids['val-loudness'])]
      await probe('window.__captureSteady={min:0,max:-120};true')
      const series = []
      for (let i = 0; i < 12; i++) {
        const data = await read(),
          measured = await instrument()
        series.push({
          source: +data.ids['val-loudness'],
          sourceTap: await probe('window.__observedAnalyzer'),
          crestDb: measured.readout[2],
          native: measured.readout[3],
          nativeTap: measured.levels
        })
        await new Promise((r) => setTimeout(r, 140))
      }
      const transport = await ref(
        '(()=>{const p=window.__meterTransport||{};return {volume:p.volume,backend:p.actualBackend,rate:p.actualSampleRate,chs:p.sourceChannels,replayGainDb:p.replayGainDb,loudnorm:p.loudnormActive}})()'
      )
      const nativeTransport = engine().native
      const sourceRange = await probe('window.__captureSteady')
      record('steady-tone', {
        source,
        native: meter,
        series,
        sourceRange,
        transport,
        nativeTransport
      })
      assert.equal(transport.volume, 0.7)
      assert(
        Math.abs(transport.volume - nativeTransport.volume) < 0.0001,
        'actual decoder gain, not only slider state'
      )
      assert(
        series.every((s) => Math.abs(s.sourceTap.peak - s.nativeTap[0]) < 0.08),
        'capture peak at the same physical input and saved software gain'
      )
      assert(source[1] > -60 && meter[1] > -60)
      // The old document used a spectrum-height ratio, not a crest factor in dB.
      assert(
        series.every(({ crestDb, nativeTap: [peak, rms] }) =>
          [crestDb, peak, rms].every(Number.isFinite) && Math.abs(crestDb - (peak - rms)) < 0.001
        ),
        'crest factor uses the peak and RMS from the same native block'
      )
      if (plainSine)
        assert(
          series.every((s) => Math.abs(s.source - s.native) < 0.16),
          'steady 3kHz readout agrees across capture blocks'
        )
      else {
        const minSrc = Math.min(sourceRange.min, ...series.map((s) => s.source)),
          maxSrc = Math.max(sourceRange.max, ...series.map((s) => s.source))
        assert(
          series.every((s) => s.native >= minSrc - 0.2 && s.native <= maxSrc + 0.2),
          'independent blocks of the two-tone recording stay in the same measured loudness interval'
        )
      }
    } else {
      const tempo = await until(
        async () => {
          const source = await read(),
            v = ui()?.instrument
          if (
            v?.readout?.[1] !== (live ? 'live' : 'metadata') ||
            source.bpmTitle !== (live ? 'Live BPM' : 'Metadata BPM')
          )
            return false
          return {
            source: source.ids['display-bpm'],
            native: v.readout[0],
            kind: v.readout[1],
            sourceMeters: [source.ids['val-dynamic-range'], source.ids['val-loudness']],
            nativeMeters: v.readout.slice(2)
          }
        },
        live ? 'live tempo from the two audio taps' : 'analyzed BPM reaches both panels',
        live ? 30000 : 10000
      )
      record('tempo-readout', tempo)
      if (live) {
        assert(
          Math.abs(+tempo.source - 120) < 5 && Math.abs(tempo.native - 120) < 5,
          'both analyzers find the 120 BPM pulse train'
        )
        assert(
          !fs.existsSync(path.join(nativeProfile, 'data', 'bpm-analysis-cache.json')),
          'auto-analysis disabled: live readout does not create any recording analysis'
        )
      } else {
        const { DatabaseSync } = require('node:sqlite')
        const readCache = (dir) =>
          JSON.parse(fs.readFileSync(path.join(dir, 'bpm-analysis-cache.json'))).entries
        const sc = readCache(path.join(output, 'electron-profile')),
          nc = readCache(path.join(nativeProfile, 'data'))
        const key = Object.keys(sc).find((s) => s.includes('night bloom.wav'))
        const { analyzedAt: srcDate, ...s } = sc[key],
          { analyzedAt: nativeDate, ...n } = nc[key]
        assert.equal(+tempo.source, tempo.native)
        assert.equal(n.bpm, tempo.native)
        assert.deepEqual(n, s)
        assert(n.tempoMap?.length && srcDate && nativeDate)
        const db = new DatabaseSync(path.join(nativeProfile, 'data', 'twilight.sqlite'), {
          readOnly: true
        })
        try {
          const { json } = db
            .prepare(
              "SELECT json_extract(e.source_payload_json,'$.bpmAnalysis') AS json FROM track_ext e JOIN tracks t ON e.track_id=t.id WHERE t.title=?"
            )
            .get('Night Bloom')
          assert.deepEqual(JSON.parse(json), nc[key])
        } finally {
          db.close()
        }
        record('discovered-tempo', { key, source: sc[key], native: nc[key], persisted: true })
      }
    }
    if (process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY !== '1') {
      captureOne(referenceWindow, 'electron-visualizer-playing')
      captureOne(nw, 'gpui-visualizer-playing')
      await inspectInk('playing', true, first)
    }
    await hit('vis-play')
    await until(
      () =>
        engine().transport === 'Paused' &&
        ui()?.instrument?.active === false &&
        !ui()?.barRuntime?.spectrumLease,
      'native pauses and releases its tap',
      6500
    )
  }
  await probe("document.querySelector('#btn-play-pause').click()")
  const paused = await until(async () => {
    const s = await read()
    return !s.playing && s
  }, 'analyzer transport paused')
  record('visualizer-reference-paused', paused)
  if (paired)
    record('paused-receipt', {
      source: paused.ids['playhead-badge'],
      native: engine().position,
      tap: (await instrument()).active,
      lease: ui().barRuntime.spectrumLease
    })
  if (!paired && process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY !== '1')
    captureOne(referenceWindow, 'electron-visualizer-paused')
  if (paired) {
    await hit('vis-wave', 0.63)
    const pos = await until(() => {
      const v = engine()
      return v.transport === 'Paused' && Math.abs(v.position - 25.2) < 0.16 && v.position
    }, 'waveform seek commits to native audio')
    await probe(
      "(()=>{const e=document.querySelector('#waveform-scrubber'),r=e.getBoundingClientRect();e.dispatchEvent(new MouseEvent('click',{bubbles:true,clientX:r.x+.63*r.width,clientY:r.y+r.height/2}))})()"
    )
    const scr = await until(async () => {
      const v = await read()
      return v.ids['playhead-badge'] === '0:25' && v.ids['playhead-badge']
    }, 'source waveform updates playhead')
    record('visualizer-scrub', { source: scr, native: pos })
    const still = await read()
    record('paused-meters', {
      reference: [still.ids['val-dynamic-range'], still.ids['val-loudness']],
      native: (await instrument()).readout.slice(2)
    })
    if (plainSine) {
      const [r, l] = (await instrument()).readout.slice(2)
      assert(
        Math.abs(10 * Math.log10(2) - r) < 0.25 &&
          Math.abs(+still.ids['val-loudness'] - l) < 0.45,
        'paused meters preserve the sine crest factor and measured loudness'
      )
    }
    if (process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY !== '1') {
      captureOne(referenceWindow, 'electron-visualizer-paused')
      captureOne(nw, 'gpui-visualizer-paused')
      await inspectInk('paused', false, still)
    }

    await hit('vis-next')
  }
  await probe("document.querySelector('#btn-next').click()")
  await until(async () => {
    const s = await read()
    if (s.ids['display-title'] === 'Night Rain') {
      record('visualizer-reference-next', s)
      return true
    }
  }, 'analyzer advances the actual queue')
  if (paired) {
    await until(
      () => ui()?.instrument?.title === 'Night Rain',
      'native analyzer follows the next recording'
    )
    await hit('vis-prev')
    await until(() => ui()?.instrument?.title === 'Night Bloom', 'native analyzer goes back')
    await hit('vis-close')
    await until(
      () =>
        !ui()?.instrument &&
        !ui()?.barRuntime?.spectrumLease &&
        ui()?.elements?.['pb-standard-seek'],
      'close restores ordinary native player'
    )
  }
  await click('.visualizer-toggle-button--close')
  await until(
    () =>
      ref(
        "!document.querySelector('.visualizer-iframe')&&!!document.querySelector('.app-shell-player .progress-slider')"
      ),
    'close returns to the cover and bar'
  )
  if (paired && process.env.TWILIGHT_GPUI_VIS_SETTINGS === '1')
    await require('./gpui-tempo-settings-parity.cjs')({
      cdp,
      ref,
      nw,
      referenceWindow,
      hit,
      click,
      ui,
      until,
      env,
      capture,
      captureOne,
      nativeProfile,
      output,
      record
    })
}
