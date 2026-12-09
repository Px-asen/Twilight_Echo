'use strict'
// Compare emitted ink to the original token resolver and measure the actual GPU glyphs.
const assert = require('node:assert/strict')
const fs = require('node:fs'),
  path = require('node:path'),
  { pathToFileURL } = require('node:url')
const { PNG } = require('pngjs')
const rgb = (s) =>
  s.startsWith('#')
    ? [...s.slice(1).matchAll(/../g)].map((m) => parseInt(m[0], 16)).concat(255)
    : (() => {
        const n = s.match(/[\d.]+/g).map(Number)
        return [n[0], n[1], n[2], Math.round(255 * (n[3] ?? 1))]
      })()
function L(c) {
  const v = c
    .slice(0, 3)
    .map((x) => x / 255)
    .map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4))
  return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
}
function readout(im, rect) {
  const [x, y, w, h] = rect
  // The uninterrupted strip immediately above each filename/credit is the local
  // stage color. Sample it in the same column as each glyph, not from the window corner.
  const pixel = (x, y) =>
    Array.from(im.data.subarray(4 * (y * im.width + x), 4 * (y * im.width + x) + 3))
  const rows = []
  for (let j = Math.max(0, Math.ceil(y)); j < Math.min(im.height, Math.floor(y + h)); j++) {
    for (
      let i = Math.max(0, Math.ceil(x), Math.floor(x + w / 2 - 110));
      i < Math.min(im.width, Math.floor(x + w), Math.ceil(x + w / 2 + 110));
      i++
    ) {
      const fg = pixel(i, j),
        bg = pixel(i, Math.max(0, Math.floor(y) - 3)),
        f = L(fg),
        b = L(bg)
      rows.push({ ratio: (Math.max(f, b) + 0.05) / (Math.min(f, b) + 0.05), fg, bg })
    }
  }
  assert(rows.length >= 40, 'missing painted glyph area')
  rows.sort((a, b) => b.ratio - a.ratio)
  const sample = rows[15] // median among the 32 most contrasted stroke pixels
  return { ...sample, ratio: +sample.ratio.toFixed(2) }
}
async function run() {
  const [out, reference, old] = process.argv.slice(2).map((p) => path.resolve(p))
  const { variantFromDefaults } = await import(
    pathToFileURL(path.join(reference, 'src/shared/themeTokens.ts'))
  )
  const { defaultBackground, backgroundCssVariables } = await import(
    pathToFileURL(path.join(reference, 'src/shared/appAppearance.ts'))
  )
  const names = [
    'light-fluid',
    'dark-fluid',
    'light-cover-blur',
    'dark-cover-blur',
    'solid-art',
    'custom-paper',
    'custom-night'
  ]
  const receipts = names.map((name) => {
    const m = JSON.parse(fs.readFileSync(path.join(out, name + '.json')))
    const img = PNG.sync.read(fs.readFileSync(path.join(out, name + '.png')))
    const tokens = variantFromDefaults(m.tone === 'light' ? 'pureWhite' : 'dark').tokens
    let expected = [tokens['playback.track.title'], tokens['playback.track.artist']]
    if (m.custom) {
      const b = defaultBackground('player')
      b.customized = true
      b.light = m.custom
      b.dark = m.custom
      const v = backgroundCssVariables(b, m.tone)
      expected = [v['--appearance-text'], v['--appearance-muted']]
    }
    for (const [i, key] of ['titleInk', 'artistInk'].entries())
      assert.deepEqual(m[key], rgb(expected[i]), name + ' original ' + key)
    if (name.includes('cover-blur'))
      assert.match(m.cover, /journal-credits\.png/, 'real static cover not loaded')
    const title = readout(img, m.title),
      artist = readout(img, m.artist)
    return { name, source: expected, title, artist }
  })
  const m = JSON.parse(fs.readFileSync(path.join(out, 'light-fluid.json')))
  const before = PNG.sync.read(fs.readFileSync(old)),
    baseline = { title: readout(before, m.title), artist: readout(before, m.artist) }
  fs.writeFileSync(
    path.join(out, 'contrast.json'),
    JSON.stringify(
      {
        method:
          '16th strongest of the rendered glyph pixels versus the same-column background strip immediately above; sRGB relative luminance',
        baseline,
        states: receipts
      },
      null,
      2
    )
  )
  for (const row of receipts) {
    assert(row.title.ratio >= 3 && row.artist.ratio >= 4.5, JSON.stringify(row))
  }
  assert(
    receipts[0].title.ratio > baseline.title.ratio &&
      receipts[0].artist.ratio > baseline.artist.ratio
  )
  const html =
    '<!doctype html><meta charset="utf-8"><title>播放页曲名和艺人 · 对比度</title><style>body{font:15px/1.5 "Segoe UI","Microsoft YaHei UI",sans-serif;background:#f8f9fb;color:#172034;margin:32px}main{display:grid;grid-template-columns:repeat(auto-fit,minmax(390px,1fr));gap:24px}img{width:100%;border:1px solid #ccd3dd}h2{font-size:16px}p{color:#43526a}</style><h1>播放页曲名和艺人</h1><p>实际 GPU 帧；点击图片放大。比值来自文字像素与同列背景，不是只比较配置值。</p><p><a href="contrast.json">颜色及测量数据</a></p><main>' +
    receipts
      .map(
        (r) =>
          '<article><h2>' +
          r.name +
          '</h2><a href="' +
          r.name +
          '.png"><img src="' +
          r.name +
          '.png"></a><p>曲名 ' +
          r.title.ratio +
          ' : 1　·　艺人 ' +
          r.artist.ratio +
          ' : 1</p></article>'
      )
      .join('') +
    '</main>'
  fs.writeFileSync(path.join(out, 'review.html'), html)
  console.log(
    JSON.stringify({
      baseline,
      states: receipts.map((r) => [r.name, r.title.ratio, r.artist.ratio])
    })
  )
}
run().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
