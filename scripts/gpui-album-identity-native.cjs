// Decisions must work through real controls on sibling copies of the same indexed library.
'use strict'
const assert = require('node:assert/strict'),
  { readFileSync, writeFileSync, existsSync } = require('node:fs'),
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
  restartNative,
  settledControl
}) => {
  const oracle = JSON.parse(readFileSync(join(output, 'identity-source-oracle.json'), 'utf8')),
    id = oracle.entity
  const targets = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const conflict = existsSync(join(output, 'identity-conflict-targets.json'))
    ? JSON.parse(readFileSync(join(output, 'identity-conflict-targets.json'), 'utf8'))
    : null
  const m = () => state().releaseBrowser,
    e = () => m().identity_editor
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow }),
    button = (k) => act('album-rating-detail-' + k)
  const ready = (f, label) =>
    wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && f(s.releaseBrowser), label)
  const album = state().searchLibraryDetail.id
  const shared = () => [
    db
      .prepare('SELECT steps FROM personal_rating_values WHERE target_key=?')
      .get(conflict.shared.rating).steps,
    db
      .prepare('SELECT state FROM personal_preference_values WHERE target_key=?')
      .get(conflict.shared.preference).state
  ]
  const trace = [],
    link = () =>
      db
        .prepare(
          'SELECT id,state,revision,target_id FROM metadata_identity_links WHERE entity_id=?'
        )
        .get(id)
  const events = () =>
    db
      .prepare(
        'SELECT state,target_id,seq,evidence FROM metadata_identity_history WHERE link_id=? ORDER BY seq'
      )
      .all(link().id)
  async function capture(name) {
    await new Promise((r) => setTimeout(r, 300))
    captureOne(candidateWindow, 'gpui-identity-' + name)
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-identity-' + name + '.png'),
      join(output, 'gpui-identity-' + name + '.png'),
      join(output, 'identity-' + name + '-comparison')
    )
    const expected = oracle.trace.find((s) => s.name === name)
    assert.equal(link().state, expected.link.state)
    assert.equal(link().revision, expected.link.revision)
    assert.deepEqual(
      events().map((h) => h.state),
      expected.events.map((h) => h.state)
    )
    if (conflict) assert.deepEqual(shared(), expected.shared)
    trace.push({
      name,
      revision: link().revision,
      state: link().state,
      events: events().map((h) => h.state),
      shared: conflict ? shared() : null
    })
  }
  const read = async () => {
    await button('read-identity')
    await ready(
      (m) => !m.identity_editor.invalid && m.identity?.entityId === id,
      'reread actual subject'
    )
  }
  const open = async () => {
    await act('album-rating-details')
    await ready((m) => m.parent === id, 'target release opened')
    await button('source-tab-curation')
    await ready(
      (m) => m.tab === 'curation' && m.identity?.entityId === id,
      'curation matches oracle'
    )
    await read()
  }
  async function choices(mode) {
    if (!conflict) return
    assert.equal(e().preview.rating.conflict, true)
    assert.equal(e().preview.preference.conflict, true)
    const rev = link().revision
    await button('identity-confirm')
    assert.equal(link().revision, rev)
    await button('identity-rating-' + mode)
    await ready((m) => m.identity_editor.choices.rating === mode, 'rating choice')
    await button('identity-confirm')
    assert.equal(link().revision, rev)
    await button('identity-pref-' + mode)
    await ready((m) => m.identity_editor.choices.preference === mode, 'both impacts addressed')
  }
  await open()
  await ready((m) => m.candidates.total === 1, 'one available candidate')
  await button('identity-candidate-0')
  await ready((m) => !!m.identity_editor.preview, 'read original candidate receipt')
  assert.equal(e().preview.stale, false)
  assert.equal(e().preview.evidence.evidence.incomplete, true)
  assert.equal(e().preview.references[0].value, '701001')
  // A concurrent personal-data change must invalidate an already visible preview.
  if (conflict) {
    db.prepare(
      'UPDATE personal_rating_values SET updated_at=updated_at+1,revision=revision+1 WHERE target_key=?'
    ).run(conflict.current.rating)
    await ready(
      (m) => m.identity_editor.invalid && !m.identity_editor.preview,
      'concurrent rating change closes stale comparison'
    )
    assert.equal(link().state, 'unresolved')
    await read()
    await button('identity-candidate-0')
    await ready((m) => !!m.identity_editor.preview, 'fresh candidate comparison')
  }
  await choices('target')
  await capture('preview')
  await button('identity-confirm')
  await ready(
    (m) => m.identity_editor.invalid && link().state === 'confirmed',
    'committed and invalidated obsolete views'
  )
  await read()
  await capture('confirmed')
  const target = link().target_id
  if (conflict) assert.equal(target, conflict.target)
  await button('identity-detach')
  await ready((m) => m.identity_editor.detaching, 'detach confirmation visible')
  await button('identity-detach-cancel')
  await ready((m) => !m.identity_editor.detaching, 'cancel detach keeps same identity')
  assert.equal(link().target_id, target)
  await button('identity-detach')
  await ready((m) => m.identity_editor.detaching, 'detach warning')
  await capture('detach-review')
  await button('identity-detach-now')
  await ready((m) => m.identity_editor.invalid && link().state === 'detached', 'detached')
  await read()
  await button('identity-history')
  await ready(
    (m) => m.history?.items.some((h) => h.hasSnapshot),
    'immutable confirmation available for comparison'
  )
  const seq = m().history.items.find((h) => h.hasSnapshot).seq
  await button('identity-restore-' + seq)
  await ready((m) => !!m.identity_editor.preview?.request.origin.History, 'restore comparison')
  await choices('current')
  await capture('restore-review')
  await button('identity-confirm')
  await ready(
    (m) => m.identity_editor.invalid && link().state === 'confirmed',
    'restored historical target'
  )
  await read()
  await capture('restored')
  assert.equal(link().target_id, target)
  assert.equal(JSON.parse(events().at(-1).evidence).decision.restoredFrom, seq)
  assert.equal(
    db.prepare('SELECT count(*) n FROM catalog_sources WHERE release_id=?').get(id).n,
    oracle.sourceCount
  )
  assert.equal(
    JSON.parse(
      db.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(id).payload
    ).value,
    oracle.retainedManualText
  )
  const sibling = db
    .prepare(
      "SELECT target_id FROM metadata_identity_links WHERE entity_id=? AND state='confirmed'"
    )
    .get(targets[1].id)
  if (conflict) assert.equal(sibling.target_id, target)
  else assert.equal(sibling, undefined)
  await restartNative()
  if (!state().menuOpen) await click('tb-menu')
  await settledControl('nav-child-albums', true)
  await click('nav-child-albums')
  if (state().menuOpen) await click('tb-menu')
  await settledControl('sl-open-album:' + album, false)
  await click('sl-open-album:' + album)
  await open()
  assert.equal(m().identity.link.targetId, target)
  await button('identity-filter-trigger')
  await ready((m) => m.identity_editor.menu, 'keyboard focus on open filter')
  native('--key', candidateWindow.hwnd, candidateWindow.pid, 'down')
  await ready((m) => m.identity_editor.highlight === 1, 'arrow onto rejected candidates')
  native('--key', candidateWindow.hwnd, candidateWindow.pid, 'enter')
  await ready(
    (m) => m.identity_editor.filter === 'rejected' && m.candidates.total === 1,
    'restoring history does not fabricate a fresh candidate'
  )
  await button('identity-candidate-0')
  await ready((m) => m.identity_editor.preview, 'old suppressed candidate preview')
  assert.equal(e().preview.stale, true)
  await button('identity-confirm')
  assert.equal(link().revision, 3)
  writeFileSync(
    join(output, 'identity-result.json'),
    JSON.stringify(
      {
        entity: id,
        sourceCount: oracle.sourceCount,
        notes: oracle.retainedManualText,
        conflict: !!conflict,
        restarted: true,
        staleCandidateRejected: true,
        trace
      },
      null,
      2
    )
  )
}
