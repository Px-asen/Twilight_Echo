// What does the real "联网重新识别" button do when network metadata is explicitly disabled?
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
  assert.equal(process.env.TWILIGHT_METADATA_ENABLED, '0')
  assert.equal(process.env.TWILIGHT_METADATA_PUBLIC_SERVICE_APPROVED, '0')
  const [album] = JSON.parse(readFileSync(join(output, 'rating-targets.json'), 'utf8'))
  const root = '.album-metadata-dialog[open]',
    review = root + ' .identity-review'
  const button = (scope, label) =>
    'Array.from(document.querySelectorAll(' +
    JSON.stringify(scope + ' button') +
    ')).find(b=>b.innerText.trim()===' +
    JSON.stringify(label) +
    '&&!b.disabled)'
  const click = async (scope, label) => {
    const b = button(scope, label)
    await rr('!!' + b, label + ' enabled')
    await reference(b + '.click()')
  }
  const tasks = () =>
    refDb
      .prepare(
        "SELECT id,task_key,state,payload FROM metadata_jobs WHERE entity_id=? AND json_extract(payload,'$.type')='identify' ORDER BY task_key"
      )
      .all(album.id)
      .map(({ payload, ...r }) => {
        const j = JSON.parse(payload)
        return {
          ...r,
          provider: j.provider,
          reason: j.reason,
          generation: j.generation,
          attempts: j.attempts,
          matcherVersion: j.identification.matcherVersion,
          demands: refDb
            .prepare('SELECT batch_id FROM metadata_demands WHERE job_id=? ORDER BY batch_id')
            .all(r.id)
            .map((d) => d.batch_id)
        }
      })
  const refCount = () =>
    refDb
      .prepare('SELECT COUNT(*) n FROM metadata_identity_candidates WHERE entity_id=?')
      .get(album.id).n
  const count = refCount()
  await rclick('.album-sources-trigger')
  await click(root, '身份与整理')
  await click(review, '读取最新身份')
  const before = tasks()
  const stages = []
  for (let n = 0; n < 2; n++) {
    const previous = new Set(tasks().flatMap((j) => j.demands))
    await click(review, '联网重新识别')
    await until(
      () => tasks().some((j) => j.demands.some((v) => !previous.has(v))),
      'durable demand from explicit click'
    )
    await until(
      () =>
        tasks().length > 0 &&
        tasks().every((j) => j.state === 'blocked' && j.reason === 'metadata_disabled'),
      'worker explains disabled policy'
    )
    stages.push(tasks())
    await click(review, '读取最新身份')
  }
  assert.equal(refCount(), count)
  assert.deepEqual(
    stages[1].map((j) => j.id),
    stages[0].map((j) => j.id)
  )
  for (let i = 0; i < stages[0].length; i++) {
    assert.ok(stages[1][i].demands.length > stages[0][i].demands.length)
  }
  await rr(
    "(()=>{const e=document.querySelector('.identity-review .identity-actions');if(!e)return false;e.scrollIntoView({block:'center'});return true})()",
    'freshly loaded review rows'
  )
  captureOne(referenceWindow, 'electron-identity-policy')
  let labels
  if (process.env.TWILIGHT_GPUI_IDENTITY_PAGES === '1') {
    const selector = root + ' .metadata-update-controls'
    await rr(
      'document.querySelector(' + JSON.stringify(selector + ' button') + ')?.disabled===true',
      'metadata update disabled by policy'
    )
    await rr(
      'document.querySelectorAll(' +
        JSON.stringify(selector + ' li') +
        ').length===' +
        stages[1].length,
      'three task rows on confirmed release'
    )
    const expr =
      'Array.from(document.querySelectorAll(' +
      JSON.stringify(selector + ' li') +
      ')).map(e=>e.innerText.trim())'
    await rr(
      expr + ".every(s=>s.includes(' · ') && !s.includes('排队') && !s.includes('处理中'))",
      'terminal status'
    )
    labels = (await reference(expr)).map((s) => s.replace(/\s+/g, ' ').trim()).sort()
    await reference(
      'document.querySelector(' +
        JSON.stringify(selector + ' button') +
        ").scrollIntoView({block:'center'})"
    )
    captureOne(referenceWindow, 'electron-identity-update')
    await rclick(root + ' button[aria-label="关闭专辑资料"]')
    await rclick('button[aria-controls="app-notice-history"]')
    const center = '#app-notice-history'
    await rr(
      "document.querySelector('#app-notice-history .metadata-tasks .task-summary')?.innerText.includes('3 条查询的资料源受阻')",
      'persisted tasks in notification center'
    )
    await click(center, '需处理')
    await rclick(center + ' .metadata-tasks .task-records summary')
    await rr(
      "document.querySelectorAll('#app-notice-history .metadata-task-record').length===3",
      'attention filter shows all three records'
    )
    captureOne(referenceWindow, 'electron-metadata-task-center')
    writeFileSync(
      join(output, 'task-center-reference.json'),
      JSON.stringify(
        await reference(
          "({summary:document.querySelector('#app-notice-history .metadata-tasks .task-summary').innerText,items:[...document.querySelectorAll('#app-notice-history .metadata-task-record')].map(e=>({title:e.querySelector('strong').innerText,status:e.querySelector('header span').innerText,actions:[...e.querySelectorAll('button')].filter(b=>b.offsetHeight).map(b=>b.innerText.trim())}))})"
        ),
        null,
        2
      )
    )
  }
  writeFileSync(
    join(output, 'identity-policy-oracle.json'),
    JSON.stringify(
      { entity: album.id, candidatesUnchanged: count, before, stages, labels },
      null,
      2
    )
  )
}
