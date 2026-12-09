'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const [ref, nat] = process.argv.slice(2).map(p => path.resolve(p))
const read = (dir, file) => JSON.parse(fs.readFileSync(path.join(dir, file), 'utf8'))
const inline = fs.existsSync(path.join(nat, 'inline-receipt.json'))
const rn = inline ? 'inline-receipt.json' : 'receipt.json'
const nn = inline ? 'inline-receipt.json' : 'folder-receipt.json'
const r = read(ref, rn), n = read(nat, nn)
if (inline) {
  assert.equal(r.version, n.version)
  assert.deepEqual(r.before.slice(0, 2), ['true', 'true'])
  assert.deepEqual(n.before, [true, true])
  assert.deepEqual(r.after, [false, false])
  assert.deepEqual(r.after, n.after)
  assert.deepEqual(r.writes, [{ video: '49011', folder: '41001', add: false }])
  assert.deepEqual(n.sourceFolderAfter, r.sourceFolderAfter)
  assert.equal(n.nativeRemainingRows, 1)
  assert(r.parentRowNotActivated && n.currentEntryUnchanged && n.rowSelectionUnchanged)
} else {
  assert.equal(r.version, n.installed)
  assert.equal(n.pcm.id, r.selected)
  assert.equal(r.mediaPart.index, 2)
  assert.equal(n.pcm.queue[1], r.selected)
  assert(n.pcm.peak > .005 && Math.abs(n.pcm.frequency - 784) < 16)
  assert.equal(n.afterRemoveP2.length, 1)
  assert.deepEqual(n.afterAddP1, n.first)
  assert.deepEqual(r.writes.map(w => w.add), [false, true])
}
const prefix = path.relative(nat, ref).split(path.sep).join('/') + '/'
const names = inline ? [['inline-collected', '展开：P1、P2 共用收藏状态'], ['inline-removed', '点 P2 心形：整个视频移除，另一首保留']] : [['collection-shelf', '收藏夹列表'], ['collection-folded', '默认收起'], ['collection-parts', '展开分 P'], ['collection-p2-playing', '选中第二段'], ['collection-filter', '搜索命中 P2 自动展开'], ['collection-cleared', '清空查询后恢复折叠'], ['collection-restored', '恢复收藏并重开']]
const title = inline ? '点 P2 的心形，取消整个视频的收藏' : '收藏夹：从一个视频到可播放的分 P'
const link = (src, caption) => `<a href="${src}"><img src="${src}" alt="${caption}" loading=lazy></a>`
const html = names.map(([name, desc]) => {
  assert(fs.existsSync(path.join(ref, name + '.png')) && fs.existsSync(path.join(nat, 'gpui-' + name + '.png')))
  return `<section><h2>${desc}</h2><div>${link(prefix + name + '.png', 'Electron')}${link('gpui-' + name + '.png', 'GPUI')}</div></section>`
}).join('')
fs.writeFileSync(path.join(nat, 'index.html'), `<!doctype html><html lang=zh-CN><meta charset=utf-8><title>Bilibili 0.1.18 · 收藏夹与分 P</title><style>body{font:16px/1.6 system-ui;background:#f6f5f2;color:#202023;max-width:1480px;margin:3% auto}section{margin:2rem 0}section div{display:grid;grid-template-columns:1fr 1fr;gap:8px}img{width:100%;display:block}</style><h1>${title}</h1><p>左：原版 Electron 组件，右：完整 GPUI 主窗。<a href="${prefix}${rn}">原版选择与写入</a> · <a href="${nn}">原生结果与读回</a></p>${html}</html>`)
console.log(title, '·', names.length, 'paired states')
