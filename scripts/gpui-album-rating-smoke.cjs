'use strict'

// Optional extension to the real album-actions window run. Both executables and
// both databases come from its disposable, PID-checked session.
const assert = require('node:assert/strict')
const { readFileSync } = require('node:fs')
const { join } = require('node:path')

module.exports = function ratingChecks({ db, refDb, click, rclick, reference, rr, wait, pair, output }) {
  const targets = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const [physicalRelease, homonym] = targets
  const panel = '.album-detail-page .rating-release-section .personal-ratings.is-compact'
  const sourceValue = panel + ' .compact-rating-value'
  const full = '.album-metadata-dialog[open] .personal-ratings:not(.is-compact)'
  const fullText = (selector) => `document.querySelector(${JSON.stringify(full + ' ' + selector)})?.textContent.trim()`
  const selected = (s) =>
    s.albumRating?.ready && !s.albumRating.busy && s.albumRating.selected_id === physicalRelease.id
  function rows(database) {
    const values = database.prepare(
      'SELECT target_key, steps, revision FROM personal_rating_values ORDER BY target_key'
    ).all()
    const history = database.prepare(
      'SELECT target_key, steps, revision, reason FROM personal_rating_history ORDER BY revision'
    ).all()
    return {
      values: values.map((v) => ({ ...v })),
      history: history.map((v) => ({ ...v }))
    }
  }
  function compareStores(...steps) {
    const history = steps.map((value, i) => ({
      target_key: physicalRelease.targetKey,
      steps: value,
      revision: i + 1,
      reason: value === null ? 'clear' : 'set'
    }))
    const values = steps.length
      ? [{ target_key: physicalRelease.targetKey, steps: steps.at(-1), revision: steps.length }]
      : []
    const expected = { values, history }
    assert.deepEqual(rows(refDb), expected, 'Electron release, receipt and history')
    assert.deepEqual(rows(db), expected, 'GPUI release, receipt and history')
    return expected
  }
  const visibleValue = (text) => rr(
    `document.querySelector(${JSON.stringify(sourceValue)})?.textContent.trim()===${JSON.stringify(text)}`,
    'source album rating ' + text
  )
  return {
    async setOnOpen() {
      const localIds = db.prepare(
        "SELECT track_id,release_id FROM catalog_sources WHERE provider='local' AND track_id IN ('visual-search:0','visual-search:403') ORDER BY track_id"
      ).all()
      assert.deepEqual(localIds.map((v) => v.release_id), targets.map((v) => v.id))
      await wait((s) => selected(s) && s.albumRating.targets.length === 1 && s.albumRating.saved_steps == null, 'native unrated concrete release')
      await visibleValue('未评分')
      // On this Electron baseline the first compact card repeatedly requests
      // targets without making its stars editable. Opening the real detail,
      // reading the receipt and returning enables its normal compact control.
      // The GPUI candidate must be editable directly; we do not warm up its model.
      await rclick('.album-sources-trigger')
      await rr(`!!document.querySelector(${JSON.stringify(full + ' .ratings-header .ghost-btn:not(:disabled)')})`, 'source concrete release details ready')
      await rclick(full + ' .ratings-header .ghost-btn')
      await rr(fullText('.saved-rating') + "?.includes('未评分')", 'source read a real initial rating receipt')
      await rclick('.album-metadata-close')
      await rr(`!!document.querySelector(${JSON.stringify(panel + ' .step-pill:not(:disabled)')})`, 'source compact control has a real editable release')
      compareStores()
      // The left half of the fourth star represents seven half-steps.
      await rclick(panel + ' .star-unit:nth-child(4) .star-hit.left')
      await click('album-rating-step-7')
      await visibleValue('3.5 星')
      await wait((s) => selected(s) && s.albumRating.saved_steps === 7, 'native 3.5-star receipt')
      compareStores(7)
      await pair('album-release-rated')
    },
    async confirmFavoriteRefresh() {
      const revision = (scope) => db.prepare('SELECT revision FROM browse_revisions WHERE scope=?').get(scope).revision
      await wait((s) => selected(s) && s.albumRating.saved_steps === 7 &&
        s.albumRatingRevisions?.[0] === revision('library') &&
        s.albumRatingRevisions[1] === revision('catalog'),
      'filtered favorite refresh rebinds the current concrete-release receipt')
    },
    async clearReopened() {
      await wait((s) => selected(s) && s.albumRating.saved_steps === 7, '3.5 stars after normal restart and navigation')
      compareStores(7)
      await rclick('.album-sources-trigger')
      await click('album-rating-details')
      await rr(`!!document.querySelector(${JSON.stringify(full + ' .ratings-header .ghost-btn:not(:disabled)')})`, 'source release details ready after filtered actions')
      await rclick(full + ' .ratings-header .ghost-btn')
      await rr(fullText('.saved-rating') + "?.includes('3.5 星')", 'source details scoped to the rated release')
      const sourceHistory = full + ' .history-footer button'
      await rclick(sourceHistory)
      await click('album-rating-detail-history')
      await rr(fullText('.history-main') + "==='3.5 星 · 设置评分'", 'source history row for concrete release')
      await wait((s) => selected(s) && s.inspectorRating.history?.total === 1 &&
        s.inspectorRating.history.rows[0].includes('3.5') && s.elements['album-rating-detail-history-row-0']?.length, 'native displayed concrete release history row')
      await reference(`document.querySelector(${JSON.stringify(full + ' .history-main')}).scrollIntoView({block:'nearest'})`)
      await pair('album-release-history')
      // Create a draft with both real detail panels. Invalidate only the rating
      // revision in these disposable databases; neither current score is touched.
      await rclick(full + ' .step-pill:nth-of-type(9)')
      await click('album-rating-detail-choice-9')
      await rr(fullText('.rating-draft') + "?.includes('4.5 星')", 'source unsaved 4.5-star rating')
      await wait((s) => selected(s) && s.inspectorRating.draft === 9, 'native unsaved 4.5-star rating')
      const bump = (database, sql) => assert.equal(database.prepare(sql).run().changes, 1)
      bump(refDb, "UPDATE personal_ratings_state SET revision=revision+1 WHERE profile_id='default'")
      bump(db, "UPDATE browse_revisions SET revision=revision+1 WHERE scope='ratings'")
      await rclick(full + ' .rating-actions .primary-btn')
      await click('album-rating-detail-save')
      await rr(fullText('.rating-draft') + "?.includes('4.5 星') && " +
        `document.querySelector(${JSON.stringify(full)})?.innerText.includes('请重新读取评分')`,
      'source stale token preserves the actual draft')
      await wait((s) => !s.inspectorRating?.busy && s.inspectorRating?.draft === 9 &&
        s.inspectorRating.error?.length, 'native stale token preserves the actual draft')
      compareStores(7)
      await pair('album-release-stale')
      await rclick(full + ' .ratings-header .ghost-btn')
      await click('album-rating-detail-refresh')
      await rr(fullText('.rating-draft') + "?.includes('4.5 星') && !document.querySelector(" +
        JSON.stringify(full + ' .rating-actions .primary-btn') + ")?.disabled", 'source retained score ready for retry')
      await wait((s) => selected(s) && s.inspectorRating.draft === 9 && !s.inspectorRating.error,
        'native refreshed receipt retains the intended score')
      await rclick(full + ' .rating-actions .primary-btn')
      await click('album-rating-detail-save')
      await rr(fullText('.saved-rating') + "?.includes('4.5 星')", 'source confirmed retry')
      await wait((s) => selected(s) && s.inspectorRating.saved_steps === 9, 'native confirmed retry')
      compareStores(7, 9)
      await rclick('.album-metadata-close')
      await click('album-rating-detail-close')
      await visibleValue('4.5 星')
      await rclick(panel + ' .compact-clear-btn')
      await click('album-rating-clear')
      await visibleValue('未评分')
      await wait((s) => selected(s) && s.albumRating.saved_steps == null, 'native cleared rating receipt')
      const receipts = compareStores(7, 9, null)
      await pair('album-release-cleared')
      return { release: physicalRelease, untouchedHomonym: homonym, afterRestartSteps: 7,
        displayedHistory: true, conflictDraftSteps: 9, confirmedRetrySteps: 9, ...receipts }
    }
  }
}
