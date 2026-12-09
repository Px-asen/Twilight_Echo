'use strict'
// Pair actual frames only after both databases agree on the selected entities.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const base = path.resolve(process.argv[2] || '.cache/parity/people-personal')
const output = path.resolve(process.argv[3] || 'dist/gpui-exploration-personal-review-20261125')
const read = (file) => JSON.parse(fs.readFileSync(path.join(base, file), 'utf8'))
const native = read('native/actions.json'),
  original = read('reference/source-actions.json')
assert.deepEqual(
  native.tagMembers.map(({ id, kind }) => ({ id, kind })).sort((a, b) => a.id.localeCompare(b.id)),
  original.members
)
assert.equal(native.expandedRecordings, 0)
assert.equal(original.tagsAfterConfirmedDelete, native.tagsAfterConfirmedDelete)
assert.equal(
  native.workPreferenceAfterCancel,
  original.preferences.find((p) => p.kind === 'work').state
)
assert.equal(native.personPreference, original.preferences.find((p) => p.kind === 'artist').state)
const states = [
  [
    'preference-conflict',
    '修改冲突',
    '列表打开后另一处更新了偏好。两端均保留操作，直到用户重读后才可保存。'
  ],
  [
    'work-preference',
    '作品不推荐',
    '保存、重新读取并核对目标；作品的整理状态不影响参与曲目的自动选曲。'
  ],
  ['work-tag', '管理标签', '从 night 重命名为 dusk，加入当前作品。人物与作品引用不自动展开歌曲。'],
  ['artist-preference', '人物喜欢', '同一标签同时引用了人物与作品；两者的偏好仍然独立。'],
  ['work-return', '返回作品', '切换人物再返回作品，保留原有标签及「不推荐」；再次点击后清除。'],
  [
    'delete-confirmation',
    '删除确认',
    '先取消，再确认删除。双方数据库均移除标签及其引用，保留人物与作品。'
  ]
]
const frames = path.join(output, 'frames')
fs.mkdirSync(frames, { recursive: true })
for (const [key] of states) {
  for (const [side, prefix] of [
    ['reference', 'electron'],
    ['native', 'gpui']
  ]) {
    const name = prefix + '-' + key + '.png'
    fs.copyFileSync(path.join(base, side, name), path.join(frames, name))
  }
}
fs.writeFileSync(path.join(output, 'receipts.json'), JSON.stringify({ original, native }, null, 2))
const page = `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>人物与作品 · 标签与偏好实机对照</title><style>
:root{color-scheme:dark;font-family:"Microsoft YaHei",sans-serif;background:#141519;color:#e9e9ef}body{max-width:1660px;margin:0 auto;padding:32px clamp(16px,3vw,52px)}h1{font-size:clamp(28px,3.2vw,44px);margin:8px 0}h2{font-size:21px}p,figcaption{color:#c4c6d2;line-height:1.7}header{margin-bottom:34px}section{border-top:1px solid #393b44;padding:12px 0 24px}a{color:#aac9ff}nav a{display:inline-block;margin:0 16px 8px 0}figure{margin:0}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}img{width:100%;display:block}figcaption{font-size:13px;margin:0 0 6px}@media(max-width:900px){.pair{grid-template-columns:1fr}}</style>
<header><h1>人物与作品：标签与偏好</h1><p>同一份曲库资料，两个真实窗口。左边是原版 Electron 搜索组件，右边是完整 GPUI 播放器。点击图片查看原始分辨率。</p><nav>${states.map(([id, title]) => `<a href="#${id}">${title}</a>`).join('')}<a href="receipts.json">数据库读回</a></nav></header>
${states
  .map(
    ([id, title, body]) =>
      `<section id="${id}"><h2>${title}</h2><p>${body}</p><div class="pair">${[
        ['electron', 'Electron · 原搜索组件'],
        ['gpui', 'GPUI · 原生桌面']
      ]
        .map(([prefix, name]) => {
          const src = 'frames/' + prefix + '-' + id + '.png'
          return `<figure><figcaption>${name}</figcaption><a href="${src}"><img loading="lazy" alt="${title}，${name}" src="${src}"></a></figure>`
        })
        .join('')}</div></section>`
  )
  .join('')}</html>`
fs.writeFileSync(path.join(output, 'index.html'), page)
console.log(path.join(output, 'index.html'))
