'use strict'

const assert = require('node:assert/strict')
const { readFileSync } = require('node:fs')
const { join, resolve } = require('node:path')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
const { DatabaseSync } = require('node:sqlite')

// Independent Electron oracle. Use the actual private source selectors from the
// track documents, not catalog snapshots (which redact the original path).
async function sourceMask(root, database, ids) {
  const { LibraryDatabasePreferences } = await import(pathToFileURL(join(root, 'src/main/library/libraryDatabasePreferences.ts')))
  const sql = new DatabaseSync(database, { readOnly: true })
  try {
    const preferences = new LibraryDatabasePreferences({ sql, transaction() { throw Error('read-only oracle') } })
    return preferences.automaticEligibility(ids.map((id) =>
      JSON.parse(sql.prepare('SELECT payload FROM tracks WHERE id=?').get(id).payload)))
  } finally { sql.close() }
}
if (require.main === module) {
  const [root, database, ...ids] = process.argv.slice(2)
  sourceMask(root, database, ids).then((rows) => console.log(JSON.stringify(rows)))
    .catch((e) => { console.error(e); process.exitCode = 1 })
}

module.exports = function checks({ db, refDb, click, rclick, reference, rr, wait, pair, output, native, candidateWindow }) {
  const [release, homonym] = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const root = resolve(__dirname, '..')
  const source = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  const ids = ['visual-search:0', 'visual-search:1', 'visual-search:403']
  const cases = {}
  const sourceRereads = []
  let sourceConflict
  const compact = '.album-detail-page .personal-preferences.is-compact'
  const detail = '.album-metadata-dialog[open] .personal-preferences:not(.is-compact)'
  const selector = (prefix, tail) => prefix + ' ' + tail
  const sourceReady = (prefix, tail) => rr(`!!document.querySelector(${JSON.stringify(selector(prefix, tail + ':not(:disabled)'))})`,
    'source accessible ' + tail)
  const sourcePressed = (prefix, tail, pressed) => rr(`document.querySelector(${JSON.stringify(selector(prefix, tail))})?.getAttribute('aria-pressed')===${JSON.stringify(String(pressed))}`,
    'source pressed ' + tail + ': ' + pressed)
  async function confirmSource(state, prefix) {
    await wait(() => refDb.prepare('SELECT state FROM personal_preference_values WHERE target_key=?')
      .get(release.targetKey)?.state === state, 'persisted source preference ' + state)
    const visible = await reference(`(()=>{const p=document.querySelector(${JSON.stringify(prefix)});return p&&
      ['favorite','ban'].every(k=>{const b=p.querySelector('.'+k+'-btn');return b&&!b.disabled&&b.getAttribute('aria-pressed')===String(k===${JSON.stringify(state)})})})()`)
    if (!visible) {
      // The reference can invalidate its own receipt after writing the value;
      // read it back through the real control, never repeat the mutation.
      sourceRereads.push(state)
      if (prefix === compact) await rclick('.album-sources-trigger')
      if (!(await reference(`!!document.querySelector(${JSON.stringify(detail)})`))) {
        const base = '.album-metadata-dialog[open] .personal-ratings .ratings-header .ghost-btn'
        await rr(`!!document.querySelector(${JSON.stringify(base + ':not(:disabled)')})`, 'source can reread withdrawn concrete target')
        await rclick(base)
      }
      await sourceReady(detail, '.pref-header .ghost-btn')
      await rclick(selector(detail, '.pref-header .ghost-btn'))
      await sourceReady(detail, '.favorite-btn')
      await sourcePressed(detail, '.favorite-btn', state === 'favorite')
      await sourcePressed(detail, '.ban-btn', state === 'ban')
      if (prefix === compact) {
        await rclick('.album-metadata-dialog[open] .personal-ratings .ratings-header .ghost-btn')
        await rr("document.querySelector('.album-metadata-dialog[open] .saved-rating')?.textContent.includes('3.5 星')", 'source read independent rating')
        await rclick('.album-metadata-close')
      }
    }
    await sourcePressed(prefix, '.favorite-btn', state === 'favorite')
    await sourcePressed(prefix, '.ban-btn', state === 'ban')
  }
  function uiState(value) {
    return wait((s) => {
      const model = (s.releaseBrowser ? s.inspectorRating : s.albumRating)?.preference
      return model?.entity_id === release.id && model.ready && !model.loading && !model.saving &&
        !model.blocked && (value === null ? model.saved == null : model.saved === value)
    }, 'native preference ' + value)
  }
  function compareMask(name, expected) {
    const opts = { cwd: source, encoding: 'utf8', windowsHide: true, timeout: 15000 }
    const electron = JSON.parse(execFileSync(process.execPath, ['--disable-warning=ExperimentalWarning',
      '--experimental-transform-types', '--import', './scripts/register-renderer-aliases.mjs', __filename,
      source, join(output, 'electron-profile', 'music-library.sqlite'), ...ids], opts))
    const gpui = JSON.parse(execFileSync(join(root, 'target/debug/examples/release_preference_eligibility.exe'),
      [join(output, 'gpui-profile/data/twilight.sqlite'), ...ids], opts))
    assert.deepEqual(electron, expected, name + ' Electron automatic eligibility')
    assert.deepEqual(gpui, expected, name + ' GPUI automatic eligibility')
    cases[name] = { ids, electron, gpui }
  }
  function assertReceipts(...states) {
    for (const database of [db, refDb]) {
      const values = database.prepare(`SELECT target_key,state,revision FROM personal_preference_values
        WHERE target_key IN (?,?)`).all(release.targetKey, homonym.targetKey)
      const history = database.prepare(`SELECT target_key,state,revision,reason FROM personal_preference_history
        WHERE target_key IN (?,?) ORDER BY revision`).all(release.targetKey, homonym.targetKey)
      assert.deepEqual(values.map((v) => ({ ...v })), states.length ? [{
        target_key: release.targetKey, state: states.at(-1), revision: states.length
      }] : [])
      assert.deepEqual(history.map((v) => ({ ...v })), states.map((state, i) => ({
        target_key: release.targetKey, state, revision: i + 1, reason: state === 'none' ? 'clear' : 'set'
      })))
    }
  }
  // Other personal values and logical playlist members, including revisioned
  // rating receipts, must be identical before/after each *preference* operation.
  function unaffected() {
    return [db, refDb].map((database) => {
      const q = (sql, ...args) => database.prepare(sql).all(...args).map((r) => ({ ...r }))
      const lists = database === db
        ? q('SELECT playlist_id,position,track_id FROM playlist_items ORDER BY playlist_id,position')
        : JSON.parse(database.prepare('SELECT payload FROM personal_preference_playlists WHERE id=1').get()?.payload || '[]')
          .map((p) => ({ id: p.id, members: p.trackIds }))
      return { lists,
        ratings: q('SELECT target_key,steps,revision FROM personal_rating_values ORDER BY target_key'),
        history: q('SELECT target_key,steps,revision,reason FROM personal_rating_history ORDER BY target_key,revision'),
        otherPreferences: q('SELECT target_key,state,revision FROM personal_preference_values WHERE target_key<>? ORDER BY target_key', release.targetKey) }
    })
  }
  async function openDetail() {
    await rclick('.album-sources-trigger')
    await click('album-rating-details')
    if (!(await reference(`!!document.querySelector(${JSON.stringify(detail)})`))) {
      const button = '.album-metadata-dialog[open] .personal-ratings .ratings-header .ghost-btn'
      await rr(`!!document.querySelector(${JSON.stringify(button + ':not(:disabled)')})`, 'source can reselect the concrete target')
      await rclick(button)
    }
    await sourceReady(detail, '.pref-header .ghost-btn')
    await rclick(selector(detail, '.pref-header .ghost-btn'))
    await sourceReady(detail, '.ban-btn')
  }
  async function closeDetail() {
    await rclick('.album-metadata-close')
    await click('album-rating-detail-close')
    await wait((s) => !s.dialog, 'native release detail closed')
  }
  return {
    async favoriteAndBan() {
      assertReceipts()
      const before = unaffected()
      await sourceReady(compact, '.favorite-btn')
      await uiState(null)
      await rclick(selector(compact, '.favorite-btn'))
      await click('album-rating-pref-favorite')
      await confirmSource('favorite', compact)
      await uiState('favorite')
      assertReceipts('favorite')
      assert.deepEqual(unaffected(), before)
      compareMask('favorite', [true, true, true])
      await pair('release-preference-favorite')

      await openDetail()
      await sourcePressed(detail, '.favorite-btn', true)
      await uiState('favorite')
      assert.equal(refDb.prepare("UPDATE personal_preferences_state SET revision=revision+1 WHERE profile_id='default'").run().changes, 1)
      assert.equal(db.prepare("UPDATE browse_revisions SET revision=revision+1 WHERE scope='preferences'").run().changes, 1)
      await rclick(selector(detail, '.ban-btn'))
      await click('album-rating-detail-pref-ban')
      sourceConflict = await rr(`(()=>{const p=document.querySelector(${JSON.stringify(detail)});
        if(p?.querySelector('.pref-draft-box')?.innerText.includes('禁播'))return 'retained';
        if(!p&&document.querySelector('.album-metadata-dialog[open] .personal-ratings')?.innerText.includes('请重新读取具体评分条目'))return 'target-withdrawn'})()`,
      'source retained the operation or withdrew its stale concrete target')
      await wait((s) => {
        const p = s.inspectorRating?.preference
        return p?.entity_id === release.id && p.draft === 'ban' && p.blocked && !p.saving
      }, 'native rejected stale ban without changing saved favorite')
      assertReceipts('favorite')
      await pair('release-preference-stale')
      if (sourceConflict === 'target-withdrawn') {
        // This old desktop invalidates the parent catalog selection as well:
        // the preference editor is unmounted. The user must reread the exact
        // release and, when necessary, reselect the refused operation.
        await rclick('.album-metadata-dialog[open] .personal-ratings .ratings-header .ghost-btn')
        await sourceReady(detail, '.pref-header .ghost-btn')
      }
      await rclick(selector(detail, '.pref-header .ghost-btn'))
      await click('album-rating-detail-pref-refresh')
      await sourceReady(detail, '.ban-btn')
      await wait((s) => s.inspectorRating?.preference?.ready && s.inspectorRating.preference.draft === 'ban', 'native retained ban ready for retry')
      if (await reference(`!!document.querySelector(${JSON.stringify(selector(detail, '.pref-draft-box .primary-btn:not(:disabled)'))})`)) {
        await rclick(selector(detail, '.pref-draft-box .primary-btn'))
      } else {
        assert.equal(sourceConflict, 'target-withdrawn', 'a mounted editor must retain the ban draft')
        await sourcePressed(detail, '.favorite-btn', true)
        await rclick(selector(detail, '.ban-btn'))
      }
      await click('album-rating-detail-pref-save')
      await confirmSource('ban', detail)
      await uiState('ban')
      assertReceipts('favorite', 'ban')
      assert.deepEqual(unaffected(), before)
      compareMask('banned', [false, false, true])
      await pair('release-preference-banned')
      await closeDetail()
    },
    async reopenAndUnban() {
      // The outer runner reopened the real Windows process, then replayed the
      // original 31-track playlist assertions and rating clear/retry flow.
      await uiState('ban')
      assertReceipts('favorite', 'ban')
      const before = unaffected()
      const nativeSession = () => {
        try { return JSON.parse(readFileSync(join(output, 'gpui-profile/audit-state.session.json'), 'utf8')) }
        catch { return null }
      }
      // Explicit album playback is allowed while banned. Do not confuse an
      // ordinary list's own progression with a recommendation session.
      await click('sl-album-play')
      const playing = await wait(() => {
        const s = nativeSession()
        return s?.transport === 'Playing' && s.native?.state?.toLowerCase() === 'playing' &&
          /take (?:0[012]\d|030)\.wav$/i.test(s.native.source) && s
      }, 'real ordinary playback from the banned release')
      // The default transport pill is centered between the measured previous
      // and next controls; it does not export its own audit bounds.
      const controls = await wait((s) => {
        const l = s.elements['pb-prev']?.[0], r = s.elements['pb-next']?.[0]
        return l && r && [(l[0] + l[2] / 2 + r[0] + r[2] / 2) / 2, l[1] + l[3] / 2]
      }, 'visible native transport controls')
      native('--client-click', candidateWindow.hwnd, candidateWindow.pid, ...controls.map((px) => Math.round(px * candidateWindow.dpi / 96)))
      await wait(() => nativeSession()?.transport === 'Paused', 'pause the candidate')
      await sourceReady('.album-detail-page', '.album-play-primary')
      await rclick('.album-detail-page .album-play-primary')
      await rr("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]') && /Take 0[0-3]\\d/.test(document.querySelector('.player-bar').innerText)", 'source ordinary playback from banned album')
      const referenceTitle = await reference("document.querySelector('.player-bar .player-title-row')?.textContent.trim()")
      assert.match(referenceTitle, /Take 0[0-3]\d/)
      await rclick('.player-bar .btn-play[aria-label=暂停]')
      await openDetail()
      await sourcePressed(detail, '.ban-btn', true)
      await rclick(selector(detail, '.ban-btn'))
      await click('album-rating-detail-pref-ban')
      await confirmSource('none', detail)
      await uiState('none')
      assertReceipts('favorite', 'ban', 'none')
      assert.deepEqual(unaffected(), before)
      compareMask('unbanned', [true, true, true])
      await pair('release-preference-cleared')
      await closeDetail()
      return { release, homonym, afterRestart: 'ban', history: ['favorite', 'ban', 'none'],
        staleDraft: 'ban', sourceConflict, sourceRereads, manualPlayback: { source: playing.native.source, state: playing.native.state,
          referencePlaying: true, referenceTitle }, automaticEligibility: cases }
    }
  }
}
