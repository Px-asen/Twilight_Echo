'use strict'
// Assemble a portable, offline review for the first combined Windows history/settings/media batch.
// Jobs must have passed; an aborted job's old images are never evidence for its replacement.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const workspace = path.resolve(__dirname, '..')
const [one, two, out] = process.argv.slice(2).map((p) => path.resolve(p))
if (!one || !two || !out)
  throw Error('Expected first-run, repaired-run and new report directories.')
const cached = (s) => path.join(workspace, '.cache', s)
const read = (base, file) =>
  JSON.parse(fs.readFileSync(path.join(base, file), 'utf8').replace(/^\uFEFF/, ''))
const pass = (base, name) =>
  assert.equal(read(base, 'batch.json').jobs.find((j) => j.id === name)?.state, 'passed', name)
for (const id of ['build', 'podcasts', 'zones-independent', 'zones-group', 'zones-lifecycle'])
  pass(one, id)
for (const id of ['theme-stack-contract', 'build', 'history', 'settings']) pass(two, id)
const hDir = path.join(two, 'history-highlight'),
  sDir = path.join(two, 'settings')
const hRef = cached('parity/recent-main-20261125/reference'),
  sRef = path.join(two, 'settings-reference-fixed')
const podcastDir = path.join(one, 'podcasts'),
  podcastRef = cached('podcast-ui-reference-complete')
const zi = path.join(one, 'zones-independent'),
  zg = path.join(one, 'zones-group'),
  zl = path.join(one, 'zones-lifecycle')
const h = read(hDir, 'receipt.json'),
  s = read(sDir, 'native-result.json'),
  e = read(sRef, 'source-result.json')
const pod = read(podcastDir, 'receipt.json'),
  independent = read(zi, 'receipt.json'),
  group = read(zg, 'receipt.json')
assert.equal(read(hRef, 'original-interactions.json').checks, 'RECENT_TRACK_LOCATOR_OK')
assert.deepEqual(h.liveCounts, [203, 0, 1])
assert.equal(h.allIncludingUnavailable, 406)
assert.equal(h.audio.actual, 'bridge-pcm')
assert.equal(
  h.audio.displayTitle,
  'Recent track ' + h.native.selected.split('-').at(-1).padStart(3, '0')
)
assert.equal(s.reopenedTrack, 'Keep the music')
assert.equal(s.reopenedSettings.softwareVolume, e.volume)
assert.equal(s.reopenedSettings.language, e.language)
assert.equal(e.prompts.length, 7)
assert.equal(pod.initial.engine.position, 7)
assert.equal(pod.initial.engine.rate, 1.25)
assert.equal(pod.initial.engine.actualOutput, 'bridge-pcm')
assert.equal(pod.beforeReject.queue, pod.afterReject.queue)
assert.equal(pod.undoPage, 'allSongs')
assert.ok(pod.pcm.playedFrames > 0)
assert.equal(independent.livingFrames, 0)
assert.ok(independent.studyFrames > 0)
assert.deepEqual(group.bothArmMediaFrames, [96000, 96000])
const groups = [
  {
    key: 'history',
    label: '最近播放',
    title: '在完整历史中定位，再从选中行播放',
    caption:
      '原版是 405 行的 RecentPlaybackPage 组件；原生窗口还包含标题栏与播放器。原版夹具标为 FLAC，原生本地曲目是可解码的静音 WAV。两边按同一顺序比较，不把不同测试资料当成同一录音。',
    metrics: '405 首历史 · 202 首平台来源 · 203 首本地来源',
    scenes: [
      ['all', '全平台列表', '总数和时长覆盖整张列表，而非已挂载的首屏。', hRef, hDir],
      [
        'sources',
        '选择已注册的音源',
        '下拉菜单按实际注册音源列出本地、全平台和测试平台。',
        hRef,
        hDir
      ],
      [
        'filters',
        '筛选与排序',
        '最近播放默认按时间降序。平台记录在 DSD 筛选下为零，重置后恢复 202 首。',
        hRef,
        hDir
      ],
      [
        'located',
        '定位到第二页',
        '原版定位记录 339；GPUI 定位记录 338。定位没有改变当前歌曲、队列及播放状态。',
        hRef,
        hDir
      ],
      [
        'local-play',
        '从当前行载入本地队列',
        '实际点选 ' +
          h.audio.displayTitle +
          '，提交 203 首，实读内存音频 ' +
          h.audio.frames +
          ' 帧。另测含已停用音源时全平台保留 406 首。',
        null,
        hDir
      ]
    ]
  },
  {
    key: 'settings',
    label: '设置备份',
    title: '先确认，再覆盖设置',
    caption:
      'Electron 使用原组件及 CoreSettingsBackupService，文件选择与原生确认对话框使用隔离测试输入；原版确认问题另记入回执。GPUI 通过真实按钮确认或取消，然后从磁盘重开。',
    metrics: '四组独立重置 · 保留曲库与插件 · 恢复后音量 0.28',
    scenes: [
      ['backup', '备份入口', '设置文件与个人音乐数据是两个独立入口。', sRef, sDir],
      [
        'import',
        '确认导入后重读',
        '两端均读回 en-US。GPUI 重开后仍有 Keep the music，原音量 0.28 未被分组重置清除。',
        sRef,
        sDir
      ],
      [
        'confirm',
        '导入确认',
        '选择文件不会立即写入。原版使用系统确认框；这里展示原生 GPUI 确认窗口。',
        null,
        sDir
      ],
      ['invalid', '无效文件', '原版和原生均拒绝损坏的 JSON，不覆盖当前设置。', sRef, sDir],
      ['stale', '原设置已变化', '文件选中后音量发生变化，旧确认不再有效，须重新选择。', null, sDir]
    ]
  },
  {
    key: 'podcasts',
    label: '播客',
    title: '从一集续播，提交整份节目单',
    caption: '两端读取同一份隔离 RSS 和静音样本。第三集已听 31/32 秒，因此再次点它时从头播放。',
    metrics: '4 集 · 第 2 集从 7 秒以 1.25× 播放 · 损坏音源未替换队列',
    scenes: [
      [
        'middle-playing',
        '从第二集起播',
        '下一集顺序正确；GPUI 从已提交的 48 kHz 双声道 Bridge 实读 ' +
          pod.pcm.playedFrames.toLocaleString('zh-CN') +
          ' 帧。',
        podcastRef,
        podcastDir
      ],
      [
        'narrow-episodes',
        '窄窗口节目单',
        '620 像素的隐藏验收窗口，仍能找到每集的进度和操作按钮。',
        podcastRef,
        podcastDir
      ],
      [
        'notice-restored',
        '从另一页撤销退订',
        '恢复订阅后仍留在「所有歌曲」，没有强制打开详情或清掉进度。',
        podcastRef,
        podcastDir
      ]
    ]
  },
  {
    key: 'zones',
    label: '声区',
    title: '按目标发送音频，等待接收端确认',
    caption:
      '使用两个独立 TLS 内存接收器；验证传输、定位和停止确认，没有用真实扬声器或双 DAC 测量声学误差。',
    metrics:
      '书房 ' +
      independent.studyFrames.toLocaleString('zh-CN') +
      ' 帧 · 客厅 0 帧 · 两端从第 96,000 帧同步起播',
    scenes: [
      [
        'solo-playing',
        '独立书房播放',
        '界面仍选中客厅，书房才是实际的音频接收端。',
        cached('parity/zones-solo-controls-review'),
        zi
      ],
      [
        'group-seek',
        '同步组拖到 2 秒',
        '两个 48 kHz 接收端都确认从第 96,000 帧开始。',
        cached('parity/zones-group-transport-review'),
        zg
      ],
      [
        'member-offline',
        '断线后等待停止确认',
        '断线成员未经确认时，不允许误报已停止或已解组。',
        cached('parity/zones-live-accepted'),
        zl
      ]
    ]
  }
]
if (fs.existsSync(out)) throw Error('Choose a new report directory, not an existing delivery.')
fs.mkdirSync(path.join(out, 'frames'), { recursive: true })
const evidence = []
const esc = (s) =>
  String(s).replace(
    /[&<>"]/g,
    (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]
  )
function shot(file, id, side) {
  const b = fs.readFileSync(file)
  assert.equal(b.readUInt32BE(0), 0x89504e47)
  const name = 'frames/' + id + '-' + side + '.png'
  fs.writeFileSync(path.join(out, name), b)
  evidence.push({
    frame: name,
    source: path.relative(workspace, file).replaceAll('\\', '/'),
    size: [b.readUInt32BE(16), b.readUInt32BE(20)]
  })
  return (
    '<figure><figcaption>' +
    { electron: 'Electron 原版', gpui: 'GPUI 原生窗口' }[side] +
    '</figcaption><a href="' +
    name +
    '"><img loading="lazy" src="' +
    name +
    '" alt="' +
    id +
    ' · ' +
    side +
    '"></a></figure>'
  )
}
const html = groups
  .map(
    (g, i) =>
      '<section id="' +
      g.key +
      '"><div class=k>0' +
      (i + 1) +
      ' / ' +
      g.label +
      '</div><h2>' +
      g.title +
      '</h2><strong>' +
      esc(g.metrics) +
      '</strong><p>' +
      g.caption +
      '</p>' +
      g.scenes
        .map(
          ([key, title, desc, ref, native]) =>
            '<article><h3>' +
            esc(title) +
            '</h3><p>' +
            esc(desc) +
            '</p><div class="pair' +
            (ref ? '' : ' single') +
            '">' +
            (ref
              ? shot(path.join(ref, 'electron-' + key + '.png'), g.key + '-' + key, 'electron')
              : '') +
            shot(path.join(native, 'gpui-' + key + '.png'), g.key + '-' + key, 'gpui') +
            '</div></article>'
        )
        .join('') +
      '</section>'
  )
  .join('')
fs.writeFileSync(
  path.join(out, 'index.html'),
  '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Twilight Echo · Windows 四域实机验收</title><style>*{box-sizing:border-box}html{color-scheme:dark}body{margin:0;background:#171819;color:#ececed;font:16px/1.6 system-ui,sans-serif}main{max-width:1640px;margin:auto;padding:42px clamp(18px,4vw,72px)}a{color:#aecaff}h1,h2,h3{line-height:1.2;margin:.4em 0}h1{font-size:clamp(32px,4vw,52px)}h2{font-size:clamp(23px,3vw,34px)}.k{letter-spacing:.1em;color:#9dbbf1;font-size:12px}p{color:#c3c6cd;max-width:860px;margin:8px 0 18px}nav{display:flex;flex-wrap:wrap;gap:18px;margin:22px 0 36px}section{padding-top:22px;margin-bottom:52px;border-top:1px solid #46484c}article{margin:26px 0 38px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:14px;align-items:start}.pair.single{grid-template-columns:minmax(0,860px)}figure{margin:0}figcaption{font-size:13px;color:#a9b1bb;padding-bottom:5px}img{width:100%;height:auto;display:block}@media(max-width:760px){.pair{grid-template-columns:1fr}}</style><main><header><div class=k>TWILIGHT ECHO / WINDOWS x64</div><h1>播放器整批实机对照</h1><p>按操作比较原版和 GPUI，点击截图可看原始尺寸。四条路径来自同一批集成代码；修复启动解析栈之后只重验受影响的最近播放和设置路径。所有测试均在隔离资料和隐藏窗口中执行。</p></header><nav>' +
    groups.map((g) => '<a href="#' + g.key + '">' + g.label + '</a>').join('') +
    '<a href="evidence.json">数据与截图索引</a></nav>' +
    html +
    '</main></html>'
)
fs.writeFileSync(
  path.join(out, 'evidence.json'),
  JSON.stringify(
    {
      productionBase: path.basename(read(one, 'batch.json').source),
      repair: path.basename(read(two, 'batch.json').source),
      recent: h,
      settings: {
        sourceLanguage: e.language,
        prompts: e.prompts,
        restoredLanguage: s.reopenedSettings.language,
        retainedVolume: s.reopenedSettings.softwareVolume,
        retainedTrack: s.reopenedTrack
      },
      podcasts: {
        pcm: pod.pcm,
        position: pod.initial.engine.position,
        rate: pod.initial.engine.rate,
        undoPage: pod.undoPage
      },
      zones: {
        studyFrames: independent.studyFrames,
        livingFrames: independent.livingFrames,
        mediaFrames: group.bothArmMediaFrames
      },
      scenes: evidence
    },
    null,
    2
  )
)
console.log(evidence.length + ' frames; ' + out)
