'use strict'
// Compare original, unmasked captures; navigation acceptance is layout and behavior,
// while full-screen differences remain visible separately.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { PNG } = require('pngjs')
const { comparePixels } = require('./gpui-pixel-diff.cjs')
const out = path.resolve(process.argv[2])
const read = (p) => JSON.parse(fs.readFileSync(path.join(out, p), 'utf8'))
const scenes = read('reference/reference.json').records.map((ref) => {
  const native = read('native/native-' + ref.name + '.json')
  assert(native.hidden && native.section === ref.section, ref.name + ' section/visibility')
  assert.deepEqual(native.viewport, ref.viewport, ref.name + ' viewport')
  const src = PNG.sync.read(
    fs.readFileSync(path.join(out, 'reference/electron-' + ref.name + '.png'))
  )
  const dst = PNG.sync.read(fs.readFileSync(path.join(out, 'native/gpui-' + ref.name + '.png')))
  const diff = comparePixels(src, dst)
  assert.equal(diff.width, ref.viewport[0])
  const navDelta = native.nav.map((v, i) => v - ref.nav[i])
  const contentDelta = native.content.slice(0, 3).map((v, i) => v - ref.header[i])
  const activeVisible = ref.name.startsWith('compact')
    ? !!native.select
    : native.active[1] >= native.nav[1] &&
      native.active[1] + native.active[3] <= native.nav[1] + native.nav[3]
  return {
    name: ref.name,
    section: ref.section,
    navDelta,
    contentDelta,
    activeVisible,
    fullScreenChangedPixels: diff.changedPixels,
    meanChannelDelta: diff.meanChannelDelta,
    exactMatch: diff.passed
  }
})
const deviceResult = read('native/device-panel.json')
const expectedDevices = read('reference/device-panel.json').cards
const chipLabel = { verified: '已验证', 'runtime-probed': '运行时探测', unknown: '未知' }
assert.equal(deviceResult.devices.length, expectedDevices.length)
for (const [i, d] of deviceResult.devices.entries()) {
  const chips = [
    ['DoP', d.dopSupportState],
    ['Native DSD', d.nativeDsdSupportState]
  ]
    .filter(([, state]) => state !== 'unsupported')
    .map(([label, state]) => label + ' ' + chipLabel[state])
  assert.deepEqual(chips, expectedDevices[i].chips, d.id)
  assert.equal(d.label, expectedDevices[i].name)
}
const extra = [
  ['设备能力与链路', 'reference/electron-device-panel.png', 'native/gpui-device-panel.png'],
  ...(fs.existsSync(path.join(out, 'native/gpui-desktop-sponsors.png'))
    ? [
        ['赞助名单', 'desktop-sponsors'],
        ['赞助方式', 'desktop-sponsor-options'],
        ['交流群', 'desktop-qq']
      ].map(([label, key]) => [
        label,
        'reference/electron-' + key + '.png',
        'native/gpui-' + key + '.png'
      ])
    : [])
]
// A contact sheet for delivery; the individual PNGs above remain unaltered.
const panelFrames = ['reference/electron-device-panel.png', 'native/gpui-device-panel.png'].map(
  (f) => PNG.sync.read(fs.readFileSync(path.join(out, f)))
)
const [left, right] = panelFrames
const pair = new PNG({
  width: left.width + 12 + right.width,
  height: Math.max(left.height, right.height)
})
pair.data.fill(0)
PNG.bitblt(left, pair, 0, 0, left.width, left.height, 0, 0)
PNG.bitblt(right, pair, 0, 0, right.width, right.height, left.width + 12, 0)
fs.writeFileSync(path.join(out, 'paired-device-panel.png'), PNG.sync.write(pair))
const accepted = scenes.every(
  (s) => [...s.navDelta, ...s.contentDelta].every((d) => Math.abs(d) <= 1) && s.activeVisible
)
fs.writeFileSync(path.join(out, 'navigation.json'), JSON.stringify({ accepted, scenes }, null, 2))
fs.writeFileSync(
  path.join(out, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>设置导航 · Electron / GPUI</title><style>body{font:16px system-ui;background:#17181b;color:#eee;margin:24px}figure{margin:30px 0}div{display:grid;grid-template-columns:1fr 1fr;gap:8px}img{max-width:100%;height:auto}figcaption{margin-bottom:8px}</style><h1>设置导航对照</h1><p>左：原版 Electron 设置组件。右：原生 GPUI 设置工作区。两端使用相同客户区尺寸，原图未裁切。</p>${scenes.map((s) => '<figure><figcaption>' + s.name + '</figcaption><div><a href="reference/electron-' + s.name + '.png"><img src="reference/electron-' + s.name + '.png"></a><a href="native/gpui-' + s.name + '.png"><img src="native/gpui-' + s.name + '.png"></a></div></figure>').join('')}${extra.map(([name, ref, native]) => '<figure><figcaption>' + name + '</figcaption><div><a href="' + ref + '"><img src="' + ref + '"></a><a href="' + native + '"><img src="' + native + '"></a></div></figure>').join('')}</html>`
)
console.table(scenes)
assert(accepted, 'Navigation geometry/active category differs; see navigation.json')
