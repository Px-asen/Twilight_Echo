'use strict'
// Bundle the shipping renderer and GPUI window captures with the exact playback receipts.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const [root, revision, output] = process.argv.slice(2)
if (!root || !/^r\d+$/.test(revision) || !output)
  throw Error('usage: node scripts/gpui-provider-evidence.cjs <evidence-dir> rN <delivery-dir>')
const json = (p) => JSON.parse(fs.readFileSync(p, 'utf8'))
const esc = (text) =>
  String(text)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
const reference = json(path.join(root, 'reference/provider-reference.json'))
const sources = [
  ['bili', 'Bilibili', '0.1.18'],
  ['qq', 'QQ 音乐', '0.3.2'],
  ['kugou', '酷狗音乐', '0.3.0'],
  ['ytm', 'YouTube Music', '1.0.5']
]
const details = []
for (const [id, label, version] of sources) {
  const base = path.join(root, id + '-audio-' + revision)
  const pcm = json(path.join(base, 'native-playback.json')),
    original = reference[id],
    probe = json(path.join(base, 'probe-result.json'))
  const row = json(path.join(base, 'result.json')).rows[0]
  assert.equal(probe.error, null)
  assert.equal(pcm.provider, id)
  assert.equal(pcm.track, original.id)
  assert.equal(JSON.parse(row.id)[2], pcm.track)
  assert.equal(original.queued, pcm.track)
  assert.equal(original.playing.notice, false)
  assert.equal(original.provider, label)
  assert(original.title.includes(row.title))
  assert.equal(original.toast, false)
  assert(
    pcm.decodedFrames >= 2048 &&
      pcm.peak > 0.002 &&
      Math.abs(pcm.measuredHz - pcm.expectedHz) < 3 &&
      pcm.paused
  )
  assert(pcm.rate === 48000 && pcm.channels === 2 && pcm.clockDuration === pcm.decoderDuration)
  const images = {
    reference: path.join(root, 'reference', id + '-result.png'),
    native: path.join(base, 'gpui-result.png'),
    playing: path.join(base, 'gpui-decoded-selection.png'),
    originalPlaying: path.join(root, 'reference', id + '-selected.png'),
    failure: path.join(base, 'gpui-upstream-error.png')
  }
  const dir = path.join(output, id)
  fs.mkdirSync(dir, { recursive: true })
  for (const [name, p] of Object.entries(images)) fs.copyFileSync(p, path.join(dir, name + '.png'))
  fs.writeFileSync(
    path.join(dir, 'receipt.json'),
    JSON.stringify({ version, source: original, playback: pcm }, null, 2) + '\n'
  )
  const fig = (name, title) =>
    `<figure><a href="${id}/${name}.png"><img loading="lazy" src="${id}/${name}.png" alt="${esc(label + ' · ' + title)}"></a><figcaption>${title}</figcaption></figure>`
  details.push(
    `<section id="${id}"><div class="title"><h2>${label} <small>${version}</small></h2><span>${pcm.expectedHz.toFixed(0)} Hz → 实测 ${pcm.measuredHz.toFixed(2)} Hz</span></div><p>${esc(row.title)} · ${esc(row.artist)} <code>${esc(pcm.track)}</code></p><div class="pair">${fig('reference', 'Electron 原版 · 搜索结果')}${fig('native', 'GPUI 原生 · 同一搜索结果')}</div><footer><a href="${id}/originalPlaying.png">原版点播后</a><a href="${id}/playing.png">GPUI 点播后</a><a href="${id}/failure.png">查看音源故障状态</a><a href="${id}/receipt.json">查看曲目与 PCM 记录</a></footer></section>`
  )
}
fs.writeFileSync(
  path.join(output, 'search-playback.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>搜索与点播 · 音源迁移实机对照</title><style>
*{box-sizing:border-box}html{scroll-behavior:smooth}body{font:16px/1.6 "Microsoft YaHei UI",sans-serif;color:#eee9df;background:#181917;margin:0}main{max-width:1400px;margin:auto;padding:44px clamp(18px,4vw,68px) 80px}h1{font-size:clamp(29px,4vw,49px);line-height:1.2;margin:5px 0 18px}h2{font-size:26px;margin:0}small,code{color:#b9bcb2}small{font-size:16px;font-weight:400}.lead{max-width:880px;color:#c2c5ba}.eyebrow{font-size:13px;color:#eaba78}nav,footer,.title{display:flex;align-items:center;gap:20px;flex-wrap:wrap}nav{margin:26px 0 34px}a{color:#ecc794;text-underline-offset:4px}.title{justify-content:space-between}.title span{color:#c1d5b2;font-variant-numeric:tabular-nums}.pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:15px}section{padding:26px 0 32px;border-top:1px solid #43473c}section p{margin:5px 0 16px;color:#c2c5ba}code{overflow-wrap:anywhere}figure{margin:0}img{border:1px solid #3d4039;border-radius:8px;display:block;width:100%;height:auto}figcaption{font-size:14px;color:#bfbbb2;margin-top:6px}footer{font-size:14px;margin-top:16px}@media(max-width:760px){.pair{grid-template-columns:1fr}} </style><main>
<div class="eyebrow">TWILIGHT ECHO · WINDOWS 实机验收</div><h1>从搜索结果到听到的那首歌</h1><p class="lead">四个音源分别使用自己的固定插件包，在隔离资料中搜索「月光」。左图是原版 Electron 界面，右图是相同曲目与注册能力下的 GPUI 窗口。点击图像可看原始像素。</p><p class="lead">每首测试录音只有一秒，频率各不相同。点播后从原生解码器的 48 kHz 双声道 Bridge 取样，同时核对队列身份、时长与暂停状态。使用的是受控服务、合成录音和测试账号，不需要个人账号或实体声卡。</p><nav>${sources.map(([id, label]) => `<a href="#${id}">${label}</a>`).join('')}</nav>${details.join('')}</main></html>`
)
