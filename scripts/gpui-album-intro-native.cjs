// The same physical library and source-linked text are presented to both real windows.
'use strict'
const assert = require('node:assert/strict')
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
module.exports = async ({
  oracle,
  click,
  key,
  type,
  native,
  candidateWindow,
  state,
  wait,
  captureOne,
  db,
  output,
  restartNative,
  settledControl
}) => {
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow })
  const button = (k) => act('album-rating-detail-' + k)
  const album = state().searchLibraryDetail.id
  const m = () => state().releaseBrowser
  const ready = (f, l) =>
    wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && f(s.releaseBrowser), l)
  async function pair(name) {
    await new Promise((r) => setTimeout(r, 350))
    captureOne(candidateWindow, 'gpui-intro-' + name)
    writeFileSync(join(output, 'gpui-intro-' + name + '.json'), JSON.stringify(m(), null, 2))
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-intro-' + name + '.png'),
      join(output, 'gpui-intro-' + name + '.png'),
      join(output, 'intro-' + name + '-comparison')
    )
  }
  const row = (id = oracle.entity) => {
    const v = db.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(id)
    return v ? JSON.parse(v.payload) : null
  }
  const matches = (name) => {
    const r = oracle.steps.find((s) => s.key === name).row
    const clean = (r) => (r ? { mode: r.mode, value: r.value, language: r.language } : null)
    assert.deepEqual(clean(row()), clean(r))
    assert.equal(row(oracle.sibling), null)
  }
  await wait(
    (s) =>
      s.albumMetadataPreview?.detail?.introduction?.value === 'An annotated original pressing.',
    'compact displays imported introduction'
  )
  assert.equal(state().albumMetadataPreview.date.value, '1999-11-21')
  captureOne(candidateWindow, 'gpui-intro-compact')
  await act('album-intro-expand')
  await ready(
    (m) => m.editor.expanded && m.tab === 'overview',
    'compact expands into full biography'
  )
  await ready(
    (m) => m.metadata?.introduction?.value === 'An annotated original pressing.',
    'read imported Wikipedia text'
  )
  assert.equal(m().metadata.entity, oracle.entity)
  assert.equal(m().metadata.introduction.attribution.attribution, 'Fixture archive')
  await pair('initial')
  // Activate a tab with its native arrow-key contract, without leaving the tab strip.
  await button('source-tab-overview')
  await ready((m) => m.tab === 'overview', 'focus overview tab')
  key('right')
  await ready((m) => m.tab === 'sources', 'Right moves to release sources')
  key('end')
  await ready((m) => m.tab === 'curation', 'End moves to curation')
  key('home')
  await ready((m) => m.tab === 'overview' && m.metadata, 'Home returns to overview')
  await button('intro-edit')
  await ready(
    (m) => m.editor.edit?.Value?.value === '',
    'external text is never copied into a manual draft'
  )
  // Exercise the textarea's native visual-line navigation (not just its value callback).
  type('First pressing.')
  key('enter')
  type('Recorded live in the winter garden.')
  key('up')
  key('home')
  type('!')
  key('backspace')
  key('down')
  key('end')
  await ready(
    (m) => m.editor.edit?.Value?.value === oracle.value,
    'native multiline draft retained from keyboard'
  )
  await button('intro-language')
  await ready((m) => m.editor.languages, 'choose language')
  await button('intro-lang-2')
  await ready((m) => m.editor.edit?.Value?.language === 'en', 'English edition notes')
  matches('draft')
  await pair('draft')
  const resize = 'album-rating-detail-intro-text-resize',
    input = 'album-rating-detail-intro-text'
  await wait((s) => s.elements?.[resize]?.[0]?.[2] > 0, 'textarea resize grip')
  const handle = state().elements[resize][0],
    box = state().elements[input][0],
    z = candidateWindow.dpi / 96
  const x = Math.round((handle[0] + handle[2] / 2) * z),
    y = Math.round((handle[1] + handle[3] / 2) * z)
  native(
    '--client-drag',
    candidateWindow.hwnd,
    candidateWindow.pid,
    x,
    y,
    x,
    y + Math.round(47 * z)
  )
  await wait(
    (s) => s.elements?.[input]?.[0]?.[3] > box[3] + 15,
    'native textarea resizes vertically'
  )
  assert.equal(m().editor.edit.Value.value, oracle.value)
  await button('intro-submit')
  await ready(
    (m) => !m.editor.edit && m.metadata?.introduction?.value === oracle.value,
    'manual introduction is displayed'
  )
  matches('saved')
  await pair('saved')
  await restartNative()
  captureOne(candidateWindow, 'gpui-intro-after-restart', true)
  if (!state().menuOpen) await click('tb-menu')
  await settledControl('nav-child-albums', true)
  await click('nav-child-albums')
  if (state().menuOpen) await click('tb-menu')
  await settledControl('sl-open-album:' + album, false)
  await click('sl-open-album:' + album)
  await wait(
    (s) => s.albumMetadataPreview?.detail?.introduction?.value === oracle.value,
    'manual biography survives original-profile resync and process restart'
  )
  await act('album-intro-expand')
  await ready(
    (m) => m.metadata?.manual?.value === oracle.value,
    'original edition receipt after restart'
  )
  await button('intro-clear')
  await ready((m) => m.editor.edit?.Clear, 'clear asks for confirmation')
  await button('intro-cancel')
  await ready((m) => !m.editor.edit, 'cancel without mutation')
  matches('saved')
  await button('intro-clear')
  await button('intro-submit')
  await ready(
    (m) => m.metadata?.hint === '已隐藏介绍' && !m.metadata.introduction && !m.editor.edit,
    'clear hides the automatic text'
  )
  matches('cleared')
  await pair('cleared')
  await button('intro-reset')
  await ready((m) => m.editor.edit === 'Reset', 'reset confirmation')
  await button('intro-submit')
  await ready(
    (m) => !m.editor.edit && m.metadata?.introduction?.value === 'An annotated original pressing.',
    'reset to cached automatic source'
  )
  matches('automatic')
  await pair('automatic')
  await button('intro-edit')
  await ready((m) => m.editor.edit?.Value, 'new draft')
  type('Keep my notes.')
  await ready((m) => m.editor.edit?.Value?.value === 'Keep my notes.', 'type retained draft')
  // Concurrent editor modifies the same entity. The failed write must leave this newer value intact.
  db.exec('BEGIN IMMEDIATE')
  try {
    db.prepare('UPDATE metadata_subjects SET revision=revision+1 WHERE id=?').run(oracle.entity)
    db.prepare('INSERT OR REPLACE INTO metadata_overrides VALUES(?,?)').run(
      oracle.entity,
      JSON.stringify({
        mode: 'value',
        value: 'Other window.',
        language: 'en',
        updatedAt: Date.now()
      })
    )
    db.exec('COMMIT')
  } catch (e) {
    db.exec('ROLLBACK')
    throw e
  }
  await button('intro-submit')
  await ready(
    (m) =>
      m.editor.review &&
      m.editor.edit?.Value?.value === 'Keep my notes.' &&
      m.metadata?.introduction?.value === 'Other window.',
    'stale draft and latest text together'
  )
  assert.equal(row().value, 'Other window.')
  await button('intro-accept')
  await button('intro-submit')
  await ready(
    (m) => m.metadata?.introduction?.value === 'Keep my notes.' && !m.editor.edit,
    'reconciled intentional edit'
  )
  await button('layer-project')
  await ready(
    (m) => m.project_layer && m.metadata?.introduction?.value === 'Project biography.',
    'project introduction independent of release'
  )
  await button('layer-release')
  await ready(
    (m) => !m.project_layer && m.metadata?.introduction?.value === 'Keep my notes.',
    'return to release'
  )
  await button('source-tab-curation')
  await ready(
    (m) => m.metadata?.providers?.includes('discogs'),
    'authorized source preference choices'
  )
  await button('meta-providers')
  await ready((m) => m.source_editor.providers, 'provider list')
  await button('meta-provider-' + m().metadata.providers.indexOf('discogs'))
  await ready((m) => m.source_editor.edit?.Provider === 'discogs', 'staged provider')
  await button('meta-submit')
  await ready(
    (m) => m.metadata?.preferred === 'discogs' && !m.source_editor.edit,
    'saved provider preference'
  )
  await button('source-tab-overview')
  await ready(
    (m) => m.metadata?.introduction?.origin === 'manual',
    'manual still precedes preferred provider'
  )
  await button('intro-reset')
  await button('intro-submit')
  await ready(
    (m) => m.metadata?.introduction?.value === 'Edition notes from the catalog.',
    'reset reveals preferred authorized source'
  )
  await pair('preferred')
  assert.equal(
    db
      .prepare('SELECT provider FROM metadata_source_preferences WHERE entity_id=?')
      .get(oracle.entity).provider,
    'discogs'
  )
  key('escape')
  await wait((s) => !s.releaseBrowser, 'close metadata')
  await wait(
    (s) =>
      s.albumMetadataPreview?.detail?.introduction?.value === 'Edition notes from the catalog.',
    'compact follows saved preference'
  )
  await act('album-intro-expand')
  await ready(
    (m) => m.metadata?.preferred === 'discogs' && m.editor.expanded,
    'reopened current preferred biography'
  )
  key('escape')
  await wait((s) => !s.releaseBrowser, 'dismiss expanded biography')
  writeFileSync(
    join(output, 'intro-result.json'),
    JSON.stringify(
      {
        entity: oracle.entity,
        modes: ['value', 'clear', 'reset'],
        multilineValue: oracle.value,
        language: 'en',
        staleReview: true,
        restarted: true,
        resized: true,
        projectIndependent: true,
        preferredAfterReset: 'discogs'
      },
      null,
      2
    )
  )
}
