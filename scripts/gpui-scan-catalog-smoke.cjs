'use strict'

const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { DatabaseSync } = require('node:sqlite')

// Product writes are made by native scan and rating controls. This observer's
// SQLite handle is strictly read-only. Its reference catalog is never imported.
module.exports = async function scanCatalog({ output, profile, executable, launch, close, capture, read, click, until, type }) {
  const expected = JSON.parse(fs.readFileSync(path.join(output, 'reference.json'), 'utf8'))
  const sqlite = path.join(profile, 'data', 'twilight.sqlite')
  assert(!fs.existsSync(sqlite), 'start with no app DB')
  const scanJobs = [], scenes = []
  const checkPreference = process.env.TWILIGHT_GPUI_VERIFY_RELEASE_PREFERENCE === '1'
  const checkTags = process.env.TWILIGHT_GPUI_VERIFY_RELEASE_TAGS==='1'
  let db, editionTag
  const tagState = (f,label)=>until(()=>{const v=read()?.albumRating?.tags;return v&&!v.loading&&!v.blocked&&f(v)},label)
  const tagClick=async id=>{await settled('album-rating-tags-'+id,false);await click('album-rating-tags-'+id)}
  function shot(name) {
    const image = capture(name), state = read()
    const record = { name, image, pid: state.pid, page: state.page, libraryCount: state.libraryCount,
      scan: state.scan, rating: state.albumRating, revisions: state.albumRatingRevisions }
    fs.writeFileSync(path.join(output, name + '.json'), JSON.stringify(record, null, 2))
    scenes.push(name)
  }
  async function scan(label, count) {
    if (read().tool !== 'Settings') await click('tb-settings')
    if (read().settingsSection !== 'library') await click('settings-nav-library')
    await until(() => read()?.tool === 'Settings' && read().settingsSection === 'library', 'library settings')
    if (!read().diagnosticsOpen) await click('settings-scan-toggle')
    const priorJob = read().scan.jobId
    await click('settings-scan-library')
    await until(() => {
      const s = read()
      return s?.scan?.jobId > priorJob && s.scan.state === 'completed' &&
        db.prepare("SELECT count(*) n FROM tracks WHERE source='local'").get().n === count
    }, 'completed real scan: ' + label)
    const state = read().scan
    assert.equal(state.progress.failedFiles, 0, 'all fixture files are valid')
    scanJobs.push({ label, ...state })
    shot(label)
  }
  function catalog() {
    const rows = db.prepare(`SELECT s.id,s.source_key,s.recording_id,s.release_id,s.album_key,
      s.availability,p.project_id,e.title,e.artist,
      EXISTS(SELECT 1 FROM catalog_memberships m WHERE m.owner='local' AND m.source_id=s.id) AS live
      FROM catalog_sources s JOIN catalog_entities e ON e.id=s.release_id AND e.kind='release' AND e.identity='source'
      JOIN catalog_release_projects p ON p.release_id=e.id WHERE s.provider='local' ORDER BY s.source_key`).all()
    assert.equal(rows.length, 3, 'one physical catalog binding per file')
    return expected.map((ref) => {
      const row = rows.find((r) => r.source_key === ref.source_key)
      assert(row, 'same source selector as Electron for ' + ref.file)
      assert.equal(row.album_key, ref.album_key, 'same album key as Electron')
      assert.deepEqual([row.title, row.artist], [ref.title, ref.artist])
      return { ...row }
    })
  }
  function stable(rows) {
    return rows.map(({ id, recording_id, release_id, project_id, source_key, album_key }) =>
      ({ id, recording_id, release_id, project_id, source_key, album_key }))
  }
  async function album(index, release, steps) {
    if (read().tool === 'Settings') {
      await click('tb-settings')
      await until(() => !read()?.tool, 'settings overlay closed')
    }
    if (!read().menuOpen) await click('tb-menu')
    await until(() => read()?.menuOpen, 'navigation menu opened')
    const nav = read().navigationPages.find((p) => p.id === 'albums')
    if (nav?.group_id && !read().expandedGroups.includes(nav.group_id)) {
      await click('nav-group-' + nav.group_id)
      await until(() => read().expandedGroups.includes(nav.group_id), 'local-library group expanded')
    }
    await settled('nav-child-albums', true)
    await click('nav-child-albums')
    const card = expected[index].card
    // The ordinary album grid keeps its original browse-summary keys; the
    // card click resolves to the canonical collection and its physical release.
    const link = db.prepare(`SELECT t.album_key FROM catalog_sources s JOIN tracks t ON t.id=s.track_id
      WHERE s.source_key=? AND s.provider='local'`).get(expected[index].source_key).album_key
    await until(() => read()?.page === 'albums' && read().elements['sl-open-album:' + link]?.length,
      'native album card ' + card)
    if (read().menuOpen) await click('tb-menu')
    // Closing the navigation rail reflows the grid. Its first audit can still
    // have pre-animation coordinates; click only after the real card settles.
    await settled('sl-open-album:' + link, false)
    await click('sl-open-album:' + link)
    await until(() => {
      const m = read()?.albumRating
      return m?.album_id === card && m.ready && !m.busy && m.selected_id === release &&
        m.targets.length === 1 && m.saved_steps === steps
    }, 'live rating receipt for ' + card)
    assert.equal(read().libraryCount, index === 2 ? 1 : 2)
  }
  async function settled(id, menuOpen) {
    let lastBounds, stableSince
    await until(() => {
      const s = read(), bounds = s?.elements[id]?.[0]
      if (!bounds || s.menuOpen !== menuOpen || s.tool) return false
      const current = JSON.stringify(bounds)
      if (lastBounds !== current) { lastBounds = current; stableSince = Date.now(); return false }
      return Date.now() - stableSince >= 350
    }, 'stationary visible ' + id)
    fs.appendFileSync(path.join(output, 'input.jsonl'), JSON.stringify({ id, menuOpen, bounds: JSON.parse(lastBounds), page: read().page }) + '\n')
  }
  async function rate(steps) {
    await click('album-rating-step-' + steps)
    await until(() => read()?.albumRating?.ready && !read().albumRating.busy &&
      read().albumRating.saved_steps === steps, 'saved native rating ' + steps)
  }
  const preference = (id, saved) => until(() => {
    const p = read()?.albumRating?.preference
    return p?.entity_id === id && p.ready && !p.loading && !p.saving && p.saved === saved
  }, 'saved preference on the exact physical release')
  function ratings() {
    return db.prepare('SELECT target_key,steps,revision,reason FROM personal_rating_history ORDER BY id').all()
      .map((r) => ({ ...r }))
  }
  const missing = expected[2].file
  const holding = path.join(output, 'temporarily-withdrawn.wav')
  let moved = false
  try {
    await launch('empty-profile')
    assert.equal(read().libraryCount, 0)
    db = new DatabaseSync(sqlite, { readOnly: true })
    assert.equal(db.prepare('SELECT count(*) n FROM catalog_sources').get().n, 0)
    await scan('first-scan', 3)
    const imported = catalog(), ids = stable(imported)
    assert(imported.every((s) => s.live && s.availability === 'indexed'))
    assert.equal(imported[0].release_id, imported[1].release_id)
    assert.notEqual(imported[0].release_id, imported[2].release_id)
    assert.equal(new Set(imported.map((r) => r.recording_id)).size, 3)
    const a = imported[0].release_id, b = imported[2].release_id
    await album(0, a, null)
    await rate(7)
    if (checkPreference) {
      await preference(a, null)
      await settled('album-rating-pref-favorite', false)
      await click('album-rating-pref-favorite')
      await preference(a, 'favorite')
    }
    shot('rated-first-edition')
    await album(2, b, null)
    if (checkPreference) await preference(b, null)
    await rate(3)
    if(checkTags){
      await tagState(v=>v.entity_id===b,'tag anchor for the reissue')
      await tagClick('toggle')
      await tagState(v=>v.opened&&v.snapshot.list.total===0,'fresh native tag manager')
      await tagClick('create-input');type('再版')
      await tagState(v=>v.create_name==='再版','tag name')
      await tagClick('create')
      await tagState(v=>v.snapshot.list?.items[0]?.name==='再版','tag created on new native profile')
      await tagClick('assign-0');await tagState(v=>v.snapshot.assigned.total===1,'reissue assigned')
      editionTag=read().albumRating.tags.snapshot.assigned.items[0].id
    }
    shot('rated-second-edition')
    const receipts = [a, b].map((id, i) => ({
      target_key: JSON.stringify(['entity', 'release', id]), steps: [7, 3][i], revision: 1, reason: 'set'
    }))
    assert.deepEqual(ratings(), receipts)
    await scan('repeat-scan', 3)
    assert.deepEqual(stable(catalog()), ids)
    assert.deepEqual(ratings(), receipts)
    // Only withdraw the file this runner just generated. Keep the directory online
    // so this is an actual missing-file observation, not an inaccessible root.
    assert.equal(path.dirname(path.dirname(path.resolve(missing))), path.join(output, 'music'))
    assert(!fs.existsSync(holding))
    fs.renameSync(missing, holding)
    moved = true
    await scan('second-edition-offline', 2)
    const offline = catalog()
    assert.deepEqual(stable(offline), ids)
    assert.deepEqual(offline.map((r) => [r.live, r.availability]), [[1, 'indexed'], [1, 'indexed'], [0, 'missing']])
    assert.deepEqual(ratings(), receipts)
    if(checkTags){
      await album(0,a,7)
      await tagState(v=>v.entity_id===a&&v.snapshot.assigned.total===0,'homonym is not tagged')
      await tagClick('toggle')
      await tagState(v=>v.snapshot.list?.items[0]?.id===editionTag,'retained offline tag')
      await tagClick('show-0')
      await tagState(v=>v.snapshot.selected?.members.items[0]?.id===b && v.snapshot.selected.members.items[0].sourceCount===0 && v.snapshot.selected.recordings.total===0,'offline release remains a reference, not a playable track')
      shot('tags-offline-edition')
    }
    fs.renameSync(holding, missing)
    moved = false
    await scan('second-edition-restored', 3)
    assert.deepEqual(stable(catalog()), ids)
    assert(catalog().every((s) => s.live && s.availability === 'indexed'))
    db.close()
    db = null
    await close()
    await launch('restart')
    db = new DatabaseSync(sqlite, { readOnly: true })
    assert.deepEqual(stable(catalog()), ids)
    assert.deepEqual(ratings(), receipts)
    await album(2, b, 3)
    if(checkTags){
      await tagState(v=>v.entity_id===b&&v.snapshot.assigned.items[0]?.id===editionTag,'tag retained after restart')
      await tagClick('chip-0')
      await tagState(v=>v.snapshot.selected?.recordings.total===1&&v.snapshot.selected.members.items[0].sourceCount===1,'restored source expands again')
      shot('tags-restored-edition')
    }
    if (checkPreference) await preference(b, null)
    await album(0, a, 7)
    if (checkPreference) {
      await preference(a, 'favorite')
      const keys = [a, b].map((id) => JSON.stringify(['entity', 'release', id]))
      assert.deepEqual(db.prepare('SELECT target_key,state,revision FROM personal_preference_values WHERE target_key IN (?,?)')
        .all(...keys).map((r) => ({ ...r })), [{ target_key: keys[0], state: 'favorite', revision: 1 }])
    }
    await click('album-rating-details')
    await click('album-rating-detail-history')
    await until(() => read()?.albumRating?.history?.rows?.[0]?.includes('3.5 星') &&
      read().elements['album-rating-detail-history-row-0']?.length, 'visible history after restart')
    assert.equal(read().albumRating.history.total, 1)
    shot('retained-rating-history')
    const result = { passed: true, executable: path.resolve(executable), schema: db.prepare('PRAGMA user_version').get().user_version,
      reference: 'reference.json', freshScanBindings: ids, offline, scanJobs, receipts, scenes,
      ...(checkTags ? {releaseTagAfterRestart:{id:editionTag,release:b,untouched:a,offlineMembers:1,offlineRecordings:0,restoredRecordings:1}} : {}),
      ...(checkPreference ? { releasePreferenceAfterRestart: { favorite: a, untouched: b } } : {}) }
    await close()
    fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
    process.stdout.write(JSON.stringify({ output, passed: true, scenes, sourceFolders: 2 }) + '\n')
  } finally {
    if (moved) fs.renameSync(holding, missing)
    db?.close()
  }
}
