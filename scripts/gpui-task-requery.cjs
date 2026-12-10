'use strict'
const assert = require('node:assert/strict'),
  { join } = require('node:path'),
  { writeFileSync } = require('node:fs')
module.exports = async ({
  state,
  click,
  native,
  candidateWindow,
  captureOne,
  db,
  output,
  reference,
  rr,
  until,
  rclick,
  refDb,
  btn,
  entity,
  target
}) => {
  const shelf = '#app-notice-history',
    group = shelf + ' .metadata-tasks',
    record = group + ' .metadata-task-record:first-of-type',
    panel = record + ' .metadata-requery'
  const nc = require('./gpui-task-click.cjs')({ state, click, native, candidateWindow })
  const ready = (p, l) =>
    until(() => {
      const m = state().taskArchive
      return m && !m.loading && !m.writing && p(m)
    }, l)
  const read = (d) =>
    d
      .prepare(
        "SELECT id,json_extract(payload,'$.provider') provider,json_extract(payload,'$.generation') generation,state,(select count(*) from metadata_demands where job_id=j.id) demands FROM metadata_jobs j WHERE entity_id=? ORDER BY rowid DESC"
      )
      .all(target)
  const rb = async (s, t) => {
    const expr =
      '[...document.querySelectorAll(' +
      JSON.stringify(s + ' button') +
      ')].find(e=>e.innerText.trim()===' +
      JSON.stringify(t) +
      '&&!e.disabled)'
    await rr('!!' + expr, t)
    await reference(expr + '.click()')
  }
  const before = read(db)
  await rclick('.album-metadata-dialog[open] button[aria-label="关闭专辑资料"]')
  await rclick('button[aria-controls="app-notice-history"]')
  await rr(
    "!!document.querySelector('#app-notice-history .task-records>summary')",
    'enrichment archive'
  )
  await rclick(group + ' .task-records>summary')
  await rb(record, '重新查询')
  await rb(panel, '选择库内条目')
  await rr(
    'document.querySelectorAll(' + JSON.stringify(panel + ' li button') + ').length===1',
    'one live confirmed consumer'
  )
  await rclick(panel + ' li button')
  await rb(panel, '联网重新查询所选（1）')
  await until(
    () => read(refDb)[0].generation === 3 && read(refDb)[0].state === 'blocked',
    'source requery generation'
  )
  await btn('close')
  await until(() => !state().releaseBrowser, 'release closed')
  await click('tb-notifications')
  await ready((m) => m.data.total === 2, 'native enrichment archive')
  await nc('records')
  await nc('job-0-requery')
  await nc('job-0-sources')
  await ready(
    (m) => m.data.sources?.items.length === 1 && m.data.sources.items[0].entity.id === entity,
    'live source, not shared identity ID'
  )
  await nc('source-0')
  await ready((m) => m.selected?.entity.id === entity, 'source selected')
  captureOne(candidateWindow, 'gpui-archive-selected')
  await nc('requery-submit')
  await until(
    () => read(db)[0].generation === 3 && read(db)[0].state === 'blocked',
    'native requery on selected source'
  )
  await ready((m) => m.message.includes('已建立 1 项'), 'submission receipt')
  const nativeRows = read(db),
    original = read(refDb)
  const safe = (rows) => rows.map(({ id: _id, ...v }) => v)
  assert.deepEqual(safe(nativeRows), safe(original))
  assert.equal(nativeRows[1].generation, before[1].generation)
  writeFileSync(
    join(output, 'archive-requery.json'),
    JSON.stringify(
      { nativeRows, original, entity, target, message: state().taskArchive.message },
      null,
      2
    )
  )
}
