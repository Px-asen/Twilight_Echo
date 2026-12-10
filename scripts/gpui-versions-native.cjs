'use strict'
const assert = require('node:assert/strict')
const { join } = require('node:path')
const { writeFileSync, appendFileSync } = require('node:fs')
module.exports = async function ({
  oracle,
  click,
  type,
  key,
  wait,
  state,
  native,
  settledControl,
  output,
  captureOne,
  candidateWindow,
  db,
  restartNative
}) {
  const m = () => state().versions
  const ready = (f, label) =>
    wait(
      (s) =>
        s.versions &&
        !s.versions.loading &&
        !s.versions.saving &&
        !s.versions.playing &&
        f(s.versions),
      label
    )
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const pair = (scene) => {
    captureOne(candidateWindow, 'gpui-versions-' + scene)
    writeFileSync(join(output, 'native-versions-' + scene + '.json'), JSON.stringify(m(), null, 2))
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-versions-' + scene + '.png'),
      join(output, 'gpui-versions-' + scene + '.png'),
      join(output, 'versions-' + scene + '-comparison')
    )
  }
  async function act(id) {
    let last, since
    for (let n = 0; n < 90; n++) {
      const s = state(),
        r = s.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0)
      if (!r) {
        await sleep(100)
        continue
      }
      const g = JSON.stringify(r)
      if (last !== g) {
        last = g
        since = Date.now()
      }
      if (Date.now() - since < 280) {
        await sleep(100)
        continue
      }
      const cy = r[1] + r[3] / 2
      if (cy > 1 && cy < (m() ? 751 : 697)) {
        appendFileSync(
          join(output, 'versions-native-clicks.jsonl'),
          JSON.stringify({ id, r }) + '\n'
        )
        await click(id)
        return
      }
      const z = candidateWindow.dpi / 96
      native(
        '--scroll',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round(945 * z),
        Math.round(490 * z),
        cy > 751 ? -900 : 900
      )
      await sleep(140)
    }
    throw Error('versions control unavailable: ' + id)
  }
  const button = (id) => act('versions-' + id)
  const open = async () => {
    await act('sl-album-more')
    await act('sl-album-versions')
    await ready(
      (v) => v.rows.length === 2 && v.selected.length === 1,
      'native standalone version workspace'
    )
  }
  const album = state().searchLibraryDetail.id
  await open()
  assert.equal(m().scope, 'albums')
  assert.equal(m().query, 'Night Garden')
  assert.deepEqual(
    m().rows.map((r) => r.key),
    oracle.originalSources
  )
  // Native dialog autofocus starts at Back; Tab then Down must open the first actual control.
  key('tab')
  key('down')
  await ready((v) => v.scope_open, 'keyboard scope selector from autofocus')
  key('escape')
  await ready(
    (v) => !v.scope_open && v.scope === 'albums',
    'Escape dismisses selector, not workspace'
  )
  const [a, b] = oracle.originalSources
  assert.deepEqual(m().selected, [a])
  assert.deepEqual(
    m().rows.map((r) => r.count),
    [401, 2]
  )
  pair('open')
  const snap = () =>
    db
      .prepare("SELECT revision,payload_json FROM app_kv_domains WHERE domain='core:versions'")
      .get()
  const graph = () => Object.values(JSON.parse(snap()?.payload_json ?? '{}'))
  const canonical = (rows) => {
    const v = rows.filter((v) => Array.isArray(v.sources))
    const name = (id) => v.find((v) => v.id === id)?.sources.join('|')
    return {
      versions: v
        .map((v) => [v.sources, v.label, v.preferredSource])
        .sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b))),
      families: rows
        .filter((f) => Array.isArray(f.versions))
        .map((f) => [f.versions.map(name), name(f.preferredVersion) || null])
    }
  }
  const choose = async (...wanted) => {
    for (let i = 0; i < 2; i++)
      if (m().selected.includes([a, b][i]) !== wanted.includes(i)) {
        await button('check-' + i)
        await ready((v) => v.selected.includes([a, b][i]) === wanted.includes(i), 'selection ' + i)
      }
  }
  const label = async (name) => {
    await button('label')
    key('end')
    for (const _ of m().label) {
      key('backspace')
    }
    type(name)
    await ready((v) => v.label === name, 'native version name')
  }
  const edit = async (i, scene) => {
    const rev = snap()?.revision ?? 0
    await button('op-' + i)
    await ready((v) => v.preview && !v.error, 'native preview ' + scene)
    assert.equal(snap()?.revision ?? 0, rev)
    if (scene === 'label') {
      pair('preview')
      await button('cancel-preview')
      await ready((v) => !v.preview, 'cancel preview')
      assert.equal(snap()?.revision ?? 0, rev)
      await button('op-' + i)
      await ready((v) => v.preview, 'fresh preview')
    }
    await button('confirm')
    await ready((v) => !v.preview && !v.error && v.notice.includes('已保存'), 'commit ' + scene)
    assert.equal(snap().revision, rev + 1)
    assert.deepEqual(canonical(graph()), canonical(oracle[scene].rows), scene)
  }
  await label('夜航首版')
  await edit(4, 'label')
  await choose(0, 1)
  await label('再版')
  await edit(1, 'family')
  await choose(1)
  await edit(6, 'prefer-version')
  await choose(0)
  await button('play')
  await ready((v) => v.notice.includes('已开始播放'), 'native preferred reissue playback')
  const q = state().queue.queue_id
  assert.deepEqual(
    db
      .prepare('SELECT track_id FROM queue_entries WHERE queue_id=? ORDER BY position')
      .all(q)
      .map((r) => r.track_id),
    oracle.preferredQueue
  )
  await button('detail-0')
  await ready(
    (v) => v.details.length === 50 && v.detail_total === 401,
    'native source detail first 50'
  )
  await button('detail-next')
  await ready(
    (v) => v.detail_page === 1 && v.details.some((t) => t.title === 'Take 050'),
    'native source detail second 50'
  )
  await button('detail-close')
  await ready((v) => !v.detail, 'close source tracks')
  await choose(0, 1)
  await edit(0, 'merge')
  await choose(1)
  await edit(5, 'prefer-source')
  await edit(7, 'clear')
  await edit(2, 'split')
  await button('back')
  await wait((s) => !s.versions, 'leave versions')
  await restartNative()
  captureOne(candidateWindow, 'gpui-versions-restarted', true)
  if (!state().menuOpen) await click('tb-menu')
  await settledControl('nav-child-albums', true)
  await click('nav-child-albums')
  if (state().menuOpen) await click('tb-menu')
  await settledControl('sl-open-album:' + album, false)
  await click('sl-open-album:' + album)
  await open()
  assert.deepEqual(canonical(graph()), canonical(oracle.split.rows))
  await choose(0, 1)
  await edit(3, 'reset')
  await button('scope')
  await button('scope-tracks')
  await ready((v) => v.scope === 'tracks' && v.selected.length === 0, 'track scope')
  assert(m().total >= 401)
  await button('next')
  await ready((v) => v.page === 1 && v.rows.length === 50, 'second track source page')
  const trackSourceTotal = m().total
  await button('check-0')
  const selected = m().rows[0].key
  await ready((v) => v.selected.includes(selected), 'select source from second page')
  await label('录音室')
  await button('op-4')
  await ready((v) => v.preview && !v.error, 'track preview before another editor')
  // Equivalent to an idempotent edit on another client: same graph, newer durable receipt.
  db.exec(
    "BEGIN IMMEDIATE; UPDATE app_kv_domains SET revision=revision+1 WHERE domain='core:versions'; UPDATE browse_revisions SET revision=revision+1 WHERE scope='catalog'; COMMIT;"
  )
  await button('confirm')
  await ready(
    (v) => v.stale && v.error.includes('重新预览') && v.label === '录音室',
    'rejected competing receipt'
  )
  assert.deepEqual(graph(), [])
  await button('refresh')
  await ready(
    (v) => !v.stale && !v.preview && v.selected.includes(selected),
    're-read retained selection and text'
  )
  await button('op-4')
  await ready((v) => v.preview && !v.error, 'explicit track re-preview')
  await button('confirm')
  await ready(
    (v) => !v.preview && !v.error && v.notice.includes('已保存'),
    'track rename after re-preview'
  )
  assert.deepEqual(graph()[0].sources, [selected])
  await button('back')
  await wait((s) => !s.versions, 'back to album')
  await act('album-rating-details')
  await act('album-rating-detail-manage-versions')
  await ready(
    (v) => v.scope === 'albums' && !v.query && !v.selected.length,
    'independent nested manager from release metadata'
  )
  pair('nested')
  await button('back')
  await wait(
    (s) => !s.versions && s.dialog === '编辑专辑信息',
    'return to original metadata dialog'
  )
  writeFileSync(
    join(output, 'versions-result.json'),
    JSON.stringify(
      {
        albums: oracle.originalSources,
        operations: 8,
        confirmedQueue: oracle.preferredQueue,
        restarted: true,
        trackSourceTotal,
        stalePreviewRejected: true,
        nestedReleaseReturn: true
      },
      null,
      2
    )
  )
}
