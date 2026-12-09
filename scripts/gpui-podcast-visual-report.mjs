import fs from 'node:fs'
import path from 'node:path'

// Pair independently captured Windows screenshots; never synthesize state or pixels.
const [native, electron, output] = process.argv.slice(2).map((p) => path.resolve(p))
if (!output) throw Error('需要 GPUI 实机结果目录、Electron 实机结果目录和 HTML 输出路径')
const N = JSON.parse(fs.readFileSync(path.join(native, 'receipt.json'), 'utf8'))
const E = JSON.parse(fs.readFileSync(path.join(electron, 'receipt.json'), 'utf8'))
const link = (folder, file) => {
  const f = path.join(folder, file)
  if (!fs.statSync(f).isFile()) throw Error('缺少证据：' + f)
  return path.relative(path.dirname(output), f).split(path.sep).map(encodeURIComponent).join('/')
}
function shot(folder, prefix, state, title) {
  const url = link(folder, prefix + '-' + state + '.png')
  return (
    '<figure><figcaption>' +
    title +
    '</figcaption><a href="' +
    url +
    '"><img src="' +
    url +
    '" alt="' +
    title +
    '" loading="lazy"></a></figure>'
  )
}
const pairs = [
  [
    'empty-default',
    '默认设置',
    '两端的正式主题默认均为蓝色。没有已选的播客时，详情区请用户选择一个播客。'
  ],
  ['empty', '改为琥珀色', '同一页面切换到琥珀，强调色随主题变化。'],
  [
    'subscribed',
    '订阅与详情',
    '订阅成功后打开新节目；未听过的集只显示时长，有进度的第二集显示 22%，第三集显示已听完。'
  ],
  ['hover', '指针停在播放上', '真实窗口向第二集播放按钮发送指针移动，保留原有动作和紧凑布局。'],
  ['middle-playing', '从第二集继续', '按播放后两端均提交四集列表；初始位置 7 秒，播速 1.25×。'],
  [
    'progress',
    '播放期间的徽章',
    '两端拉取的帧数和采样时刻不同。左侧原版显示 ' +
      E.progress.badge +
      '，右侧 GPUI 按已写入的 ' +
      N.progress.toFixed(2) +
      ' 秒更新，无需刷新列表。'
  ],
  [
    'narrow',
    '620px：表单和订阅区',
    '两个实际窗口展示相同宽度的生产页面。GPUI 验证入口允许低于发行版 760px 最小主窗宽度。'
  ],
  [
    'narrow-episodes',
    '620px：节目与逐集操作',
    '向下滚动后，剧集标题、时长、条件徽章和播放按钮依次堆叠。'
  ],
  ['unsubscribed', '取消订阅', '两个列表均清空，用户不会被自动带到另一张详情页。'],
  [
    'notice-away',
    '在其他内容上打开通知',
    '左侧保留原版电台标签，右侧保留 GPUI 所有歌曲；两端均从真实通知记录点击撤销。'
  ],
  ['notice-restored', '恢复后不导航', '相同通知位置已换成恢复结果，当前页不变。'],
  ['restored-unselected', '撤销后仍未选中', '撤销恢复订阅和进度；恢复本身不代替用户选择节目。'],
  ['restored', '主动重新打开', '点击恢复后的订阅后，才显示刚才收听的节目和已保存的进度。']
]
let html =
  '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>播客 · Windows 实机对照</title><style>*{box-sizing:border-box}body{margin:0;background:#191917;color:#f4efe6;font:16px/1.55 "Segoe UI","Microsoft YaHei",sans-serif}main{max-width:1660px;margin:auto;padding:clamp(22px,3vw,64px)}h1{font-size:clamp(32px,4.5vw,69px);line-height:1.12;margin:7px 0 14px;letter-spacing:-.05em}header{padding-bottom:28px;margin-bottom:15px;border-bottom:1px solid #565047}small{color:#e0ae69;letter-spacing:.15em;font:12px/1.5 Consolas,monospace}h2{font-size:clamp(22px,2.2vw,34px);margin:.2em 0}p{color:#ccc5b9;margin:.5em 0}a{color:#efc88b;text-underline-offset:3px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:12px 0 0;min-width:0}figcaption{color:#d8d1c7;font-size:14px;margin-bottom:5px}img{max-width:100%;height:auto;display:block;border:1px solid #4a453e}.case{padding-top:23px;margin-bottom:25px}nav{display:flex;gap:1em;flex-wrap:wrap;margin-top:16px}@media(max-width:750px){.pair{grid-template-columns:1fr}}</style><main><header><small>TWILIGHT ECHO / WINDOWS</small><h1>播客页：从订阅到继续听</h1><p>左侧是原版 Electron 组件实窗，右侧是带桌面外壳的 GPUI 实窗。点击图片查看原始尺寸；两端均使用隔离资料与可解码的环回节目。</p><nav><a href="' +
  link(electron, 'receipt.json') +
  '">Electron 操作与布局记录 ↗</a><a href="' +
  link(native, 'receipt.json') +
  '">GPUI 队列、布局、还原与 PCM ↗</a><a href="' +
  link(native, 'bridge-preflight.json') +
  '">输出路由预检 ↗</a></nav></header>'
for (const [i, [k, title, description]] of pairs.entries())
  html +=
    '<section class="case"><small>' +
    String(i + 1).padStart(2, '0') +
    ' / 配对操作</small><h2>' +
    title +
    '</h2><p>' +
    description +
    '</p><div class="pair">' +
    shot(electron, 'electron', k, 'Electron · 原版播客页面') +
    shot(native, 'gpui', k, 'GPUI · Windows 桌面窗口') +
    '</div></section>'
html +=
  '<section class="case"><small>14 / GPUI 解码失败</small><h2>仍然保留第二集</h2><p>点第四集被真实解码器拒绝后，原队列和播放位置保留。</p>' +
  shot(native, 'gpui', 'decoder-rejected', 'GPUI · 播放失败后的当前集') +
  '</section></main></html>'
fs.writeFileSync(output, html)
