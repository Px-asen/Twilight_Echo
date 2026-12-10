'use strict'
const assert = require('node:assert/strict'),
  { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path')
module.exports = async ({
  wait,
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
  referenceWindow
}) => {
  assert.equal(process.env.TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED, '0')
  const f = JSON.parse(readFileSync(join(output, 'identity-pages-fixture.json'), 'utf8'))
  const root = '.album-metadata-dialog[open]',
    updates = root + ' .metadata-update-controls',
    act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow }),
    btn = (id) => act('album-rating-detail-' + id)
  const ready = (p, l) =>
    wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && p(s.releaseBrowser), l)
  const jobs = (d) =>
    d
      .prepare(
        "SELECT id,payload FROM metadata_jobs WHERE entity_id=? AND json_extract(payload,'$.type')='enrich' ORDER BY task_key"
      )
      .all(f.target)
      .map((r) => {
        const j = JSON.parse(r.payload)
        return {
          id: r.id,
          provider: j.provider,
          state: j.state,
          reason: j.reason,
          attempts: j.attempts,
          generation: j.generation,
          demands: d.prepare('SELECT count(*) n FROM metadata_demands WHERE job_id=?').get(r.id).n
        }
      })
  const readLabels = () =>
    reference(
      'Array.from(document.querySelectorAll(' +
        JSON.stringify(updates + ' li') +
        ')).map(b=>b.innerText.trim())'
    )
  const eligible = (d) =>
    d
      .prepare('SELECT provider,kind,id_type,value FROM metadata_identity_refs WHERE target_id=?')
      .all(f.target)
  for (const d of [db, refDb])
    assert.deepEqual(
      eligible(d).map((r) => [r.provider, r.kind, r.value]),
      [['musicbrainz', 'release', f.mbid]]
    )
  const note = (d) =>
      d.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(f.id)?.payload,
    before = [note(db), note(refDb)]
  await rclick('.album-sources-trigger')
  const tab =
    "Array.from(document.querySelectorAll('.album-metadata-dialog[open] button')).find(b=>b.innerText.trim()==='身份与整理')"
  await rr('!!' + tab, 'curation button')
  await reference(tab + '.click()')
  await act('album-rating-details')
  await ready((m) => m.parent === f.id, 'native physical release')
  await btn('source-tab-curation')
  const records = []
  const readJobs = async (d, gen) => {
    let result
    await until(() => {
      result = jobs(d)
      return (
        result.length === 2 &&
        result.every(
          (j) => j.generation >= gen && !['running', 'queued', 'retry_wait'].includes(j.state)
        )
      )
    }, 'two terminal enrichments')
    return result
  }
  for (let n = 1; n <= 2; n++) {
    const el = 'document.querySelector(' + JSON.stringify(updates + ' button') + ')'
    await rr(el + '?.disabled===false', 'permitted sources enable update')
    await reference(el + '.click()')
    const original = await readJobs(refDb, n)
    await ready(
      (m) => m.requested_metadata?.providers?.length === 2,
      'two eligible update adapters'
    )
    await btn('metadata-update')
    const nativeJobs = await readJobs(db, n)
    const projection = (rows) => rows.map(({ id: _id, ...fields }) => fields)
    assert.deepEqual(projection(nativeJobs), projection(original))
    assert.ok(
      original.every((j) => j.state === 'blocked' && j.reason === 'public_service_not_approved')
    )
    await ready(
      (m) =>
        m.update_notice?.includes('2 项') &&
        m.requested_metadata?.jobs.every((j) => j.generation === n && j.state === 'blocked'),
      'submitted work reconciled'
    )
    await rr(
      el + ".parentElement.querySelector('[role=status]')?.innerText.includes('2 项')",
      'both accepted'
    )
    assert.deepEqual(
      state()
        .releaseBrowser.requested_metadata.jobs.map((j) => j.label)
        .sort(),
      (await readLabels()).map((s) => s.replace(/\\s+/g, ' ').trim()).sort()
    )
    assert.equal(state().releaseBrowser.identity_editor.invalid, true)
    records.push({ original, native: nativeJobs })
  }
  for (const side of ['original', 'native'])
    assert.deepEqual(
      records[1][side].map((j) => j.id),
      records[0][side].map((j) => j.id)
    )
  assert.deepEqual([note(db), note(refDb)], before)
  captureOne(referenceWindow, 'electron-identity-submit')
  captureOne(candidateWindow, 'gpui-identity-submit')
  writeFileSync(
    join(output, 'metadata-updates.json'),
    JSON.stringify(
      { subject: f.id, identity: f.target, records, notice: state().releaseBrowser.update_notice },
      null,
      2
    )
  )
  if(process.env.TWILIGHT_GPUI_ARCHIVE_REQUERY==='1')await require('./gpui-task-requery.cjs')({state,click,native,candidateWindow,captureOne,db,output,reference,rr,until,rclick,refDb,referenceWindow,btn,entity:f.id,target:f.target});

}
