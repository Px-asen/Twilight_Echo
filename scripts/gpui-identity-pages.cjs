// A previously confirmed MusicBrainz release with seven genuine historical decisions and eight new NCM matches.
'use strict'
const assert = require('node:assert/strict'),
  { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path')
exports.seed = ({ db, identity, id, proposal, output }) => {
  const ref = {
    provider: 'musicbrainz',
    kind: 'release',
    idType: 'mbid',
    value: 'deaf0832-a00e-471e-8a89-1c797008b1cd'
  }
  const [c] = identity.publish(
    identity.input(id),
    [{ ...proposal, provider: 'musicbrainz', name: 'Original pressing', references: [ref] }],
    1010
  )
  identity.decide(
    { candidateId: c.id, revision: c.revision, linkRevision: c.linkRevision, decision: 'confirm' },
    1011
  )
  for (let n = 0; n < 3; n++) {
    const link = identity.detail(id).link
    identity.detach(link.id, link.revision, 1020 + 2 * n)
    const page = identity.history({ entityId: id })
    identity.restore(
      {
        entityId: id,
        historySeq: page.items.find((v) => v.hasSnapshot).seq,
        inputVersion: page.inputVersion,
        linkRevision: page.current.link.revision
      },
      1021 + 2 * n
    )
  }
  const target = identity.detail(id).link.targetId
  db.ratingsSet({ entityId: id, token: db.ratingsDetail(id).token, steps: 8 }, 1040)
  db.preferencesSet(
    { entityId: id, token: db.preferencesDetail(id).token, state: 'favorite' },
    1041
  )
  identity.publish(
    identity.input(id),
    Array.from({ length: 8 }, (_, n) => ({
      ...proposal,
      name: 'Archive pressing ' + (n + 1),
      references: [{ ...proposal.references[0], value: String(810000 + n) }]
    })),
    1050
  )
  writeFileSync(
    join(output, 'identity-pages-fixture.json'),
    JSON.stringify({
      id,
      target,
      mbid: ref.value,
      ratingKey: db.ratingsDetail(id).token.targetKey,
      prefKey: db.preferencesDetail(id).token.targetKey
    })
  )
}
exports.run = async ({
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
  rset,
  rclick,
  refDb,
  referenceWindow
}) => {
  const f = JSON.parse(readFileSync(join(output, 'identity-pages-fixture.json'), 'utf8'))
  const root = '.album-metadata-dialog[open]',
    review = root + ' .identity-review',
    hist = review + ' .identity-history'
  const expr = (s, x) =>
    '(()=>{const e=document.querySelector(' + JSON.stringify(s) + ');return e&&(' + x + ')})()'
  const by = (l) =>
    'Array.from(e.querySelectorAll("button")).find(b=>b.innerText.trim()===' +
    JSON.stringify(l) +
    '&&!b.disabled)'
  const rbutton = async (s, l) => {
    await rr(expr(s, '!!' + by(l)), l + ' enabled')
    await reference(expr(s, by(l) + '.click()'))
  }
  const ready = (fn, l) =>
      wait((s) => s.releaseBrowser && !s.releaseBrowser.busy && fn(s.releaseBrowser), l),
    m = () => state().releaseBrowser
  const act = require('./gpui-release-modal-click.cjs')({ state, click, native, candidateWindow }),
    btn = (k) => act('album-rating-detail-' + k)
  const query = (d) =>
    d
      .prepare('SELECT id,state,revision,target_id FROM metadata_identity_links WHERE entity_id=?')
      .get(f.id)
  const candidates = (d, status) =>
    d
      .prepare(
        'SELECT id,revision,payload FROM metadata_identity_candidates WHERE entity_id=? AND state=? ORDER BY id'
      )
      .all(f.id, status)
  const rows = (d) =>
    d
      .prepare(
        'SELECT seq,state,evidence FROM metadata_identity_history WHERE link_id=? ORDER BY seq'
      )
      .all(query(d).id)
  const settled = async (label) => {
    await rbutton(review, '读取最新身份')
    await rr(expr(review, '!!e.querySelector(".identity-current")'), label)
  }
  const compare = () => {
    assert.equal(query(db).target_id, f.target)
    assert.equal(query(db).revision, query(refDb).revision)
    assert.deepEqual(
      rows(db).map((x) => x.state),
      rows(refDb).map((x) => x.state)
    )
  }
  const cap = async (label) => {
    await new Promise((r) => setTimeout(r, 220))
    captureOne(referenceWindow, 'electron-identity-' + label)
    captureOne(candidateWindow, 'gpui-identity-' + label)
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-identity-' + label + '.png'),
      join(output, 'gpui-identity-' + label + '.png'),
      join(output, 'identity-' + label + '-comparison')
    )
  }
  await rclick('.album-sources-trigger')
  await rbutton(root, '身份与整理')
  await settled('confirmed identity')
  await act('album-rating-details')
  await ready((m) => m.parent === f.id, 'physical release')
  await btn('source-tab-curation')
  await ready((m) => m.tab === 'curation' && m.identity, 'curation')
  await btn('read-identity')
  await ready(
    (m) => m.candidates?.total === 8 && !m.identity_editor.invalid,
    'eight pending candidates'
  )
  assert.equal(m().candidates.items.length, 6)
  await rbutton(review, '下一页候选')
  await btn('identity-candidates-next')
  await ready(
    (m) => m.identity_editor.offset === 6 && m.candidates.items.length === 2,
    'two archive candidates on page two'
  )
  const last = candidates(refDb, 'candidate')[7],
    picked = JSON.parse(last.payload)
  assert.equal(m().candidates.items[1].id, last.id)
  await rr(
    expr(
      review,
      'e.querySelectorAll(".identity-candidates li").length===2 && e.innerText.includes(' +
        JSON.stringify(picked.name) +
        ')'
    ),
    'source second page'
  )
  await cap('last-page')
  await rclick(review + ' .identity-candidates li:nth-child(2) button')
  await btn('identity-candidate-1')
  await ready((m) => m.identity_editor.preview?.evidence.id === last.id, 'last candidate')
  await rbutton(review, '拒绝此候选')
  await until(
    () => candidates(refDb, 'rejected').some((c) => c.id === last.id),
    'original rejection committed'
  )
  await btn('identity-reject')
  await ready(
    (m) => m.identity_editor.invalid && candidates(db, 'rejected').some((c) => c.id === last.id),
    'native rejection committed'
  )
  compare()
  await settled('current identity kept')
  await btn('read-identity')
  await ready((m) => !m.identity_editor.invalid && m.identity, 'native rejection reconciled')
  await rset(review + ' .identity-actions select', 'rejected', 'change')
  await btn('identity-filter-trigger')
  await btn('identity-filter-opt-1')
  await ready(
    (m) =>
      m.identity_editor.filter === 'rejected' && m.candidates.items.some((c) => c.id === last.id),
    'rejected filter includes exact row'
  )
  await rr(
    expr(
      review,
      'Array.from(e.querySelectorAll(".identity-candidates li")).some(b=>b.innerText.includes(' +
        JSON.stringify(picked.name) +
        '))'
    ),
    'original rejected row visible'
  )
  await reference(
    expr(
      review,
      'Array.from(e.querySelectorAll(".identity-candidates li")).find(b=>b.innerText.includes(' +
        JSON.stringify(picked.name) +
        ')).querySelector("button").click()'
    )
  )
  await btn('identity-candidate-' + m().candidates.items.findIndex((c) => c.id === last.id))
  await ready(
    (m) => m.identity_editor.preview?.attach && m.identity_editor.preview?.evidence.suppressed,
    'reattach only NCM ref to same target'
  )
  await rr(expr(review, '!!' + by('确认同一身份，补充网易云引用')), 'original attach action')
  await cap('attach')
  const before = rows(db).length
  await rbutton(review, '确认同一身份，补充网易云引用')
  await until(() => rows(refDb).length === before + 1, 'original attachment')
  await btn('identity-attach')
  await ready(
    (m) => m.identity_editor.invalid && rows(db).length === before + 1,
    'native attachment'
  )
  compare()
  assert.equal(JSON.parse(rows(db).at(-1).evidence).decision.attachToCurrent, true)
  for (const d of [db, refDb]) {
    const refs = d
      .prepare(
        'SELECT provider,value FROM metadata_identity_refs WHERE target_id=? ORDER BY provider'
      )
      .all(f.target)
    assert.deepEqual(
      refs.map((r) => [r.provider, r.value]),
      [
        ['musicbrainz', f.mbid],
        ['ncm', picked.references[0].value]
      ]
    )
    assert.equal(
      d.prepare('SELECT steps FROM personal_rating_values WHERE target_key=?').get(f.ratingKey)
        .steps,
      8
    )
    assert.equal(
      d.prepare('SELECT state FROM personal_preference_values WHERE target_key=?').get(f.prefKey)
        .state,
      'favorite'
    )
  }
  await settled('shared identity preserved')
  await btn('read-identity')
  await ready(
    (m) => !m.identity_editor.invalid && m.identity?.references.length === 2,
    'both references read back'
  )
  await rbutton(hist, '查看关联历史')
  await btn('identity-history')
  await ready((m) => m.history?.total === 9, 'nine actual events')
  assert.equal(m().history.items.length, 6)
  await rbutton(hist, '下一页历史')
  await btn('identity-next')
  await ready((m) => m.history?.offset === 6 && m.history.items.length === 3, 'three older events')
  assert.equal(m().history.items.at(-1).seq, 1)
  await rr(
    expr(hist, 'e.querySelectorAll(".history-items > li").length===3'),
    'original second history page'
  )
  await rclick(hist + ' .history-items > li:last-child button')
  await btn('identity-restore-1')
  await ready(
    (m) => m.identity_editor.preview?.action === 'keep',
    'same-target restore unavailable'
  )
  await rr(
    expr(hist, 'e.innerText.includes("当前已使用此身份，无需恢复")'),
    'original same-target decision'
  )
  await cap('history-keep')
  await btn('identity-confirm')
  assert.equal(rows(db).length, 9)
  writeFileSync(
    join(output, 'identity-pages-result.json'),
    JSON.stringify(
      {
        entity: f.id,
        target: f.target,
        candidates: [6, 2],
        history: [6, 3],
        rejected: last.id,
        attachedReference: picked.references[0],
        ratingSteps: 8,
        preference: 'favorite',
        keptHistoricalTarget: true
      },
      null,
      2
    )
  )
}
