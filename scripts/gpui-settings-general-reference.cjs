'use strict'
// Native key events go only to the hidden Electron target; captureMode and persistence below use the original settings view.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
module.exports = async ({ win, js, out, snap }) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    wait = async (check) => {
      for (let i = 0; i < 60; i++) {
        if (await check()) return
        await sleep(35)
      }
      throw Error(
        'General settings state did not settle: ' +
          (await js(
            'JSON.stringify({active:document.activeElement?.outerHTML, track:lyricSettings().trackActivationMode,home:lyricSettings().homePageMode})'
          ))
      )
    }
  const client = win.webContents.debugger
  client.attach('1.3')
  const key = async (key, code, vk, modifiers = 0) => {
    const ch = key === 'Enter' ? '\r' : key === ' ' ? ' ' : null
    for (const type of [ch ? 'keyDown' : 'rawKeyDown', 'keyUp'])
      await client.sendCommand('Input.dispatchKeyEvent', {
        type,
        key,
        code,
        windowsVirtualKeyCode: vk,
        nativeVirtualKeyCode: vk,
        modifiers,
        ...(ch && type === 'keyDown' ? { text: ch, unmodifiedText: ch } : {})
      })
    await sleep(25)
  }
  try {
    await js("document.querySelector('[data-settings-category=general]').click()")
    const first = '#setting-track-activation button'
    await wait(() => js(`!!document.querySelector('${first}')?.checkVisibility()`))
    await js(
      `document.querySelector('${first}').focus();document.querySelector('${first}').click()`
    )
    await key('Tab', 'Tab', 9)
    await key('Enter', 'Enter', 13)
    await wait(() => js("lyricSettings().trackActivationMode==='doubleClick'"))
    await key('Tab', 'Tab', 9)
    await key('Tab', 'Tab', 9)
    await key(' ', 'Space', 32)
    await wait(() => js("lyricSettings().homePageMode==='local'"))
    await key('Tab', 'Tab', 9, 8)
    await key('Enter', 'Enter', 13)
    await wait(() => js("lyricSettings().homePageMode==='auto'"))
    await key('Tab', 'Tab', 9)
    await key(' ', 'Space', 32)
    await wait(() => js("lyricSettings().homePageMode==='local'"))
    await snap('general-modes')
    await js(
      "window.welcomeActivations=0;document.querySelector('#setting-onboarding button').addEventListener('click',()=>window.welcomeActivations++)"
    )
    for (let i = 0; i < 5; i++) await key('Tab', 'Tab', 9)
    await key('Enter', 'Enter', 13)
    assert.equal(await js('window.welcomeActivations'), 1)
    fs.writeFileSync(
      path.join(out, 'general-keyboard.json'),
      JSON.stringify(
        await js(
          '({trackActivationMode:lyricSettings().trackActivationMode,homePageMode:lyricSettings().homePageMode,welcomeActivations})'
        ),
        null,
        2
      )
    )
  } finally {
    client.detach()
  }
}
