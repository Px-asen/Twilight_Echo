// The already-indexed Electron and native databases are separate copies. Open the real OS picker; never inject an artwork intent.
'use strict'
const assert = require('node:assert/strict'),
  { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path'),
  { execFileSync } = require('node:child_process')
module.exports = async ({
  click,
  wait,
  state,
  native,
  candidateWindow,
  captureOne,
  db,
  output,
  restartNative,
  settledControl
}) => {
  const oracle = JSON.parse(readFileSync(join(output, 'artwork-source-oracle.json'), 'utf8'))
  const file = join(output, 'manual-artwork-fixture.png'),
    bytes = readFileSync(file)
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow })
  const button = (k) => act('album-rating-detail-' + k),
    m = () => state().releaseBrowser
  const ready = (f, label) =>
    wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && f(s.releaseBrowser), label)
  const row = (id = oracle.subject) => {
    const x = db.prepare('SELECT payload FROM metadata_artwork_overrides WHERE entity_id=?').get(id)
    return x ? JSON.parse(x.payload) : null
  }
  const cover = () =>
    db.prepare("SELECT cover_ref value FROM tracks WHERE id='visual-search:0'").get().value
  const originalCover = cover(),
    album = state().searchLibraryDetail.id
  assert.ok(originalCover, 'fixture must have a playback cover')
  const capture = async (stage) => {
    await new Promise((r) => setTimeout(r, 320))
    captureOne(candidateWindow, 'gpui-artwork-' + stage)
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-artwork-' + stage + '.png'),
      join(output, 'gpui-artwork-' + stage + '.png'),
      join(output, 'artwork-' + stage + '-comparison')
    )
  }
  const pick = async (path) => {
    await button('art-pick')
    execFileSync(
      'powershell.exe',
      [
        '-NoLogo',
        '-NoProfile',
        '-NonInteractive',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        join(__dirname, 'gpui-artwork-picker.ps1'),
        '-ProcessId',
        String(candidateWindow.pid),
        '-Selection',
        path
      ],
      { windowsHide: true, timeout: 20000 }
    )
  }
  const curation = async () => {
    await act('album-rating-details')
    await ready((m) => m.parent === oracle.subject, 'matching physical release')
    await button('source-tab-curation')
    await ready(
      (m) => m.tab === 'curation' && m.metadata?.entity === oracle.subject,
      'open personal imagery on that release'
    )
  }
  await curation()
  await pick(':cancel')
  await ready(
    (m) => !m.source_editor.reading && !m.source_editor.edit,
    'cancel OS picker without starting a draft'
  )
  await pick(join(output, 'not-an-image.png'))
  await ready(
    (m) =>
      !m.source_editor.reading &&
      m.source_editor.error &&
      m.source_editor.edit?.Artwork?.Value === null,
    'decoder rejects invalid image'
  )
  assert.equal(row(), null)
  await pick(file)
  await ready(
    (m) =>
      m.source_editor.edit?.Artwork?.Value?.startsWith('data:image/png;base64,') &&
      !m.source_editor.error,
    'staged decoded bitmap'
  )
  assert.equal(row(), null)
  await capture('draft')
  const preview = state().elements['album-rating-detail-art-preview'][0]
  assert.equal(Math.round(preview[2]), 144)
  assert.equal(Math.round(preview[3]), 96)
  const screenshot = require('pngjs').PNG.sync.read(
    readFileSync(join(output, 'gpui-artwork-draft.png'))
  )
  const scale = candidateWindow.dpi / 96
  const discX = Math.round((preview[0] + (preview[2] * 59) / 96) * scale),
    discY = Math.round((preview[1] + (preview[3] * 27) / 64) * scale)
  const at = 4 * (discY * screenshot.width + discX)
  assert.ok(
    [246, 189, 119].every((v, i) => Math.abs(v - screenshot.data[at + i]) < 10),
    'decoded image visible at its measured centre'
  )
  await pick(':cancel')
  await ready(
    (m) => !m.source_editor.reading && m.source_editor.edit?.Artwork?.Value,
    'cancel replacement preserves staged bitmap'
  )
  await button('art-submit')
  await ready(
    (m) =>
      m.artwork_mode === 'value' &&
      m.source_editor.notice === '资料图片已保存' &&
      !m.source_editor.edit,
    'persist original bytes'
  )
  assert.deepEqual(Buffer.from(row().dataUrl.split(',')[1], 'base64'), bytes)
  assert.equal(row(oracle.other), null)
  await button('source-tab-overview')
  await ready((m) => m.tab === 'overview' && m.metadata, 'local overview after saving picture')
  assert.equal(state().elements?.['album-rating-detail-art-preview']?.length ?? 0, 0)
  assert.equal(cover(), originalCover)
  await capture('overview-after-save')
  await restartNative()
  if (!state().menuOpen) await click('tb-menu')
  await settledControl('nav-child-albums', true)
  await click('nav-child-albums')
  if (state().menuOpen) await click('tb-menu')
  await settledControl('sl-open-album:' + album, false)
  await click('sl-open-album:' + album)
  await curation()
  assert.equal(m().artwork_mode, 'value')
  assert.deepEqual(Buffer.from(row().dataUrl.split(',')[1], 'base64'), bytes)
  await button('art-clear')
  await ready((m) => m.source_editor.edit?.Artwork === 'Clear', 'hide review')
  await button('art-cancel')
  await ready((m) => !m.source_editor.edit, 'cancel hide')
  assert.equal(row().mode, 'value')
  await button('art-clear')
  await button('art-submit')
  await ready(
    (m) => m.artwork_mode === 'clear' && m.source_editor.notice === '已隐藏资料图片',
    'hide persisted'
  )
  assert.equal(row().mode, 'clear')
  assert.equal(row().dataUrl, undefined)
  await capture('hidden')
  await button('art-reset')
  await ready((m) => m.source_editor.edit?.Artwork === 'Reset', 'review restore')
  await button('art-submit')
  await ready(
    (m) => !m.artwork_mode && m.source_editor.notice === '已恢复自动图片',
    'reset returns to automatic'
  )
  assert.equal(row(), null)
  await capture('automatic')
  await button('layer-project')
  await ready(
    (m) => m.project_layer && m.metadata?.entity === oracle.project,
    'project identity independent of physical release'
  )
  for (const [extension, mime] of [
    ['jpg', 'image/jpeg'],
    ['webp', 'image/webp']
  ]) {
    const path = join(output, 'project-artwork.' + extension),
      url = 'data:' + mime + ';base64,' + readFileSync(path).toString('base64')
    await pick(path)
    await ready(
      (m) => m.source_editor.edit?.Artwork?.Value === url,
      'load ' + extension + ' project picture'
    )
    await button('art-submit')
    await ready(
      (m) => m.artwork_mode === 'value' && !m.source_editor.edit,
      'store ' + extension + ' on project'
    )
    assert.equal(row(oracle.project).dataUrl, url)
    assert.equal(row(), null)
  }
  await pick(file)
  await ready((m) => !!m.source_editor.edit?.Artwork?.Value, 'stage unsaved project replacement')
  await button('layer-release')
  await ready(
    (m) => !m.project_layer && m.metadata?.entity === oracle.subject && !m.source_editor.edit,
    'project draft cannot follow a different release'
  )
  assert.equal(row(), null)
  // A competing client writes after the bitmap is staged, without changing the app's optimistic receipt.
  await pick(file)
  await ready((m) => m.source_editor.edit?.Artwork?.Value, 'stage competing edit')
  db.exec('BEGIN IMMEDIATE')
  try {
    db.prepare('UPDATE metadata_subjects SET revision=revision+1 WHERE id=?').run(oracle.subject)
    db.prepare('INSERT OR REPLACE INTO metadata_artwork_overrides VALUES(?,?)').run(
      oracle.subject,
      JSON.stringify({ mode: 'clear', updatedAt: Date.now() })
    )
    db.exec('COMMIT')
  } catch (e) {
    db.exec('ROLLBACK')
    throw e
  }
  await button('art-submit')
  await ready(
    (m) =>
      m.source_editor.review && m.artwork_mode === 'clear' && m.source_editor.edit?.Artwork?.Value,
    'reject stale receipt without losing bitmap'
  )
  assert.equal(row().mode, 'clear')
  await button('art-accept')
  await ready((m) => !m.source_editor.review, 'accept read-back')
  await button('art-submit')
  await ready((m) => m.artwork_mode === 'value' && !m.source_editor.edit, 'save reconciled draft')
  assert.deepEqual(Buffer.from(row().dataUrl.split(',')[1], 'base64'), bytes)
  assert.equal(row(oracle.other), null)
  assert.equal(cover(), originalCover)
  // Source preference and picture share one curation form but must never mutate each other's slot.
  await button('meta-providers')
  await ready((m) => m.source_editor.providers, 'open source choices after saving an image')
  await button('meta-auto')
  await ready((m) => m.source_editor.edit?.Provider === null, 'edit only the source preference')
  assert.equal(state().elements?.['album-rating-detail-art-pick']?.length ?? 0, 0)
  await button('meta-submit')
  await ready(
    (m) => m.source_editor.notice === '资料源首选已保存' && !m.source_editor.edit,
    'source preference saved independently'
  )
  assert.deepEqual(Buffer.from(row().dataUrl.split(',')[1], 'base64'), bytes)
  writeFileSync(
    join(output, 'artwork-result.json'),
    JSON.stringify(
      {
        subject: oracle.subject,
        width: oracle.width,
        height: oracle.height,
        bytes: bytes.length,
        systemPicker: true,
        project: oracle.project,
        formats: ['image/png', 'image/jpeg', 'image/webp'],
        previewDiscPixel: Array.from(screenshot.data.subarray(at, at + 3)),
        rejectedInvalid: true,
        restarted: true,
        clearedAndReset: true,
        retainedDraft: true,
        coverUnchanged: true,
        siblingUnchanged: true
      },
      null,
      2
    )
  )
}
