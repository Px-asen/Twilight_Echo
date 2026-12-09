'use strict'
// Drives the mounted original Vue form. The only changes injected between clicks are external SQLite conflicts.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
exports.exercise = async ({ out, sql, dbFile, reader, js, b, wait, snap, seen, key }) => {
  sql.exec(
    "INSERT INTO tracks VALUES('twin-track');INSERT INTO catalog_sources VALUES('twin-source','local','twin-track','twin-rec',NULL);"
  )
  sql.exec(fs.readFileSync(path.join(__dirname, 'fixtures/performance-editor.sql'), 'utf8'))
  const e = '.performance-editor',
    r = '.music-exploration'
  const dom = (src) => js('(()=>{' + src + '})()')
  const exists = (sel) => dom('return !!document.querySelector(' + JSON.stringify(sel) + ')')
  const text = (needle) =>
    dom(
      'return document.querySelector(".music-exploration")?.innerText.includes(' +
        JSON.stringify(needle) +
        ')'
    )
  const shot = async (n, sel) => {
    await dom(
      'document.querySelector(' + JSON.stringify(sel) + ').scrollIntoView({block:"center"})'
    )
    await snap(n)
  }
  const press = async (sel) => {
    await wait(() => exists(sel + ':not(:disabled)'))
    await dom('document.querySelector(' + JSON.stringify(sel) + ').click()')
  }
  const field = async (sel, v) =>
    dom(
      'const i=document.querySelector(' +
        JSON.stringify(sel) +
        ');i.value=' +
        JSON.stringify(v) +
        ';i.dispatchEvent(new Event("input",{bubbles:true}))'
    )
  const order = (id, db = sql) =>
    db
      .prepare(
        "SELECT to_id FROM music_exploration_relations e JOIN music_exploration_sets s ON s.id=e.set_id WHERE from_id=? AND kind='performance_recording' AND origin='manual' ORDER BY position"
      )
      .all(id)
      .map((i) => i.to_id)
  const row = async (title, label) => {
    const expr =
      '[...document.querySelectorAll(".relation-list li")].find(r=>r.querySelector(".entity-link").textContent.trim()===' +
      JSON.stringify(title) +
      ')'
    await wait(() => dom('return !!' + expr))
    await dom(
      '[...' +
        expr +
        '.querySelectorAll("button")].find(b=>b.textContent.trim()===' +
        JSON.stringify(label) +
        ').click()'
    )
  }
  const uiWork =
    "[...document.querySelectorAll('.exploration-search>ul button')].find(e=>e.innerText.includes('· 作品'))"
  await wait(() => dom('return !!' + uiWork))
  await dom(uiWork + '.click()')
  await wait(() => text('建立人工演绎'))
  await b('建立人工演绎')
  await field(e + ' input', 'x')
  await b('取消编辑')
  assert(!(await exists(e)))
  await b('建立人工演绎')
  await field(e + ' input', 'live')
  await field(e + ' form input', 'glass')
  const pickScope = (scope) =>
    dom(
      `const s=document.querySelector('.performance-editor select');s.value=${JSON.stringify(scope)};s.dispatchEvent(new Event('change',{bubbles:true}))`
    )
  await pickScope('catalog')
  await b('查找录音')
  await wait(() => text('下一页录音'))
  await b('下一页录音')
  await wait(() => text('13–14 / 14'))
  await shot('catalog', '.performance-editor nav')
  await pickScope('library')
  await b('查找录音')
  await wait(() => exists('[aria-label="加入录音 twin-rec"]'))
  const add = '[aria-label="加入录音 twin-rec"]'
  const remove = '[aria-label="移除录音 1"]'
  const recordings = () => dom('return document.querySelectorAll(".performance-editor ol>li").length')
  await press(add)
  await wait(async () => (await recordings()) === 1)
  await key(add, 'Enter', ['control'])
  assert.equal(await recordings(), 1, 'modified Enter must not activate the recording button')
  for (const [code, count] of [['Enter', 2], ['Space', 3]]) {
    await key(add, code)
    assert.equal(await recordings(), count, `${code} adds exactly one recording`)
  }
  await shot('keyboard-added-once', e + ' ol')
  await press(remove)
  await wait(async () => (await recordings()) === 2)
  for (const [code, count] of [['Enter', 1], ['Space', 0]]) {
    await key(remove, code)
    assert.equal(await recordings(), count, `${code} removes exactly one recording`)
  }
  await shot('keyboard-removed-once', e)
  fs.writeFileSync(path.join(out, 'keyboard-receipt.json'), JSON.stringify({
    hidden: true, foreground: false, input: 'webContents.sendInputEvent',
    documentFocusEmulated: true, modifiedEnter: 0, enterAdd: 1, spaceAdd: 1, enterRemove: 1, spaceRemove: 1
  }, null, 2))
  for (const id of ['twin-rec', 'noct-rec', 'twin-rec'])
    await press('[aria-label="加入录音 ' + id + '"]')
  await press('[aria-label="上移录音 3"]')
  await press('[aria-label="下移录音 2"]')
  await press('[aria-label="移除录音 2"]')
  await press('[aria-label="加入录音 noct-rec"]')
  await shot('draft', e + ' ol')
  await shot('picker', e + ' .picker-list')
  await b('保存人工演绎')
  await wait(() => text('人工演绎已保存。'))
  const id = seen['exploration.performance.save'].entity.id
  assert.deepEqual(order(id), ['twin-rec', 'twin-rec', 'noct-rec'])
  await row('live', 'live')
  await wait(() => text('编辑此人工演绎'))
  await b('编辑此人工演绎')
  await wait(() => exists('[aria-label="上移录音 3"]'))
  await shot('current', e + ' ol')
  await b('取消编辑')
  await b('返回上一层')
  await wait(() => text('建立人工演绎'))
  await row('live', '编辑演绎')
  await wait(() => exists('[aria-label="上移录音 3"]'))
  await press('[aria-label="上移录音 3"]')
  sql.exec('UPDATE music_exploration_state SET revision=revision+1')
  await b('保存人工演绎')
  await wait(() => text('关系已变化，编辑内容已保留'))
  await shot('conflict', r + ' [role=alert]')
  await b('重新读取关系')
  await wait(() => exists(e + ' form button:not(:disabled)'))
  sql.exec(
    "CREATE TRIGGER fail_submit BEFORE INSERT ON music_exploration_relations WHEN NEW.kind='performance_recording' BEGIN SELECT RAISE(ABORT,'fixture storage unavailable');END"
  )
  await b('保存人工演绎')
  await wait(() => text('提交结果未确认'))
  assert.deepEqual(order(id), ['twin-rec', 'twin-rec', 'noct-rec'])
  sql.exec('DROP TRIGGER fail_submit')
  await b('重新读取关系')
  await wait(() => exists('.unknown-receipt button:not(:disabled)'))
  await shot('uncertain', '.unknown-receipt')
  await b('已核对关系，允许手动提交')
  await b('保存人工演绎')
  await wait(() => text('人工演绎已保存。'))
  const disk = new (require('node:sqlite').DatabaseSync)(dbFile)
  assert.deepEqual(order(id, disk), ['twin-rec', 'noct-rec', 'twin-rec'])
  disk.close()
  await row('live', '删除演绎')
  await shot('delete', '.delete-confirmation')
  await b('保留演绎')
  assert.equal(order(id).length, 3)
  await row('live', '删除演绎')
  await b('确认删除演绎')
  await wait(() => text('人工演绎已删除；录音仍保留。'))
  await shot('deleted', r + ' > header')
  assert.deepEqual(order(id), [])
  assert.equal(reader.detail({ entityId: id }).entity.id, id)
  fs.writeFileSync(
    path.join(out, 'receipts.json'),
    JSON.stringify(
      {
        id,
        work: 'noct-work',
        create: ['twin-rec', 'twin-rec', 'noct-rec'],
        edit: ['twin-rec', 'noct-rec', 'twin-rec'],
        deleteEdges: 0
      },
      null,
      2
    )
  )
}
