'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const root = path.resolve(__dirname, '..'),
  reference = path.resolve(process.argv[2]),
  output = path.resolve(process.argv[3])
assert(!fs.existsSync(output), 'Use a new evidence directory')
fs.mkdirSync(output, { recursive: true })
const run = (exe, args) =>
  execFileSync(exe, args, {
    cwd: root,
    stdio: 'inherit',
    windowsHide: true,
    timeout: 90000,
    env: {
      ...process.env,
      PATH: [path.join(root, 'target/debug'), process.env.PATH].join(path.delimiter)
    }
  })
const reuseReference = process.argv[4]
if (reuseReference) {
  const prior = path.resolve(reuseReference)
  assert(JSON.parse(fs.readFileSync(path.join(prior, 'reference.json'), 'utf8')).hidden)
  fs.cpSync(prior, path.join(output, 'reference'), { recursive: true })
} else
  run(process.execPath, [
    path.join(__dirname, 'gpui-playback-settings-reference.cjs'),
    reference,
    path.join(output, 'reference')
  ])
run(path.join(root, 'target/debug/examples/playback_settings_states.exe'), [
  path.join(output, 'native')
])
const read = (file) => JSON.parse(fs.readFileSync(path.join(output, file), 'utf8'))
assert(read('native/result.json').passed)
const keys = ['playbackResumeMode', 'previousButtonAction', 'ncmPlaybackQuality', 'sleepTimer']
const scenes = read('reference/reference.json').records.map((source) => {
  const native = read('native/native-' + source.name + '.json')
  assert(native.hidden)
  for (const key of keys)
    assert.deepEqual(native.settings[key], source.settings[key], source.name + ' ' + key)
  assert.equal(native.model.resume, source.settings.playbackResumeMode)
  assert.equal(native.model.previous, source.settings.previousButtonAction)
  assert.equal(native.model.quality, source.settings.ncmPlaybackQuality)
  if (source.name.startsWith('transitions')) {
    for (const [key, fallback] of [
      ['gapless', true],
      ['crossfadeSeconds', 0],
      ['crossfadeCurve', 'linear'],
      ['crossfadeContent', 'conservative']
    ])
      assert.deepEqual(
        native.settings.audioProcessing[key] ?? fallback,
        source.audio.processing[key] ?? fallback,
        key
      )
    for (const [key, fallback] of [
      ['playbackPolicy', 'bit-perfect-first'],
      ['continuitySampleRate', 48000]
    ])
      assert.deepEqual(
        native.settings.audioOutputConfig[key] ?? fallback,
        source.audio.output[key] ?? fallback,
        key
      )
  }
  if (source.name.startsWith('dsd')) {
    assert.equal(native.model.backend, source.audio.backend)
    assert.deepEqual(native.settings.audioProcessing.dsdRoute, source.audio.processing.dsdRoute)
    assert.equal(
      native.settings.audioProcessing.dsdOutputMode,
      source.audio.processing.dsdOutputMode
    )
    assert.equal(native.settings.audioOutputConfig.pcmToDsdMode, source.audio.output.pcmToDsdMode)
    assert.equal(native.model.dsd.enabled, source.audio.processing.dsdRoute.enabled)
    assert.equal(native.model.dsd.mode, source.audio.processing.dsdOutputMode)
    assert.equal(
      native.model.dsd.strict_passthrough,
      source.audio.processing.dsdRoute.strictPassthrough
    )
  }
  if (source.name.startsWith('engine')) {
    const fields = {
      preferredBufferSize: 'buffer_frames',
      routingMode: 'routing',
      upmixCenterGain: 'center_gain',
      upmixLfeGain: 'lfe_gain',
      upmixLfeLowpassHz: 'lfe_lowpass_hz',
      upmixSurroundGain: 'surround_gain',
      upmixSideGain: 'side_gain',
      upmixSurroundDelayMs: 'surround_delay_ms'
    }
    for (const [key, model] of Object.entries(fields)) {
      assert.deepEqual(
        native.settings.audioOutputConfig[key],
        source.audio.output[key],
        source.name + ' ' + key
      )
      assert.deepEqual(
        native.model.engine[model],
        source.audio.output[key],
        source.name + ' model ' + key
      )
    }
    assert.equal(
      native.model.engine.asio_channel_start,
      (source.audio.output.asioOutputChannelStart ?? 0) + 1
    )
    assert.equal(
      native.model.engine.wasapi_push,
      source.audio.output.wasapiExclusivePushMode ?? false
    )
  }
  return {
    name: source.name,
    dailyValuesMatch: true,
    pixels: compareFiles(
      path.join(output, 'reference/electron-' + source.name + '.png'),
      path.join(output, 'native/gpui-' + source.name + '.png'),
      path.join(output, 'differences', source.name)
    )
  }
})
const report = {
  dailyControlsPassed: true,
  hardwareExercised: false,
  transitionControlsPassed: true,
  dsdControlsPassed: true,
  engineControlsPassed: true,
  conditionalEngineViewsUseDisplayFixtures: true,
  visualParityPassed: scenes.every((s) => s.pixels.passed),
  scenes
}
fs.writeFileSync(path.join(output, 'report.json'), JSON.stringify(report, null, 2) + '\n')
fs.writeFileSync(
  path.join(output, 'review.html'),
  `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>播放设置对照</title><style>body{background:#131313;color:#eee;margin:24px;font:16px system-ui}.pair{display:grid;grid-template-columns:1fr 1fr;gap:12px}img{width:100%}section{margin-bottom:40px}</style><h1>播放设置：控件、保存与画面对照</h1><p>日常播放、无缝／淡化／连续播放、DSD 与高级引擎设置的受测选项值与原版相同。原生运行实际控制器和隔离存储，音频只经内存捕获后端；ASIO／WASAPI 条件控件使用显示模型，实际输出保持 Bridge。原版使用组件测试宿主、模拟音频状态和原始输出参数归一化逻辑。真实设备验收、AutoMix、音频恢复及完整画面对齐仍待完成。</p>${scenes.map((s) => `<section><h2>${s.name}</h2><div class="pair"><div>Electron<img src="reference/electron-${s.name}.png"></div><div>GPUI<img src="native/gpui-${s.name}.png"></div></div></section>`).join('')}</html>`
)
console.log(
  JSON.stringify({
    output,
    ...report,
    scenes: scenes.map((s) => ({
      name: s.name,
      dailyValuesMatch: s.dailyValuesMatch,
      visualParity: s.pixels.passed
    }))
  })
)
