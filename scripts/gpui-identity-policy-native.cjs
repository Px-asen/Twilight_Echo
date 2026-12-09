'use strict'
const { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path'),
  assert = require('node:assert/strict')
module.exports = async ({
  wait,
  state,
  click,
  native,
  candidateWindow,
  captureOne,
  db,
  output,
  rr,
  reference,
  rclick,
  referenceWindow
}) => {
  const oracle = JSON.parse(readFileSync(join(output, 'identity-policy-oracle.json'), 'utf8'))
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow }),
    btn = (k) => act('album-rating-detail-' + k)
  const ready = (fn, label) =>
    wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && fn(s.releaseBrowser), label)
  const jobs = () =>
    db
      .prepare(
        "SELECT id,task_key,payload FROM metadata_jobs WHERE entity_id=? AND json_extract(payload,'$.type')='identify' ORDER BY task_key"
      )
      .all(oracle.entity)
      .map(({ id, task_key, payload }) => {
        const j = JSON.parse(payload)
        return {
          id,
          task_key,
          state: j.state,
          provider: j.provider,
          reason: j.reason,
          generation: j.generation,
          attempts: j.attempts,
          matcherVersion: j.identification.matcherVersion,
          demands: db
            .prepare('SELECT batch_id FROM metadata_demands WHERE job_id=? ORDER BY batch_id')
            .all(id)
            .map((d) => d.batch_id)
        }
      })
  const compare = (j) => ({
    provider: j.provider,
    state: j.state,
    reason: j.reason,
    generation: j.generation,
    attempts: j.attempts,
    matcherVersion: j.matcherVersion,
    demandCount: j.demands.length
  })
  const count = () =>
    db
      .prepare('SELECT count(*) n FROM metadata_identity_candidates WHERE entity_id=?')
      .get(oracle.entity).n
  assert.equal(count(), oracle.candidatesUnchanged)
  await act('album-rating-details')
  await ready((m) => m.parent === oracle.entity, 'native physical release')
  await btn('source-tab-curation')
  await ready((m) => m.tab === 'curation' && m.identity, 'native curation')
  const stages = []
  for (const expected of oracle.stages) {
    await btn('read-identity')
    await ready((m) => !m.identity_editor.invalid, 'fresh identity')
    await btn('identity-online')
    await wait(() => {
      const j = jobs()
      return (
        j.length === expected.length &&
        j.every((x) => x.state === 'blocked' && x.generation === expected[0].generation)
      )
    }, 'native worker settled')
    const actual = jobs()
    assert.deepEqual(actual.map(compare), expected.map(compare))
    stages.push(actual)
    assert.equal(count(), oracle.candidatesUnchanged)
  }
  assert.deepEqual(
    stages[1].map((j) => j.id),
    stages[0].map((j) => j.id)
  )
  await ready((m) => !m.identity_editor.saving, 'worker acknowledged')
  await btn('read-identity')
  await ready((m) => !m.identity_editor.invalid, 'inspect final archive')
  assert.ok(state().releaseBrowser.identity_editor.message.includes('已提交后台识别'))
  const scrollTo = require('./gpui-metadata-scroll.cjs')({ state, native, candidateWindow })
  await scrollTo('album-rating-detail-identity-online')
  captureOne(candidateWindow, 'gpui-identity-policy')
  if (oracle.labels) {
    await ready(
      (m) =>
        m.requested_metadata?.confirmed &&
        m.requested_metadata.jobs.length === oracle.labels.length,
      'three registered task rows'
    )
    const view = state().releaseBrowser.requested_metadata
    assert.equal(view.error, '')
    assert.deepEqual(view.providers, [])
    assert.equal(view.references, 1)
    assert.deepEqual(
      view.jobs.map((j) => j.label.replace(/\s+/g, ' ').trim()).sort(),
      oracle.labels
    )
    await btn('metadata-update')
    assert.deepEqual(jobs(), stages[1])
    captureOne(candidateWindow, 'gpui-identity-update')
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-identity-update.png'),
      join(output, 'gpui-identity-update.png'),
      join(output, 'identity-update-comparison')
    )
  }
  writeFileSync(
    join(output, 'identity-policy-native.json'),
    JSON.stringify({ entity: oracle.entity, candidatesUnchanged: count(), stages }, null, 2)
  )
  require('./gpui-pixel-diff.cjs').compareFiles(
    join(output, 'electron-identity-policy.png'),
    join(output, 'gpui-identity-policy.png'),
    join(output, 'identity-policy-comparison')
  )
  if (process.env.TWILIGHT_GPUI_VERIFY_METADATA_SETTINGS === '1') {
    await require('./gpui-metadata-settings-parity.cjs')({
      rr,
      reference,
      rclick,
      referenceWindow,
      wait,
      state,
      click,
      btn,
      scrollTo,
      candidateWindow,
      captureOne,
      output
    })
  }
}
