'use strict'
// Build this comparison only from completed original-Electron and native-GPUI runs.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const root = path.resolve(__dirname, '..')
const base = path.join(root, '.cache/parity/online-dashboard')
const get = (name) => JSON.parse(fs.readFileSync(path.join(base, name), 'utf8'))
const source = get('reference/online-reference.json')
const native = get('native/online-native.json')
// A stopped Windows fixture can also be re-read independently, without reopening the player.
if (process.argv[2]) {
  const { DatabaseSync } = require('node:sqlite')
  const db = new DatabaseSync(path.resolve(process.argv[2]), { readOnly: true })
  try {
    const queues = db
      .prepare(
        "SELECT id, total_count, selected_entry FROM queues WHERE state='ready' AND json_extract(source_meta_json,'$.providerId')='meridian' ORDER BY created_at"
      )
      .all()
    const rows = queues.map((q) => {
      const entries = db
        .prepare('SELECT track_id,entry_id FROM queue_entries WHERE queue_id=? ORDER BY position')
        .all(q.id)
      const index = entries.findIndex((x) => x.entry_id === q.selected_entry),
        ids = entries.map((x) => x.track_id)
      return { total: q.total_count, index, selected: ids[index], ids }
    })
    assert.deepEqual(rows, source.commits)
    fs.writeFileSync(path.join(base, 'native/queue-readback.json'), JSON.stringify(rows, null, 2))
  } finally {
    db.close()
  }
}
assert.deepEqual(get('native/queue-readback.json'), source.commits)
assert.equal(source.initial.provider, native.source)
assert.equal(source.initial.songs.length, 6)
assert.equal(source.initial.lists.length, 6)
assert.equal(
  source.refreshed.songs[5],
  native.current,
  'the clicked row must be from the refreshed snapshot'
)
assert.equal(native.recommendedQueue, 12)
assert.equal(native.clickedIndex, 5)
assert.equal(native.repeatClickPaused, true)
assert.equal(native.playlistQueue, 211)
assert.equal(native.playlistIndex, 0)
const rows = [
  ['online-top', '推荐主卡与快捷入口'],
  ['online-shelves', '歌曲与歌单'],
  ['online-refresh', '刷新同一音源']
]
const section = rows.map(([k, title]) => {
  for (const side of ['reference', 'native'])
    assert(fs.existsSync(path.join(base, side, k + '.png')))
  return `<section><h2>${title}</h2><div>${[
    ['reference', 'Electron 原版'],
    ['native', 'GPUI 原生']
  ]
    .map(
      ([side, text]) =>
        `<figure><figcaption>${text}</figcaption><a href="${side}/${k}.png"><img alt="${text}：${title}" loading="lazy" src="${side}/${k}.png"></a></figure>`
    )
    .join('')}</div></section>`
})
fs.writeFileSync(
  path.join(base, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>在线首页 · Windows 实机对照</title><style>:root{color-scheme:dark;font-family:system-ui,sans-serif;background:#16181c;color:#eee}body{max-width:1600px;margin:auto;padding:40px 3.6vw}a{color:#aabeff}header p{max-width:58em;line-height:1.75}section{margin:40px 0}section div{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}figcaption{font-size:14px;margin-bottom:6px;color:#bac4cc}img{max-width:100%;display:block}@media(max-width:800px){section div{grid-template-columns:1fr}}</style><header><small>TWILIGHT ECHO / WINDOWS</small><h1>在线首页</h1><p>同一个测试音源、空本地曲库、1264 × 727。首页从音源读取 12 首推荐、展示前 6 首。刷新后点第 6 首，GPUI 队列仍为 12 首；再点同一首时暂停。点歌单后，队列变为该歌单的 211 首。测试使用本机回环 WAV 与 Bridge PCM。</p><p><a href="reference/online-reference.json">原版控件与 SQLite 队列</a> · <a href="native/online-native.json">原生播放读回</a> · <a href="native/queue-readback.json">223 个队列成员及顺序</a></p></header>${section.join('')}</html>`
)
console.log(path.join(base, 'review.html'))
