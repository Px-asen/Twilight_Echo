// Reference flow for the standalone source/version editor, not the album metadata dialog.
'use strict'
const { DatabaseSync } = require('node:sqlite')
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
const assert = require('node:assert/strict')

module.exports = async function ({
  reference,
  rclick,
  rr,
  rset,
  until,
  output,
  captureOne,
  referenceWindow,
  refDb
}) {
  const root = 'dialog.music-versions-dialog .versions-panel'
  const core = new DatabaseSync(join(output, 'electron-profile', 'core-state.sqlite'), {
    readOnly: true
  })
  const js = (body) =>
    '(()=>{const p=document.querySelector(' +
    JSON.stringify(root) +
    ');return p && (' +
    body +
    ')})()'
  const button = (name) =>
    reference(
      js(
        'Array.from(p.querySelectorAll("button")).find(b=>b.textContent.trim()===' +
          JSON.stringify(name) +
          ').click()'
      )
    )
  const ready = () =>
    rr(
      js("p.querySelector('.version-list li') && !p.innerText.includes('正在读取数据库分页')"),
      'source versions catalog populated'
    )
  const count = () => refDb.prepare('SELECT count(*) n FROM tracks').get().n
  const document = () =>
    core
      .prepare("SELECT key,value FROM core_state WHERE domain='versions' ORDER BY key")
      .all()
      .map((r) => ({ key: r.key, ...JSON.parse(r.value) }))
  const rev = () =>
    core.prepare("SELECT revision FROM core_domain_revisions WHERE domain='versions'").get()
      ?.revision ?? 0
  const record = {}
  const capture = async (scene) => {
    await new Promise((r) => setTimeout(r, 330))
    captureOne(referenceWindow, 'electron-versions-' + scene)
    writeFileSync(
      join(output, 'reference-versions-' + scene + '.json'),
      JSON.stringify(
        await reference(
          js(
            '({text:p.innerText,scope:p.querySelector("select").value,search:p.querySelector("input").value,nodes:[p,...p.querySelectorAll("header,h2,.version-tools,button,input,.version-list,li,footer")].map(e=>({text:e.innerText.slice(0,90),rect:e.getBoundingClientRect().toJSON()}))})'
          )
        ),
        null,
        2
      )
    )
  }
  const checkboxes = async (indexes) => {
    await reference(
      js(
        'Array.from(p.querySelectorAll(".version-list input")).forEach((box,i)=>{if(box.checked!==(' +
          JSON.stringify(indexes) +
          ').includes(i))box.click()})'
      )
    )
    await rr(
      js('p.innerText.includes(' + JSON.stringify(indexes.length + ' 项已选') + ')'),
      'source checkbox state'
    )
  }
  const label = (value) => rset(root + ' .version-tools label:nth-of-type(3) input', value)
  const edit = async (operation, scene) => {
    const revision = rev()
    await button(operation)
    await rr(js("!!p.querySelector('.version-preview')"), 'preview ' + operation)
    assert.equal(rev(), revision, 'preview must not persist')
    if (scene === 'label') {
      await capture('preview')
      await button('取消预览')
      await rr(js("!p.querySelector('.version-preview')"), 'cancel without write')
      assert.equal(rev(), revision)
      await button(operation)
    }
    await button('确认保存关系')
    await until(() => rev() === revision + 1, 'source durable ' + operation)
    await rr(
      js(
        "!p.querySelector('.version-preview') || Array.from(p.querySelectorAll('[role=alert]')).some(e=>e.textContent.includes('版本记录已变化，请重新预览'))"
      ),
      'saved or reported changed receipt: ' + operation
    )
    const retained = await reference(js("!!p.querySelector('.version-preview')"))
    record[scene] = { revision: rev(), rows: document(), retainedPreviewAfterCommit: retained }
    if (retained) {
      // Electron can receive its own revision event during save and leave the old
      // preview onscreen. The graph has advanced exactly once. Never replay the write.
      await capture('durable-with-retained-preview-' + scene)
      await button('取消预览')
      await rr(js("!p.querySelector('.version-preview')"), 'dismiss obsolete preview')
      assert.equal(rev(), revision + 1)
    }
    return record[scene].rows
  }
  try {
    const total = count()
    await rclick('.album-more-trigger')
    await rr("!!document.querySelector('.album-versions-btn')", 'reference versions menu')
    captureOne(referenceWindow, 'electron-versions-menu')
    await rclick('.album-versions-btn')
    await ready()
    await rr(
      js(
        "p.querySelector('select').value==='albums' && p.querySelector('input').value==='Night Garden' && p.querySelectorAll('.version-list li').length===2 && p.innerText.includes('1 项已选')"
      ),
      'correct initial scope, query and concrete selection'
    )
    await capture('open')
    await label('夜航首版')
    let rows = await edit('修改版本标签', 'label')
    const a = rows.find((r) => r.label === '夜航首版').sources[0]
    await checkboxes([0, 1])
    await label('再版')
    rows = await edit('关联为不同版本', 'family')
    let f = rows.find((r) => r.versions)
    assert.equal(f.versions.length, 2)
    const b = rows.find((r) => r.sources && !r.sources.includes(a)).sources[0]
    assert.notEqual(a, b)
    await checkboxes([1])
    rows = await edit('设为偏好版本', 'prefer-version')
    assert.equal(
      rows.find((r) => r.versions).preferredVersion,
      rows.find((r) => r.sources?.includes(b)).id
    )
    await checkboxes([0])
    await button('播放偏好版本')
    await rr(
      "!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')",
      'preferred homonym playing'
    )
    await rclick('.player-bar .btn-play[aria-label=暂停]')
    const queue = refDb
      .prepare('SELECT id,total_count FROM queues ORDER BY created_at DESC LIMIT 1')
      .get()
    assert.equal(queue.total_count, 2)
    record.preferredQueue = refDb
      .prepare('SELECT track_id FROM queue_entries WHERE queue_id=? ORDER BY position')
      .all(queue.id)
      .map((r) => r.track_id)
    await reference(js("p.querySelector('.version-list li button:last-child').click()"))
    await rr(
      js("p.querySelector('section[aria-label=来源曲序] ol')?.children.length===50"),
      'full source paged track order'
    )
    await button('下一页曲目')
    await rr(
      js("p.querySelector('section[aria-label=来源曲序] ol')?.innerText.includes('Take 050')"),
      'second source-detail page'
    )
    await checkboxes([0, 1])
    rows = await edit('关联为同版本的多个来源', 'merge')
    assert.equal(rows.filter((r) => r.sources).length, 1)
    assert.deepEqual(rows[0].sources, [a, b])
    await checkboxes([1])
    rows = await edit('设为偏好来源', 'prefer-source')
    assert.equal(rows[0].preferredSource, b)
    rows = await edit('清除偏好', 'clear')
    assert.equal(rows[0].preferredSource, null)
    rows = await edit('拆分所选来源', 'split')
    assert.equal(rows.filter((r) => r.sources?.length === 1).length, 2)
    await checkboxes([0, 1])
    assert.deepEqual(await edit('撤回所选人工关系', 'reset'), [])
    assert.equal(count(), total)
    record.originalSources = [a, b]
    writeFileSync(join(output, 'versions-source-result.json'), JSON.stringify(record, null, 2))
    if (process.env.TWILIGHT_GPUI_VERIFY_VERSIONS === '1') {
      await button('返回')
      await rclick('.album-sources-trigger')
      const release = '.album-metadata-dialog[open] .album-versions'
      const nestedAction =
        'Array.from(document.querySelectorAll(' +
        JSON.stringify(release + ' button') +
        ')).find(b=>b.textContent.trim()==="管理播放版本关系")'
      await rr('!!(' + nestedAction + ')', 'reference release sources manager action')
      await reference('(' + nestedAction + ').click()')
      await ready()
      await rr(
        js(
          "p.querySelector('select').value==='albums' && !p.querySelector('input').value && p.innerText.includes('0 项已选')"
        ),
        'nested manager does not inherit the album-header query'
      )
      await capture('nested')
      await button('返回')
      await rr(
        '!!document.querySelector(' +
          JSON.stringify(release) +
          ') && !document.querySelector(' +
          JSON.stringify(root) +
          ')',
        'reference manager returns to release metadata'
      )
      captureOne(referenceWindow, 'electron-versions-parent')
    }
    return record
  } finally {
    core.close()
  }
}
