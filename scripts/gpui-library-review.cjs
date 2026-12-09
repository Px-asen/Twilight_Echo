'use strict'
// Assemble only completed native runs; retain the full, unmasked source and native frames.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const root = path.resolve(__dirname, '..')
const evidence = path.join(root, '.cache/parity')
const output = path.resolve(process.argv[2] || path.join(root, 'dist/gpui-library-review-20261125'))
const read = (p) => JSON.parse(fs.readFileSync(path.join(evidence, p), 'utf8'))
const paths = {
  table: 'catalog-table-verified/native',
  source: 'catalog-table-original/reference',
  folders: 'folder-collections',
  volume: 'volume-dial',
  journal: 'analytics-journal-20261125',
  files: 'catalog-file-actions',
  online: 'online-catalog'
}
const catalog = read(paths.table + '/receipt.json'),
  folders = read(paths.folders + '/native/playback.json'),
  volume = read(paths.volume + '/native/gpui.json')
assert.deepEqual(catalog.selectionQueued, ['a2', 'a3'])
assert.equal(catalog.keyboardPlayback.total, 6)
assert.deepEqual(folders.persistedQueue, ['b', 'd', 'a'])
assert.equal(volume.reopened, 0.48)
const journal = read(paths.journal + '/comparison.json')
assert.equal(journal.matchingRhythmDates, 90)
assert.equal(journal.matchingCalendarPageDates, 31)
const removal = read(paths.files + '/native/removal-readback.json'),
  online = read(paths.online + '/native/playback.json')
assert.deepEqual(removal.recordCounts, [2, 2, 1, 0])
assert.deepEqual(online.queue, ['blue', 'local', 'red'])
const areas = [
  {
    id: 'file-actions',
    title: '移除与恢复',
    detail:
      '先取消，再分别检验部分失败和成功。两条同名录音对应两个文件，回收边界拒绝的文件仍留在库内；普通移除没有删除 WAV。排除记录数依次为 2、取消清除后仍为 2、恢复一项后 1、清除剩余记录后 0。回收成功/失败的回执来自可控测试接口，没有调用系统回收站。',
    source: paths.files + '/reference',
    target: paths.files + '/native',
    cases: [['removed', '相同的两条排除记录']],
    extra: [
      ['confirm-trash', '回收站确认'],
      ['partial-trash', '一个成功、一个仍被占用'],
      ['confirm-library', '仅从库内移除'],
      ['library-success', '回到曲库并显示处理结果'],
      ['confirm-clear', '清除记录前确认']
    ]
  },
  {
    id: 'online',
    title: '全库网络搜索',
    detail:
      '同一检索保留三份录音的来源；点击蓝录音室的结果后，实际打开 blue.wav，按 blue → local → red 入队。故障及迟到的提供者不能替换已显示的正确录音。源端与原生均使用隔离测试音源。',
    source: paths.online + '/reference',
    target: paths.online + '/native',
    cases: [
      ['off', '仅本地'],
      ['no-provider', '没有启用的音源'],
      ['partial', '部分音源失败'],
      ['failed', '在线音源均失败']
    ],
    extra: [['playing', '播放实际点击的音源']]
  },

  {
    id: 'songs',
    title: '歌曲表',
    detail:
      '用空格选择、回车播放。“02 · Tide”是两条不同的录音；加入队列后读回 a2、a3。筛到 44.1 kHz 后剩六首，回车从 a2 开始播放。',
    source: paths.source,
    target: paths.table,
    cases: [
      ['table', '曲库'],
      ['selection', '选中一首'],
      ['two', '选中两条同名录音'],
      ['filters', '筛选器'],
      ['filtered', '44.1 kHz']
    ],
    extra: [
      ['track-info', '从标题打开歌曲信息'],
      ['offscreen', '当前歌曲在视口外'],
      ['located', '定位到当前歌曲']
    ]
  },
  {
    id: 'folders',
    title: '文件夹',
    detail:
      '搜索成员可以找回它的各级目录。进入 100%_Live 后只读到三首，未串入 100XXLive。播放顺序为 b → d → a，引擎打开了 b.wav。',
    source: paths.folders + '/reference',
    target: paths.folders + '/native',
    cases: [
      ['grid', '目录'],
      ['detail', '目录中的曲目'],
      ['search', '从曲名找目录']
    ]
  },
  {
    id: 'volume',
    title: '播放条音量',
    detail:
      '滚轮、Home、方向键和 Unity 操作后的引擎读数为 73%、0%、1%、100%。设备上限为 48% 时，Unity 只调到 48%；重开配置不变。',
    source: paths.volume + '/reference',
    target: paths.volume + '/native',
    cases: [
      ['opened', '70% · 打开'],
      ['wheel', '73% · 滚轮'],
      ['silent', '0% · Home'],
      ['one', '1% · 方向键'],
      ['unity', '100% · Unity'],
      ['closed', 'Esc · 收起']
    ],
    extra: [
      ['ceiling', '输出上限 48%'],
      ['reordered', '播放条按钮换位']
    ]
  },
  {
    id: 'journal',
    title: '听歌统计',
    detail: '按同一 UTC 日期对照累计收听、90 天明细和全年日历。切换曲线区间，不应改变累计榜单。',
    source: paths.journal,
    target: paths.journal,
    cases: [
      ['overview', '总览'],
      ['ninety-days', '90 天'],
      ['calendar-page-two', '日历第二页']
    ]
  }
]
const frames = path.join(output, 'frames')
fs.mkdirSync(frames, { recursive: true })
function asset(dir, name, dest) {
  fs.copyFileSync(path.join(evidence, dir, name), path.join(frames, dest))
  return 'frames/' + dest
}
function image(area, dir, state, key) {
  const src = asset(dir, key + '-' + state + '.png', area + '-' + key + '-' + state + '.png')
  return (
    '<a href="' +
    src +
    '"><img loading="lazy" alt="' +
    (key === 'gpui' ? 'GPUI' : 'Electron') +
    '" src="' +
    src +
    '"></a>'
  )
}
function section(a) {
  let figures = a.cases
    .map(
      ([state, title], i) =>
        '<details ' +
        (!i ? 'open' : '') +
        '><summary>' +
        title +
        '</summary><div class="pair"><figure>' +
        image(a.id, a.source, state, 'electron') +
        '<figcaption>Electron · 原版组件</figcaption></figure><figure>' +
        image(a.id, a.target, state, 'gpui') +
        '<figcaption>GPUI · Windows 实机</figcaption></figure></div></details>'
    )
    .join('')
  if (a.extra)
    figures +=
      '<details><summary>原生操作细节</summary><div class="pair">' +
      a.extra
        .map(
          ([state, title]) =>
            '<figure>' +
            image(a.id, a.target, state, 'gpui') +
            '<figcaption>' +
            title +
            '</figcaption></figure>'
        )
        .join('') +
      '</div></details>'
  return (
    '<section id="' +
    a.id +
    '"><h2>' +
    a.title +
    '</h2><p>' +
    a.detail +
    '</p>' +
    figures +
    '</section>'
  )
}
areas.push({
  id: 'people',
  title: '人物与作品',
  detail:
    '切换范围、翻页、查看演绎详情。库内范围共有十三个实体，包含已保存的外部目录时为十五个；同名作品和演绎保留不同 ID。含过期与数据变化后重新读取的画面。',
  source: 'people-search/reference',
  target: 'people-search/accepted',
  cases: [
    ['library', '库内参与内容'],
    ['next', '库内第二页'],
    ['catalog', '含外部目录缓存'],
    ['performance', '打开演绎详情'],
    ['stale', '读取后数据变更'],
    ['expired', '缓存过期'],
    ['retried', '重新读取']
  ]
})
const order = ['songs', 'folders', 'file-actions', 'online', 'people', 'volume', 'journal']
areas.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id))
const survey = path.join(evidence, 'live-route-review-v2-20261125')
const routes = JSON.parse(fs.readFileSync(path.join(survey, 'routes.json'), 'utf8'))
assert.equal(routes.length, 22)
assert(!routes.some((r) => r.navigationError))
const navigation = path.join(output, 'navigation')
fs.mkdirSync(navigation, { recursive: true })
for (const name of fs
  .readdirSync(survey)
  .filter((n) => n.endsWith('.png') || n === 'index.html' || n === 'routes.json')) {
  fs.copyFileSync(path.join(survey, name), path.join(navigation, name))
}
const creditDir = path.join(evidence, 'playing-credits-final-20261125')
const creditOut = path.join(output, 'credits')
fs.mkdirSync(creditOut, { recursive: true })
for (const name of fs
  .readdirSync(creditDir)
  .filter((n) => n.endsWith('.png') || n.endsWith('.json') || n === 'review.html'))
  fs.copyFileSync(path.join(creditDir, name), path.join(creditOut, name))
const content = areas.map(section).join('')
fs.writeFileSync(
  path.join(output, 'index.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Twilight Echo · Windows 迁移实录</title><style>*{box-sizing:border-box}html{scroll-behavior:smooth}body{max-width:1550px;margin:auto;padding:42px clamp(16px,4vw,64px);font:16px/1.65 system-ui,"Microsoft YaHei",sans-serif;background:#fafaf8;color:#262724}header{border-top:4px solid #292f34;padding-top:22px}small{color:#61706e;letter-spacing:.08em}h1{font-size:clamp(30px,4vw,55px);line-height:1.12;margin:10px 0 18px}h2{font-size:28px;margin:0}p{max-width:75ch;margin:.5em 0 1.2em;color:#495156}nav{display:flex;flex-wrap:wrap;gap:1.3em}a{color:#155c58;text-underline-offset:3px}section{border-top:1px solid #cbd2cf;margin:2.5rem 0;padding:1.5rem 0}details{border-bottom:1px solid #dde1dd}summary{padding:.7em 0;cursor:pointer;font-weight:650}.pair{display:grid;grid-template-columns:1fr 1fr;gap:14px;margin:10px 0 18px}figure{margin:0;min-width:0}img{width:100%;height:auto;display:block;border:1px solid #d4d9d8}figcaption{font-size:13px;color:#555f64;margin:.35em 0}@media(max-width:680px){.pair{grid-template-columns:1fr}}</style><header><small>TWILIGHT ECHO / WINDOWS</small><h1>曲库与播放 · 实机对照</h1><p>左侧是隐藏 Electron 窗口里的原版组件，右侧是 GPUI 本机渲染。点击图片看原始帧。原版组件不含完整应用外壳，不能按整窗像素差判断功能等价。音频回读使用内存 Bridge，不占用扬声器。</p><p><a href="navigation/index.html">浏览 22 个整机入口</a> · <a href="navigation/contact.png">查看导航缩略图</a> · <a href="credits/review.html">播放页的七种文字与背景对照</a></p><nav>${areas.map((a) => '<a href="#' + a.id + '">' + a.title + '</a>').join('')}</nav></header>${content}<a href="readback.json">查看队列、引擎与设置读回</a></html>`
)
fs.writeFileSync(
  path.join(output, 'readback.json'),
  JSON.stringify({ catalog, folders, volume, journal, removal, online }, null, 2)
)
console.log(path.join(output, 'index.html'))
