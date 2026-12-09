'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const out = path.resolve(process.argv[2])
const read = (file) => JSON.parse(fs.readFileSync(path.join(out, file), 'utf8'))
const source = read('reference-data.json')
const daily = read('native-ninety-days.json')
const year = read('native-calendar-page-two.json')
const plays = year.footprint.reduce((total, row) => total + row.plays, 0)
assert.equal(plays, 5)
assert.equal(daily.totalSeconds, 3720)
assert.equal(daily.trackCount, 1)
assert.equal(daily.rhythm.rangeDays, 90)
assert.equal(daily.scenes['journal-daily-rows'].length, 91)
assert.equal(year.scenes['journal-calendar-page-2'].length, 31)
function compare(rows, values) {
  assert.equal(rows.length, values.length)
  values.forEach((d, i) => {
    const rounded = Math.round(d.seconds)
    const text = rounded < 60 ? rounded + '秒' : Math.floor(rounded / 60) + '分钟'
    assert(rows[i].includes(d.dayKey) && rows[i].includes(text), rows[i])
  })
}
compare(source.rhythm, daily.rhythm.days)
compare(source.footprint, year.footprint.toReversed().slice(31, 62))
const states = [
  ['overview', '累计与榜单', '5 次播放、1 首录音、3,720 秒；图形默认为最近 30 天。'],
  [
    'ninety-days',
    '90 天每日明细',
    '90 个 UTC 日期逐行核对，包括 8 月 28 日的 5 分钟以及没有记录的日期。'
  ],
  [
    'calendar-page-two',
    '全年日历的第二页',
    '31 个 UTC 日期从 10 月 25 日向前排列；没有聆听记录的日期显示零时长。'
  ]
]
const pair = ([name, title, desc]) => {
  const files = ['electron', 'gpui'].map((p) => p + '-' + name + '.png')
  const sizes = files.map((f) => {
    const b = fs.readFileSync(path.join(out, f))
    return [b.readUInt32BE(16), b.readUInt32BE(20)]
  })
  assert.deepEqual(sizes[0], sizes[1])
  return (
    '<section><h2>' +
    title +
    '</h2><p>' +
    desc +
    '</p><div>' +
    files
      .map(
        (f, i) =>
          '<figure><figcaption>' +
          (i ? 'GPUI · Windows 原生窗口' : 'Electron · 原版 Vue 页面') +
          ' · ' +
          sizes[i].join(' × ') +
          '</figcaption><a href="' +
          f +
          '"><img src="' +
          f +
          '"></a></figure>'
      )
      .join('') +
    '</div></section>'
  )
}
const html =
  '<!doctype html><meta charset="utf-8"><title>听歌统计 · 实机对照</title><style>*{box-sizing:border-box}body{font:15px/1.5 "Segoe UI","Microsoft YaHei UI",sans-serif;background:#fafafa;color:#162034;margin:32px}h1,h2{margin-bottom:0}p{margin-top:4px;color:#425065}section{margin:28px 0 36px}div{display:grid;grid-template-columns:1fr 1fr;gap:18px}figure{min-width:0;margin:0}img{width:100%;height:auto;border:1px solid #c7cbd2}figcaption{margin-bottom:5px;font-size:13px}@media(max-width:900px){div{grid-template-columns:1fr}}</style><h1>听歌统计 · 实机对照</h1><p>点击截图查看原帧。Electron 显示原版统计页面；GPUI 带完整应用外壳。两个客户端使用相同 UTC 日期与聆听样本。</p>' +
  states.map(pair).join('')
fs.writeFileSync(path.join(out, 'review.html'), html)
fs.writeFileSync(
  path.join(out, 'comparison.json'),
  JSON.stringify(
    {
      seconds: daily.totalSeconds,
      plays,
      recordings: daily.trackCount,
      matchingRhythmDates: source.rhythm.length,
      matchingCalendarPageDates: source.footprint.length,
      calendarPage: 2,
      visualParity: 'review required; shell and styling differ'
    },
    null,
    2
  )
)
