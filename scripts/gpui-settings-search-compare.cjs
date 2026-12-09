'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const dir = path.resolve(process.argv[2]),
  read = (f) => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'))
let html =
  '<!doctype html><meta charset="utf-8"><title>设置搜索 · 实机对照</title><style>body{max-width:1450px;margin:3rem auto;padding:1rem;background:#17191e;color:#edf0f4;font:16px system-ui}img{width:100%}section{display:grid;grid-template-columns:1fr 1fr;gap:12px}figure{margin:0}figcaption{margin:.6rem 0 1.4rem}</style><h1>设置搜索 → 直接用键盘修改</h1><p>在搜索框键入 previous，回车选中「上一首按钮行为」。不再点击，直接用 End 或 Home 改值。左：原版 Electron；右：GPUI 原生窗口。</p>'
const scenes = []
for (const mode of ['compact', 'desktop']) {
  const ref = read('reference/reference-' + mode + '.json'),
    native = read('native/native-' + mode + '.json')
  assert(
    native.hidden &&
      ref.highlight &&
      ref.hasFocus &&
      ref.focused === 'SELECT' &&
      ref.value === native.persisted
  )
  const delta = native.geometry.target.map((x, i) => x - ref.target[i])
  assert(delta.slice(0, 3).every((v) => Math.abs(v) <= 1) && Math.abs(delta[3]) <= 2)
  html += '<h2>' + mode + '</h2><section>'
  for (const state of ['results', 'selected']) {
    const images = []
    for (const [sub, prefix, label] of [
      ['reference', 'electron', 'Electron'],
      ['native', 'gpui', 'GPUI']
    ]) {
      const src = sub + '/' + prefix + '-' + mode + '-' + state + '.png'
      const img = PNG.sync.read(fs.readFileSync(path.join(dir, src)))
      images.push(img)
      html +=
        '<figure><a href="' +
        src +
        '"><img src="' +
        src +
        '"></a><figcaption>' +
        label +
        ' · ' +
        (state === 'results' ? '匹配结果' : '焦点已转移') +
        '</figcaption></figure>'
    }
    const [left, right] = images
    assert.equal(left.width, right.width)
    assert.equal(left.height, right.height)
    const joined = new PNG({ width: left.width * 2, height: left.height })
    PNG.bitblt(left, joined, 0, 0, left.width, left.height, 0, 0)
    PNG.bitblt(right, joined, 0, 0, right.width, right.height, left.width, 0)
    fs.writeFileSync(
      path.join(dir, 'paired-' + mode + '-' + state + '.png'),
      PNG.sync.write(joined)
    )
  }
  html += '</section>'
  scenes.push({
    mode,
    query: native.query,
    observedValue: native.persisted,
    keys: native.action,
    delta
  })
}
fs.writeFileSync(path.join(dir, 'review.html'), html)
fs.writeFileSync(path.join(dir, 'comparison.json'), JSON.stringify(scenes, null, 2))
