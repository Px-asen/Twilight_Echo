'use strict'
// Exercise the already-launched original ArchiveHome. Capture the actual record IDs via the shared fixture titles.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
module.exports = async ({ js, win, dir, wait, tracks }) => {
  const titles = () =>
    js("[...document.querySelectorAll('.archive-record > strong')].map(e=>e.textContent.trim())")
  const ids = async () => {
    const values = await titles()
    return values.map((t) => {
      const matches = tracks.filter((r) => r.title === t)
      assert.equal(matches.length, 1, t)
      return matches[0].id
    })
  }
  const shot = async (name) => {
    await new Promise((r) => setTimeout(r, 140))
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(
      path.join(dir, 'electron-' + name + '.png'),
      (await win.webContents.capturePage()).toPNG()
    )
  }
  const first = await ids()
  assert.deepEqual(first, ['a12', 'a11', 'a10', 'a9'])
  await js("document.querySelector('button[aria-label=下一页唱片]').click()")
  await wait("document.querySelector('.archive-page-count').innerText.includes('02')")
  const next = await ids()
  assert.deepEqual(next, ['a8', 'a7', 'a6', 'a5'])
  await shot('archive-next')
  await js("(()=>{const b=document.querySelector('#archive-tab-recent');b.click();b.focus()})()")
  await wait("document.querySelector('.archive-shelf-empty')")
  await shot('archive-recent-empty')
  win.webContents.debugger.attach('1.3')
  try {
    for (const type of ['rawKeyDown', 'keyUp'])
      await win.webContents.debugger.sendCommand('Input.dispatchKeyEvent', {
        type,
        key: 'End',
        code: 'End',
        windowsVirtualKeyCode: 35
      })
  } finally {
    win.webContents.debugger.detach()
  }
  await wait("document.querySelector('#archive-tab-added').getAttribute('aria-selected')==='true'")
  assert.deepEqual(await ids(), first)
  await js("document.querySelector('.archive-discover').scrollIntoView({block:'center'})")
  await shot('archive-discover')
  fs.writeFileSync(
    path.join(dir, 'archive-actions.json'),
    JSON.stringify({ added: first, next, recent: [] }, null, 2)
  )
}
