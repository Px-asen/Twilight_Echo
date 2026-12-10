'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const [input, native] = process.argv.slice(2).map((p) => path.resolve(p))
const rel = path.relative(input, native).replaceAll('\\', '/')
const rows = [
  ['collapsed', '默认折叠'],
  ['custom', 'DIY：320 px、深蓝表面'],
  ['expanded', '展开播放控件']
]
const states = rows.map(([name, label]) => {
  const source = path.join(input, 'reference', `electron-${name}.png`),
    target = path.join(native, `gpui-${name}.png`)
  const result = compareFiles(source, target, path.join(native, 'diff', name))
  return {
    name,
    label,
    match: result.passed,
    reference: `reference/electron-${name}.png`,
    candidate: `${rel}/gpui-${name}.png`,
    width: result.width,
    height: result.height,
    changedPixels: result.changedPixels,
    reason: result.reason
  }
})
const escaped = (s) =>
  String(s).replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;')
fs.writeFileSync(
  path.join(input, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset=utf-8><title>灵动岛实机对照</title><style>body{margin:2rem auto;padding:0 1rem;max-width:920px;background:#17181a;color:#e8e8ea;font:16px system-ui}h1{font-size:28px}section{margin:28px 0}figure{margin:0}article{display:flex;gap:18px;align-items:flex-start}figcaption{margin:8px 0;color:#bdbec1}img{display:block;width:100%;max-width:430px;background:repeating-conic-gradient(#353537 0 25%,#3e3e40 0 50%) 0/16px 16px}</style><h1>灵动岛 · Windows 实机对照</h1><p>同一无曲目状态，原始 PNG。点击可放大；棋盘格为透明区域。</p>${states
    .map(
      (s) =>
        `<section><h2>${s.label}</h2><article>${[
          ['Electron 原版', s.reference],
          ['GPUI 移植', s.candidate]
        ]
          .map(
            ([l, f]) =>
              `<figure><figcaption>${l}</figcaption><a href="${escaped(f)}"><img src="${escaped(f)}"></a></figure>`
          )
          .join('')}</article></section>`
    )
    .join('')}`
)
fs.writeFileSync(path.join(input, 'scenes.json'), JSON.stringify(states, null, 2))
