'use strict'
const assert = require('node:assert/strict'),
  { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path')
exports.seed = ({ db, id, output }) => {
  let now = Date.now() - 60000
  const recs = db.sql
    .prepare('SELECT recording_id id FROM catalog_sources WHERE release_id=? ORDER BY id LIMIT 12')
    .all(id)
  assert.equal(recs.length, 12)
  const provider = { id: 'musicbrainz', matcherVersion: 'mb-verify-v4-local-corroboration' },
    blocked = { state: 'blocked', reason: 'metadata_disabled' }
  const add = (entityId, batchId) =>
    db.identificationEnqueue({ entityId, batchId, providers: [provider] }, now++)[0].id
  const finish = (job, res) => {
    const work = db.metadataClaim(now++)
    assert.equal(work?.job.id, job)
    assert.equal(db.metadataFinish(work, res, now++), true)
  }
  for (const { id: entity } of recs.slice(0, 10)) {
    const j = add(entity, 'archive:historical')
    finish(j, blocked)
  }
  const reviewed = add(id, 'archive:historical')
  finish(reviewed, blocked)
  const enrich = db.metadataEnqueue(
    {
      entityId: id,
      batchId: 'archive:enrich',
      provider: 'platform.ncm',
      type: 'enrich',
      language: 'en'
    },
    now++
  )
  finish(enrich.id, { state: 'blocked', reason: 'public_service_not_approved' })
  const cooldown = {
    state: 'retry_wait',
    reason: 'metadata_http_429',
    nextAttemptAt: Date.now() + 86400000
  }
  const single = add(recs[10].id, 'archive:solo')
  finish(single, cooldown)
  const shared = add(recs[11].id, 'archive:00')
  for (let i = 1; i < 8; i++) assert.equal(add(recs[11].id, 'archive:0' + i), shared)
  finish(shared, cooldown)
  writeFileSync(
    join(output, 'archive-fixture.json'),
    JSON.stringify({ reviewed, shared, single, enrich: enrich.id, entity: id }, null, 2)
  )
}
exports.run = async ({
  wait,
  state,
  click,
  native,
  candidateWindow,
  captureOne,
  db,
  output,
  reference,
  rr,
  until,
  rclick,
  refDb,
  referenceWindow
}) => {
  const f = JSON.parse(readFileSync(join(output, 'archive-fixture.json'), 'utf8')),
    shelf = '#app-notice-history',
    group = shelf + ' .metadata-tasks',
    rec = group + ' .metadata-task-record'
  const q = JSON.stringify
  const rb = async (scope, txt) => {
    const expr =
      '[...document.querySelectorAll(' +
      q(scope + ' button') +
      ')].find(e=>e.innerText.trim()===' +
      q(txt) +
      '&&!e.disabled)'
    await rr('!!' + expr, txt)
    await reference(expr + '.click()')
  }
  const rd = async (sel) => {
    await rr('!!document.querySelector(' + q(sel) + ')', sel)
    await rclick(sel)
  }
  const model = () => state()?.taskArchive
  const ready = (p, l) =>
    wait(
      (s) => s.taskArchive && !s.taskArchive.loading && !s.taskArchive.writing && p(s.taskArchive),
      l
    )
  const nc = require('./gpui-task-click.cjs')({ state, click, native, candidateWindow })
  const saved = (d, id) => {
    const j = JSON.parse(d.prepare('SELECT payload FROM metadata_jobs WHERE id=?').get(id).payload)
    return {
      state: j.state,
      generation: j.generation,
      provider: j.provider,
      demands: d
        .prepare('SELECT batch_id FROM metadata_demands WHERE job_id=? ORDER BY batch_id')
        .all(id)
        .map((r) => r.batch_id)
    }
  }
  const cap = (w, name) => captureOne(w, name)
  const settle = () => new Promise((r) => setTimeout(r, 140))
  const align = async (electron, review = false) => {
    if (electron) {
      await reference(
        "(()=>{const s=document.querySelector('#app-notice-history .notice-history-body');const e=s.querySelector('.identity-review header');s.scrollTop=" +
          (review
            ? 's.scrollTop+(e.getBoundingClientRect().top-s.getBoundingClientRect().top)-55'
            : '0') +
          '})()'
      )
      await reference('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))')
      return
    }
    const z = candidateWindow.dpi / 96
    for (let i = 0; i < 32; i++) {
      const s = state(),
        v = s.elements?.['tc-viewport']?.[0],
        e = s.elements?.[review ? 'tc-identity-read-identity' : 'tc-refresh']?.[0]
      if (!v || !e) {
        await settle()
        continue
      }
      const dy = e[1] - v[1] - (review ? 55 : 20)
      if (Math.abs(dy) < (review ? 35 : 18)) break
      native(
        '--scroll',
        candidateWindow.hwnd,
        candidateWindow.pid,
        Math.round((v[0] + v[2] * 0.7) * z),
        Math.round((v[1] + v[3] * 0.5) * z),
        review
          ? -Math.sign(dy) * Math.min(3, Math.max(1, Math.round(Math.abs(dy) / 75))) * 120
          : 2400
      )
      await settle()
    }
  }

  const boundedRows = (d, filter) =>
    d
      .prepare(
        'SELECT id FROM metadata_jobs ' +
          (filter === 'active'
            ? "WHERE state IN ('queued','running','retry_wait')"
            : filter === 'attention'
              ? "WHERE state IN ('blocked','failed','needs_review')"
              : '') +
          ' ORDER BY rowid DESC LIMIT 10'
      )
      .all()
      .map((r) => r.id)
  const run = async (electron) => {
    let d = electron ? refDb : db
    const filter = async (k, l) => {
      if (electron) await rb(shelf, l)
      else {
        await nc('filter-' + k)
        await ready((m) => m.filter === k, l)
      }
    }
    const index = (id, mode) => {
      const i = boundedRows(d, mode).indexOf(id)
      assert.ok(i >= 0, id)
      return i
    }
    const article = (i) => rec + ':nth-of-type(' + (i + 1) + ')'
    const translate = async (id, sel) => {
      if (electron) await rd(sel)
      else await nc(id)
    }
    const action = async (id, scope, l) => {
      if (electron) await rb(scope, l)
      else await nc(id)
    }
    const predicate = async (x, y, name) => (electron ? rr(x, name) : ready(y, name))
    if (electron) await rd('button[aria-controls="app-notice-history"]')
    else {
      await click('tb-notifications')
      await ready((m) => m.data?.total === 14, 'native 14 persisted tasks')
    }
    await filter('active', '进行中')
    await translate('records', group + ' .task-records>summary')
    await predicate(
      'document.querySelectorAll(' + q(rec) + ').length===2',
      (m) => m.records && m.data.total === 2,
      'two active retry waits'
    )
    const i = index(f.shared, 'active'),
      r = article(i)
    await translate('job-' + i + '-technical', r + ' .technical-details>summary')
    await action('job-' + i + '-demands', r, '当前需求（8）')
    await predicate(
      'document.querySelectorAll(' + q(r + ' li') + ').length===6',
      (m) => m.data.demands?.items.length === 6,
      'bounded demands'
    )
    await action('需求-next', r, '下一页需求')
    await predicate(
      'document.querySelectorAll(' + q(r + ' li') + ').length===2',
      (m) => m.data.demands.offset === 6,
      'last two demands'
    )
    await action('job-' + i + '-cancel-0', r + ' li:first-child', '取消此项需求')
    await until(() => saved(d, f.shared).demands.length === 7, 'only clicked consumer removed')
    const shared = saved(d, f.shared)
    assert.equal(shared.state, 'retry_wait')
    assert.ok(!shared.demands.includes('archive:06'))
    await action('job-' + i + '-batch-0', r + ' li:first-child', '查看此批次任务')
    await predicate(
      'document.querySelector(' +
        q(group + ' .batch-filter') +
        ")?.innerText.includes('archive:07')",
      (m) => m.batch === 'archive:07' && m.data.total === 1,
      'retained batch'
    )
    await action('batch-clear', group, '查看全部批次')
    const si = index(f.single, 'active'),
      sr = article(si)
    await translate('job-' + si + '-technical', sr + ' .technical-details>summary')
    await action('job-' + si + '-demands', sr, '当前需求（1）')
    await action('job-' + si + '-cancel-0', sr, '取消此项需求')
    await until(() => saved(d, f.single).state === 'cancelled', 'last demand cancelled the job')
    await filter('all', '全部')
    await action('任务-next', group, '下一页任务')
    await predicate(
      'document.querySelectorAll(' + q(rec) + ').length===4',
      (m) => m.data.offset === 10 && m.data.items.length === 4,
      'four on page two'
    )
    await filter('attention', '需处理')
    const ri = index(f.reviewed, 'attention'),
      rr0 = article(ri)
    await translate('job-' + ri + '-technical', rr0 + ' .technical-details>summary')
    await action('job-' + ri + '-review', rr0, '管理身份')
    await predicate(
      '!!document.querySelector(' + q(rr0 + ' .identity-review') + ')',
      (m) => m.review === f.reviewed && m.identity?.identity?.entityId === f.entity,
      'inline live source identity'
    )
    await action('identity-read-identity', rr0 + ' .identity-review', '读取最新身份')
    await predicate(
      '!!document.querySelector(' + q(rr0 + ' .identity-candidates li') + ')',
      (m) => m.identity?.candidates?.total === 8,
      'archived candidates'
    )
    await align(electron, true)
    cap(
      electron ? referenceWindow : candidateWindow,
      (electron ? 'electron' : 'gpui') + '-archive-review'
    )
    const chosen = d
      .prepare(
        "SELECT id,payload FROM metadata_identity_candidates WHERE entity_id=? AND state='candidate' ORDER BY id LIMIT 1"
      )
      .get(f.entity)
    const title = JSON.parse(chosen.payload).name
    if (electron) await rb(rr0 + ' .identity-candidates li:first-child', '复核此候选')
    else {
      assert.equal(model().identity.candidates.items[0].id, chosen.id)
      await nc('identity-identity-candidate-0')
    }
    await predicate(
      'document.querySelector(' +
        q(rr0 + ' .identity-review') +
        ")?.innerText.includes('拒绝此候选')",
      (m) => m.identity?.identity_editor?.preview?.evidence.id === chosen.id,
      'same selected candidate in comparison'
    )
    await action('identity-identity-reject', rr0 + ' .identity-review', '拒绝此候选')
    await until(
      () =>
        d.prepare('SELECT state FROM metadata_identity_candidates WHERE id=?').get(chosen.id)
          .state === 'rejected',
      'committed rejection from task center: ' + title
    )
    await action('job-' + ri + '-review', rr0, '关闭身份复核')
    await action('job-' + ri + '-retry', rr0, '重新查询')
    await until(
      () => saved(d, f.reviewed).generation === 2 && saved(d, f.reviewed).state === 'blocked',
      'fresh retry on the same release'
    )
    await action('refresh', group, '刷新状态')
    await predicate(
      'document.querySelector(' +
        q(group + ' .task-summary') +
        ")?.innerText.includes('后台查询 1 条')",
      (m) => m.data.counts.retry_wait === 1,
      'latest counts'
    )
    await align(electron)
    if (electron)
      writeFileSync(
        join(output, 'archive-layout.json'),
        JSON.stringify(
          await reference(
            "Object.fromEntries(['.notice-history','.notice-history-header','.notice-filters','.notice-history-body','.notice-history-footer','.metadata-tasks','.metadata-tasks header','.task-summary','.metadata-task-record'].map(k=>{const e=document.querySelector('#app-notice-history'+(k==='.notice-history'?'':' '+k));const r=e.getBoundingClientRect(),s=getComputedStyle(e);return[k,[r.x,r.y,r.width,r.height,s.fontSize,s.lineHeight]]}))"
          ),
          null,
          2
        )
      )
    const actual = {
      rejected: chosen.id,
      shared,
      single: saved(d, f.single),
      retry: saved(d, f.reviewed),
      counts: d
        .prepare('SELECT state,count(*) n FROM metadata_jobs GROUP BY state ORDER BY state')
        .all()
    }
    return actual
  }
  const original = await run(true)
  cap(referenceWindow, 'electron-archive-records')
  writeFileSync(join(output, 'archive-original.json'), JSON.stringify(original, null, 2))
  if (process.env.TWILIGHT_GPUI_TASK_ARCHIVE === 'reference') return
  const actual = await run(false)
  assert.equal(actual.rejected, original.rejected)
  assert.deepEqual(actual.shared, original.shared)
  assert.deepEqual(actual.single, original.single)
  assert.deepEqual(actual.counts, original.counts)
  assert.equal(actual.retry.demands.length, original.retry.demands.length)
  cap(candidateWindow, 'gpui-archive-records')
  writeFileSync(
    join(output, 'archive-result.json'),
    JSON.stringify({ original, native: actual }, null, 2)
  )
}
