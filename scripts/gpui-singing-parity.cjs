// One local TTML recording runs through both real library, audio, lyric and
// glyph-rendering paths. The probes only observe layout/paint; seeking uses the
// actual progress rails. Input-only iterations leave the paired pictures to review.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { evaluate } = require('./theme-visual-regression.cjs')
const score =
  '<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata"><head><metadata><ttm:agent xml:id="v1" type="person"/><ttm:agent xml:id="v2" type="person"/></metadata></head><body><div>' +
  '<p begin="0" end="7" ttm:agent="v1"><span begin="0" end="4">MMMM</span> <span begin="4" end="7">rises</span><span ttm:role="x-translation" begin="0" end="7">银色的月光</span><span ttm:role="x-bg" begin="2.4" end="4.3"><span begin="2.4" end="4.3">echo</span><span ttm:role="x-translation" begin="2.4" end="4.3">回声</span></span></p>' +
  '<p begin="0.12" end="7" ttm:agent="v2"><span begin="0.12" end="3.6">星</span><span begin="3.6" end="7">光</span></p>' +
  '<p begin="8" end="15" ttm:agent="v2"><span begin="8" end="12">ليالي</span> <span begin="12" end="15">الصيف</span></p>' +
  '<p begin="16" end="22" ttm:agent="v1"><span begin="16" end="18">Sil</span><span begin="18" end="20">ver </span><span begin="20" end="22">🌙</span></p></div></body></tt>'
// Measure the painted strokes, not just the gradient's declared coordinates.
// The local empty gutter removes the backdrop. Four equal sections then
// distinguish an illuminated first M from the remaining unsung strokes.
function paintedStrokeBands(file, rect, padding, scale) {
  const { PNG } = require('pngjs'),
    p = PNG.sync.read(fs.readFileSync(file))
  const [x, y, w, h] = rect,
    ink = (i, j) => {
      let k = (Math.round(j) * p.width + Math.round(i)) * 4
      return p.data[k] * 0.213 + p.data[k + 1] * 0.715 + p.data[k + 2] * 0.072
    }
  const bands = [0, 0, 0, 0],
    width = Math.floor((w - padding * 2) * scale)
  for (let i = 0; i < width; i++) {
    const b = Math.floor((i * 4) / width)
    for (let j = Math.ceil((y + h * 0.17) * scale); j < Math.floor((y + h * 0.86) * scale); j++)
      bands[b] = Math.max(
        bands[b],
        Math.round(ink((x + padding) * scale + i, j) - ink((x + padding - 13) * scale, j))
      )
  }
  return bands
}
exports.prepare = (out) => {
  const f = path.join(out, 'fixture-music', 'Night Garden', 'Night Bloom.lrc')
  fs.writeFileSync(f, score, { flag: 'wx' })
}
exports.check = async ({
  cdp,
  capture,
  candidateWindow: nw,
  referenceWindow: sw,
  nativeProfile,
  readCandidateState: ui,
  env,
  captureOne,
  until,
  output
}) => {
  const karaoke = process.env.TWILIGHT_GPUI_WORD_KARAOKE !== '0'
  const reduced = ['reduced', 'off'].includes(process.env.TWILIGHT_GPUI_WORD_MOTION)
  const ref = (js) => evaluate(cdp, js),
    sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    z = nw.dpi / 96
  const call = (...args) =>
    execFileSync(capture, args.map(String), {
      env,
      windowsHide: true,
      timeout: 15000,
      encoding: 'utf8'
    })
  const record = (name, obj) =>
    fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify(obj, null, 2))
  const clock = () => {
    try {
      return JSON.parse(
        fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json'), 'utf8')
      )
    } catch {
      return {}
    }
  }
  const el = (id) => ui()?.elements?.[id]?.[0]
  const click = async (id, ratio = 0.5) => {
    const b = await until(() => el(id)?.[2] > 0 && el(id), id, 7000)
    call(
      '--client-click',
      nw.hwnd,
      nw.pid,
      Math.round((b[0] + b[2] * ratio) * z),
      Math.round((b[1] + b[3] / 2) * z)
    )
  }
  const button = async (s) => {
    await until(
      () => ref('!!document.querySelector(' + JSON.stringify(s) + ')'),
      'source control ' + s,
      8000
    )
    await ref('document.querySelector(' + JSON.stringify(s) + ').click()')
  }
  const readSource = () =>
    ref(
      "(()=>{const rect=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height]}, p=document.querySelector('.playing-music');return {clock:p.querySelector('.playback-time')?.textContent.trim().split('/')[0].trim(),pos:Number(document.querySelector('.app-shell-player .progress-slider')?.value),mode:document.documentElement.dataset.teMotion,rows:[...p.querySelectorAll('.lyric-row')].map(r=>({hot:r.classList.contains('is-singing'),text:r.textContent.trim(),bounds:rect(r),voices:[...r.querySelectorAll('.lyric-voice')].map(v=>({text:v.textContent.trim(),hidden:v.getAttribute('aria-hidden'),role:v.className,lane:v.parentElement.className,bounds:rect(v),words:[...v.querySelectorAll('.lyric-word')].map(w=>({text:w.dataset.wordText,paint:(()=>{const p=[];for(let e=w;e&&!e.classList.contains('lyric-row');e=e.parentElement){const s=getComputedStyle(e);p.push([e.className,s.color,s.opacity,s.fontWeight,s.fontSize,s.lineHeight,s.marginTop])}return p})(),rect:rect(w),pad:parseFloat(getComputedStyle(w).paddingLeft),mask:getComputedStyle(w).maskImage,x:getComputedStyle(w).maskPosition,cssDir:getComputedStyle(w.parentElement).direction,chars:[...w.querySelectorAll('.lyric-char')].map(c=>({t:c.textContent,x:rect(c)[0],w:rect(c)[2]})),transform:getComputedStyle(w).transform,char:w.querySelector('.lyric-char')&&getComputedStyle(w.querySelector('.lyric-char')).transform,animations:w.getAnimations().length}))}))}))}})()"
    )
  await ref(
    "(()=>{window.api.core.onMessage(({message})=>{if(message.kind==='state' && message.snapshot.playback){const {position,state}=message.snapshot.playback;window.__wordClockProbe={position,state}}});return true})()"
  )
  await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
  if (el('consent-decline')) await click('consent-decline')
  await button('.hero-actions .transport-play')
  await click('home-hero-play')
  await button('.app-shell-player [title=打开播放页面]')
  await click('pb-cover')
  await until(
    async () =>
      ui()?.playingStage?.lineCount === 3 &&
      (await ref("!!document.querySelector('.playing-music .lyric-duet-grid--split')")),
    'paired recording and duet lanes',
    18000
  )
  await button('.app-shell-player [aria-label=暂停]')
  await click('pb-play-pause')
  await until(() => clock().transport === 'Paused', 'paused transport')
  const seek = async (target) => {
    const engine = () => ref('window.__wordClockProbe||{}')
    const rail = await ref(
      "(()=>{const e=document.querySelector('.app-shell-player .progress-slider'),r=e.getBoundingClientRect();return {x:r.x,y:r.y,w:r.width,h:r.height,max:Number(e.max)}})()"
    )
    const clickReference = (t) =>
      call(
        '--client-click',
        sw.hwnd,
        sw.pid,
        Math.round(z * (rail.x + (rail.w * t) / rail.max)),
        Math.round(z * (rail.y + rail.h / 2))
      )
    // First try a normal paused seek. Wait past the optimistic thumb update;
    // on a stalled source decoder, briefly run it before freezing the new position.
    const trace = []
    clickReference(target)
    await sleep(650)
    let fixed = await engine()
    trace.push({ step: 'paused seek', ...fixed })
    if (fixed.state !== 'paused' || Math.abs(fixed.position - target) > 0.12) {
      await button('.app-shell-player [aria-label=播放]')
      await until(async () => (await engine()).state === 'playing', 'source playing before seek')
      clickReference(Math.max(0, target - 0.14))
      await sleep(90)
      await button('.app-shell-player [aria-label=暂停]')
      await until(async () => (await engine()).state === 'paused', 'reference decoder pauses', 5500)
      fixed = await engine()
      trace.push({ step: 'play, seek and pause', ...fixed })
    }
    record('source-seek-' + target, trace)
    assert(
      Math.abs(fixed.position - target) < 0.4,
      'reference seek ' + target + ' settled at ' + fixed.position
    )
    await click('pb-standard-seek', fixed.position / 40)
    const native = await until(
      () => {
        const c = clock()
        return c.transport === 'Paused' && Math.abs(c.position - fixed.position) < 0.1 && c.position
      },
      'native decoder reaches reference ' + target,
      5500
    )
    let last
    try {
      await until(
        async () => {
          last = await readSource()
          return Math.abs(last.pos - fixed.position) < 0.15
        },
        'source displays frozen engine ' + target,
        5500
      )
    } catch (e) {
      record('unmatched-clock', { native, target, fixed, rail, source: last })
      throw e
    }
    await sleep(420)
    last = await readSource()
    const settled = await engine()
    record('transport-' + target, { target, native, sourceEngine: settled, railValue: last.pos })
    assert(
      Math.abs(last.pos - native) < 0.16 && Math.abs(settled.position - native) < 0.11,
      'both audio clocks and displayed time are held together'
    )
    return { source: last, sourceEngine: settled, native }
  }
  async function phase(tag, t, row, voice) {
    const p = await seek(t),
      n = ui()
    const boxes = n.elements['pm-song-' + row + '-' + voice + '-main-0'] ?? []
    const source = p.source.rows.find((r) => r.hot)
    assert(source, 'reference singing row')
    const words = source.voices.flatMap((v) => v.words)
    assert(words.length, 'reference timed syllables')
    if (!reduced && karaoke) {
      assert(
        words.some((w) => w.mask !== 'none' && w.animations > 0),
        'reference uses measured masks'
      )
      assert(boxes.length === 2, 'native glyph coverage and sweep positions')
    } else if (!reduced) {
      assert(
        words.every((w) => w.mask === 'none') && words.some((w) => w.animations > 0),
        'karaoke off retains only word lift'
      )
      assert(boxes.length === 1, 'no native sweep when karaoke is disabled')
    } else {
      assert(
        words.every((w) => w.mask === 'none' && !w.animations),
        'reduced motion has no running word animations'
      )
      assert(boxes.length === 1, 'native static glyphs have no mask')
    }
    const facts = {
      ...p,
      stage: n.playingStage,
      words: Object.fromEntries(
        Object.entries(n.elements).filter(
          ([id]) => id.startsWith('pm-song-' + row + '-') || id.startsWith('pm-voice-' + row + '-')
        )
      )
    }
    record(tag, facts)
    if (process.env.TWILIGHT_GPUI_WORD_INPUT_ONLY !== '1') {
      captureOne(sw, 'electron-' + tag)
      captureOne(nw, 'gpui-' + tag)
      if (['duet-mid', 'duet-response', 'rtl-mid'].includes(tag)) {
        const a = paintedStrokeBands(
          path.join(output, 'electron-' + tag + '.png'),
          words[0].rect,
          words[0].pad,
          z
        )
        const b = paintedStrokeBands(path.join(output, 'gpui-' + tag + '.png'), boxes[0], 0, z)
        record(tag + '-ink', {
          electron: a,
          gpui: b,
          unit: 'peak luminance above local backdrop, 0–255'
        })
        if (tag === 'duet-response') {
          const layers = {}
          for (const [name, voiceIndex, prefix] of [
            ['lead', 0, 'pm-song-0-0-tr-0'],
            ['backing', 1, 'pm-song-0-1-tr-0']
          ]) {
            const tr = source.voices[voiceIndex].words.at(-1)
            const src = paintedStrokeBands(
              path.join(output, 'electron-' + tag + '.png'),
              tr.rect,
              tr.pad,
              z
            )
            const native = paintedStrokeBands(
              path.join(output, 'gpui-' + tag + '.png'),
              n.elements[prefix][0],
              0,
              z
            )
            layers[name] = { source: src, native }
          }
          record('translated-voice-ink', layers)
          for (const [name, { source: src, native }] of Object.entries(layers)) {
            assert(
              Math.abs(Math.max(...src) - Math.max(...native)) < 14,
              name + ' translation follows nested layer opacity'
            )
          }
        }
        if (tag === 'rtl-mid') {
          for (const ink of [a, b]) {
            assert(
              Math.max(...ink.slice(0, 3)) < 12,
              'no-repeat image clips the unsung Arabic prefix'
            )
            assert(ink[3] > 35 && ink[3] < 115, 'only dim rightmost Arabic ink remains')
          }
        }
        if (tag === 'duet-mid') {
          for (const ink of [a, b]) {
            assert(
              ink[0] > 200 && ink[1] < ink[0] && ink[1] > ink[2] + 40 && ink[3] < 110,
              'mid-word sweep crosses the painted M strokes'
            )
          }
        }
      }
    }
    return { n, source, boxes, time: p.native }
  }
  const first = await phase(
    reduced ? 'motion-static' : karaoke ? 'duet-mid' : 'word-lift',
    1.95,
    0,
    0
  )
  const v0 = first.n.elements['pm-voice-0-0'][0],
    v2 = first.n.elements['pm-voice-0-2'][0]
  assert(v2[0] > v0[0] + v0[2], 'two lead lanes with gutter')
  assert(first.source.voices.some((v) => v.role.includes('supporting') && v.hidden === 'true'))
  assert(el('pm-voice-0-1')[3] < 1, 'support hidden before start')
  if (!reduced && karaoke) {
    const bg = await phase('duet-response', 3.1, 0, 0)
    assert(bg.source.voices.some((v) => v.role.includes('supporting') && v.hidden === 'false'))
    assert(
      el('pm-voice-0-1')[3] > 0 && el('pm-song-0-1-tr-0'),
      'supporting voice and its timed translation'
    )
    if (process.env.TWILIGHT_GPUI_WORD_LAYERS_ONLY === '1') return
    const after = await seek(5.3)
    record('after-response', after)
    await until(
      async () =>
        (await readSource()).rows.some(
          (r) => r.hot && r.voices.some((v) => v.role.includes('supporting') && v.hidden === 'true')
        ),
      'source releases the response',
      4500
    )
    assert(el('pm-voice-0-1')[3] < 1, 'support also exits before the lead')
    const rtl = await phase('rtl-mid', 9.9, 1, 0)
    assert(
      rtl.source.voices.some((v) =>
        v.words.some((w) => w.mask.includes('to left') || w.mask.includes('270deg'))
      ),
      'RTL source mask'
    )
    assert(rtl.boxes[1][2] < 0, 'native sweep runs right to left')
    const grouped = await phase('joined-syllables', 18.4, 2, 0)
    assert.equal(grouped.source.voices[0].words.map((w) => w.text.trim()).join(''), 'Silver🌙')
    assert(el('pm-song-2-0-main-2'), 'emoji renders as its own masked syllable')
    const again = await phase('duet-rewind', 1.95, 0, 0)
    assert(
      Math.abs(again.boxes[1][0] - first.boxes[1][0] - (again.time - first.time) * 22.4) < 1,
      'seek reconstructs mask on return'
    )
    // Observe actual transport frames and the frozen outcome, never set an animation's time.
    const observe = async () => {
      const src = (await readSource()).rows[0].voices[0].words[0]
      const [glyph, mask] = ui().elements['pm-song-0-0-main-0']
      return { source: parseFloat(src.x), native: mask[0] - glyph[0], position: clock().position }
    }
    await button('.app-shell-player [aria-label=播放]')
    await click('pb-play-pause')
    const samples = []
    for (let i = 0; i < 5; i++) {
      samples.push(await observe())
      await sleep(95)
    }
    await button('.app-shell-player [aria-label=暂停]')
    await click('pb-play-pause')
    await until(() => clock().transport === 'Paused', 'pause after live sweep')
    await sleep(300)
    const held = await observe()
    await sleep(240)
    const later = await observe()
    record('live-clock', { samples, held, later })
    for (const k of ['source', 'native']) {
      assert(samples[4][k] > samples[0][k] + 2, k + ' mask advances during playback')
      assert(Math.abs(held[k] - later[k]) < 0.7, k + ' mask freezes when paused')
    }
  }
}
