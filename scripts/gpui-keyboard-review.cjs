'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const [source, native, output] = process.argv.slice(2).map((p) => path.resolve(p))
const read = (dir, name) => JSON.parse(fs.readFileSync(path.join(dir, name + '.json'), 'utf8'))
const original = read(source, 'keyboard-actions')
const candidate = read(native, 'keyboard-actions')
assert.equal(original.hidden, true)
assert.equal(candidate.hidden, true)
assert.equal(candidate.backend, 'bridge-pcm')
assert.deepEqual(candidate.icons.clicks, [2, 1])
assert.equal(candidate.icons.disabledSkipped, true)
assert.equal(candidate.icons.explicitButtonClicks, 1)
for (const name of ['disabled-space', 'space-toggle-once', 'focused-next', 'queue-space-isolated', 'close-window']) {
  assert(original.cases.some((item) => item.case === name), name)
  assert(candidate.cases.some((item) => item.case === name), name)
}
assert(candidate.cases.some((item) => item.case === 'text-input-space-isolated'))
assert(candidate.cases.some((item) => item.case === 'text-input-tab-roundtrip' && item.returned))
for (const [name, playing, index] of [['space-playing', true, 0], ['next-focused', true, 2], ['queue-keyboard', false, 2]]) {
  const a = read(source, name).state
  const b = read(native, name).state
  assert.equal(a.playing, playing, name)
  assert.equal(b.playing, playing, name)
  assert.equal(a.queue.index, index, name)
  assert.equal(b.index, index, name)
}
const escape = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c])
const relative = (p) => path.relative(output, p).split(path.sep).join('/')
const image = (dir, name, label) => {
  const file = path.join(dir, name + '.png')
  assert(fs.existsSync(file), file)
  return `<figure><a href="${escape(relative(file))}"><img src="${escape(relative(file))}" alt="${escape(label)}"></a><figcaption>${escape(label)} · <a href="${escape(relative(path.join(dir, name + '.json')))}">状态读回</a></figcaption></figure>`
}
fs.mkdirSync(output, { recursive: true })
fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({ original, candidate }, null, 2))
fs.writeFileSync(path.join(output, 'review.html'), `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>播放与窗口快捷键 · Electron / GPUI</title><style>body{max-width:1900px;margin:auto;padding:28px;background:#15171c;color:#eceef2;font:16px/1.6 system-ui}h1,h2{line-height:1.25}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{display:block;width:100%}figcaption,p{color:#bfc7d4}a{color:#a4c6ff}section{margin:36px 0}</style><h1>播放与窗口快捷键</h1><p>左侧是原版完整 Electron 界面，右侧是 GPUI 主窗口。使用同一组 12 首曲目与 1264 × 727 视口；原生播放由内存 Bridge 处理。两侧均发送完整的按下与抬起事件。</p>` +
  [['space-playing', '空格播放'], ['next-focused', '聚焦下一首后用空格切歌'], ['queue-keyboard', '队列按钮处理空格，歌曲保持暂停']].map(([name, label]) => `<section><h2>${label}</h2><div class="pair">${image(source, name, 'Electron')}${image(native, name, 'GPUI')}</div></section>`).join('') +
  `<p>禁用的空格、带修饰键的空格和长按不切换播放。Ctrl+W 按关闭窗口设置发出一次请求；禁用时不请求关闭。原生另核对了文本输入焦点、图标按钮 Tab/Shift+Tab 顺序、Enter/Space 和禁用按钮跳过。</p><p><a href="receipt.json">两端操作记录</a> · <a href="${escape(relative(path.join(native, 'icon-focus.png')))}">图标按钮原生焦点帧</a></p></html>`)
console.log(output)
