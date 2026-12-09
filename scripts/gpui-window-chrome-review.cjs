'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const [source, native, dest] = process.argv.slice(2).map(p => path.resolve(p))
const read = (dir, name) => JSON.parse(fs.readFileSync(path.join(dir, name + '.json'), 'utf8'))
const src = read(source, 'chrome')
assert.equal(src.hidden, true)
const cases = [
  ['01-zh', '简体中文', '设置页与系统窗口按钮使用当前语言。'],
  ['02-en', '选择 English 后', '无须重启，原版翻译的语言行、账号和标题栏提示即时切换。通用页其余中文与原版一致。'],
  ['03-dock-wide', '1280 像素的外观工具栏', '当前色调、2D／3D 和回到概览使用原版图标与文字。'],
  ['04-layered', '切换到分层预览', '已打开时，按钮显示下一步可做的“2D 预览”，不会继续提示开启 3D。'],
  ['05-dock-compact', '1020 像素的外观工具栏', '到达原版断点后收起文字，用图标和悬停提示保留同一操作。'],
]
fs.mkdirSync(dest, { recursive: true })
const picture = (dir, kind, name) => {
  const target = kind + '-' + name + '.png'
  fs.copyFileSync(path.join(dir, name + '.png'),path.join(dest,target))
  return target
}
const rows = []
for (const [name,title,detail] of cases) {
  const n=read(native,name), s=src.states[name]
  assert.equal(s.locale, n.locale)
  assert.equal(s.width, n.width)
  if (name.startsWith('0') && n.dock.length) {
    const sourceDock=s.buttons.filter(b=>b.id)
    assert.deepEqual(n.dock.map(b=>b.title),sourceDock.map(b=>b.title))
    assert.deepEqual(n.dock.map(b=>b.disabled),sourceDock.map(b=>b.disabled))
    assert.equal(sourceDock.every(b=>b.textVisible),n.width>1020)
  }
  const a=picture(source,'electron',name), b=picture(native,'gpui',name)
  rows.push(`<section><h2>${title}</h2><p>${detail}</p><div class="pair"><figure><figcaption>Electron 原版</figcaption><a href="${a}"><img src="${a}"></a></figure><figure><figcaption>GPUI</figcaption><a href="${b}"><img src="${b}"></a></figure></div></section>`)
}
const cold=read(native,'07-reopen-en')
assert.equal(cold.locale,'en-US')
assert.equal(cold.settings.title,'Language')
picture(native,'gpui','07-reopen-en')
fs.writeFileSync(path.join(dest,'index.html'), `<!doctype html><html lang="zh-CN"><meta charset="UTF-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>界面语言与窗口操作</title><style>body{font:16px/1.6 "Segoe UI","Microsoft YaHei",sans-serif;color:#222c33;background:#fafafa;max-width:1480px;margin:auto;padding:32px}h1{margin:4px 0}h2{margin:0;font-size:21px}p{margin:4px 0 16px;color:#4d5c68}.pair{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}section{padding:22px 0;border-top:1px solid #dae0e2}figure{margin:0}figcaption{font-size:13px;margin-bottom:4px;color:#586779}img{width:100%;display:block}a{color:#245589}@media(max-width:780px){.pair{grid-template-columns:1fr}body{padding:16px}}</style><h1>界面语言与窗口操作</h1><p>同一台 Windows 的 Electron、GPUI 真实窗口。点图可看原始尺寸。本组主要核对窗口顶部与“通用”页；相机画布另有专项验收。</p>${rows.join('')}<p><a href="gpui-07-reopen-en.png">关闭后重新启动：英文设置与悬停提示仍然生效</a></p></html>`)
