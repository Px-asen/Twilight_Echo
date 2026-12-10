'use strict'
const assert = require('node:assert/strict'),
  { writeFileSync } = require('node:fs'),
  { join } = require('node:path'),
  { DatabaseSync } = require('node:sqlite')
module.exports = async ({
  output,
  profile,
  read,
  click,
  until,
  capture,
  close,
  launch,
  trackCount
}) => {
  const m = () => read()?.taskArchive,
    db = new DatabaseSync(join(profile, 'data/twilight.sqlite'), { readOnly: true })
  try {
    await click('tb-notifications')
    await until(() => m()?.scan?.pause, 'active first scan in the shelf')
    const runningId = m().scan.id
    const evidence = () => ({
      time: Date.now(),
      archive: m()?.scan,
      loading: m()?.loading,
      scan: read()?.scan,
      hit: read()?.elements?.['tc-scan-pause']
    })
    const before = evidence()
    capture('scan-archive-active')
    await click('tc-scan-pause')
    writeFileSync(
      join(output, 'first-pause.json'),
      JSON.stringify({ before, after: evidence() }, null, 2)
    )
    await until(() => m()?.scan?.label === '已暂停', 'first pause from task center')
    capture('scan-archive-paused')
    await click('tc-scan-cancel')
    await until(
      () => m()?.scan_notice?.id === runningId && m().scan_notice.label === '已取消',
      'cancelled request becomes a notice'
    )
    await click('tc-filter-attention')
    await until(() => m()?.filter === 'attention', 'attention notices')
    capture('scan-archive-attention')
    await click('tc-scan-notice-retry')
    await until(
      () => m()?.scan?.active && m().scan.id !== runningId,
      'retry starts an independent job'
    )
    await click('tc-filter-active')
    await until(() => m()?.filter === 'active' && m()?.scan?.pause, 'retried scan is controllable')
    await click('tc-scan-pause')
    await until(() => m()?.scan?.label === '已暂停', 'pause the retried scan')
    await click('tc-scan-resume')
    await until(
      () => read()?.scan?.state === 'completed' && read()?.libraryCount === trackCount,
      'retried scan commits all actual tracks',
      180000
    )
    await click('tc-filter-all')
    await until(() => m()?.scan_notice?.label === '已完成', 'completed notice')
    await click('tc-dnd')
    await until(
      () =>
        db
          .prepare(
            "SELECT payload_json v FROM app_kv_domains WHERE domain='twilight-echo:notice-do-not-disturb'"
          )
          .get()?.v === 'true',
      'durable quiet preference'
    )
    const completed = m().scan_notice
    await click('tc-clear')
    await until(
      () => !m()?.scan && !m()?.scan_notice,
      'cleared terminal result without erasing job'
    )
    assert.equal(read().libraryCount, trackCount)
    await click('tc-close')
    await close()
    await launch('scan-center-restart')
    await click('tb-notifications')
    await until(() => m()?.scan?.label === '已完成', 'durable scan on restart')
    await click('tc-dnd')
    await until(
      () =>
        db
          .prepare(
            "SELECT payload_json v FROM app_kv_domains WHERE domain='twilight-echo:notice-do-not-disturb'"
          )
          .get()?.v === 'false',
      'DND restored and toggled off'
    )
    await click('tc-scan-library')
    await until(() => !read()?.taskArchive && read()?.page === 'allSongs', 'view live library')
    writeFileSync(
      join(output, 'scan-center.json'),
      JSON.stringify(
        {
          initialJob: runningId,
          completed,
          tracks: read().libraryCount,
          dndRestored: true,
          libraryAction: 'allSongs'
        },
        null,
        2
      )
    )
    await close()
  } finally {
    db.close()
  }
}
