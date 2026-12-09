// Compare real Electron and GPUI album actions against sibling copies of one frozen library.
'use strict'
const assert = require('node:assert/strict')
const { writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { DatabaseSync } = require('node:sqlite')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
module.exports = async function ({
  click: rawClick,
  cdp,
  native,
  reference,
  until,
  candidateWindow,
  referenceWindow,
  readCandidateState,
  captureOne,
  output,
  restartNative
}) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
  const state = () => readCandidateState() || {}
  const modalClick=require('./gpui-release-modal-click.cjs')({state,click:rawClick,native,candidateWindow})
  const click=id=>id.startsWith('album-rating-detail-') && id!=='album-rating-detail-close' ? modalClick(id) : rawClick(id)
  const rclick = (selector) =>
    reference(`document.querySelector(${JSON.stringify(selector)}).click()`)
  const rset = (selector, value, event = 'input') =>
    reference(
      `(()=>{const i=document.querySelector(${JSON.stringify(selector)});i.value=${JSON.stringify(value)};i.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`
    )
  const key = (k) => native('--key', candidateWindow.hwnd, candidateWindow.pid, k)
  const type = (v) => native('--text', candidateWindow.hwnd, candidateWindow.pid, v)
  const rr = (expr, label) => until(() => reference(expr), label)
  const wait = (check, label) => until(() => {
    const snapshot = readCandidateState()
    return snapshot?.pid === candidateWindow.pid && check(snapshot)
  }, label)
  async function settledControl(id, menuOpen) {
    let previous, since
    await wait((s) => {
      const bounds = s.elements?.[id]?.[0]
      if (s.menuOpen !== menuOpen || !bounds || s.tool) return false
      const current = JSON.stringify(bounds)
      if (previous !== current) { previous = current; since = Date.now(); return false }
      return Date.now() - since >= 350
    }, 'stationary ' + id)
  }
  const album = (model) => model.page === 'albums' && model.detailSection === 'albumDetail'
  const db = new DatabaseSync(join(output, 'gpui-profile', 'data', 'twilight.sqlite'))
  const refDb = new DatabaseSync(join(output, 'electron-profile', 'music-library.sqlite'))
  db.exec('PRAGMA busy_timeout=5000')
  refDb.exec('PRAGMA busy_timeout=5000')
  const favorites = () =>
    db
      .prepare(
        'SELECT count(*) AS n FROM playlist_items i JOIN playlists p ON i.playlist_id=p.id AND p.is_favorites_backing=1'
      )
      .get().n
  const checkScope = (n) =>
    wait(
      (s) => album(s) && s.albumActions.scopeCount === n && s.libraryCount === n,
      'native album members ' + n
    )
  const waitRefCount = (n) =>
    rr(
      `Array.from(document.querySelectorAll('.album-detail-page *')).some(e=>!e.children.length && e.textContent.trim()===${JSON.stringify(n + ' 首')})`,
      'source count ' + n
    )
  // The last field must be reachable on a short screen even if it starts below
  // the player. Scroll the filter surface itself, not the album underneath it.
  async function revealField(id) {
    for (let attempt = 0; attempt < 8; attempt++) {
      const rect = state().elements['album-filter-viewport']?.[0]
      const child = state().elements[id]?.[0]
      assert(rect, 'measured filter viewport')
      const [x, y, w, h] = rect
      const cy = child
        ? child[1] + child[3] / 2
        : id === 'album-filter-reset'
          ? -Infinity
          : Infinity
      if (cy >= y + 3 && cy <= y + h - 3) return
      const scale = candidateWindow.dpi / 96
      native(
        '--scroll',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round((x + w / 2) * scale),
        Math.round((y + h / 2) * scale),
        cy > y + h - 3 ? -160 : 160
      )
      await sleep(160)
    }
    throw Error('Filter field unreachable: ' + id)
  }
  const phases = []
  async function pair(name) {
    await reference(
      'document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
    )
    await sleep(450)
    const source = captureOne(referenceWindow, 'electron-' + name, true),
      candidate = captureOne(candidateWindow, 'gpui-' + name, true)
    const metrics = compareFiles(
      join(output, 'electron-' + name + '.png'),
      join(output, 'gpui-' + name + '.png'),
      join(output, name + '-comparison')
    )
    assert.equal(source.width, candidate.width)
    assert.equal(source.height, candidate.height)
    phases.push({ name, source, candidate, metrics })
    writeFileSync(
      join(output, name + '-state.json'),
      JSON.stringify(
        { native: state(), source: await reference('document.body.innerText') },
        null,
        2
      )
    )
  }
  let rejected = false
  try {
    const checkPreferences = process.env.TWILIGHT_GPUI_VERIFY_RELEASE_PREFERENCE === '1'
    const ratings = checkPreferences || process.env.TWILIGHT_GPUI_VERIFY_ALBUM_RATING === '1'
      ? require('./gpui-album-rating-smoke.cjs')({ db, refDb, click, rclick, reference, rr, wait, pair, output })
      : null
    const preferences = checkPreferences
      ? require('./gpui-release-preference-smoke.cjs')({ db, refDb, click, rclick, reference, rr, wait, pair, output, native, candidateWindow })
      : null
    await rclick('.search-source-trigger')
    await rr(
      "Array.from(document.querySelectorAll('.search-source-option')).some(e=>e.textContent.includes('本地'))",
      'source local search choice'
    )
    await reference(
      "Array.from(document.querySelectorAll('.search-source-option')).find(e=>e.textContent.includes('本地')).dispatchEvent(new MouseEvent('mousedown',{bubbles:true}))"
    )
    await click('search-source-trigger')
    await wait((s) => s.streaming.searchStatus.sourceOpen, 'native source picker')
    const local = state().streaming.searchStatus.sources.findIndex(([id]) => id === 'local')
    assert(local >= 0)
    await click('search-source-opt-' + local)
    await reference(
      "Array.from(document.querySelectorAll('.search-tab-pill')).find(e=>e.textContent.trim()==='专辑').click()"
    )
    await click('native-search-kind-Albums')
    await rset('.streaming-search-input input', 'Night')
    await click('streaming-unified-search')
    type('Night')
    await rr(
      "Array.from(document.querySelectorAll('.album-search-card')).some(e=>e.textContent.includes('Echo Quartet'))",
      'source merged album'
    )
    await reference(
      "Array.from(document.querySelectorAll('.album-search-card')).find(e=>e.textContent.includes('Echo Quartet')).click()"
    )
    await wait(
      (s) => s.streaming?.searchStatus.collections.some((c) => c.subtitle === 'Echo Quartet'),
      'native merged album'
    )
    await click(
      'search-collection-' +
        state().streaming.searchStatus.collections.findIndex((c) => c.subtitle === 'Echo Quartet')
    )
    await checkScope(401)
    await rr(
      "document.querySelector('.album-detail-title')?.textContent.trim()==='Night Garden'",
      'source album detail'
    )
    if (process.env.TWILIGHT_GPUI_VERIFY_RELEASE_LAYERS === '1') {
      await rclick('.album-sources-trigger')
      await rr("!!document.querySelector('.album-metadata-dialog[open] .metadata-layers button:nth-child(2)')",'source project layer')
      await rclick('.album-metadata-dialog[open] .metadata-layers button:nth-child(2)')
      await rr("document.querySelector('.album-metadata-dialog[open] .metadata-layers button:nth-child(2)')?.getAttribute('aria-pressed')==='true'",'source project selected')
      await rawClick('album-rating-details')
      await wait(s=>s.releaseBrowser?.sources?.total===401,'native release layer')
      await click('album-rating-detail-layer-project')
      await wait(s=>s.releaseBrowser?.project_layer && !s.releaseBrowser.busy && s.releaseBrowser.scope_entity!==s.releaseBrowser.parent && s.releaseBrowser.sources?.total===401,'native project layer')
      const project=state().releaseBrowser.scope_entity
      await click('album-rating-detail-manage-versions')
      await wait(s=>s.versions?.scope==='albums' && !s.versions.query && !s.versions.selected.length,'independent version manager')
      await rawClick('versions-back')
      await wait(s=>!s.versions && s.releaseBrowser?.scope_entity===project,'return to inspected project')
      await click('album-rating-detail-layer-release')
      await wait(s=>!s.releaseBrowser?.busy && s.releaseBrowser?.scope_entity===s.releaseBrowser?.parent && !s.releaseBrowser.project_layer,'restore physical layer')
      await click('album-rating-detail-close')
      await wait(s=>!s.releaseBrowser,'dismiss restored inspector')
      writeFileSync(join(output,'release-layers.json'),JSON.stringify({project,nestedManagerReturnedToProject:true,physicalLayerRestored:true},null,2))
      return
    }
    if(process.env.TWILIGHT_GPUI_IDENTITY_REFERENCE_ONLY==='1'||process.env.TWILIGHT_GPUI_VERIFY_IDENTITY==='1'){
      if(process.env.TWILIGHT_GPUI_TASK_ARCHIVE)return await require('./gpui-task-archive.cjs').run({wait,state,click:rawClick,native,candidateWindow,captureOne,db,output,reference,rr,until,rclick,refDb,referenceWindow})
      if(process.env.TWILIGHT_GPUI_VERIFY_METADATA_SETTINGS==='only')return await require('./gpui-metadata-settings-parity.cjs')({wait,state,click:rawClick,candidateWindow,captureOne,output,reference,rr,rclick,referenceWindow,scrollTo:require('./gpui-metadata-scroll.cjs')({state,native,candidateWindow})})
      if(process.env.TWILIGHT_GPUI_VERIFY_METADATA_UPDATE==='1')return await require('./gpui-metadata-update-parity.cjs')({wait,state,click:rawClick,native,candidateWindow,captureOne,db,output,reference,rr,until,rclick,refDb,referenceWindow})
      if(process.env.TWILIGHT_GPUI_IDENTITY_POLICY_REFERENCE==='1'){
        await require('./gpui-identity-policy-reference.cjs')({reference,rr,until,rclick,refDb,captureOne,referenceWindow,output})
        if(process.env.TWILIGHT_GPUI_VERIFY_IDENTITY==='1')await require('./gpui-identity-policy-native.cjs')({wait,state,click:rawClick,native,candidateWindow,captureOne,db,output,rr,reference,rclick,referenceWindow})
        return
      }
      if(process.env.TWILIGHT_GPUI_IDENTITY_PAGES==='1')return await require('./gpui-identity-pages.cjs').run({wait,state,click:rawClick,native,candidateWindow,captureOne,db,output,reference,rr,until,rset,rclick,refDb,referenceWindow})
      await require('./gpui-album-identity-reference.cjs')({reference,rr,until,rclick,refDb,captureOne,referenceWindow,output})
      if(process.env.TWILIGHT_GPUI_VERIFY_IDENTITY==='1')await require('./gpui-album-identity-native.cjs')({wait,state,click:rawClick,native,candidateWindow,captureOne,db,output,restartNative,settledControl})
      return
    }
    if(process.env.TWILIGHT_GPUI_ARTWORK_REFERENCE_ONLY==='1' || process.env.TWILIGHT_GPUI_VERIFY_ARTWORK==='1'){
      await require('./gpui-album-artwork-reference.cjs')({cdp,rclick,rr,reference,referenceWindow,captureOne,refDb,output})
      if(process.env.TWILIGHT_GPUI_VERIFY_ARTWORK==='1')
        await require('./gpui-album-artwork-native.cjs')({click:rawClick,wait,state,native,candidateWindow,captureOne,db,output,restartNative,settledControl})
      return
    }
    if(process.env.TWILIGHT_GPUI_VERIFY_INTRO_GROUPS==='1')return await require('./gpui-album-intro-groups.cjs')({rclick,rr,rset,reference,wait,state,click:rawClick,key,type,native,candidateWindow,referenceWindow,captureOne,db,refDb,output})
    if (process.env.TWILIGHT_GPUI_INTRO_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1') {
      const oracle=await require('./gpui-album-intro-reference.cjs')({reference,rclick,rr,rset,captureOne,referenceWindow,output,refDb})
      if(process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1')
        await require('./gpui-album-intro-native.cjs')({oracle,click:rawClick,key,type,native,candidateWindow,state,wait,captureOne,db,output,restartNative,settledControl})
      return
    }
    if (process.env.TWILIGHT_GPUI_RELEASE_BROWSE_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1') {
      const oracle = await require('./gpui-release-browse-reference.cjs')({reference,rclick,rr,rset,captureOne,referenceWindow,output,refDb})
      if (process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1')
        await require('./gpui-release-browse-native.cjs')({oracle,wait,state,click:rawClick,key,native,candidateWindow,captureOne,db,output})
      return
    }
    if (process.env.TWILIGHT_GPUI_VERSIONS_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_VERSIONS === '1') {
      const oracle=await require('./gpui-versions-reference.cjs')({ reference, rclick, rr, rset, until, output, captureOne, referenceWindow, refDb })
      if(process.env.TWILIGHT_GPUI_VERIFY_VERSIONS === '1'){
        await require('./gpui-versions-native.cjs')({oracle,click,type,key,wait,state,until,native,settledControl,output,captureOne,candidateWindow,db,restartNative})
      }
      return
    }
    if (process.env.TWILIGHT_GPUI_VERIFY_RELEASE_TAGS === '1') {
      return await require('./gpui-release-tags-smoke.cjs')({click,key,type,native,settledControl,reference,rclick,rset,rr,wait,state,captureOne,candidateWindow,referenceWindow,output,db,refDb,restartNative})
    }
    const query = 'input[placeholder="搜索本专辑歌曲"]',
      favorite = '.album-favorite-btn',
      playlist = '.album-playlist-btn'
    if (ratings) await ratings.setOnOpen()
    if (preferences) await preferences.favoriteAndBan()
    await rset(query, 'Take 000')
    await click('sl-search')
    type('Take 000')
    await checkScope(1)
    await waitRefCount(1)
    await rclick(favorite)
    await click('sl-album-favorite')
    await wait((s) => !s.albumActions.pending && favorites() === 1, 'native one initially liked')
    await rr(
      "document.querySelector('.album-favorite-btn').getAttribute('aria-pressed')==='true'",
      'source initially liked'
    )
    await rset(query, '')
    await click('sl-search')
    key('end')
    for (const _ of 'Take 000') key('backspace')
    await checkScope(401)
    const trigger = '.library-filter-trigger',
      rate = 'input[aria-label*="采样率"]'
    await rclick(trigger)
    await click('sl-album-filter')
    await rr("!!document.querySelector('.library-filter-panel')", 'source filter panel')
    await wait((s) => s.elements['album-filter-rate']?.length, 'native filter panel')
    await pair('album-filter-open')
    await rset(rate, '96000', 'change')
    await revealField('album-filter-rate')
    await click('album-filter-rate')
    type('96000')
    key('enter')
    await checkScope(31)
    await waitRefCount(31)
    await rclick(trigger)
    if (state().elements['album-filter-rate']?.length) await click('sl-album-filter')
    await wait(
      (s) => s.albumActions.all === false && !s.albumActions.pending,
      'partial native favorites'
    )
    await rr(
      "document.querySelector('.album-favorite-btn').getAttribute('aria-pressed')==='false'",
      'partial source favorites'
    )
    assert.equal(favorites(), 1)
    if (ratings) await ratings.confirmFavoriteRefresh()
    await pair('album-partially-liked')
    await rclick(favorite)
    await click('sl-album-favorite')
    await wait(
      (s) => s.albumActions.all === true && favorites() === 31,
      'native filtered favorites'
    )
    await rr(
      "document.querySelector('.album-favorite-btn').getAttribute('aria-pressed')==='true'",
      'source filtered favorites'
    )
    await rclick(playlist)
    await click('sl-album-create-playlist')
    await rr("!!document.querySelector('.create-playlist-dialog input')", 'source naming dialog')
    await wait((s) => s.dialog === '创建歌单', 'native naming dialog')
    const name = 'Night selection'
    await rset('.create-playlist-dialog input', name)
    await click('dlg-text-input')
    type(name)
    await pair('album-name-playlist')
    // Invalidate the exact frozen album view in each disposable database after opening the
    // naming dialog. Both UIs must keep the draft, not silently rebind the old selection.
    const originalRevision = refDb
      .prepare("SELECT value FROM meta WHERE key='revision'")
      .get().value
    refDb
      .prepare("UPDATE meta SET value=? WHERE key='revision'")
      .run(String(Number(originalRevision) + 1))
    db.prepare("UPDATE browse_revisions SET revision=revision+1 WHERE scope='library'").run()
    await rclick('.create-playlist-dialog .confirm')
    await click('dlg-confirm')
    await wait(
      (s) => s.playlistDialogError?.length > 0 && !s.playlistSavePending,
      'native stale selection'
    )
    await sleep(700)
    const sourceFailure = await reference(
      "({dialog:!!document.querySelector('.create-playlist-dialog'),text:document.body.innerText,reason:document.querySelector('.repair-status')?.textContent})"
    )
    writeFileSync(join(output, 'reference-rejection.json'), JSON.stringify(sourceFailure, null, 2))
    assert(sourceFailure.dialog, 'source must retain naming draft on stale view')
    assert(!db.prepare('SELECT id FROM playlists WHERE name=?').get(name))
    await pair('album-stale-selection')
    // Reopen both queries (instead of downgrading revisions) before accepting new writes.
    await rclick('.create-playlist-dialog .cancel')
    await click('dlg-cancel')
    await rset(query, 'Take')
    await click('sl-search')
    type('Take')
    await checkScope(31)
    await waitRefCount(31)
    await rclick(playlist)
    await click('sl-album-create-playlist')
    await rset('.create-playlist-dialog input', name)
    await click('dlg-text-input')
    type(name)
    db.exec(
      "CREATE TRIGGER reject_album_playlist BEFORE INSERT ON playlist_items WHEN (SELECT name FROM playlists WHERE id=NEW.playlist_id)='Night selection' AND NEW.position=3 BEGIN SELECT RAISE(ABORT,'test write refused');END"
    )
    await click('dlg-confirm')
    await wait(
      (s) => s.playlistDialogError?.includes('test write refused') && !s.playlistSavePending,
      'native write rollback'
    )
    assert(!db.prepare('SELECT id FROM playlists WHERE name=?').get(name))
    rejected = true
    db.exec('DROP TRIGGER reject_album_playlist')
    await rclick('.create-playlist-dialog .confirm')
    await click('dlg-confirm')
    await wait((s) => !s.dialog && s.albumActions?.message?.includes('31'), 'native create retry')
    await rr("!document.querySelector('.create-playlist-dialog')", 'source create retry')
    const saved = () =>
      db
        .prepare(
          'SELECT i.track_id FROM playlist_items i JOIN playlists p ON i.playlist_id=p.id WHERE p.name=? ORDER BY i.position'
        )
        .all(name)
        .map((x) => x.track_id)
    assert.deepEqual(
      saved(),
      Array.from({ length: 31 }, (_, i) => 'visual-search:' + i)
    )
    const referenceLists = () =>
      JSON.parse(
        refDb.prepare('SELECT payload FROM personal_preference_playlists WHERE id=1').get().payload
      )
    await until(
      () => referenceLists().some((p) => p.name === name && p.trackIds?.length === 31),
      'reference persisted named playlist'
    )
    assert.deepEqual(referenceLists().find((p) => p.name === name).trackIds, saved())
    assert.deepEqual(referenceLists().find((p) => p.isDefault).trackIds, saved())
    await click('sl-album-create-playlist')
    await click('dlg-text-input')
    type(name)
    await click('dlg-confirm')
    await wait(
      (s) => !s.dialog && s.albumActions?.message?.includes('已经有'),
      'same-name no duplicates'
    )
    await click('sl-album-create-playlist')
    await click('dlg-cancel')
    if (ratings) {
      await rclick(favorite)
      await rr("document.querySelector('.album-favorite-btn').getAttribute('aria-pressed')==='false'", 'source clears filtered favorites')
    }
    await click('sl-album-favorite')
    await wait((s) => !s.albumActions.pending && favorites() === 0, 'unfavorite all 31')
    assert.equal(saved().length, 31)
    const canonicalId = state().searchLibraryDetail.id
    await restartNative()
    if (!state().menuOpen) await click('tb-menu')
    await settledControl('nav-child-albums', true)
    await click('nav-child-albums')
    await wait(
      (s) => s.page === 'albums' && s.elements['sl-open-album:' + canonicalId]?.length,
      'canonical album in regular grid'
    )
    if (state().menuOpen) await click('tb-menu')
    await settledControl('sl-open-album:' + canonicalId, false)
    await click('sl-open-album:' + canonicalId)
    await checkScope(31)
    assert.equal(state().albumView.filters.sampleRate, 96000)
    assert.equal(favorites(), 0)
    assert.equal(saved().length, 31)
    const releaseRating = ratings ? await ratings.clearReopened() : null
    const releasePreference = preferences ? await preferences.reopenAndUnban() : null
    await click('sl-album-filter')
    await click('album-filter-reset')
    await checkScope(401)
    await click('album-filter-sort-trigger')
    await click('album-filter-sort-opt-2')
    await wait((s) => s.albumView.sortKey === 'artist', 'choose artist sort')
    await click('album-filter-direction-trigger')
    await click('album-filter-direction-opt-1')
    await wait((s) => s.albumView.sortDirection === 'desc', 'choose descending order')
    await revealField('album-filter-provider')
    await click('album-filter-provider')
    type('local')
    key('enter')
    await wait((s) => s.albumView.filters.provider === 'local', 'scroll to source filter')
    await checkScope(401)
    await revealField('album-filter-reset')
    await click('album-filter-reset')
    await wait(
      (s) =>
        s.albumView.sortKey === 'trackNumber' &&
        s.albumView.sortDirection === 'asc' &&
        !s.albumView.filters.provider,
      'restore clean album view'
    )
    writeFileSync(
      join(output, 'album-actions-result.json'),
      JSON.stringify(
        {
          passed: true,
          sourceRows: 405,
          album: 401,
          filtered: 31,
          initiallyLiked: 1,
          rollback: rejected,
          restartScope: 31,
          resetScope: 401,
          sortAndDirectionClicked: true,
          sourceFieldReachable: true,
          matchedReferencePlaylistIds: true,
          ...(releaseRating ? { releaseRating } : {}),
          ...(releasePreference ? { releasePreference } : {}),
          orderedIds: saved(),
          scenes: phases
        },
        null,
        2
      )
    )
  } finally {
    try {
      db.exec('DROP TRIGGER IF EXISTS reject_album_playlist')
    } finally {
      db.close()
      refDb.close()
    }
  }
}
