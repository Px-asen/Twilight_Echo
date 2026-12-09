'use strict'
// Pair each action's actual frames, centered on the speaker rather than assuming a fixed
// screen coordinate. Both uncropped frames remain available beside the measured geometry.
const fs = require('node:fs')
const path = require('node:path')
const { PNG } = require('pngjs')
const root = path.resolve(process.argv[2])
const src = JSON.parse(fs.readFileSync(path.join(root, 'reference/electron.json')))
const native = JSON.parse(fs.readFileSync(path.join(root, 'native/gpui.json')))
function detail(dir, key, state, name) {
  const frame = PNG.sync.read(fs.readFileSync(path.join(root, dir, name + '-' + key + '.png')))
  const r = state.speaker.flat(),
    mid = Math.round(r[0] + r[2] / 2),
    top = Math.round(r[1]) - 196
  const w = 164,
    h = 242
  const crop = new PNG({ width: w, height: h })
  PNG.bitblt(frame, crop, Math.max(0, mid - w / 2), Math.max(0, top), w, h, 0, 0)
  fs.writeFileSync(path.join(root, name + '-' + key + '-detail.png'), PNG.sync.write(crop))
  return (
    '<a href="' +
    dir +
    '/' +
    name +
    '-' +
    key +
    '.png"><img alt="' +
    name +
    ' ' +
    key +
    '" src="' +
    name +
    '-' +
    key +
    '-detail.png"></a>'
  )
}
const rows = [],
  measured = {}
for (const [key, label] of Object.entries({
  opened: '打开 · 70%',
  wheel: '滚轮 · 73%',
  silent: 'Home · 0%',
  one: '↑ · 1%',
  unity: 'Unity · 100%',
  closed: 'Esc · 关闭'
})) {
  const a = src[key],
    b = native.states[key]
  const geometry = (s, border = 0) => {
    if (!s.drawer) return null
    const r = s.drawer.flat(),
      a = s.speaker.flat()
    return {
      width: r[2] + 2 * border,
      height: r[3] + 2 * border,
      gap: a[1] - r[1] - r[3] - border,
      centerOffset: a[0] + a[2] / 2 - r[0] - r[2] / 2
    }
  }
  // DOMRect includes the outer border. The native absolute canvas starts inside
  // its 1px border (visible in the original GPU frame). Retain both observations.
  measured[key] = { electronBorderBox: geometry(a), gpuiInterior: geometry(b), gpuiBorderBox: geometry(b, 1) }
  rows.push(
    '<section><h2>' +
      label +
      '</h2><div>' +
      detail('reference', key, a, 'electron') +
      detail('native', key, b, 'gpui') +
      '</div></section>'
  )
}
fs.writeFileSync(path.join(root, 'geometry.json'), JSON.stringify(measured, null, 2))
fs.writeFileSync(
  path.join(root, 'review.html'),
  '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>主播放栏 · 音量</title><style>body{background:#121416;color:#eee;font:16px system-ui;margin:2em}main{display:grid;grid-template-columns:repeat(auto-fit,minmax(342px,1fr));gap:1em}h2{font-size:17px}section img{width:164px;height:242px;margin-right:4px}a{color:#a8cfff}</style><h1>主播放栏 · 音量</h1><p>每组左侧为 Electron 原版组件，右侧为原生 GPUI。点击局部图可查看隐藏窗口原始全帧。</p><main>' +
    rows.join('') +
    '</main><p><a href="geometry.json">按钮与弹层几何</a> · <a href="native/gpui.json">引擎与重开记录</a></p></html>'
)
