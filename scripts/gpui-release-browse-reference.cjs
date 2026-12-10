// Source-side oracle for the metadata dialog, separate from the version-rule editor.
'use strict'
const { writeFileSync } = require('node:fs')
const { join } = require('node:path')
const assert = require('node:assert/strict')
module.exports = async ({
  reference,
  rclick,
  rr,
  rset,
  captureOne,
  referenceWindow,
  output,
  refDb
}) => {
  const root = '.album-metadata-dialog[open]',
    body = root + ' .album-versions',
    list = body + ' .source-list li'
  const expr = (f) =>
    '(()=>{const p=document.querySelector(' + JSON.stringify(body) + ');return p&&(' + f + ')})()'
  const clickText = (scope, text) =>
    reference(
      'Array.from(document.querySelectorAll(' +
        JSON.stringify(scope + ' button') +
        ')).find(b=>b.textContent.trim()===' +
        JSON.stringify(text) +
        ').click()'
    )
  const read = async (scene) => {
    await new Promise((r) => setTimeout(r, 300))
    captureOne(referenceWindow, 'electron-release-' + scene)
    const state = await reference(
      '(()=>{const d=document.querySelector(' +
        JSON.stringify(root) +
        ');return {text:d.innerText,sources:Array.from(d.querySelectorAll(".source-list li")).map(e=>e.innerText),tabs:Array.from(d.querySelectorAll("[role=tab]")).map(e=>[e.textContent.trim(),e.getAttribute("aria-selected")]),layers:Array.from(d.querySelectorAll(".metadata-layers button")).map(e=>[e.innerText,e.getAttribute("aria-pressed")]),order:d.querySelector(".source-order select")?.value}})()'
    )
    writeFileSync(join(output, 'release-' + scene + '.json'), JSON.stringify(state, null, 2))
    return state
  }
  const actualTrack = () =>
    refDb
      .prepare(
        'SELECT e.track_id FROM queues q JOIN queue_entries e ON q.id=e.queue_id AND e.entry_id=q.selected_entry ORDER BY q.created_at DESC LIMIT 1'
      )
      .get().track_id
  await rclick('.album-sources-trigger')
  await rr(
    expr('p.querySelector(".source-list li")||p.querySelector(".error")'),
    'release data or actionable stale notice'
  )
  if (!(await reference(expr('!!p.querySelector(".source-list li")'))))
    await clickText(body, '重新读取版本')
  await rr(
    expr('p.querySelectorAll(".source-list li").length===20 && p.innerText.includes("1–20 / 401")'),
    '20 of 401 release sources'
  )
  const first = await read('sources')
  assert.deepEqual(
    first.tabs.map((v) => v[0]),
    ['专辑资料', '发行与音源', '身份与整理']
  )
  await rset(body + ' .source-order select', 'local-first', 'change')
  await clickText(body, '下一页音源')
  await rr(expr('p.innerText.includes("21–40 / 401")'), 'release second source page')
  const second = await read('second-page')
  await rclick(list + ' .source-actions button:nth-child(2)')
  await rr(
    "!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')",
    'play only clicked release source'
  )
  const exactTrack = actualTrack()
  await rclick('.player-bar .btn-play[aria-label=暂停]')
  await rclick(list + ' .source-actions button:first-child')
  await rr(
    expr('p.querySelector(".play-result")?.innerText.includes("实际音源")'),
    'unified play confined to release'
  )
  const unifiedTrack = actualTrack()
  await read('unified')
  if (await reference("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')"))
    await rclick('.player-bar .btn-play[aria-label=暂停]')
  const tab = (name) =>
    reference(
      'Array.from(document.querySelectorAll(' +
        JSON.stringify(root + ' [role=tab]') +
        ')).find(t=>t.innerText.trim()===' +
        JSON.stringify(name) +
        ').click()'
    )
  let sibling
  if (process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1') {
    await rclick(body + ' .release-section li:nth-child(2) button')
    await rr(
      expr('p.querySelectorAll(".source-list li").length === 2'),
      'related edition has two sources'
    )
    const rating = body + ' .personal-ratings:not(.is-compact)'
    await rr(
      '!!document.querySelector(' +
        JSON.stringify(rating + ' .rating-choices button:nth-child(7):not(:disabled)') +
        ')',
      'related release rating ready'
    )
    await rclick(rating + ' .rating-choices button:nth-child(7)')
    await clickText(rating, '保存评分')
    await rr(
      'document.querySelector(' +
        JSON.stringify(rating + ' .saved-rating') +
        ')?.innerText.includes("3.5 星")',
      'rated related edition'
    )
    sibling = Object.assign(
      {},
      refDb.prepare('SELECT target_key,steps FROM personal_rating_values').get()
    )
    assert.equal(sibling.steps, 7)
    await rclick(body + ' .release-section li:first-child button')
    await rr(
      expr('p.querySelectorAll(".source-list li").length === 20'),
      'restore original edition'
    )
  }
  await tab('专辑资料')
  await read('overview')
  await tab('身份与整理')
  await read('curation')
  writeFileSync(
    join(output, 'release-browse-source-result.json'),
    JSON.stringify(
      {
        exactTrack,
        unifiedTrack,
        pages: [first.sources.length, second.sources.length],
        providerOrder: second.order,
        tabs: first.tabs.map((t) => t[0]),
        first: first.sources[0],
        second: second.sources[0]
      },
      null,
      2
    )
  )
  return { first, second, exactTrack, unifiedTrack, sibling }
}
