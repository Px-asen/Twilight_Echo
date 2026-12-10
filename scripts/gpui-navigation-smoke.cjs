'use strict'
// Called within the isolated real-application playlist run; uses only HWND messages.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
module.exports = async function navigationSmoke({
  ui,
  click,
  key,
  capture,
  call,
  until,
  win,
  pid,
  profile
}) {
  const initial = ui().navigationPages
  assert.equal(initial.filter((p) => p.visible).length, 13)
  for (const id of ['analytics', 'radio', 'network'])
    assert.equal(initial.find((p) => p.id === id).visible, false)
  await click('nav-tool-edit-pages')
  await until(() => ui()?.dialog === '编辑页面', 'navigation editor')
  const initialDraft = ui().navigationEditor.draft
  assert(initialDraft.hidden.includes('analytics'))
  capture('navigation-editor')
  await click('nav-tog-streaming-home')
  await until(() => ui().navigationEditor.draft.hidden.includes('streaming-home'), 'draft checkbox')
  assert.deepEqual(ui().navigationPages, initial, 'draft must not change the accepted sidebar')
  key('escape')
  await until(() => !ui()?.dialog, 'navigation cancel')
  await click('nav-tool-edit-pages')
  await until(() => ui()?.dialog === '编辑页面', 'navigation reopen')
  assert.deepEqual(ui().navigationEditor.draft, initialDraft, 'cancel discards draft')
  await click('nav-down-local-home')
  await until(
    () => ui().navigationEditor.draft.order[0] === 'streaming-home',
    'navigation step reorder'
  )
  const rect = (id) => ui().elements[id].find((r) => r[2] > 0 && r[3] > 0)
  const from = rect('navigation-drag-local-home')
  const to = rect('navigation-drag-streaming-home')
  const scale = win.dpi / 96
  call([
    '--client-drag',
    win.hwnd,
    pid,
    ...[from[0] + from[2] / 2, from[1] + from[3] / 2, to[0] + to[2] / 2, to[1] + to[3] / 2].map(
      (v) => Math.round(v * scale)
    )
  ])
  await until(
    () => ui().navigationEditor.draft.order[0] === 'local-home',
    'native navigation drag reorder'
  )
  // State audit is emitted before layout: wait for the reordered hitboxes to settle.
  await until(
    () => rect('navigation-drag-local-home')[1] < rect('navigation-drag-streaming-home')[1],
    'drag layout settled'
  )
  await new Promise((resolve) => setTimeout(resolve, 160))
  await click('nav-tog-streaming-home')
  await until(
    () => ui().navigationEditor.draft.hidden.includes('streaming-home'),
    'reordered checkbox identity'
  )
  await click('nav-down-local-home')
  const acceptedBefore = JSON.parse(
    fs.readFileSync(path.join(profile, 'data/settings.json'), 'utf8')
  ).navigationPages
  const blocker = path.join(profile, 'data/settings.json.tmp')
  fs.mkdirSync(blocker)
  try {
    await click('dlg-confirm')
    await until(
      () => ui()?.navigationEditor?.error?.includes('无法保存页面配置'),
      'navigation write failure'
    )
    assert.deepEqual(ui().navigationPages, initial)
    assert.deepEqual(
      JSON.parse(fs.readFileSync(path.join(profile, 'data/settings.json'), 'utf8')).navigationPages,
      acceptedBefore
    )
    capture('navigation-save-error')
  } finally {
    fs.rmdirSync(blocker)
  }
  await click('dlg-confirm')
  await until(
    () =>
      !ui()?.dialog &&
      ui().navigationPages.find((p) => p.id === 'streaming-home').visible === false,
    'navigation save retry'
  )
  const saved = ui().navigationPages
  await click('nav-tool-edit-pages')
  await until(() => ui()?.dialog === '编辑页面', 'navigation reset draft')
  await click('nav-editor-reset')
  await until(
    () => !ui()?.navigationEditor?.draft.hidden.includes('streaming-home'),
    'navigation reset'
  )
  assert.deepEqual(ui().navigationEditor.draft.hidden, ['analytics', 'radio', 'network'])
  await click('dlg-cancel')
  await until(() => !ui()?.dialog, 'reset cancel')
  assert.deepEqual(ui().navigationPages, saved)
  await click('nav-child-playlists')
  await until(() => ui()?.localRoute === 'playlists', 'playlist library for page modal')
  await click('pl-new-btn')
  await until(() => ui()?.dialog === '新建歌单', 'page-owned modal')
  await click('dlg-confirm')
  await until(() => !!ui()?.playlistDialogError, 'empty playlist name stays open')
  await click('dlg-text-input')
  call(['--text', win.hwnd, pid, '侧栏验证歌单'])
  await click('dlg-confirm')
  await until(
    () => !ui()?.dialog && ui().playlists.some((p) => p.title === '侧栏验证歌单'),
    'page-owned create saves'
  )
  await click('pl-new-btn')
  await until(() => ui()?.dialog === '新建歌单', 'page-owned modal reopened')
  if (process.env.TWILIGHT_GPUI_CAPTURE_PAGE_DIALOG === '1') capture('playlist-page-overlay')
  await click('nav-item-local-home')
  await until(
    () => !ui()?.dialog && ui()?.localRoute === 'home',
    'sidebar above page modal navigates and unmounts it'
  )
  return saved
}
