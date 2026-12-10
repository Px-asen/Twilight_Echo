'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
module.exports = async function ({
  ui,
  session,
  call,
  click,
  key,
  until,
  command,
  db,
  win,
  pid,
  output,
  sleep
}) {
  const m = () => ui()?.streaming
  const settled = () => m()?.searchLoading === false && m().searchStatus.busy === false
  const selectedEntry = db.prepare(`SELECT e.track_id AS trackId,e.position AS position,
    q.total_count AS total,(SELECT count(*) FROM queue_entries e2 WHERE e2.queue_id=q.id) AS actualTotal
    FROM queues q JOIN queue_entries e ON e.queue_id=q.id AND e.entry_id=q.selected_entry WHERE q.id=?`)
  const localId = (row) => {
    const [prefix, key, id] = JSON.parse(row.id)
    assert.equal(prefix, 'search-row')
    const [source, filePath] = JSON.parse(key)
    assert.equal(source, 'local')
    assert(
      db
        .prepare('SELECT 1 FROM tracks WHERE id=? AND portable_path=? COLLATE NOCASE')
        .get(id, filePath)
    )
    return id
  }
  const playingEntry = () => session()?.queueId && selectedEntry.get(session().queueId)
  async function rowPointer(index, right = false) {
    const id = `search-result-${index}-hit`
    let rect = await until(() => ui()?.elements?.[id]?.[0], 'search row ' + index)
    for (let i = 0; i < 24; i++) {
      const y = (rect[1] + 12) * win.dpi / 96
      if (y >= 42 * win.dpi / 96 && y < win.height - 110 * win.dpi / 96) break
      call(['--scroll', win.hwnd, pid, Math.round(win.width * 0.65), Math.round(win.height * 0.55), y > win.height / 2 ? -480 : 480])
      await sleep(180)
      const next = ui()?.elements?.[id]?.[0]
      assert(next && Math.abs(next[1] - rect[1]) >= 1, 'could not reveal ' + id)
      rect = next
    }
    call([right ? '--client-right-click' : '--client-click', win.hwnd, pid,
      Math.round((rect[0] + rect[2] - 18) * win.dpi / 96),
      Math.round((rect[1] + 12) * win.dpi / 96)])
    await sleep(160)
  }
  async function playRow(index) {
    if (m().searchStatus.doubleClickToPlay) {
      await rowPointer(index)
      key('enter')
    } else await rowPointer(index)
  }
  await command('>搜索', 'page:search')
  await until(() => ui()?.page === 'search' && m()?.searchStatus.native && settled(), 'search page')
  async function query(value, wait = true) {
    await click('streaming-unified-search')
    key('end')
    for (const _ of m().searchQuery) key('backspace')
    call(['--text', win.hwnd, pid, value])
    if (wait) await until(() => m()?.searchQuery === value && settled(), 'page query ' + value)
  }
  async function source(id) {
    await click('search-source-trigger')
    await until(() => m()?.searchStatus.sourceOpen, 'sources open')
    const index = m().searchStatus.sources.findIndex(([key]) => key === id)
    assert(index >= 0, id)
    await click('search-source-opt-' + index)
    await until(() => m()?.searchSourceFilter === id && settled(), 'source ' + id)
  }
  await query('Online')
  assert.equal(m().searchTracks.length, 30)
  assert.equal(m().searchTotal, 45)
  assert(m().searchStatus.warnings.some((s) => s.includes('测试故障音源')))
  await click('search-next')
  await until(() => m()?.searchStatus.offset === 30 && settled(), 'search second page')
  assert.equal(m().searchTracks.length, 15)
  await click('search-previous')
  await until(() => m()?.searchStatus.offset === 0 && settled(), 'search first page')
  if (process.env.TWILIGHT_GPUI_COLLECTIONS === '1') {
    await source('palette-lists')
    assert.equal(m().searchKind, 'playlists')
    assert.deepEqual(m().searchStatus.availableKinds, ['playlists'])
    assert.equal(m().searchTotal, 45)
    await click('native-search-kind-Songs')
    assert.equal(m().searchKind, 'playlists')
    await source('local')
    await click('native-search-kind-Songs')
    await until(() => settled() && m().searchKind === 'songs', 'return to local songs')
  } else {
    await source('local')
  }

  assert.equal(m().searchTotal, 0)
  await query('Needle')
  assert.equal(m().searchTotal, 45)
  assert.equal(m().searchTracks.length, 30)
  await click('search-next')
  await until(() => settled() && m().searchStatus.offset === 30, 'local result page two')
  const expectedLocalId = localId(m().searchTracks[0])
  await playRow(0)
  await until(
    () =>
      settled() &&
      session()?.transport === 'Playing' &&
      playingEntry()?.trackId === expectedLocalId,
    'local result playback'
  )
  assert.deepEqual(
    { ...playingEntry() },
    { trackId: expectedLocalId, position: 30, total: 45, actualTotal: 45 }
  )
  await source('palette-online')
  assert.equal(m().searchTotal, 0)
  await query('Online')
  assert.equal(m().searchTracks.length, 30)
  await source('palette-broken')
  assert(m().searchError.includes('intentional fixture failure'))
  await click('search-retry')
  await until(() => settled() && m()?.searchError, 'failed provider retry')
  await source('palette-online')
  // Superseded slow provider results cannot replace the newer query.
  await query('late', false)
  await until(() => m()?.searchQuery === 'late' && m()?.searchLoading, 'slow request')
  await sleep(330)
  await query('Online')
  await sleep(500)
  assert.equal(m().searchQuery, 'Online')
  assert.equal(m().searchTracks.length, 30)
  const current = () =>
    db.prepare('SELECT selected_entry,revision FROM queues WHERE id=?').get(session().queueId)
  const queue = session().queueId,
    selected = current().selected_entry
  const before = db.prepare('SELECT count(*) n FROM queue_entries WHERE queue_id=?').get(queue).n
  const beforeOrder = db.prepare('SELECT entry_id FROM queue_entries WHERE queue_id=? ORDER BY position').all(queue).map(r => r.entry_id)
  const selectedPosition = beforeOrder.indexOf(selected)
  assert(selectedPosition >= 0)
  await rowPointer(0, true)
  await until(() => m()?.searchStatus.contextMenuRow === 0, 'search row context menu')
  await click('search-row-menu-0-item-next')
  await until(() => settled() && m()?.searchStatus.notice === '将在下一首播放', 'search play next')
  assert.equal(session().queueId, queue)
  assert.equal(current().selected_entry, selected)
  assert.equal(
    db.prepare('SELECT count(*) n FROM queue_entries WHERE queue_id=?').get(queue).n,
    before + 1
  )
  const afterOrder = db.prepare('SELECT entry_id,track_id FROM queue_entries WHERE queue_id=? ORDER BY position').all(queue)
  assert.equal(afterOrder[selectedPosition + 1].track_id, 'palette-online:0')
  assert.deepEqual(afterOrder.filter((_, i) => i !== selectedPosition + 1).map(r => r.entry_id), beforeOrder)
  db.exec(
    "CREATE TRIGGER fail_search_favorite BEFORE INSERT ON playlist_items BEGIN SELECT RAISE(ABORT,'search favorite injected failure'); END;"
  )
  await click('search-favorite-0')
  await until(() => settled() && m()?.searchStatus.actionError, 'favorite write error')
  assert(m().searchStatus.actionError.includes('search favorite injected failure'))
  assert.equal(m().searchTracks[0].liked, false)
  db.exec('DROP TRIGGER fail_search_favorite')
  await click('search-favorite-0')
  await until(() => settled() && m()?.searchTracks[0]?.liked, 'favorite retry persisted')
  const favoriteEntry = db.prepare(
    "SELECT 1 FROM playlist_items i JOIN playlists p ON p.id=i.playlist_id WHERE p.is_favorites_backing=1 AND i.track_id='palette-online:0'"
  )
  assert(favoriteEntry.get())
  // The metadata-independent row is the real keyboard selection target.
  for (let i = 0; i < 160 && !ui()?.elements?.['search-row-focused-0']; i++) { key('tab'); await sleep(80) }
  assert(ui()?.elements?.['search-row-focused-0'], 'Tab reached first real row')
  key('space')
  await until(() => m().selectedTrackIds.includes(m().searchTracks[0].id), 'Space selected first row')
  await click('search-batch-favorite')
  await until(
    () => settled() && m().searchTracks[0]?.liked === false && !favoriteEntry.get(),
    'batch remove existing favorite'
  )
  await click('search-favorite-0')
  await until(
    () => settled() && m().searchTracks[0]?.liked === true && favoriteEntry.get(),
    'single favorite restored for restart'
  )
  if (m().selectedTrackIds.length) await click('search-clear-selection')
  await playRow(0)
  await until(
    () =>
      settled() &&
      session()?.transport === 'Playing' &&
      db.prepare('SELECT track_id FROM queue_entries WHERE queue_id=?').get(session().queueId)
        ?.track_id === 'palette-online:0',
    'page native playback'
  )
  let capture
  let collections
  if (process.env.TWILIGHT_GPUI_COLLECTIONS === '1') {
    async function kind(name) {
      await click('native-search-kind-' + name)
      await until(() => m()?.searchKind === name.toLowerCase() && settled(), 'kind ' + name)
    }
    await kind('Albums')
    assert.equal(m().searchTotal, 45)
    assert.equal(m().searchStatus.collections.length, 30)
    await click('search-next')
    await until(() => m()?.searchStatus.offset === 30 && settled(), 'collection next')
    assert.equal(m().searchStatus.collections.length, 15)
    await click('search-previous')
    await until(() => m()?.searchStatus.offset === 0 && settled(), 'collection previous')
    await click('search-collection-3')
    await until(() => settled() && m()?.searchError, 'album error')
    assert(m().searchError.includes('intentional album failure'))
    await click('tb-back')
    await until(() => settled() && !m()?.searchStatus.detail, 'back from failed album')
    await click('search-collection-0')
    await until(
      () => settled() && m()?.searchStatus.detail && m()?.searchTracks.length === 30,
      'album detail'
    )
    assert.equal(m().searchTotal, 65)
    if (process.env.TWILIGHT_GPUI_CAPTURE === '1') {
      const shot = JSON.parse(
        call([win.hwnd, pid, win.width, win.height, path.join(output, 'provider-album-detail.png')])
      )
      fs.writeFileSync(
        path.join(output, 'provider-album-detail.capture.json'),
        JSON.stringify(shot, null, 2)
      )
    }
    await click('search-next')
    await until(() => settled() && m()?.searchStatus.offset === 30, 'album page two')
    await click('search-next')
    await until(() => settled() && m()?.searchStatus.offset === 60, 'album last page')
    assert.equal(m().searchTracks.length, 5)
    await playRow(0)
    await until(
      () =>
        settled() &&
        session()?.transport === 'Playing' &&
        db.prepare('SELECT track_id FROM queue_entries WHERE queue_id=?').get(session().queueId)
          ?.track_id === 'palette-online:60',
      'album detail playback'
    )
    await click('tb-back')
    await until(
      () => settled() && !m()?.searchStatus.detail && m().searchQuery === 'Online',
      'title-bar return to album results'
    )
    await kind('Artists')
    await click('search-collection-0')
    await until(() => settled() && m()?.searchStatus.detail, 'artist detail')
    assert.equal(m().searchTotal, 35)
    await click('tb-back')
    await until(() => settled() && !m()?.searchStatus.detail, 'artist back')
    await kind('Playlists')
    await click('search-collection-0')
    await until(() => settled() && m()?.searchStatus.detail, 'playlist detail')
    assert.equal(m().searchTracks.length, 7)
    assert(m().searchStatus.totalUnknown)
    await click('search-next')
    await until(() => settled() && m()?.searchStatus.offset === 50, 'playlist cursor')
    assert.equal(m().searchTracks.length, 2)
    assert.equal(m().searchStatus.displayOffset, 7)
    assert.equal(m().searchHasMore, false)
    await click('search-previous')
    await until(() => settled() && m()?.searchStatus.offset === 0, 'previous provider cursor')
    assert.equal(m().searchTracks.length, 7)
    assert.equal(m().searchStatus.displayOffset, 0)
    await click('tb-back')
    await until(() => settled() && !m()?.searchStatus.detail, 'playlist back')
    await kind('Albums')
    await source('local')
    await query('Needle')
    assert.equal(m().searchTotal, 1)
    await click('search-collection-0')
    await until(
      () =>
        ui()?.page === 'albums' &&
        ui().detailSection === 'albumDetail' &&
        ui().searchLibraryDetail?.count === 45,
      'authoritative local album route'
    )
    // Scroll the real virtual list to the 31st member, not page 2 of the search result list.
    async function revealMember(target) {
      for (let n = 0; n < 35; n++) {
        const snapshot = ui(),
          height = snapshot.height
        const visible = Object.entries(snapshot.elements)
          .filter(([id]) => /^sl-row-\d+$/.test(id))
          .flatMap(([id, rects]) =>
            rects.map((r) => ({ i: Number(id.slice(7)), x: r[0] + r[2] / 2, y: r[1] + r[3] / 2 }))
          )
          .filter((p) => p.y > 90 && p.y < height - 125)
          .sort((a, b) => a.i - b.i)
        if (visible.some((p) => p.i === target)) return
        if (visible.length === 0) {
          await sleep(120)
          continue
        }
        const mid = visible[Math.floor(visible.length / 2)]
        call([
          '--scroll',
          win.hwnd,
          pid,
          Math.round((mid.x * win.dpi) / 96),
          Math.round((mid.y * win.dpi) / 96),
          mid.i < target ? -360 : 360
        ])
        await sleep(160)
      }
      throw Error('Cannot reveal local album member ' + target)
    }
    await revealMember(30)
    await click('sl-row-30')
    await until(
      () =>
        session()?.transport === 'Playing' &&
        playingEntry()?.trackId === 'palette-030' &&
        playingEntry().total === 45,
      'local album member playback'
    )
    assert.deepEqual(
      { ...playingEntry() },
      { trackId: 'palette-030', position: 30, total: 45, actualTotal: 45 }
    )
    collections = {
      albumPages: [30, 30, 5],
      providerSearchPages: [30, 15],
      artistDetail: true,
      playlistCursor: [0, 50, 0],
      playlistDisplayOffset: [0, 7, 0],
      localAlbumQueue: { count: 45, selected: 31 },
      unknownTotal: true,
      failureBack: true,
      providerPlayback: true,
      localAlbumPlayback: true
    }
    await click('tb-back')
    await until(
      () =>
        ui()?.page === 'search' &&
        settled() &&
        m().searchSourceFilter === 'local' &&
        m().searchKind === 'albums' &&
        m().searchQuery === 'Needle' &&
        m().searchStatus.offset === 0 &&
        m().searchStatus.collections.length === 1,
      'restored local album results'
    )
    await kind('Artists')
    assert.equal(m().searchTotal, 1)
    await click('search-collection-0')
    await until(
      () =>
        ui()?.page === 'artists' &&
        ui().detailSection === 'artistDetail' &&
        ui().searchLibraryDetail?.count === 45,
      'authoritative local artist route'
    )
    await click('tb-back')
    await until(
      () =>
        ui()?.page === 'search' &&
        settled() &&
        m().searchSourceFilter === 'local' &&
        m().searchKind === 'artists' &&
        m().searchQuery === 'Needle' &&
        m().searchStatus.offset === 0 &&
        m().searchStatus.collections.length === 1,
      'restored local artist results'
    )
    collections.localArtistRoute = true
    await kind('Albums')
    await source('palette-online')
    await query('Online')
  }
  if (process.env.TWILIGHT_GPUI_CAPTURE === '1') {
    capture = JSON.parse(
      call([win.hwnd, pid, win.width, win.height, path.join(output, 'search-page.png')])
    )
    fs.writeFileSync(
      path.join(output, 'search-page.capture.json'),
      JSON.stringify(capture, null, 2)
    )
  }
  return {
    pages: [30, 15],
    localSongQueue: { count: 45, selected: 31 },
    sources: true,
    failureRetry: true,
    supersededRequest: true,
    playNextPreservesCurrentAndOrder: true,
    favoriteRollbackRetry: true,
    batchUnfavoriteAndRestore: true,
    providerPlayback: true,
    collections,
    capture
  }
}
