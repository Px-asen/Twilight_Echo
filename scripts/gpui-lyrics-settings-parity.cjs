'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { compareFiles } = require('./gpui-pixel-diff.cjs')

// Both executables own invisible windows and assert they remain hidden. No OS input or audio.
const root = path.resolve(__dirname, '..')
const reference = path.resolve(process.argv[2])
const output = path.resolve(process.argv[3])
assert(!fs.existsSync(output), 'Use a new evidence directory')
fs.mkdirSync(output, { recursive: true })
const source = path.join(output, 'reference')
const native = path.join(output, 'native')
const run = (exe, args) =>
  execFileSync(exe, args, { cwd: root, windowsHide: true, stdio: 'inherit', timeout: 90000 })
run(process.execPath, [
  path.join(__dirname, 'gpui-lyrics-settings-reference.cjs'),
  reference,
  source
])
run(path.join(root, 'target/debug/examples/lyrics_settings_states.exe'), [native])
const completed = JSON.parse(fs.readFileSync(path.join(native, 'result.json'), 'utf8'))
assert(completed.passed && completed.hidden, 'Native integration did not finish')
const original = JSON.parse(fs.readFileSync(path.join(source, 'reference.json'), 'utf8'))
assert(original.hidden)
const scenes = original.records.map((record) => {
  const actual = JSON.parse(
    fs.readFileSync(path.join(native, `native-${record.name}.json`), 'utf8')
  )
  assert.deepEqual(
    actual.settings.lyricsAppearance,
    record.settings.lyricsAppearance,
    record.name + ' persisted appearance'
  )
  assert.deepEqual(
    actual.preview,
    record.settings.lyricsAppearance,
    record.name + ' live playing view'
  )
  assert.equal(actual.settings.onlineLyricsFallback, record.settings.onlineLyricsFallback)
  const pixels = compareFiles(
    path.join(source, `electron-${record.name}.png`),
    path.join(native, `gpui-${record.name}.png`),
    path.join(output, 'differences', record.name)
  )
  return { name: record.name, valuesMatch: true, pixels }
})
const report = {
  controlsAndPersistencePassed: true,
  visualParityPassed: scenes.every((s) => s.pixels.passed),
  referenceBoundary:
    'Original SettingsPage, LyricsStyleSettings, shared editor, and advanced drawer with original test store; no Electron main process',
  nativeBoundary:
    'Production desktop controller, views, settings store, and advanced editor; isolated runtime without audio engine or OS session integration',
  scenes
}
fs.writeFileSync(path.join(output, 'report.json'), JSON.stringify(report, null, 2) + '\n')
fs.writeFileSync(
  path.join(output, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>歌词设置迁移对照</title><style>body{margin:24px;background:#131313;color:#eee;font:16px system-ui}section{margin-bottom:36px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}img{width:100%}p{color:#bbb}</style><h1>歌词设置：功能与画面对照</h1><p>两端保存数据与原生播放页预览相同。画面仍有差异；原版使用组件测试宿主，原生使用实际桌面控制器。全部测试窗口隐藏。</p>${scenes.map((s) => `<section><h2>${s.name}</h2><div class="pair"><div>Electron<img src="reference/electron-${s.name}.png"></div><div>GPUI<img src="native/gpui-${s.name}.png"></div></div></section>`).join('')}</html>`
)
console.log(
  JSON.stringify({
    output,
    controlsAndPersistencePassed: true,
    visualParityPassed: report.visualParityPassed
  })
)
