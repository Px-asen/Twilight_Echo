'use strict'
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
const assert = require('node:assert/strict')
module.exports = async ({
  oracle,
  wait,
  state,
  click,
  key,
  native,
  candidateWindow,
  captureOne,
  db,
  output
}) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const model = () => state().releaseBrowser
  const ready = (test, label) =>
    wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && test(s.releaseBrowser), label)
  const latest = () =>
    db
      .prepare(
        "SELECT e.track_id,q.source_meta_json FROM queues q JOIN queue_entries e ON q.id=e.queue_id AND e.entry_id=q.selected_entry WHERE q.source_kind='release-source' ORDER BY q.created_at DESC,q.rowid DESC LIMIT 1"
      )
      .get()
  const prefix = 'album-rating-detail-'
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow })
  const button = (k) => act(prefix + k)
  const save = async (key) => {
    await sleep(260)
    captureOne(candidateWindow, 'gpui-release-' + key)
    writeFileSync(join(output, 'gpui-release-' + key + '.json'), JSON.stringify(model(), null, 2))
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-release-' + key + '.png'),
      join(output, 'gpui-release-' + key + '.png'),
      join(output, 'release-' + key + '-comparison')
    )
  }
  await act('album-rating-details')
  await ready(
    (m) => m.blocked || m.sources?.items.length === 20,
    '401-source physical release opens'
  )
  if (model().blocked) {
    await button('retry-sources')
    await ready((m) => m.sources?.items.length === 20, 'refreshed 401 sources')
  }
  const verify = (s, ref) => {
    assert.equal(s.total, 401)
    assert.equal(s.items.length, 20)
    for (const [i, v] of s.items.entries()) assert.equal(v.title, ref.sources[i].split('\n')[0])
  }
  verify(model().sources, oracle.first)
  await save('sources')
  await button('order')
  await ready((m) => m.order_open, 'order selector')
  await button('order-1')
  await ready((m) => m.order === 'local-first', 'local-first scoped')
  await button('source-next')
  await ready((m) => m.sources?.offset === 20, 'second source page')
  verify(model().sources, oracle.second)
  await button('exact-0')
  await ready((m) => m.notice?.includes('开始播放'), 'exact source transport adopted')
  const exact = latest()
  assert.equal(exact.track_id, oracle.exactTrack)
  await save('second-page')
  await button('unified-0')
  await ready((m) => m.result?.status === 'played', 'unified source transport adopted')
  const unified = latest()
  assert.equal(unified.track_id, oracle.unifiedTrack)
  assert.equal(
    model().result.sourceId ?? model().result.source_id,
    model().sources.items[0].sourceId
  )
  await button('attempts')
  await ready((m) => m.attempts, 'expand actual source decisions')
  await save('unified')
  await button('release-row-1')
  await ready((m) => m.sources?.total === 2, 'related physical edition')
  const sibling = model().sources.release.entityId,
    parent = model().parent
  assert.notEqual(parent, sibling)
  await wait(
    (s) =>
      s.inspectorRating?.selected_id === sibling &&
      s.inspectorRating.ready &&
      s.albumRating.selected_id === parent,
    'separate inspector and compact editors'
  )
  await button('choice-7')
  await wait((s) => s.inspectorRating?.draft === 7, 'related edition rating draft')
  await button('save')
  await wait(
    (s) => s.inspectorRating?.saved_steps === 7 && s.inspectorRating.ready,
    'save only related release'
  )
  assert.deepEqual(
    { ...db.prepare('SELECT target_key,steps FROM personal_rating_values').get() },
    oracle.sibling
  )
  assert.equal(state().albumRating.saved_steps, null)
  await button('release-row-0')
  await ready((m) => m.sources?.total === 401, 'restore first release')
  await wait(
    (s) =>
      s.inspectorRating?.selected_id === parent &&
      s.inspectorRating.ready &&
      s.inspectorRating.saved_steps == null,
    'restore unrated edition'
  )
  await button('source-tab-overview')
  await ready((m) => m.tab === 'overview', 'overview')
  await save('overview')
  await button('source-tab-curation')
  await ready((m) => m.tab === 'curation' && m.candidates, 'curation')
  await button('identity-history')
  await ready((m) => m.history, 'read identity history')
  await save('curation')
  key('escape')
  await wait((s) => !s.releaseBrowser, 'dismiss metadata')
  writeFileSync(
    join(output, 'release-browse-result.json'),
    JSON.stringify(
      {
        exactTrack: exact.track_id,
        unifiedTrack: unified.track_id,
        requestedSource: JSON.parse(unified.source_meta_json).requestedSourceId,
        sources: 401,
        pagesCompared: 2,
        relatedEditionRating: oracle.sibling,
        order: 'local-first',
        tabs: oracle.first.tabs.map((v) => v[0])
      },
      null,
      2
    )
  )
}
