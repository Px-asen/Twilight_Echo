'use strict'
const fs = require('node:fs'),
  assert = require('node:assert/strict')
exports.prepareProject = (p) => p
exports.importAsset = () => {
  throw Error('no assets')
}
exports.run = async ({ win, js, wait, sleep, file, playback }) => {
  win.setContentSize(1264, 727)
  await wait('document.querySelector(".player-cover-slot")')
  const emit = (type, p) =>
    win.webContents.sendInputEvent({
      type,
      x: Math.round(p.x),
      y: Math.round(p.y),
      ...(type === 'mouseMove' ? {} : { button: 'left', clickCount: 1 })
    })
  const at = (sel) =>
    js(
      `(()=>{const b=document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect();return{x:b.x+b.width/2,y:b.y+b.height/2}})()`
    )
  const click = async (p) => {
    emit('mouseMove', p)
    emit('mouseDown', p)
    emit('mouseUp', p)
    await sleep(280)
  }
  await click(await at('.player-cover-slot'))
  await wait('document.querySelector(".lyric-interlude-dots")')
  // Wait for the cover-to-stage transition, independently of each pinned dot phase.
  await sleep(1200)
  const inputOnly = process.env.TWILIGHT_GPUI_INTERLUDE_INPUT_ONLY === '1'
  const samples = inputOnly ? JSON.parse(fs.readFileSync(file('interlude.json'))).samples : []
  for (const [mode, t, name] of inputOnly
    ? []
    : [
        ['full', 0, 'mount'],
        ['full', 530, 'stagger'],
        ['full', 900, 'peak'],
        ['full', 1799, 'loop'],
        ['reduced', 530, 'reduced'],
        ['off', 900, 'off'],
        ['off', 0, 'tall']
      ]) {
    await js(`document.documentElement.dataset.teMotion=${JSON.stringify(mode)}`)
    if (name === 'tall') {
      win.setContentSize(1264, 900)
      await sleep(1300)
    }
    const dots = await js(
      `(async()=>{const dots=[...document.querySelectorAll('.lyric-interlude-dots span')];for(const e of dots)for(const a of e.getAnimations()){a.pause();a.currentTime=${t}}await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));return dots.map(e=>{const s=getComputedStyle(e),b=e.getBoundingClientRect();return{x:b.x,y:b.y,size:b.width,alpha:+s.opacity,color:s.backgroundColor,animations:e.getAnimations().length}})})()`
    )
    win.webContents.invalidate()
    await sleep(210)
    assert.equal(dots.length, 3)
    samples.push({ name, dots })
    fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG())
  }
  win.setContentSize(1264, 727)
  await sleep(300)
  const initial = playback.position,
    p = await at('.lyric-row')
  emit('mouseMove', p)
  emit('mouseDown', p)
  await sleep(160)
  assert.equal(playback.position, initial)
  emit('mouseMove', { x: 2, y: 3 })
  emit('mouseUp', { x: 2, y: 3 })
  await sleep(160)
  assert.equal(playback.position, initial)
  // CDP target input reaches Chromium's native button activation even while
  // the offscreen fixture correctly keeps the user's desktop unfocused.
  const client = win.webContents.debugger
  if (!client.isAttached()) client.attach('1.3')
  await client.sendCommand('Emulation.setFocusEmulationEnabled', { enabled: true })
  await js(
    "(()=>{const b=document.querySelector('.lyric-row');b.focus();window.interludeKeys=[];for(const type of ['keydown','keypress','keyup','click'])document.addEventListener(type,e=>window.interludeKeys.push([type,e.key,e.target===b,e.defaultPrevented,e.isTrusted]),true)})()"
  )
  for (const type of ['keyDown', 'keyUp'])
    await client.sendCommand('Input.dispatchKeyEvent', {
      type,
      key: 'Enter',
      code: 'Enter',
      windowsVirtualKeyCode: 13,
      nativeVirtualKeyCode: 13,
      ...(type === 'keyDown' ? { text: '\r', unmodifiedText: '\r' } : {})
    })
  await sleep(350)
  const keyboardSeek = playback.position
  fs.writeFileSync(
    file('input-events.json'),
    JSON.stringify(
      await js(
        "({active:document.activeElement.className,button:document.querySelector('.lyric-row').outerHTML.slice(0,310),events:window.interludeKeys})"
      )
    )
  )
  assert(Math.abs(playback.position - 24) < 0.01)
  await wait('!document.querySelector(".lyric-interlude-dots")')
  const focused = await js(
    "(()=>{const e=document.querySelector('.lyric-row'),s=getComputedStyle(e),b=e.getBoundingClientRect();return{focusVisible:e.matches(':focus-visible'),outlineWidth:s.outlineWidth,outlineOffset:s.outlineOffset,outlineColor:s.outlineColor,bounds:[b.x,b.y,b.width,b.height]}})()"
  )
  fs.writeFileSync(file('singing.png'), (await win.webContents.capturePage()).toPNG())
  const seekPoint = await js(
    "(()=>{const b=document.querySelector('.progress-slider').getBoundingClientRect();return{x:b.x+b.width*30/183,y:b.y+b.height/2}})()"
  )
  await click(seekPoint)
  const between = {
    position: playback.position,
    dots: await js("document.querySelectorAll('.lyric-interlude-dots span').length")
  }
  fs.writeFileSync(file('between.png'), (await win.webContents.capturePage()).toPNG())
  await click(await at('.lyric-row:nth-child(2)'))
  assert(Math.abs(playback.position - 48) < 0.01)
  fs.writeFileSync(
    file('interlude.json'),
    JSON.stringify(
      { samples, initial, keyboardSeek, clickedSeek: playback.position, focused, between },
      null,
      2
    )
  )
}
