'use strict'
// Two complete desktop windows per state. Assertions compare actual persisted/read state, not screenshot filenames.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const root = path.resolve(process.argv[2])
const get = (dir, name) => JSON.parse(fs.readFileSync(path.join(root, dir, name + '.json'), 'utf8'))
const scenes = {
  '00-empty-local': '空库 · 明确选择本地首页',
  '00-library-settings': '添加文件夹 · 打开媒体库设置',
  '00-return': 'Esc 从设置回到原来的空库',
  '00-empty-auto': '空库 · 自动模式打开在线首页',
  '02-light': '12 首曲库 · 浅色默认首页',
  '03-sidebar': '标题栏展开侧栏',
  '03-albums': '侧栏选择专辑',
  '03-root-escape': 'Esc 不离开侧栏根页面',
  '03-return': '返回主页',
  '03-first-child': '→ 进入首个可见子页',
  '03-focus-return': '← 折叠并聚焦分组标题'
}
const results = []
for (const [k, label] of Object.entries(scenes)) {
  const src = get('reference', k),
    n = get('native', k)
  assert.deepEqual(src.viewport, n.viewport, k)
  assert.equal(src.metadata.trackCount, n.count, k)
  assert.equal(src.mode, n.mode, k)
  assert.equal(src.menuExpanded === 'true', n.menu, k)
  if (k.startsWith('00-')) assert.deepEqual(n.folders, [], k)
  if (k === '00-empty-auto') assert.equal(n.variant, 'OnlineHome')
  else if (k === '00-empty-local' || k === '02-light') assert.equal(n.variant, 'LocalHome')
  if (k === '00-library-settings') {
    assert.equal(n.section, 'Library')
    assert(n.tool.includes('Settings'))
    assert.equal(n.scan.jobId, 0)
  }
  if (k === '00-return') assert.equal(n.tool, 'None')
  if (k === '02-light') {
    assert.equal(src.metadata.trackCount, 12)
    assert.equal(n.current, 'a1')
    assert.equal(src.diagnostics.store.player, '01 · Daybreak')
  }
  if (k === '03-root-escape' || k === '03-albums') {
    assert.equal(n.focus, 'nav-child-' + src.focus.id)
    assert.equal(n.active, src.focus.id)
    assert.equal(n.canBack, false)
  }
  if (k === '03-return') assert.equal(n.active, 'local-home')
  if (k === '03-first-child') assert.equal(n.focus, 'nav-child-' + src.focus.id)
  if (k === '03-focus-return')
    assert(n.focus.startsWith('nav-group-') && src.focus.group.includes('menu-group-toggle'))
  results.push({
    k,
    label,
    variant: n.variant,
    tracks: n.count,
    mode: n.mode,
    page: n.active,
    menu: n.menu,
    focus: n.focus,
    originalFocus: src.focus
  })
}
if (process.argv.includes('--shelves')) {
  const labels = {
    '04-fallback': '无收听记录：使用曲库最先入库的六首',
    '04-ranked': '按累计时长排列，区分同名录音',
    '04-october': '日历按自然月反映真实聆听时长',
    '04-albums': '专辑按曲数精选，点击播放整张'
  }
  for (const [k, label] of Object.entries(labels)) {
    const src = get('reference', k),
      native = get('native', k)
    assert.deepEqual(
      src.rows.map((r) => r.id),
      native.homeShelves.rank.map((r) => r.track_id),
      k
    )
    assert.deepEqual(
      src.albums.map((a) => a.title),
      native.homeShelves.albums.map((a) => a.title),
      k
    )
    assert.deepEqual(
      src.albums.map((a) => parseInt(a.count)),
      native.homeShelves.albums.map((a) => a.track_count),
      k
    )
    const box = native.controls[k === '04-albums' ? 'home-gallery-all' : 'home-footprint-recent'][0]
    assert(
      Math.abs(src.headerCenter - (box[1] + box[3] * 0.5)) < 8,
      k + ' anchor mismatch ' + src.headerCenter + ' vs ' + box
    )
    if (k === '04-fallback') assert(!native.homeShelves.recorded)
    else {
      assert(native.homeShelves.recorded)
      assert.deepEqual(
        native.homeShelves.rank.map((r) => r.plays),
        [3, 2, 9, 4]
      )
      assert.deepEqual(
        native.homeShelves.rank.map((r) => r.seconds),
        [5400, 4800, 1800, 360]
      )
    }
    if (k === '04-october') {
      assert(native.controls['home-calendar-2026-10'])
      assert.equal(src.summary, '1 天在听 · 共 30 分钟')
    }
    results.push({
      k,
      label,
      identity: native.homeShelves.rank.map((r) => r.track_id),
      albums: src.albums,
      month: src.month
    })
  }
  const a = get('reference', '04-queues'),
    b = get('native', '04-queues')
  assert.deepEqual(
    a.map((r) => [r.index, r.ids]),
    b.map((r) => [r.index, r.ids])
  )
}
fs.writeFileSync(path.join(root, 'receipt.json'), JSON.stringify(results, null, 2))
fs.writeFileSync(
  path.join(root, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1"><title>默认首页与导航键盘对照</title><style>body{font:16px/1.7 system-ui;color:#182437;background:#fafafa;margin:3vw}p{max-width:72ch}.pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}figure{margin:0}figcaption{color:#526078}img{width:100%}h2{margin-top:32px}</style><h1>默认首页 · 空库与导航返回</h1><p>本地模式的空库入口只打开媒体库设置；自动模式的空库则进入在线首页。侧栏选择的是导航根，所以按 Esc 不会悄悄回到主页或收起侧栏。两端都是实际的 1264 × 727 Windows 窗口，点击可查看完整帧。</p><p><a href=receipt.json>对照模式、曲数、页面与焦点</a></p>${results.map(({ k, label }) => `<section><h2>${label}</h2><div class=pair>${['reference', 'native'].map((dir, i) => `<figure><figcaption>${i ? 'GPUI' : 'Electron'}</figcaption><a href="${dir}/${k}.png"><img src="${dir}/${k}.png" alt="${label}"></a></figure>`).join('')}</div></section>`).join('')}</html>`
)
