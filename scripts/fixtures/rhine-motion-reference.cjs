'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')

function motionState() {
  const rect = e => { const b = e.getBoundingClientRect(); return [b.x, b.y, b.width, b.height] }
  const read = e => {
    const s = getComputedStyle(e)
    return { text: e.textContent, box: rect(e), display: s.display, visibility: s.visibility, font: s.font, tracking: s.letterSpacing, line: s.lineHeight, transform: s.transform, opacity: s.opacity, mask: s.maskImage, clip: s.clipPath }
  }
  const selectors = ['selection-number', 'selection-total', 'selection-code-number', 'genre-index', 'genre-total', 'selection-genre', 'genre-name', 'selection-format', 'selection-artist', 'selection-meta']
  const fields = Object.fromEntries(selectors.map(id => {
    const e = document.getElementById(id), reel = e.querySelector('.music-inline-reel'), plain = e.querySelector('.music-inline-plain')
    return [id, { ...read(e), title: e.title, trend: (reel || e).dataset.rnTrend, semantic: (reel || e).querySelector('.rn-value')?.textContent, reel: reel && read(reel), plain: plain && read(plain),
      slots: [...e.querySelectorAll('.rn-slot')].map(s => ({ ...read(s), key: s.dataset.rnKey, roll: read(s.querySelector('.rn-reel')), faces: [...s.querySelectorAll('.rn-face')].map(read) })),
      animations: e.getAnimations({ subtree: true }).map(a => ({ target: a.effect.target.className, time: a.currentTime, duration: a.effect.getTiming().duration, state: a.playState, rate: a.playbackRate })) }]
  }))
  const title = document.getElementById('selection-title')
  return { at: performance.now(), wall: Date.now(), selected: window.rhineMusic.selectedAlbum.id, viewport: [innerWidth, innerHeight], hidden: document.hidden, reduced: document.querySelector('.music-app').classList.contains('reduce-motion'), phase: window.rhineMusic.presentation,
    fields, title: { label: title.getAttribute('aria-label'), slots: [...title.querySelectorAll('.music-title-slot')].filter(s => getComputedStyle(s).visibility !== 'hidden').slice(0, 7).map(s => ({ ...read(s), reel: read(s.querySelector('.music-title-wheel')), faces: [...s.querySelectorAll('.music-title-face')].filter(f => f.textContent).map(read) })) },
    redaction: [...document.querySelectorAll('#album-detail-content .document-redaction-window')].map(e => ({ ...read(e), parent: e.parentElement.className || e.parentElement.tagName, ink: read(e.querySelector('.document-redaction-ink')) })),
    detail: read(document.getElementById('album-detail-content')) }
}

module.exports = async function (openCase, sleep, out, followup = false) {
  const inputs = path.resolve(__dirname, '../../.cache/parity/batch100-20261129/rhine-titles-reference-r1/fixtures')
  const library = JSON.parse(fs.readFileSync(path.join(inputs, 'library-titles.json')))
  library.genres = [{ id: 'g0', name: 'Ambient' }, { id: 'g1', name: 'Jazz' }]
  library.albums.forEach((a, i) => {
    a.genreId = i < 10 ? 'g0' : 'g1'; a.rawGenres = [i < 10 ? 'Ambient' : 'Jazz']
    a.artist = i === 7 ? 'SYNTHETIC ENSEMBLE WITH A VERY LONG ARTIST CREDIT' : ['FIRST ENSEMBLE', 'SECOND CHOIR', 'THIRD QUARTET'][i % 3]
    a.year = 1990 + i; a.tracks.forEach((t, j) => { t.artist = a.artist; t.duration = 180 + i * 11 + j; t.format = i === 9 ? 'WAV' : 'FLAC' })
    fs.copyFileSync(path.join(inputs, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  })
  fs.writeFileSync(path.join(out, 'fixtures', 'library-motion.json'), JSON.stringify(library, null, 2))
  const c = await openCase('motion', { library, reduced: true, settings: true }, [1440, 960])
  const records = []
  const read = () => c.js(`(${motionState.toString()})()`)
  const key = async value => { await c.key('#music-browse', value); await sleep(600) }
  const shot = async name => {
    const before = await read()
    await c.shot(name)
    const after = await read()
    records.push({ name, before, after })
    return after
  }
  const reduced = async value => {
    await c.click('[data-action=settings]')
    if (await c.js('document.querySelector("#reduced-motion").checked') !== value) await c.click('#reduced-motion')
    await c.click('[data-action=close-panel]'); await sleep(400)
  }
  await c.key('.rhine-loading', 'Enter'); await c.ready()
  for (let i = 0; i < 8; i++) await key('ArrowDown')
  assert.equal((await read()).selected, 'album-0008')
  await reduced(false)
  // Warm the same original rolling instances before timing a subsequent change.
  await key('ArrowDown'); await key('ArrowUp')
  await c.js(`window.rhineMotionRead=${motionState.toString()}`)
  let paintStart = 0, paintNext = 0, paintFrames = []
  const paintTimes = [130, 260, 430]
  const onPaint = (_event, _dirty, image) => {
    const wall = Date.now()
    if (paintStart && paintNext < paintTimes.length && wall - paintStart >= paintTimes[paintNext]) {
      paintFrames.push({ wall, planned: paintTimes[paintNext++], image })
    }
  }
  const startSequence = async (name, keys) => {
    paintStart = 0; paintNext = 0; paintFrames = []
    c.w.webContents.on('paint', onPaint)
    paintStart = await c.js(`(() => {
      const start=performance.now(), wall=Date.now(), frames=[], events=[];
      window.rhineMotionTrace={name:${JSON.stringify(name)},start,frames,events,done:false};
      const keys=${JSON.stringify(keys)}; let next=0,last=start;
      const tick=()=>{const elapsed=performance.now()-start;
        if(next<keys.length&&performance.now()-last>=keys[next][0]){const [planned,key]=keys[next++];document.querySelector('#music-browse').dispatchEvent(new KeyboardEvent('keydown',{key,bubbles:true,cancelable:true}));last=performance.now();events.push({planned,key,at:last,wall:Date.now(),selected:rhineMusic.selectedAlbum.id})}
        frames.push(window.rhineMotionRead());
        if(elapsed<1100)requestAnimationFrame(tick);else window.rhineMotionTrace.done=true;
      };requestAnimationFrame(tick);return wall;
    })()`)
  }
  const finishSequence = async name => {
    await c.until('window.rhineMotionTrace.done')
    c.w.webContents.removeListener('paint', onPaint)
    const trace = await c.js('window.rhineMotionTrace')
    assert.equal(c.w.isVisible(), false); assert.equal(c.w.isFocused(), false)
    for (const [i, p] of paintFrames.entries()) {
      const before = trace.frames.filter(f => f.wall <= p.wall).at(-1) || trace.frames[0]
      const after = trace.frames.find(f => f.wall >= p.wall) || trace.frames.at(-1)
      const label = `${name}-paint-${i}`
      fs.writeFileSync(path.join(out, 'motion', label + '.png'), p.image.toPNG())
      records.push({ name: label, paintEvent: true, wall: p.wall, plannedMs: p.planned, before, after })
    }
    return trace
  }
  const traces = []
  await startSequence('row-wrap-reverse', [[0, 'ArrowDown'], [100, 'ArrowDown'], [80, 'ArrowUp']])
  traces.push(await finishSequence('row'))
  assert.equal((await read()).selected, 'album-0009')
  await shot('row-settled')
  await startSequence('lane-reverse', [[0, 'ArrowRight'], [120, 'ArrowLeft']])
  traces.push(await finishSequence('lane'))
  await shot('lane-settled')

  // Artist switches from a rollable single line to wrapped plain text on resize.
  await reduced(true)
  for (let i = 0; i < 12 && (await read()).selected !== 'album-0007'; i++) await key('ArrowUp')
  assert.equal((await read()).selected, 'album-0007')
  c.w.setContentSize(390, 844); await sleep(600); await reduced(false)
  await shot('portrait-inline-artist')
  c.w.setContentSize(700, 390); await sleep(600); await shot('narrow-wrapped-artist')
  assert.equal((await read()).fields['selection-artist'].plain.display, 'inline')
  c.w.setContentSize(390, 844); await sleep(600); await shot('portrait-inline-restored')
  assert.equal((await read()).fields['selection-artist'].reel.display, 'inline-block')

  const events = traces[0].events
  assert.equal(events.length, 3)
  assert.ok(events.slice(1).every((e, i) => e.at - events[i].at >= 60 && e.at - events[i].at < 460), 'Rapid inputs missed separate painted frames inside 460ms')
  assert.ok(traces[0].frames.some(s => s.fields['selection-number'].animations.some(a => a.state === 'running')), 'No original number rolling observed')
  if (followup) {
    const calls = await c.parent('reference.snapshot().calls')
    assert.ok(!calls.some(c => ['player.play', 'player.toggle'].includes(c.method)))
    await c.finish({ records, traces, checks: { nativeOffscreenPaintFrames: true, rowWrapReverse: true, laneReverse: true, resizeArtistFallback: true, noAudioPlayback: true }, hidden: true })
    return
  }

  // Capture the original hold/reveal timeline and resize while ink is present.
  await c.js(`window.rhineRedactionTrace=[];window.rhineRedactionStop=false;requestAnimationFrame(function sample(){window.rhineRedactionTrace.push(window.rhineMotionRead());if(!window.rhineRedactionStop)requestAnimationFrame(sample)})`)
  await c.click('[data-action=open]')
  await c.until('document.querySelectorAll("#album-detail-content .document-redaction-window").length>0 && rhineMusic.presentation.phase==="detail"')
  await shot('album-redaction-held')
  await sleep(420); await shot('album-redaction-moving')
  c.w.setContentSize(430, 844); await sleep(80); await shot('album-redaction-resize')
  await sleep(1500); await shot('album-redaction-clear')
  await c.js('window.rhineRedactionStop=true')
  const redactionTrace = await c.js('window.rhineRedactionTrace')
  assert.ok(redactionTrace.some(s => s.redaction.length > 0), 'No source redaction observed')
  assert.equal((await read()).redaction.length, 0)

  await c.click('#tab-about'); await sleep(100)
  assert.equal((await read()).redaction.length, 0, 'Tab switch unexpectedly restarted redaction')
  await c.key('#album-detail-content', 'Escape'); await c.until('rhineMusic.presentation.phase==="archive"'); await sleep(800)
  await reduced(true); await c.click('[data-action=open]')
  await c.until('rhineMusic.presentation.phase==="detail"')
  const final = await shot('album-reduced-clear')
  assert.equal(final.redaction.length, 0)
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(c => ['player.play', 'player.toggle'].includes(c.method)))
  await c.finish({ records, traces, redactionTrace, checks: { realIntermediateFrames: true, rowWrapReverse: true, laneReverse: true, resizeArtistFallback: true, redactionHoldReveal: true, reducedRedactionClear: true, noAudioPlayback: true }, hidden: true })
}
