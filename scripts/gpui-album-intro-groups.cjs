// The display album groups eight catalog identities. Only a deliberate choice authorizes its editor.
'use strict'
const assert = require('node:assert/strict'),
  { join } = require('node:path'),
  { writeFileSync } = require('node:fs')
module.exports = async ({
  rclick,
  rr,
  rset,
  reference,
  wait,
  state,
  click,
  key,
  type,
  native,
  candidateWindow,
  referenceWindow,
  captureOne,
  db,
  refDb,
  output
}) => {
  const compact = '.is-album-preview',
    modal = '.album-metadata-dialog[open]',
    edit = modal + ' .introduction-editor'
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow })
  const btn = (k) => act('album-rating-detail-' + k),
    root = (k) => act('album-rating-' + k)
  const js = (scope, s) =>
    '(()=>{const e=document.querySelector(' + JSON.stringify(scope) + ');return e&&(' + s + ')})()'
  const sbtn = (scope, name) =>
    reference(
      js(
        scope,
        'Array.from(e.querySelectorAll("button")).find(b=>b.innerText.trim()===' +
          JSON.stringify(name) +
          '&&!b.disabled)?.click()'
      )
    )
  await rr(
    js(compact, 'e.querySelectorAll(".metadata-choices button").length===6'),
    'source six out of eight subjects'
  )
  await wait(
    (s) => s.albumMetadataPreview?.subjects?.total === 8,
    'native eight independent metadata subjects'
  )
  assert.equal(state().albumMetadataPreview.entity, '')
  assert.equal(state().albumMetadataPreview.detail, null)
  assert.equal(
    await reference(js(compact, 'e.querySelector(".metadata-choices [aria-pressed=true]")===null')),
    true
  )
  const titles = await reference(
    js(compact, 'Array.from(e.querySelectorAll(".metadata-choices strong")).map(e=>e.innerText)')
  )
  assert.deepEqual(
    state().albumMetadataPreview.subjects.items.map((s) => s.title),
    titles
  )
  assert.equal(
    state().elements['album-rating-target-0']?.length ?? 0,
    0,
    'one metadata selector, not a second physical-ID list'
  )
  captureOne(referenceWindow, 'electron-group-compact')
  captureOne(candidateWindow, 'gpui-group-compact')
  // Project information is editable before a release is chosen; it must not authorize audio from a different edition.
  await rclick('.album-overview-links button:last-child')
  await act('album-rating-details')
  await wait(
    (s) => s.releaseBrowser?.tab === 'curation' && s.releaseBrowser?.subjects?.total === 8,
    'curation without silently choosing a release'
  )
  await rclick(modal + ' .metadata-layers button:nth-child(2)')
  await btn('layer-project')
  await wait(
    (s) =>
      s.releaseBrowser?.project_layer &&
      s.releaseBrowser.subjects.total === 8 &&
      !s.releaseBrowser.scope_entity,
    'no project silently selected'
  )
  await rr(
    js(modal, 'e.querySelectorAll(".metadata-choices button").length===6'),
    'source project choices'
  )
  await rclick(modal + ' .metadata-choices li:first-child button')
  await btn('meta-subject-0')
  await wait(
    (s) => s.releaseBrowser?.project_layer && s.releaseBrowser.metadata && !s.releaseBrowser.page,
    'project editable with no physical release bound'
  )
  const pr = state().releaseBrowser.scope_entity
  assert.equal(state().releaseBrowser.parent, '')
  assert.equal(state().releaseBrowser.sources, null)
  await sbtn(modal, '专辑资料')
  await btn('source-tab-overview')
  await wait(
    (s) => s.releaseBrowser?.metadata?.entity === pr && s.releaseBrowser.tab === 'overview',
    'project editor ready'
  )
  await sbtn(edit, '编辑介绍')
  await rr(js(edit, '!!e.querySelector("textarea")'), 'source project textarea')
  const projectNotes = 'Project archive notes.'
  await rset(edit + ' textarea', projectNotes)
  await sbtn(edit, '保存介绍')
  await rr(
    js(
      modal,
      'e.innerText.includes("Project archive notes.") && !e.querySelector(".introduction-editor textarea")'
    ),
    'source project saved'
  )
  await btn('intro-edit')
  await wait((s) => s.releaseBrowser?.editor?.edit?.Value, 'project native draft')
  type(projectNotes)
  await btn('intro-submit')
  await wait(
    (s) =>
      s.releaseBrowser?.metadata?.introduction?.value === projectNotes &&
      !s.releaseBrowser.editor.edit,
    'saved a project without choosing an edition'
  )
  await rclick('.album-metadata-close')
  key('escape')
  await rr(
    js(compact, 'e.innerText.includes("Project archive notes.")'),
    'source keeps project layer on dismiss'
  )
  await wait(
    (s) =>
      !s.releaseBrowser &&
      s.albumMetadataPreview?.project &&
      s.albumMetadataPreview?.detail?.introduction?.value === projectNotes &&
      !s.albumMetadataPreview.has_release,
    'compact project survives modal dismissal'
  )
  await rclick('.album-details-trigger')
  await act('album-facts-details')
  await wait(
    (s) => s.releaseBrowser?.project_layer && s.releaseBrowser.metadata?.entity === pr,
    'reopens on the project'
  )
  await rclick(modal + ' .metadata-layers button:first-child')
  await btn('layer-release')
  await wait(
    (s) =>
      !s.releaseBrowser?.busy && !s.releaseBrowser.project_layer && !s.releaseBrowser.scope_entity,
    'return to ambiguous physical layer'
  )
  await rclick('.album-metadata-close')
  key('escape')
  await wait(
    (s) => !s.releaseBrowser && !s.albumMetadataPreview?.project && !s.albumMetadataPreview?.entity,
    'physical selector restored'
  )
  await sbtn(compact, '下一页')
  await rr(
    js(compact, 'e.querySelectorAll(".metadata-choices button").length===2'),
    'second source subject page'
  )
  await root('meta-subject-next')
  await wait((s) => s.albumMetadataPreview?.subjects.offset === 6, 'second native subject page')
  const [six, seven] = state().albumMetadataPreview.subjects.items.map((s) => s.id)
  await rclick(compact + ' .metadata-choices li:nth-child(2) button')
  await rr(
    js(compact, 'e.innerText.includes(' + JSON.stringify('Notes for ' + seven) + ')'),
    'source selected seventh additional pressing'
  )
  await root('meta-subject-1')
  await wait(
    (s) => s.albumMetadataPreview?.detail?.introduction?.value === 'Notes for ' + seven,
    'native chosen seventh additional pressing'
  )
  await rclick('.album-details-trigger')
  await act('album-facts-details')
  await wait(
    (s) => s.releaseBrowser?.metadata?.entity === seven,
    'modal retains chosen subject and page'
  )
  await sbtn(edit, '编辑介绍')
  await rr(js(edit, '!!e.querySelector("textarea")'), 'source editor attached')
  await rset(edit + ' textarea', 'Discard my unsubmitted draft')
  await btn('intro-edit')
  await wait(
    (s) => s.releaseBrowser?.editor?.edit?.Value?.value === 'Notes for ' + seven,
    'native prefill only from manual value'
  )
  type(' draft')
  await rclick(modal + ' .metadata-choices li:first-child button')
  await btn('meta-subject-0')
  await wait(
    (s) => s.releaseBrowser?.metadata?.entity === six && !s.releaseBrowser.editor.edit,
    'switch discards draft and binds chosen identity'
  )
  const val = 'Only the sixth pressing.'
  await sbtn(edit, '编辑介绍')
  await rr(js(edit, '!!e.querySelector("textarea")'), 'source sixth pressing draft')
  await rset(edit + ' textarea', val)
  await sbtn(edit, '保存介绍')
  await rr(
    js(
      modal,
      'e.innerText.includes("Only the sixth pressing.") && !e.querySelector(".introduction-editor textarea")'
    ),
    'source saved selected subject'
  )
  await btn('intro-clear')
  await btn('intro-submit')
  await wait(
    (s) => s.releaseBrowser?.metadata?.manual?.mode === 'clear',
    'clear only sixth pressing'
  )
  await btn('intro-edit')
  await wait((s) => s.releaseBrowser?.editor?.edit?.Value?.value === '', 'cleared value is empty')
  type(val)
  await btn('intro-submit')
  await wait(
    (s) => s.releaseBrowser?.metadata?.introduction?.value === val,
    'native saved selected subject'
  )
  const read = (c, id) =>
    JSON.parse(
      c.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(id).payload
    )
  for (const c of [db, refDb]) {
    assert.equal(read(c, six).value, val)
    assert.equal(read(c, seven).value, 'Notes for ' + seven)
  }
  captureOne(referenceWindow, 'electron-group-selected')
  captureOne(candidateWindow, 'gpui-group-selected')
  key('escape')
  await wait(
    (s) => !s.releaseBrowser && s.albumMetadataPreview?.detail?.introduction?.value === val,
    'compact shares metadata selection after closing'
  )
  await wait(
    (s) =>
      s.albumRating?.ready && s.albumRating.target_total === 1 && s.albumRating.selected_id === six,
    'compact personal controls address the chosen physical release'
  )
  writeFileSync(
    join(output, 'group-result.json'),
    JSON.stringify(
      {
        subjects: 8,
        firstPage: titles,
        initialSelection: null,
        projectSavedWithoutRelease: pr,
        chosen: six,
        untouched: seven,
        saved: val
      },
      null,
      2
    )
  )
}
