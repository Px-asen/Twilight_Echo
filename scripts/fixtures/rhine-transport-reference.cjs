'use strict'
// Actual range keyboard/mouse input into the unmodified pinned 0.2.9 reader.
// The existing isolated host records commands and never starts an audio device.
const assert = require('node:assert/strict')

module.exports = async function (openCase, sleep) {
  const records = []
  for (const theme of ['day', 'night']) {
    const c = await openCase(`transport-${theme}`, { reduced: true, theme })
    await c.key('.rhine-loading', 'Enter')
    await c.ready()
    await c.click('#open-lyrics')
    await c.until('document.querySelector("#music-lyrics").dataset.transition==="open" && window.rhineMusic.lyrics().rendered>0')
    await sleep(600)
    const selector = '.lyrics-seek input'
    const read = async () => ({
      ...await c.js(`(()=>{const r=document.querySelector('${selector}'),b=r.getBoundingClientRect();return {value:+r.value,min:+r.min,max:+r.max,step:+r.step,disabled:r.disabled,focused:document.activeElement===r,focusVisible:r.matches(':focus-visible'),bounds:[b.x,b.y,b.width,b.height],time:document.querySelector('.lyrics-time').textContent,hot:[...document.querySelectorAll('.lyric-row.current')].map(n=>+n.dataset.lyricIndex),following:document.querySelector('.lyrics-follow').hidden}})()`),
      seeks: await c.parent('reference.calls.filter(c=>c.method==="player.seek").map(c=>c.args.value)')
    })
    const record = async label => { const state = await read(); records.push({ theme, label, ...state }); console.log(JSON.stringify({ theme, label, ...state })); return state }
    const reset = async (position = 13) => {
      // The original reader rejects divergent samples for 700 ms after seek.
      // Start each independent gesture after that original protection expires.
      await sleep(750)
      await c.parent(`reference.publish({currentTime:${position}});reference.calls.splice(0)`)
      await c.until(`+document.querySelector('${selector}').value===${position}`)
    }
    const key = async (value, modifiers = []) => {
      c.w.webContents.sendInputEvent({ type: 'keyDown', keyCode: value, modifiers })
      c.w.webContents.sendInputEvent({ type: 'keyUp', keyCode: value, modifiers })
      await sleep(100)
    }
    const pointer = async (type, x, y) => {
      c.w.webContents.sendInputEvent({ type, x: Math.round(x), y: Math.round(y), button: 'left', clickCount: 1 })
      await sleep(80)
    }
    // Focusing within the hidden guest does not focus the Windows window.
    c.w.webContents.focus()
    await c.js(`document.querySelector('${selector}').focus()`)
    assert.equal((await read()).focused, true)
    await key('Tab')
    assert.equal((await read()).focused, false)
    await key('Tab', ['shift'])
    assert.equal((await record('keyboard-focus')).focused, true)
    await c.shot('focused')
    if (process.env.TWILIGHT_RHINE_TRANSPORT_FOCUS_ONLY === '1') {
      await c.finish({ hidden:true, noAudioPlayback:true, scope:'Actual Tab and Shift+Tab focus capture', transport:records.filter(r=>r.theme===theme) })
      continue
    }
    const keyboard = []
    for (const [name, expected] of [['Right',13.01],['Left',12.99],['Up',13.01],['Down',12.99],['Home',0],['End',240],['PageUp',37],['PageDown',0]]) {
      await reset()
      await key(name)
      const state = await record(`key-${name}`)
      assert.equal(state.value, expected)
      assert.deepEqual(state.seeks, [expected])
      keyboard.push({ key: name, value: state.value, seeks: state.seeks })
    }
    await reset(240)
    await key('Right')
    assert.deepEqual((await record('clamped-end')).seeks, [])
    await reset()
    const start = await read(), [left, top, width, height] = start.bounds, y = top + height / 2
    const x1 = left + width * 0.25, x2 = left + width * 0.75
    await pointer('mouseMove', x1, y)
    await pointer('mouseDown', x1, y)
    const heldStart = await record('held-start')
    assert.deepEqual(heldStart.seeks, [])
    assert.deepEqual(heldStart.hot, [3])
    // The range and its time label preview; the lyrics keep the host clock.
    await pointer('mouseMove', x2, y)
    const held = await record('held-moved')
    assert(held.value > 170 && held.value < 190)
    assert.deepEqual(held.seeks, [])
    assert.deepEqual(held.hot, [3])
    await c.shot('held')
    await c.parent('reference.publish({currentTime:18})')
    await sleep(150)
    const pushed = await record('held-host-push')
    assert.equal(pushed.value, held.value)
    assert.deepEqual(pushed.hot, [4])
    await c.shot('held-host-push')
    await pointer('mouseUp', x2, y)
    const committed = await record('committed')
    assert.deepEqual(committed.seeks, [held.value])
    assert.equal(committed.following, true)
    await c.parent('reference.publish({currentTime:18})')
    await sleep(100)
    assert.equal((await record('committed-late-push')).value, held.value)
    await c.shot('committed')
    // Re-grabbing an existing thumb, including a point away from its center,
    // must preserve the value until the pointer actually moves.
    await reset()
    const thumb = left + 8 + (13 / 240) * (width - 16)
    await pointer('mouseMove', thumb + 3, y)
    await pointer('mouseDown', thumb + 3, y)
    assert.equal((await record('thumb-grab')).value, 13)
    await pointer('mouseUp', thumb + 3, y)
    assert.deepEqual((await record('thumb-unchanged')).seeks, [])
    await c.parent('reference.publish({duration:0})')
    await sleep(120)
    const disabled = await record('disabled')
    assert.equal(disabled.disabled, true)
    await key('Right')
    await pointer('mouseDown', x2, y)
    await pointer('mouseUp', x2, y)
    assert.deepEqual((await read()).seeks, [])
    await c.shot('disabled')
    await c.finish({ hidden:true, noAudioPlayback:true, keyboard, transport:records.filter(r=>r.theme===theme) })
  }
}
