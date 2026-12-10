'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')

function readLocate() {
  const container = document.querySelector('#album-detail-content')
  const row = [...container.querySelectorAll('.track-row')].find(e => e.dataset.track === window.rhineMusic.player.currentTrack.id)
  const box = e => { const b = e.getBoundingClientRect(); return [b.x, b.y, b.width, b.height] }
  const tabs = container.querySelector('.music-tabs')
  const style = row && getComputedStyle(row)
  const animations = row?.getAnimations().map(a => ({ time: a.currentTime, state: a.playState, duration: a.effect.getTiming().duration, iterations: a.effect.getTiming().iterations })) || []
  return { at: performance.now(), viewport: [innerWidth, innerHeight], selected: window.rhineMusic.selectedAlbum.id, scroll: container.scrollTop, max: container.scrollHeight - container.clientHeight, container: box(container), row: row && box(row), tabs: box(tabs), focused: document.activeElement === row, reducedHighlight: row?.classList.contains('search-track-highlight'), background: style?.backgroundColor, shadow: style?.boxShadow, animations }
}

module.exports = async function (openCase, sleep, out, tailOnly = false, keyOnly = false) {
  const inputs = path.resolve(__dirname, '../../.cache/parity/batch103-20261129/rhine-visual-reference-r1/fixtures')
  const library = JSON.parse(fs.readFileSync(path.join(inputs, 'library-visual-finish.json')))
  const album = library.albums[0], template = album.tracks[0]
  album.tracks = Array.from({ length: 40 }, (_, i) => ({ ...template, id: `${album.id}-track-${i}`, title: `定位测试曲目 ${String(i + 1).padStart(2, '0')}`, trackNumber: i + 1, relativePath: `synthetic/${album.id}/${i}.flac` }))
  for (let i = 0; i < 12; i++) fs.copyFileSync(path.join(inputs, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  fs.writeFileSync(path.join(out, 'fixtures', 'library-locate.json'), JSON.stringify(library, null, 2))
  const c = await openCase('locate', { library, reduced: true, settings: true }, [1440, 960])
  await c.key('.rhine-loading', 'Enter'); await c.ready()
  await c.parent('reference.publish({currentTrack:reference.config.library.albums[0].tracks[24],currentIndex:24})')
  await sleep(300)
  await c.click('[data-action=open]'); await c.until('rhineMusic.presentation.phase==="detail"'); await sleep(700)
  await c.js(`window.rhineLocateRead=${readLocate.toString()}`)
  const records = [], traces = []
  const save = () => fs.writeFileSync(path.join(out, 'locate', 'progress.json'), JSON.stringify({ tailOnly, keyOnly, records, traces }, null, 2))
  // A resized offscreen guest can reject capturePage with UnknownVizError. Use
  // its actual paint frame for the two recovery states, as the motion probe does.
  const painted = () => new Promise((resolve, reject) => {
    const size = c.w.getContentSize()
    const done = (_event, _dirty, image) => {
      const actual = image.getSize()
      if (actual.width !== size[0] || actual.height !== size[1]) return
      clearTimeout(timer); c.w.webContents.removeListener('paint', done)
      resolve({ image, wall: Date.now(), size: actual })
    }
    const timer = setTimeout(() => { c.w.webContents.removeListener('paint', done); reject(Error('Timed out waiting for resized offscreen paint')) }, 15000)
    c.w.webContents.on('paint', done)
    c.w.webContents.invalidate()
  })
  const shot = async name => {
    const record = { name, before: await c.js('rhineLocateRead()') }
    records.push(record); save()
    if (tailOnly || keyOnly) {
      assert.equal(c.w.isVisible(), false); assert.equal(c.w.isFocused(), false)
      const frame = await painted()
      record.paint = { wall: frame.wall, size: frame.size }
      fs.writeFileSync(path.join(out, 'locate', `${name}.png`), frame.image.toPNG())
      fs.writeFileSync(path.join(out, 'locate', `${name}.json`), JSON.stringify(await c.state(), null, 2))
    } else await c.shot(name)
    record.after = await c.js('rhineLocateRead()'); save()
  }
  if (!tailOnly && !keyOnly) {
  await c.click('#transport-track'); await sleep(180); await shot('reduced-highlight')
  const state = records.at(-1).before
  assert.equal(state.reducedHighlight, true); assert.equal(state.focused, true)
  assert.ok(Math.abs(state.row[1] + state.row[3] / 2 - (state.container[1] + state.tabs[3] + (state.container[3] - state.tabs[3]) / 2)) < 1)
  await sleep(1200); await shot('reduced-clear'); assert.equal(records.at(-1).before.reducedHighlight, false)
  }
  await c.click('[data-action=settings]'); await c.click('#reduced-motion'); await c.click('[data-action=close-panel]'); await sleep(500)
  const begin = async name => {
    await c.js(`(()=>{const e=document.querySelector('#album-detail-content');e.dispatchEvent(new WheelEvent('wheel',{bubbles:true}));e.scrollTop=0;window.rhineLocateTrace={name:${JSON.stringify(name)},start:performance.now(),samples:[],done:false};const tick=()=>{const t=window.rhineLocateTrace; t.samples.push(rhineLocateRead());if(performance.now()-t.start<3100)requestAnimationFrame(tick);else t.done=true};requestAnimationFrame(tick);document.querySelector('#transport-track').click()})()`)
  }
  if (keyOnly) {
    // Match the accepted transport probe: focus the hidden WebContents so real
    // keyboard input reaches Blink without focusing the native Windows window.
    c.w.webContents.focus()
    // Hidden native windows remain inactive. Ask Chromium to activate the page
    // through its supported focus-emulation state, then let a trusted key event
    // select :focus-visible naturally. No CSS pseudo-state is forced.
    c.w.webContents.debugger.attach('1.3')
    await c.w.webContents.debugger.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true })
    assert.equal(await c.js('document.hasFocus()'), true)
    assert.equal(c.w.isVisible(), false); assert.equal(c.w.isFocused(), false)
    await c.js(`(()=>{window.rhineLocateKeys=[];document.addEventListener('keydown',e=>rhineLocateKeys.push({key:e.key,code:e.code,isTrusted:e.isTrusted,target:e.target.dataset.track,at:performance.now(),documentFocused:document.hasFocus()}),true)})()`)
    await begin('cancel-key-focused')
    await c.until('rhineLocateRead().animations.length > 0 && rhineLocateRead().focused')
    const before = await c.js('rhineLocateRead()')
    c.w.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'A', modifiers: ['shift'] })
    c.w.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'A', modifiers: ['shift'] })
    await sleep(30)
    const stopped = await c.js('rhineLocateRead()')
    const inputs = await c.js('rhineLocateKeys')
    fs.writeFileSync(path.join(out, 'locate', 'key-input.json'), JSON.stringify({ before, stopped, inputs }, null, 2))
    assert.ok(inputs.some(e => e.isTrusted && e.target === 'album-0000-track-24'), 'Trusted keyboard input did not reach the focused track')
    assert.equal(stopped.animations.length, 0, 'Keyboard did not cancel the active pulse')
    await sleep(850); await shot('cancel-key-focused')
    const after = records.at(-1).after
    assert.equal(after.focused, true); assert.equal(after.animations.length, 0)
    assert.equal(after.row[3], before.row[3]); assert.equal(after.scroll, stopped.scroll)
    records.at(-1).focusStyle = await c.js(`(()=>{const e=document.activeElement,s=getComputedStyle(e);return{visible:e.matches(':focus-visible'),outline:s.outline,offset:s.outlineOffset}})()`)
    save()
    assert.equal(records.at(-1).focusStyle.visible, true)
    await c.finish({ records, traces, hidden: true, keyOnly, pageFocusEmulation: true, before, stopped, inputs, checks: { trustedKeyboardInput: true, keyCancelsHighlight: true, focusPreserved: true, rowHeightPreserved: true, scrollStopped: true } })
    return
  }
  if (!tailOnly) {
  await begin('animated')
  await sleep(200); await shot('scroll-moving')
  await sleep(600); await shot('pulse-first')
  await sleep(1050); await shot('pulse-second')
  await c.until('rhineLocateTrace.done'); await shot('animated-clear')
  traces.push(await c.js('rhineLocateTrace'))
  save()
  const samples = traces[0].samples
  assert.ok(samples.some(s => s.scroll > 1 && s.scroll < records[0].before.scroll - 1))
  assert.ok(samples.some(s => s.animations.some(a => a.iterations === 2 && a.duration === 1000)))
  assert.ok(samples.some(s => s.focused))
  }
  for (const kind of tailOnly ? ['resize'] : ['wheel', 'pointer', 'touch', 'key', 'resize']) {
    await begin(`cancel-${kind}`); await sleep(150)
    if (kind === 'resize') c.w.setContentSize(1400, 960)
    else await c.js(`(()=>{const e=document.querySelector('#album-detail-content');${kind === 'wheel' ? "e.dispatchEvent(new WheelEvent('wheel',{bubbles:true,deltaY:5}))" : kind === 'pointer' ? "e.dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}))" : kind === 'touch' ? "e.dispatchEvent(new Event('touchstart',{bubbles:true}))" : "e.dispatchEvent(new KeyboardEvent('keydown',{key:'Shift',bubbles:true}))"}})()`)
    const stop = await c.js('rhineLocateRead()'); await sleep(850); await shot(`cancel-${kind}`)
    const after = records.at(-1).before
    assert.ok(Math.abs(after.scroll - stop.scroll) < 1, `${kind} did not stop scrolling`)
    assert.equal(after.animations.length, 0); assert.equal(after.reducedHighlight, false)
    records.at(-1).cancel = { stop, after, passed: true }; save()
    if (kind === 'resize') { c.w.setContentSize(1440, 960); await sleep(300) }
  }
  c.w.setContentSize(390, 844); await sleep(350)
  await c.click('[data-action=settings]'); await c.click('#reduced-motion'); await c.click('[data-action=close-panel]'); await sleep(300)
  await c.click('#transport-track'); await sleep(150); await shot('portrait-highlight')
  const portrait = records.at(-1).before
  assert.equal(portrait.reducedHighlight, true); assert.equal(portrait.focused, true)
  assert.equal(records.at(-1).after.reducedHighlight, true, 'Portrait paint missed the highlight interval')
  assert.ok(Math.abs(portrait.row[1] + portrait.row[3] / 2 - (portrait.container[1] + portrait.tabs[3] + (portrait.container[3] - portrait.tabs[3]) / 2)) < 1)
  const calls = await c.parent('reference.snapshot().calls')
  assert.ok(!calls.some(c => ['player.play', 'player.toggle'].includes(c.method)))
  await c.finish({ records, traces, hidden: true, tailOnly, checks: tailOnly ? { portraitStickyCenter: true, portraitFocus: true, resizeCancel: true, noAudioPlayback: true } : { stickyCenter: true, focus: true, twoPulses: true, reducedTimeout: true, wheelPointerTouchKeyResizeCancel: true, noAudioPlayback: true } })
}
