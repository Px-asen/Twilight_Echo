'use strict'
// Compare accepted form state and SQLite receipts; gallery links point at the unmodified window frame.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const root = path.resolve(process.argv[2])
const directories = {
  reference: path.resolve(process.argv[3] || path.join(root, 'reference')),
  native: path.resolve(process.argv[4] || path.join(root, 'native'))
}
const load = (dir, stem) =>
  JSON.parse(fs.readFileSync(path.join(directories[dir], stem + '.json'), 'utf8'))
const a = load('reference', 'receipts'),
  b = load('native', 'receipts')
for (const k of ['work', 'create', 'edit', 'deleteEdges']) assert.deepEqual(a[k], b[k])
assert.equal(b.songsReachable, true)
const rows = [
  ['catalog', '缓存录音翻页', '13–14 / 14'],
  ['current', '沿关系进入人工演绎', '编辑人工演绎'],
  ['draft', '三条有序乐章', '新建人工演绎'],
  ['picker', '同名录音按 ID 区分', 'twin-rec'],
  ['conflict', '写入冲突，草稿保留', '关系已变化，编辑内容已保留'],
  ['uncertain', '核对后手动再次提交', '上次提交结果未知'],
  ['delete', '删除前确认 / 保留', '原录音与作品仍保留'],
  ['deleted', '仅移除人工关系', '人工演绎已删除；录音仍保留。']
]
if (fs.existsSync(path.join(directories.reference, 'keyboard-receipt.json'))) {
  const source = load('reference', 'keyboard-receipt')
  for (const key of ['enterAdd', 'spaceAdd', 'enterRemove', 'spaceRemove']) assert.equal(source[key], 1)
  assert.equal(source.modifiedEnter, 0)
  assert.equal(load('native', 'gpui-keyboard-added-once').read.view.state.editor.recordings.length, 3)
  assert.equal(load('native', 'gpui-keyboard-removed-once').read.view.state.editor.recordings.length, 0)
  rows.push(['keyboard-added-once', 'Enter / 空格每次只加入一条', '新建人工演绎'],
    ['keyboard-removed-once', 'Enter / 空格每次只移除一条', '新建人工演绎'])
}
for (const [n, _, phrase] of rows) {
  const e = load('reference', 'electron-' + n),
    g = load('native', 'gpui-' + n).read.view
  assert(e.text.includes(phrase), n)
  const st = g.state
  switch (n) {
    case 'catalog':
      assert.equal(st.picker.total, 14)
      assert.equal(st.picker.offset, 12)
      assert(st.picker.items.every((i) => !i.inLibrary))
      break
    case 'current':
      assert.equal(st.detail.entity.id, b.id)
      assert.equal(st.editor.id, b.id)
      break
    case 'draft':
      assert.deepEqual(
        st.editor.recordings.map((r) => r.id),
        a.create
      )
      assert.equal(st.editor.title, 'live')
      break
    case 'picker':
      assert.deepEqual(
        st.picker.items.map((r) => r.id),
        ['noct-rec', 'twin-rec']
      )
      assert.equal(st.picker.items[0].title, st.picker.items[1].title)
      break
    case 'conflict':
      assert(st.blocked && !st.uncertain)
      assert.deepEqual(
        st.editor.recordings.map((r) => r.id),
        a.edit
      )
      break
    case 'uncertain':
      assert(st.uncertain && g.ready && !g.canSave)
      break
    case 'delete':
      assert.equal(st.deleteId, b.id)
      break
    case 'deleted':
      assert.equal(st.notice, phrase)
      assert.equal(st.deleteId, null)
      break
  }
}
const relative = dir => path.relative(root, directories[dir]).replaceAll(path.sep, '/')
const img = (dir, p, n) =>
  `<a href="${relative(dir)}/${p}-${n}.png"><img src="${relative(dir)}/${p}-${n}.png" alt="${p} · ${n}"></a>`
fs.mkdirSync(root, { recursive: true })
fs.writeFileSync(
  path.join(root, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset=utf-8><title>人工演绎：原版与 GPUI 实机对照</title><style>body{background:#171a1f;color:#f1f2f4;font:16px/1.6 system-ui;margin:3vw}h1{font-size:2.4em}p{max-width:76ch;color:#c8ccd6}.pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}img{width:100%}a{color:#b6caff}figure{margin:0}figcaption{margin-bottom:6px;color:#b9c0ce}</style><h1>按录音身份编辑演绎</h1><p>两条录音同名同艺人，界面通过明确 ID 选择。创建顺序 B、B、A，调整后 B、A、B；过期提交保留草稿，存储故障要求核对，不会自动重试。点图查看原始窗口。原版运行 Vue 原组件和原数据库，GPUI 运行完整桌面。两边均为 1264 × 727 隐藏窗口。</p>${rows.map(([n, t]) => `<section><h2>${t}</h2><div class=pair><figure><figcaption>Electron 原版组件</figcaption>${img('reference', 'electron', n)}</figure><figure><figcaption>GPUI 原生桌面</figcaption>${img('native', 'gpui', n)}</figure></div></section>`).join('')}<p><a href="${relative('reference')}/receipts.json">原版写入回读</a> · <a href="${relative('native')}/receipts.json">原生写入回读</a> · <a href="${relative('native')}/gpui-songs-after-detail.png">展开详情后滚至歌曲行</a></p></html>`
)
