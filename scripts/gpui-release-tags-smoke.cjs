const { writeFileSync } = require('node:fs')
const { join } = require('node:path')

module.exports = async function (c) {
  const { rclick, rr, reference, output, captureOne, referenceWindow, candidateWindow } = c
  const panel = '.album-detail-page .music-tags.is-compact'
  const btn = panel + ' .compact-tag-btn'
  await rr(
    '!!document.querySelector(' + JSON.stringify(btn) + ')',
    'reference concrete-release tag entry'
  )
  const record = async (name) => {
    await new Promise((r) => setTimeout(r, 250))
    captureOne(referenceWindow, 'electron-tags-' + name)
    writeFileSync(
      join(output, 'reference-tags-' + name + '.json'),
      JSON.stringify(
        await reference(
          '(()=>{const e=document.querySelector(' +
            JSON.stringify(panel) +
            ");return {text:e.innerText,nodes:[e,...e.querySelectorAll('h4,h5,.tag-manager,button,input,li,.tags-workspace-grid')].map(el=>({tag:el.tagName,text:el.textContent.trim(),class:el.className,rect:el.getBoundingClientRect().toJSON()}))}})()"
        ),
        null,
        2
      )
    )
  }
  await record('closed')
  await rclick(btn)
  await rr(
    '!!document.querySelector(' +
      JSON.stringify(panel + ' .name-editor input:not(:disabled)') +
      ')',
    'reference tag manager ready'
  )
  await record('open')
  if (process.env.TWILIGHT_GPUI_TAG_REFERENCE_ONLY === '1') {
    captureOne(candidateWindow, 'gpui-before-tags')
    return
  }
  const assert = require('node:assert/strict')
  const { click, type, key, state, wait, rset, db, refDb, settledControl, native } = c
  const root = 'album-rating-tags-'
  const view = () => state().albumRating?.tags
  const ready = (test, label) =>
    wait((s) => {
      const v = s.albumRating?.tags
      return v && !v.loading && !v.blocked && test(v)
    }, label)
  const source = (sel) => panel + ' ' + sel
  const srcClick = (sel) => rclick(source(sel))
  const srcWait = (js, label) =>
    rr(
      '(()=>{const e=document.querySelector(' +
        JSON.stringify(panel) +
        '); return e && (' +
        js +
        ')})()',
      label
    )
  const act = async (id) => {
    const key = id.startsWith('!') ? id.slice(1) : root + id
    if(key.startsWith("album-rating-detail-"))return click(key)
    let last, began
    for (let n = 0; n < 55; n++) {
      const r = state().elements?.[key]?.find((r) => r[2] > 0 && r[3] > 0)
      if (!r) {
        await new Promise((r) => setTimeout(r, 100))
        continue
      }
      const encoded = JSON.stringify(r)
      if (encoded !== last) {
        last = encoded
        began = Date.now()
      }
      if (Date.now() - began < 360) {
        await new Promise((resolve) => setTimeout(resolve, 100))
        continue
      }
      const cy = r[1] + r[3] / 2
      if (cy >= 46 && cy < 697) {
        require('node:fs').appendFileSync(
          join(output, 'tag-native-clicks.jsonl'),
          JSON.stringify({ id, pid: candidateWindow.pid, r, generation: view()?.generation }) + '\n'
        )
        await click(key)
        return
      }
      const z = candidateWindow.dpi / 96
      native(
        '--scroll',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round(990 * z),
        Math.round(535 * z),
        cy >= 697 ? -240 : 240
      )
      await new Promise((r) => setTimeout(r, 120))
    }
    throw Error('tag control not reachable: ' + key)
  }
  const take = async (name) => {
    await record(name)
    captureOne(candidateWindow, 'gpui-tags-' + name)
    writeFileSync(join(output, 'native-tags-' + name + '.json'), JSON.stringify(view(), null, 2))
    require('./gpui-pixel-diff.cjs').compareFiles(
      join(output, 'electron-tags-' + name + '.png'),
      join(output, 'gpui-tags-' + name + '.png'),
      join(output, 'tag-' + name + '-comparison')
    )
  }
  const [rel, other] = JSON.parse(
    require('node:fs').readFileSync(join(output, 'rating-targets.json'), 'utf8')
  )
  await ready((v) => v.entity_id === rel.id, 'native tag anchor')
  const album = state().searchLibraryDetail.id
  await act('toggle')
  await ready((v) => v.snapshot.list?.total === 0, 'empty native tag manager')
  await take('manager')
  const name = '夜航'
  await rset(source('.name-editor input'), name)
  await srcClick('.name-editor button[type=submit]')
  await srcWait("e.querySelector('.tag-name')?.textContent.includes('夜航')", 'source named tag')
  await act('create-input')
  type(name)
  await ready((v) => v.create_name === name, 'native name draft')
  await act('create')
  await ready(
    (v) => v.snapshot.list?.items[0]?.name === name && v.snapshot.assigned.total === 0,
    'create only, no automatic membership'
  )
  await srcClick('button[aria-label="将当前条目加入 夜航"]')
  await srcWait("!!e.querySelector('.tag-chip-main')", 'source release assigned')
  await act('assign-0')
  await ready((v) => v.snapshot.assigned.items[0]?.name === name, 'native release assigned')
  const nameId = view().snapshot.assigned.items[0].id
  const nativeKeys = () =>
    db
      .prepare('SELECT target_key FROM personal_tag_assignments WHERE tag_id=? ORDER BY target_key')
      .all(nameId)
      .map((row) => JSON.parse(row.target_key))
  const sourceKeys = () =>
    refDb
      .prepare(
        "SELECT m.entity_id FROM personal_tag_members m JOIN personal_tags t ON t.id=m.tag_id WHERE t.name IN ('夜航','夜曲') ORDER BY m.entity_id"
      )
      .all()
      .map((r) => r.entity_id)
  assert.deepEqual(nativeKeys(), [['entity', 'release', rel.id]])
  assert.deepEqual(sourceKeys(), [rel.id])
  assert.notEqual(rel.id, other.id)
  await take('assigned')
  await rclick('.album-sources-trigger')
  await act('!album-rating-details')
  const dialog = '.album-metadata-dialog[open] .music-tags:not(.is-compact)'
  await rr(
    '!!document.querySelector(' + JSON.stringify(dialog + ' .tag-chip-main') + ')',
    'reference full tag panel'
  )
  await wait(
    (s) => s.albumRating?.detail_tags?.snapshot?.assigned.items[0]?.id === nameId,
    'independent native full panel'
  )
  assert.equal(state().albumRating.detail_tags.opened, false)
  assert.equal(state().albumRating.tags.opened, true)
  await rclick(dialog + ' .tags-header .soft-btn')
  await act('!album-rating-detail-tags-toggle')
  await wait(
    (s) => s.albumRating?.detail_tags?.opened && !s.albumRating.detail_tags.loading,
    'full manager usable'
  )
  captureOne(candidateWindow, 'gpui-tags-full-dialog')
  captureOne(referenceWindow, 'electron-tags-full-dialog')
  await rclick('.album-metadata-close')
  await click('album-rating-detail-close')
  await ready((v) => v.opened && v.snapshot.assigned.total === 1, 'return to compact editor')

  await srcClick('.tag-chip-main')
  await act('chip-0')
  await srcWait(
    "e.querySelector('.recordings-heading')?.textContent.includes('401')",
    'source expands full release'
  )
  await ready(
    (v) => v.snapshot.selected?.recordings.total === 401 && v.snapshot.selected.members.total === 1,
    'native physical release expands'
  )
  await take('contents')
  // The compact controls can be off-screen in a 401-recording collection: use real scrolling.
  await act('start-1')
  await ready((v) => !v.playing && v.notice === '已开始播放标签集合', 'native collection playback')
  const qid = state().queue.queue_id
  assert.equal(db.prepare('SELECT count(*) n FROM queue_entries WHERE queue_id=?').get(qid).n, 401)
  await click('pb-play-pause')
  await srcClick('.recording-list li:nth-child(2) button')
  await rr(
    "!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')",
    'source tag collection playback'
  )
  await rclick('.player-bar .btn-play[aria-label=暂停]')
  const qref = refDb
    .prepare('SELECT id FROM queues WHERE total_count=401 ORDER BY created_at DESC LIMIT 1')
    .get().id
  const tracks = (database, id) =>
    database
      .prepare('SELECT track_id FROM queue_entries WHERE queue_id=? ORDER BY position')
      .all(id)
      .map((r) => r.track_id)
  const played = tracks(db, qid)
  assert.deepEqual(played, tracks(refDb, qref))
  const selected = (database, id) =>
    database
      .prepare(
        'SELECT e.position FROM queues q JOIN queue_entries e ON e.queue_id=q.id AND e.entry_id=q.selected_entry WHERE q.id=?'
      )
      .get(id).position
  assert.equal(selected(db, qid), 1)
  assert.equal(selected(refDb, qref), 1)
  await c.restartNative()
  captureOne(candidateWindow, 'gpui-after-tag-restart', true)
  if (!state().menuOpen) await click('tb-menu')
  await settledControl('nav-child-albums', true)
  await click('nav-child-albums')
  if (state().menuOpen) await click('tb-menu')
  await settledControl('sl-open-album:' + album, false)
  await click('sl-open-album:' + album)
  await ready(
    (v) => v.entity_id === rel.id && v.snapshot.assigned.items[0]?.id === nameId,
    'native tag after restart'
  )
  await act('toggle')
  await ready((v) => v.opened, 'reopened manager')
  await act('rename-0')
  // Other editor commits a real rename after this draft opens.
  db.prepare(
    "UPDATE personal_tags SET display_name='另一个窗口',normalized_name='另一个窗口' WHERE id=?"
  ).run(nameId)
  await act('rename-input')
  key('end')
  key('backspace')
  key('backspace')
  type('夜曲')
  await ready((v) => v.rename_name === '夜曲', 'rename draft')
  await act('save-name')
  await wait(
    (s) => s.albumRating?.tags?.blocked && s.albumRating.tags.retained?.Rename?.name === '夜曲',
    'stale edit retained'
  )
  assert.equal(
    db.prepare('SELECT display_name FROM personal_tags WHERE id=?').get(nameId).display_name,
    '另一个窗口'
  )
  captureOne(candidateWindow, 'gpui-tags-stale')
  await act('refresh')
  await ready(
    (v) => v.retained?.Rename?.name === '夜曲' && v.snapshot.retained?.name === '另一个窗口',
    'explicit fresh receipt'
  )
  await act('retry')
  await ready((v) => v.snapshot.assigned.items[0]?.name === '夜曲' && !v.retained, 'retry saved')
  await srcClick('button[aria-label="重命名 夜航"]')
  await rset(source('.tag-list .name-editor input'), '夜曲')
  await srcClick('.tag-list .name-editor button[type=submit]')
  await srcWait("e.querySelector('.tag-chip-main')?.textContent.includes('夜曲')", 'source rename')
  await act('unassign-0')
  await ready((v) => v.snapshot.assigned.total === 0, 'native unassign')
  await srcClick('.tag-chip-remove')
  await srcWait("!e.querySelector('.tag-chip-main')", 'source unassign')
  assert.deepEqual(nativeKeys(), [])
  assert.deepEqual(sourceKeys(), [])
  await act('delete-0')
  await act('delete-cancel')
  await ready((v) => !v.delete && v.snapshot.list?.total === 1, 'cancel leaves tag')
  await act('delete-0')
  await act('delete-confirm')
  await ready((v) => v.snapshot.list?.total === 0, 'native tag deleted')
  await srcClick('button[aria-label="删除标签 夜曲"]')
  await srcClick('.delete-confirmation .danger-btn')
  await srcWait("!e.querySelector('.tag-list li')", 'reference tag deleted')
  await take('deleted')
  const remainingTags = view().snapshot.list.total
  // An indexer reclassifies every track in the visible album. The old physical
  // entity still exists: checking that entity alone would authorize a wrong edit.
  db.exec('BEGIN IMMEDIATE')
  try {
    assert.equal(
      db
        .prepare("UPDATE catalog_sources SET release_id=? WHERE release_id=? AND provider='local'")
        .run(other.id, rel.id).changes,
      401
    )
    db.prepare("UPDATE browse_revisions SET revision=revision+1 WHERE scope='catalog'").run()
    db.exec('COMMIT')
  } catch (error) {
    db.exec('ROLLBACK')
    throw error
  }
  await wait(
    (s) =>
      s.albumRating?.tags?.blocked &&
      s.albumRating.tags.entity_id === rel.id &&
      s.albumRating.tags.error.includes('专辑收录的具体发行已变化'),
    'stale physical release refused a fresh receipt'
  )
  captureOne(candidateWindow, 'gpui-tags-album-changed')
  await act('refresh')
  await ready(
    (v) => v.entity_id === other.id && v.snapshot.assigned.total === 0,
    'fresh album rebind to the surviving release'
  )
  writeFileSync(
    join(output, 'tag-result.json'),
    JSON.stringify(
      {
        release: rel.id,
        homonym: other.id,
        queueCount: played.length,
        orderedTrackIds: played,
        selectedIndex: 1,
        created: nameId,
        restarted: true,
        staleDraft: '夜曲',
        remainingTags,
        reboundAfterCatalogChange: view().entity_id
      },
      null,
      2
    )
  )
}
