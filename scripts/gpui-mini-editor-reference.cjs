// Live original editor contract for the next companion slice. Requires an isolated profile.
const { writeFileSync, readFileSync } = require('node:fs')
const { join } = require('node:path')
const { execFileSync } = require('node:child_process')
const assert = require('node:assert/strict')
const { evaluate } = require('./theme-visual-regression.cjs')
module.exports = async ({ mainCdp, output, capture, until, env, referenceProfile }, mini) => {
  const js = (expr) =>
    evaluate(
      mainCdp,
      "(async()=>{const w=process.mainModule.require('electron').BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().includes('window=mini-player'));return await w.webContents.executeJavaScript(" +
        JSON.stringify(expr) +
        ')})()'
    )
  const settings = () =>
    JSON.parse(readFileSync(join(referenceProfile, 'settings.json'), 'utf8')).miniPlayer
  const before = settings(),
    results = []
  const click = async (sel, i = 0) => {
    const e = 'document.querySelectorAll(' + JSON.stringify(sel) + ')[' + i + ']'
    await until(() => js('!!' + e), sel)
    await js(e + '.click()')
  }
  await click('.mini-tools button')
  await until(() => js("!!document.querySelector('.mini-customizer-tabs')"), 'customizer opens')
  const sample = async (name) => {
    await js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))')
    const data = await js(
      "(()=>{let b=document.querySelector('.mini-customizer-body');return {active:document.querySelector('.mini-customizer-tabs .active').innerText.trim(),text:b.innerText,controls:[...b.querySelectorAll('button,input,select')].map(e=>({tag:e.tagName,type:e.type,label:e.getAttribute('aria-label')||e.title||e.labels?.[0]?.innerText.trim()||e.innerText.trim(),value:e.value??null,active:e.classList.contains('active'),checked:e.checked??null,min:e.min,max:e.max,disabled:e.disabled}))}})()"
    )
    const w = await until(
      () =>
        JSON.parse(
          execFileSync(capture, ['--list', String(mini.pid)], {
            env,
            encoding: 'utf8',
            windowsHide: true
          })
        ).find((w) => w.hwnd === mini.hwnd && w.width >= Math.floor((520 * w.dpi) / 96)),
      'editor client size'
    )
    execFileSync(
      capture,
      [
        mini.hwnd,
        String(mini.pid),
        String(w.width),
        String(w.height),
        join(output, 'electron-editor-' + name + '.png')
      ],
      { env, windowsHide: true }
    )
    results.push({ name, ...data })
  }
  for (const [i, name] of ['theme', 'background', 'appearance', 'layout'].entries()) {
    await click('.mini-customizer-tabs button', i)
    await sample(name)
  }
  const setInput = async (type, i, value) =>
    await js(
      `(()=>{const e=document.querySelectorAll('.mini-customizer-body input[type=${type}]')[${i}];e.value=${JSON.stringify(value)};for(const t of ['input','change'])e.dispatchEvent(new Event(t,{bubbles:true}))})()`
    )
  const edits = {}
  await click('.customizer-switch-row input', 0)
  await click('.customizer-switch-row input', 6)
  await click('.customizer-segment.five-columns button', 4)
  await until(
    () => settings().profiles[before.activeStyleId].layout.preference === 'poster',
    'original poster'
  )
  const l = settings().profiles[before.activeStyleId]
  Object.assign(edits, {
    artwork: l.visibility.artwork,
    queue: l.visibility.queuePosition,
    layout: l.layout.preference
  })
  await click('.mini-customizer-tabs button', 1)
  const currentProfile = () => settings().profiles[before.activeStyleId]
  for (const [i, kind] of [
    [0, 'solid'],
    [1, 'gradient'],
    [3, 'image']
  ]) {
    await click('.customizer-section > .customizer-segment:first-child button', i)
    const persistedKind = kind === 'image' ? 'solid' : kind
    await until(
      () => currentProfile().background.kind === persistedKind,
      'persist ' + persistedKind + ' after choosing ' + kind
    )
    if (kind === 'gradient') {
      await setInput('range', 0, 90)
      await until(() => currentProfile().background.gradientAngle === 90, 'source gradient angle')
      edits.angle = 90
    }
    if (kind !== 'solid')
      await sample(kind === 'image' ? 'background-image-without-file' : 'background-' + kind)
    if (kind === 'solid') {
      await js(
        "(()=>{const e=document.querySelector('.customizer-color-row input[type=color]');e.value='#334455';for(const type of ['input','change'])e.dispatchEvent(new Event(type,{bubbles:true}))})()"
      )
      await until(
        () => currentProfile().background.solidColor.toLowerCase() === '#334455',
        'original persists the chosen solid color'
      )
      edits.color = currentProfile().background.solidColor
      await sample('background-solid')
      await click('.mini-customizer-tabs button', 2)
      await click('.mini-customizer-body button', 1)
      await click('.mini-customizer-body button', 3)
      await setInput('color', 0, '#b34274')
      await setInput('color', 1, '#06a12b')
      await setInput('range', 2, 27)
      await until(
        () =>
          currentProfile().appearance.cornerRadius === 27 &&
          currentProfile().appearance.primaryTextColor === '#06a12b',
        'source custom appearance'
      )
      Object.assign(edits, {
        accent: currentProfile().appearance.accentColor,
        primary: currentProfile().appearance.primaryTextColor,
        radius: currentProfile().appearance.cornerRadius
      })
      await sample('appearance-on-solid')
      await click('.mini-customizer-tabs button', 1)
    }
  }
  await click('.mini-customizer-footer button', 1)
  await until(
    () =>
      currentProfile().background.kind === before.profiles[before.activeStyleId].background.kind,
    'reset active skin in place'
  )
  assert.deepEqual(settings().profiles, before.profiles)
  assert(await js("!!document.querySelector('.mini-customizer')"))
  await click('.mini-customizer-tabs button', 0)
  await click('.customizer-theme-option', 1)
  await until(
    () => settings().activeStyleId === 'porcelain',
    'original persists the light skin without closing the editor'
  )
  await sample('porcelain')
  await click('.mini-customizer-footer button', 0)
  await until(
    async () =>
      (await js("!document.querySelector('.mini-customizer')")) &&
      settings().activeStyleId === before.activeStyleId,
    'session undo restores previous theme and closes editor'
  )
  await until(
    () =>
      settings().windowWidth === before.windowWidth &&
      settings().windowHeight === before.windowHeight,
    'previous window restored after editor'
  )
  assert.deepEqual(settings().profiles, before.profiles)
  writeFileSync(
    join(output, 'mini-editor-reference.json'),
    JSON.stringify(
      {
        kind: 'electron-reference',
        edits,
        tabs: results,
        originalStyle: before.activeStyleId,
        resetActiveProfileKeptEditor: true,
        previewStyle: 'porcelain',
        undoStyle: settings().activeStyleId,
        restoredSize: [settings().windowWidth, settings().windowHeight]
      },
      null,
      2
    )
  )
}
