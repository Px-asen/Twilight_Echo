'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const [source, native, output] = process.argv.slice(2).map((p) => path.resolve(p))
const read = (dir, name) => JSON.parse(fs.readFileSync(path.join(dir, name + '.json'), 'utf8'))
const original = read(source, 'queue-actions')
const candidate = read(native, 'result')
const final = read(native, 'playlist-saved')
assert(original.hidden && candidate.hidden && final.hidden)
assert.equal(candidate.backend, 'bridge-pcm')
for (const name of ['duplicateNext', 'duplicateTail', 'altMove', 'dragMove', 'membership', 'failedCreateRolledBack', 'retrySaved']) assert.equal(candidate[name], true, name)
assert.equal(final.playing, false)
assert.equal(original.playing, false)
assert.deepEqual(final.rows.map((r) => r.trackId), original.entries.map((r) => r.trackId))
assert.equal(new Set(final.rows.map((r) => r.entryId)).size, 14)
assert.equal(final.queue.selectedEntryId, final.rows[0].entryId)
const members = (rows, source) => rows.map((p) => ({ name: p.name, ids: source ? p.trackIds : p.items.map((i) => i.trackId) })).sort((a, b) => a.name.localeCompare(b.name))
assert.deepEqual(members(final.playlists, false), members(original.playlists, true))
const picker = read(native, 'playlist-picker').picker
assert.equal(picker.targetLabel, '02 · Tide · Mira Chen')
assert.deepEqual(picker.localPlaylists.map((p) => p.name), ['我收藏的音乐', 'Queue selection', 'Retry playlist'])
const escape = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c])
const rel = (p) => path.relative(output, p).split(path.sep).join('/')
const image = (dir, name, label) => {
  const png = path.join(dir, name + '.png')
  assert(fs.existsSync(png), png)
  return `<figure><a href="${escape(rel(png))}"><img src="${escape(rel(png))}" alt="${label}"></a><figcaption>${label} · <a href="${escape(rel(path.join(dir, name + '.json')))}">状态</a></figcaption></figure>`
}
fs.mkdirSync(output, { recursive: true })
fs.writeFileSync(path.join(output, 'receipt.json'), JSON.stringify({ original, candidate, queueOrder: final.rows.map((r) => r.trackId), memberships: members(final.playlists, false) }, null, 2))
const pairs = [
  ['queue-reordered', 'queue-reordered', '复制与重排保留当前曲目'],
  ['queue-picker', 'playlist-picker', '对所点曲目选择歌单'],
  ['queue-already-member', 'playlist-member', '已添加的歌单不可重复添加'],
  ['queue-create-error', 'playlist-error', '写入失败保留草稿'],
  ['queue-create-error-visible', 'playlist-error-bottom', '滚动后的错误与关闭入口'],
  ['queue-created', 'playlist-saved', '重试完成，队列保持暂停'],
  ['queue-cleared', 'queue-cleared', '清空队列后退出抽屉']
]
fs.writeFileSync(path.join(output, 'review.html'), `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>队列条目与歌单 · Electron / GPUI</title><style>body{max-width:1900px;margin:auto;padding:28px;background:#15171c;color:#eceef2;font:16px/1.6 system-ui}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{width:100%;display:block}section{margin:36px 0}a{color:#a4c6ff}figcaption,p{color:#bfc7d4}</style><h1>队列条目与歌单</h1><p>左侧为原版完整 Electron 窗口，右侧为 GPUI 生产控制器。1264 × 727、相同曲目顺序，两侧均隐藏。两首同名曲目属于不同艺人；操作的 a2 不是当前播放的 a1。</p><p>对照状态读回核对 14 个独立队列条目、原当前条目和四个歌单成员；错误文字来自各自存储层的注入故障。</p>` + pairs.map(([a, b, title]) => `<section><h2>${title}</h2><div class="pair">${image(source, a, 'Electron')}${image(native, b, 'GPUI')}</div></section>`).join('') + `<p><a href="receipt.json">完整操作记录与断言结果</a></p></html>`)
console.log(output)
