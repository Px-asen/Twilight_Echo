'use strict'
// Compare the original component's actual SQLite-backed states with the desktop's
// isolated native-window observations. Full untouched frames remain one click away.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const root = path.resolve(process.argv[2])
const read = (...f) => JSON.parse(fs.readFileSync(path.join(root, ...f), 'utf8'))
const labels = {
  library: '库内 · 首十条',
  next: '库内 · 第二页',
  catalog: '含外部目录缓存',
  performance: '同名作品与演绎 · 独立实体详情',
  stale: '版本变化 · 旧页不可继续',
  expired: '显示许可到期',
  retried: '重新读取'
}
const rows = [],
  geometry = {}
const compact = (xs) =>
  xs.map(({ id, kind, title, inLibrary, sourceCount }) => ({
    id,
    kind,
    title,
    inLibrary,
    sourceCount
  }))
function crop(folder, stem, rect) {
  const image = PNG.sync.read(fs.readFileSync(path.join(root, folder, stem + '.png')))
  const x = Math.max(0, Math.floor(rect[0] - 2)),
    y = Math.max(0, Math.floor(rect[1] - 2)),
    w = Math.min(image.width - x, Math.ceil(rect[2] + 4)),
    h = Math.min(image.height - y, Math.ceil(rect[3] + 4))
  assert(w > 0 && h > 0, 'empty crop ' + stem)
  const out = new PNG({ width: w, height: h })
  PNG.bitblt(image, out, x, y, w, h, 0, 0)
  fs.writeFileSync(path.join(root, stem + '-detail.png'), PNG.sync.write(out))
  return (
    '<a href="' +
    folder +
    '/' +
    stem +
    '.png"><img alt="' +
    stem +
    '" src="' +
    stem +
    '-detail.png"></a>'
  )
}
for (const [name, label] of Object.entries(labels)) {
  const a = read('reference', 'electron-' + name + '.json'),
    b = read('accepted', 'gpui-' + name + '.json')
  const expectedError = name === 'expired' ? '到期' : name === 'stale' ? '变化' : ''
  if (expectedError) {
    assert(
      a.text.includes(expectedError) && b.read.error.includes(expectedError) && b.read.page === null
    )
  } else {
    assert.equal(a.page.total, b.read.page.total)
    assert.equal(a.page.offset, b.read.page.offset)
    assert.deepEqual(compact(a.page.items), compact(b.read.page.items))
  }
  if (name === 'performance') {
    assert.equal(b.read.card.detail.entity.id, a.detail.entity.id)
    assert.equal(b.read.card.detail.entity.kind, 'performance')
  }
  const ar = [a.rect.x, a.rect.y, a.rect.width, a.rect.height],
    br = b.positions['people-card-bounds'][0]
  geometry[name] = { electron: ar, native: br }
  rows.push(
    '<section><h2>' +
      label +
      '</h2><div><figure><figcaption>Electron</figcaption>' +
      crop('reference', 'electron-' + name, ar) +
      '</figure><figure><figcaption>GPUI</figcaption>' +
      crop('accepted', 'gpui-' + name, br) +
      '</figure></div></section>'
  )
}
fs.writeFileSync(path.join(root, 'geometry.json'), JSON.stringify(geometry, null, 2))
fs.writeFileSync(
  path.join(root, 'review.html'),
  '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>人物与作品 · 搜索实机对照</title><style>body{margin:32px;background:#141516;color:#ececec;font:16px system-ui}h2{font-size:18px}section{margin:28px 0}section div{display:grid;grid-template-columns:1fr 1fr;gap:18px;align-items:start}figure{margin:0;min-width:0}figcaption{color:#aaa}img{width:100%;height:auto}a{color:#8cc1ff}</style><h1>人物与作品 · 搜索实机对照</h1><p>同为 1264 × 727。左侧为原版组件和原版 SQLite 查询，右侧为原生桌面。点击局部图可看整帧。</p>' +
    rows.join('') +
    '<p><a href="geometry.json">测量数据</a></p></html>'
)
