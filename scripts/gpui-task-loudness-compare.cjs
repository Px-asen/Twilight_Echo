'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { PNG } = require('pngjs')
const dir = path.resolve(process.argv[2]),
  native = process.argv[3] || 'native-accepted'
const read = (f) => JSON.parse(fs.readFileSync(path.join(dir, f), 'utf8'))
let html =
  '<!doctype html><meta charset="utf-8"><title>任务中心 · 响度分析</title><style>body{background:#14161b;color:#e8edf2;max-width:1080px;margin:4em auto;padding:1em;font:16px system-ui}img{width:100%}a{color:#95b9ff}</style><h1>从任务中心取消一次，再完成下一次</h1><p>左：原版 Electron 的通知面板和任务历史，使用可控的任务状态。右：原生 GPUI 的真实离线扫描；拍摄时只暂停第一次波形测量，不播放音频。每图下方链接保留完整窗口。</p>'
const samples = []
for (const [state, label] of [
  ['idle', '没有开始扫描'],
  ['running', '正在扫描'],
  ['cancelling', '正在取消'],
  ['cancelled', '已取消'],
  ['completed', '下一次扫描已完成']
]) {
  const src = read('reference/reference-' + state + '.json'),
    dst = read(native + '/native-' + state + '.json')
  assert.equal(src.badge, dst.badge, state + ' badge')
  assert.equal(dst.job?.state ?? 'idle', state)
  if (['completed', 'cancelled'].includes(state)) {
    assert.equal(src.records.length, 0)
    assert(dst.job.cleared)
    assert.equal(dst.notices.length, 1)
    assert(src.notice[0].message.includes(dst.notices[0].title))
    assert(src.notice[0].message.includes(dst.notices[0].message))
  } else if (state !== 'idle') {
    assert.equal(dst.job.total, 1)
    assert.equal(src.records.length, 1)
  }
  const files = ['reference/electron-' + state + '.png', native + '/gpui-' + state + '.png']
  const frames = files.map((f) => PNG.sync.read(fs.readFileSync(path.join(dir, f))))
  assert.equal(frames[0].width, frames[1].width)
  assert.equal(frames[0].height, frames[1].height)
  const w = 420,
    h = 510,
    j = new PNG({ width: w * 2, height: h })
  for (let i = 0; i < 2; i++) PNG.bitblt(frames[i], j, frames[i].width - w, 40, w, h, w * i, 0)
  fs.writeFileSync(path.join(dir, 'paired-' + state + '.png'), PNG.sync.write(j))
  html +=
    '<h2>' +
    label +
    '</h2><img src="paired-' +
    state +
    '.png"><p><a href="' +
    files[0] +
    '">Electron 整窗</a> · <a href="' +
    files[1] +
    '">GPUI 整窗</a></p>'
  samples.push({ state, source: src, native: dst })
}
assert.notEqual(samples[3].native.job.id, samples[4].native.job.id)
assert.equal(samples[4].native.job.processed, 1)
assert.equal(samples[4].native.job.failed, 0)
const { DatabaseSync } = require('node:sqlite')
const db = new DatabaseSync(path.join(dir, native, 'profile/data/twilight.sqlite'), {
  readOnly: true
})
try {
  const { replaygain_json: stored } = db
    .prepare('SELECT replaygain_json FROM track_ext WHERE track_id=?')
    .get('tone')
  const measured = JSON.parse(stored)
  assert(measured.trackLufs < -15 && measured.trackLufs > -17)
  assert(measured.truePeakDb < -11 && measured.truePeakDb > -13)
  assert(Math.abs(measured.trackGainDb + 18 + measured.trackLufs) < 0.02)
  fs.writeFileSync(
    path.join(dir, 'measurement.json'),
    JSON.stringify({ input: '440 Hz, 48000 Hz mono signed PCM16, 1 s', ...measured }, null, 2)
  )
  html += `<p>GPUI 实际写入隔离曲库：${measured.trackLufs} LUFS，真峰值 ${measured.truePeakDb} dBTP；取消的前一个任务处理了 0 首。</p>`
} finally {
  db.close()
}
fs.writeFileSync(path.join(dir, 'review.html'), html)
fs.writeFileSync(path.join(dir, 'results.json'), JSON.stringify(samples, null, 2))
