// Start from a published, unconfirmed candidate. Every decision goes through the original window.
'use strict'
const { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path'),
  assert = require('node:assert/strict')
module.exports = async ({
  reference,
  rr,
  until,
  rclick,
  refDb,
  captureOne,
  referenceWindow,
  output
}) => {
  const [album, sibling] = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const root = '.album-metadata-dialog[open]',
    review = root + ' .identity-review',
    history = review + ' .identity-history'
  const expr = (scope, js) =>
    '(()=>{const e=document.querySelector(' + JSON.stringify(scope) + ');return e&&(' + js + ')})()'
  const button = (label) =>
    'Array.from(e.querySelectorAll("button")).find(b=>b.innerText.trim()===' +
    JSON.stringify(label) +
    '&&!b.disabled)'
  const click = async (scope, label) => {
    await rr(expr(scope, '!!' + button(label)), label + ' enabled')
    await reference(expr(scope, button(label) + '.click()'))
  }
  const link = () =>
    refDb
      .prepare('SELECT id,revision,target_id,state FROM metadata_identity_links WHERE entity_id=?')
      .get(album.id)
  const events = () =>
    refDb
      .prepare(
        'SELECT seq,state,target_id FROM metadata_identity_history WHERE link_id=? ORDER BY seq'
      )
      .all(link().id)
      .map((x) => ({ ...x }))
  const notes = () =>
    JSON.parse(
      refDb.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(album.id)
        .payload
    ).value
  const physical = () =>
    refDb.prepare('SELECT count(*) n FROM catalog_sources WHERE release_id=?').get(album.id).n
  const trace = [],
    rereads = []
  const conflict =
    process.env.TWILIGHT_GPUI_IDENTITY_CONFLICTS === '1'
      ? JSON.parse(readFileSync(join(output, 'identity-conflict-targets.json'), 'utf8'))
      : null
  const stored = (key) => [
    refDb.prepare('SELECT steps FROM personal_rating_values WHERE target_key=?').get(key.rating)
      ?.steps,
    refDb
      .prepare('SELECT state FROM personal_preference_values WHERE target_key=?')
      .get(key.preference)?.state
  ]
  async function resolveBoth(scope, action, choice) {
    if (!conflict) return
    const rating = scope + ' .identity-rating-impact',
      pref = scope + ' .identity-preference-impact'
    await rr(expr(pref, '!!e.querySelector("[role=group]")'), 'both personal conflicts visible')
    assert.equal(await reference(expr(scope, '!!' + button(action))), false)
    const choose = async (sel, prefix) => {
      const found =
        'Array.from(e.querySelectorAll("button")).find(b=>b.innerText.trim().startsWith(' +
        JSON.stringify(prefix) +
        ')&&!b.disabled)'
      await rr(expr(sel, '!!' + found), prefix)
      await reference(expr(sel, found + '.click()'))
    }
    await choose(rating, '采用' + choice + '评分')
    assert.equal(
      await reference(expr(scope, '!!' + button(action))),
      false,
      'one choice cannot resolve the other conflict'
    )
    await choose(pref, '采用' + choice + '偏好')
  }
  async function committed(state, label, after) {
    await until(() => link()?.state === state && link().revision > after, 'durable ' + label)
    const current = expr(
      review,
      'e.querySelector(".identity-current")?.innerText.includes(' + JSON.stringify(label) + ')'
    )
    if (!(await reference(current))) {
      rereads.push(label)
      await click(review, '读取最新身份')
    }
    await rr(current, 'visible ' + label)
  }
  async function record(name) {
    await new Promise((r) => setTimeout(r, 250))
    captureOne(referenceWindow, 'electron-identity-' + name)
    trace.push({
      name,
      ...(conflict ? { local: stored(conflict.current), shared: stored(conflict.shared) } : {}),
      link: { ...link() },
      events: events(),
      text: await reference(expr(review, 'e.innerText'))
    })
  }
  await rclick('.album-sources-trigger')
  await click(root, '身份与整理')
  await click(review, '读取最新身份')
  await click(review, '复核此候选')
  await resolveBoth(review, '确认关联', '目标')
  await rr(expr(review, '!!' + button('确认关联')), 'candidate preview ready')
  await record('preview')
  await click(review, '确认关联')
  await committed('confirmed', '已确认', 0)
  const confirmed = link()
  assert.equal(confirmed.state, 'confirmed')
  assert.equal(notes(), 'Local liner notes.')
  assert.equal(physical(), 401)
  if (conflict) assert.deepEqual(stored(conflict.shared), [9, 'favorite'])
  await record('confirmed')
  await click(review, '解除关联')
  await rr(expr(review, '!!' + button('确认解除关联')), 'detach warning review')
  assert.equal(link().state, 'confirmed')
  await record('detach-review')
  await click(review, '确认解除关联')
  await committed('detached', '已解除关联', confirmed.revision)
  assert.equal(link().state, 'detached')
  assert.equal(notes(), 'Local liner notes.')
  assert.equal(physical(), 401)
  await click(history, '查看关联历史')
  await click(history, '比较并恢复')
  await resolveBoth(history, '确认恢复此关联', '当前')
  await rr(expr(history, '!!' + button('确认恢复此关联')), 'restorable historical identity')
  await record('restore-review')
  await click(history, '确认恢复此关联')
  await committed('confirmed', '已确认', confirmed.revision + 1)
  assert.equal(link().target_id, confirmed.target_id)
  assert.ok(link().revision > confirmed.revision)
  assert.equal(notes(), 'Local liner notes.')
  assert.equal(physical(), 401)
  const peer = refDb
    .prepare(
      "SELECT target_id FROM metadata_identity_links WHERE entity_id=? AND state='confirmed'"
    )
    .get(sibling.id)
  if (conflict) {
    assert.equal(peer.target_id, conflict.target)
    assert.equal(link().target_id, peer.target_id)
    assert.deepEqual(stored(conflict.shared), [5, 'ban'])
    assert.deepEqual(stored(conflict.current), [5, 'ban'])
  } else assert.equal(peer, undefined)
  await record('restored')
  writeFileSync(
    join(output, 'identity-source-oracle.json'),
    JSON.stringify(
      { entity: album.id, sourceCount: 401, retainedManualText: notes(), rereads, trace },
      null,
      2
    )
  )
}
