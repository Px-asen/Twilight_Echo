'use strict'
// Export representative full frames; each link leads to all exercised states and readbacks.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const root = path.resolve(process.env.TWILIGHT_EVIDENCE_ROOT || path.join(__dirname, '..'))
const out = path.resolve(process.argv[2] || path.join(root, 'dist/gpui-workflows-20261125'))
const cache = '.cache/parity/'
const pairs = [
  [
    '导入音乐',
    '取消只丢弃草稿；确认后按所选目录扫描。暂停、继续、重新打开和失败重试都跟踪同一个任务。',
    cache + 'local-import/source/electron-reopened-running.png',
    cache + 'local-import/native/gpui-reopened-running.png',
    cache + 'local-import/review.html',
    '14 组状态'
  ],
  [
    '人物与作品',
    '同一标签可以引用人物和作品，但不会把参与的录音加入队列。同名实体的偏好分别保存。',
    cache + 'people-personal/reference/electron-work-tag.png',
    cache + 'people-personal/native/gpui-work-tag.png',
    'dist/gpui-exploration-personal-review-20261125/index.html',
    '6 组状态'
  ],
  [
    '人工演绎',
    '保留重复录音与用户选择的顺序。遇到冲突先核对再提交，删除不会连带删除原录音。',
    cache + 'performance-editor/reference/electron-draft.png',
    cache + 'performance-editor/native/gpui-draft.png',
    cache + 'performance-editor/review.html',
    '8 组状态'
  ],
  [
    '主题与播放器',
    '六套出厂主题从外观设置立即应用，关闭进程后仍保留。对比使用相同的 12 首曲目和暂停状态。',
    cache + 'builtin-shell-reference/paper-light-open.png',
    cache + 'builtin-shells-verified-20261125/paper-light/open.png',
    cache + 'builtin-shells-verified-20261125/review.html',
    '6 套主题'
  ],
  [
    '极光首页',
    '侧栏展开时唱片架显示最近添加的四首，翻页后显示下一组；键盘切换活动页签会回到第一页。',
    cache + 'archive-home-polish/reference/electron-archive-discover.png',
    cache + 'archive-home-polish/polished/aurora-reference/archive-discover.png',
    cache + 'archive-home-polish/polished/aurora-reference/archive-actions.json',
    '首页操作与读回'
  ],
  [
    '默认首页与侧栏',
    '空曲库的添加按钮打开媒体库设置；回到浅色首页后，侧栏可以用键盘展开分类并定位到专辑。',
    cache + 'default-home/reference/03-first-child.png',
    cache + 'default-home/native/03-first-child.png',
    cache + 'default-home/review.html',
    '15 组状态'
  ],
  [
    '排行、日历与专辑精选',
    '排行看累计聆听时长，而不是播放次数。同名曲目按录音身份播放；点专辑只播放该专辑的五首。',
    cache + 'default-home/reference/04-ranked.png',
    cache + 'default-home/native/04-ranked.png',
    'docs/GPUI_DEFAULT_HOME.md',
    '队列成员与日历'
  ],
  [
    '在线首页',
    '只展示六首推荐，点第六首后队列仍保留本次的十二首。点歌单后播放的是该歌单的全部 211 首，不是推荐栏。',
    cache + 'online-dashboard/reference/online-top.png',
    cache + 'online-dashboard/native/online-top.png',
    cache + 'online-dashboard/review.html',
    '刷新、点播与整单'
  ],
  [
    '紧凑播放条',
    '收藏、切歌、歌词和迷你模式各自保留入口。封面存在时点击封面进出播放页；隐藏封面后由标题接替。',
    cache + 'compact-controls/source/available.png',
    cache + 'compact-controls/native/available.png',
    cache + 'compact-controls/review.html',
    '13 组双端状态'
  ],
  [
    '通用设置',
    'Tab 和 Shift+Tab 前后移动，Enter 或空格选择播放方式、首页模式；原生设置从磁盘重读后保持不变。',
    cache + 'settings-general-keys/reference/electron-general-modes.png',
    cache + 'settings-general-keys/native/gpui-general-modes.png',
    'docs/GPUI_GENERAL_KEYS.md',
    '键盘与持久化'
  ]
]
const load = (rel) => JSON.parse(fs.readFileSync(path.join(root, rel), 'utf8'))
const arc = load(cache + 'archive-home-polish/polished/aurora-reference/archive-actions.json')
const src = load(cache + 'archive-home-polish/reference/archive-actions.json')
assert.deepEqual(arc.added, src.added)
assert.deepEqual(arc.next, src.next)
assert.equal(arc.browseAll, 'allSongs')
const settings = load(cache + 'settings-general-keys/native/general-readback.json')
assert.equal(settings.trackActivationMode, 'doubleClick')
assert.equal(settings.homePageMode, 'local')
assert(settings.welcomeOpened)
const rel = (f) => path.relative(out, path.join(root, f)).split(path.sep).join('/')
const dst = path.join(out, 'frames')
fs.mkdirSync(dst, { recursive: true })
const sections = pairs.map(([title, why, s, n, link, count], i) => {
  for (const f of [s, n, link]) assert(fs.existsSync(path.join(root, f)), f)
  for (const [f, side] of [
    [s, 'electron'],
    [n, 'gpui']
  ])
    fs.copyFileSync(path.join(root, f), path.join(dst, i + '-' + side + '.png'))
  return `<section id="flow-${i}"><div class="heading"><h2>${title}</h2><a href="${rel(link)}">${count} ↗</a></div><p>${why}</p><div class="pair">${[
    ['electron', 'Electron 原版'],
    ['gpui', 'GPUI 原生']
  ]
    .map(
      ([side, label]) =>
        `<figure><figcaption>${label}</figcaption><a href="frames/${i}-${side}.png"><img loading="lazy" alt="${label} · ${title}" src="frames/${i}-${side}.png"></a></figure>`
    )
    .join('')}</div></section>`
})
fs.writeFileSync(
  path.join(out, 'index.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Twilight Echo · Windows 实机对照</title><style>
:root{color-scheme:dark;font-family:"Microsoft YaHei UI",sans-serif;color:#eeeee9;background:#151619}body{max-width:1540px;margin:auto;padding:32px clamp(15px,3.3vw,54px) 64px}h1{font-size:clamp(30px,3.5vw,52px);letter-spacing:-.04em;margin:8px 0 18px}h2{font-size:23px;margin:0}.lead,section p{line-height:1.7;color:#bdc1ce}.eyebrow{font:600 12px/1.4 Segoe UI,sans-serif;letter-spacing:.15em;color:#a7b9da}.heading,.pair{display:flex;align-items:baseline;gap:24px;justify-content:space-between}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}section{padding:22px 0 30px;border-top:1px solid #35373e}section p{margin:8px 0 16px}figure{margin:0}figcaption{font-size:13px;color:#c0c4d2;margin:0 0 6px}img{width:100%;display:block;border-radius:4px}nav{display:flex;flex-wrap:wrap;gap:20px;margin:23px 0}a{color:#aec9ff;text-underline-offset:3px}@media(max-width:780px){.pair{grid-template-columns:1fr}.heading{align-items:center;gap:8px}}
</style><header><div class="eyebrow">TWILIGHT ECHO / WINDOWS</div><h1>播放器实机对照</h1><p class="lead">点击图片可查看完整窗口。主题使用原版整窗；人物、演绎、导入与通用设置使用原版相应组件。右侧均为 GPUI 完整播放器。</p><nav>${pairs.map(([n], i) => `<a href="#flow-${i}">${n}</a>`).join('')}</nav></header>${sections.join('')}</html>`
)
console.log(path.join(out, 'index.html'))
