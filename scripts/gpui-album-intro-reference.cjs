// Capture what each editor action displays and persists on an isolated original profile.
'use strict'
const assert = require('node:assert/strict')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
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
  const d = '.album-metadata-dialog[open]',
    edit = d + ' .introduction-editor',
    l = JSON.stringify
  const expr = (css, body) =>
    '(()=>{const e=document.querySelector(' + l(css) + ');return e&&(' + body + ')})()'
  const pick = (css, text) =>
    reference(
      expr(
        css,
        'Array.from(e.querySelectorAll("button")).find(b=>b.innerText.trim()===' +
          l(text) +
          '&&!b.disabled)?.click()'
      )
    )
  const btn = (css, text) =>
    expr(
      css,
      'Array.from(e.querySelectorAll("button")).some(b=>b.innerText.trim()===' +
        l(text) +
        '&&!b.disabled)'
    )
  const [target, sibling] = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const row = (id) => {
    const r = refDb.prepare('SELECT payload FROM metadata_overrides WHERE entity_id=?').get(id)
    return r ? JSON.parse(r.payload) : null
  }
  const steps = []
  async function record(key) {
    await new Promise((r) => setTimeout(r, 200))
    steps.push({ key, row: row(target.id), body: await reference(expr(d, 'e.innerText')) })
    captureOne(referenceWindow, 'electron-intro-' + key)
  }
  if (process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1') {
    await rr(
      'document.querySelector(".album-detail-page")?.innerText.includes("An annotated original pressing.")',
      'compact reference introduction'
    )
    captureOne(referenceWindow, 'electron-intro-compact')
    const page = await reference('document.querySelector(".album-detail-page").innerText')
    assert.ok(page.includes('1999年11月21日'))
  }
  await rclick('.album-sources-trigger')
  await rr(btn(d, '专辑资料'), 'source metadata tabs')
  await pick(d, '专辑资料')
  await rr(btn(edit, '编辑介绍'), 'source local edition metadata editor')
  if (process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1') {
    await rr(
      expr(d, 'e.innerText.includes("An annotated original pressing.")'),
      'original cached prose'
    )
    await record('initial')
  }
  await pick(edit, '编辑介绍')
  await rr(expr(edit + ' textarea', 'document.activeElement===e'), 'manual editor initial focus')
  const value = 'First pressing.\nRecorded live in the winter garden.'
  await rset(edit + ' textarea', value)
  await rset(edit + ' select', 'en', 'change')
  await record('draft')
  assert.equal(row(target.id), null)
  await pick(edit, '保存介绍')
  await rr(
    expr(d, 'e.innerText.includes("First pressing.")') + ' && ' + btn(edit, '恢复自动'),
    'stored custom introduction'
  )
  assert.equal(row(target.id)?.value, value)
  assert.equal(row(target.id).language, 'en')
  await record('saved')
  await pick(edit, '清空介绍')
  await rr(btn(edit, '确认清空'), 'explicit clear')
  await pick(edit, '取消')
  await rr(btn(edit, '编辑介绍'), 'cancel clear')
  assert.equal(row(target.id).mode, 'value')
  await pick(edit, '清空介绍')
  await pick(edit, '确认清空')
  await rr(
    btn(edit, '编辑介绍') + ' && ' + expr(d, '!e.innerText.includes("First pressing.")'),
    'hidden automatic introduction'
  )
  assert.equal(row(target.id).mode, 'clear')
  await record('cleared')
  await pick(edit, '恢复自动')
  await rr(btn(edit, '确认恢复自动'), 'explicit reset')
  await pick(edit, '确认恢复自动')
  await rr(
    btn(edit, '编辑介绍') + ' && !(' + btn(edit, '恢复自动') + ')',
    'restored automatic introduction'
  )
  assert.equal(row(target.id), null)
  assert.equal(row(sibling.id), null)
  if (process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1')
    await rr(
      expr(d, 'e.innerText.includes("An annotated original pressing.")'),
      'reset restores authorized cached prose'
    )
  await record('automatic')
  if (process.env.TWILIGHT_GPUI_VERIFY_INTRO === '1') {
    await pick(d, '身份与整理')
    const sources = d + ' .source-choice select',
      editor = d + ' .personal-metadata-editor'
    await rr(
      expr(sources, 'Array.from(e.options).some(o=>o.value==="discogs")'),
      'permitted cached sources'
    )
    await rset(sources, 'discogs', 'change')
    await rr(btn(editor, '保存资料源首选'), 'explicit preference save')
    await pick(editor, '保存资料源首选')
    await rr(expr(editor, 'e.innerText.includes("资料源首选已保存")'), 'source receipt')
    assert.equal(
      refDb
        .prepare('SELECT provider FROM metadata_source_preferences WHERE entity_id=?')
        .get(target.id).provider,
      'discogs'
    )
    await pick(d, '专辑资料')
    await rr(
      expr(d, 'e.innerText.includes("Edition notes from the catalog.")'),
      'original preferred biography'
    )
    await record('preferred')
  }
  writeFileSync(
    join(output, 'intro-source-oracle.json'),
    JSON.stringify({ entity: target.id, unchangedSibling: sibling.id, steps }, null, 2)
  )
  return { entity: target.id, sibling: sibling.id, steps, value }
}
