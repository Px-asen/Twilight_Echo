// One immutable desktop candidate, one input lane, and inspectable receipts from each paired run.
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const scenarios = {
  'playlist-shelf': ['本地歌单架', 'shelf-pinned', 'shelf-scenarios.json'],
  'manual-members': ['手动歌单多源成员', 'manual-source-picker', 'manual-members-scenarios.json'],
  'external-import': ['导入外部歌单', 'import-detail', 'external-import-scenarios.json'],
  'artist-profile': [
    '艺术家资料与同名身份',
    'artist-profile-overview',
    'artist-profile-receipt.json'
  ],
  'ncm-playlists': ['网易云歌单管理', 'ncm-playlist-shelf', 'ncm-list-restarted.json'],
  'ncm-sections': ['我的音乐库与收藏', 'ncm-saved-albums', 'ncm-sections-opened.json'],
  'hifi-signal': ['HiFi 链路诊断', 'signal-path', 'signal-controls.json'],
  'hifi-output': ['输出设备与引擎参数', 'output-inventory', 'output-edits.json'],
  'hifi-dsp': ['DSP 与声像控制', 'dsp-stereo', 'dsp-deck-receipt.json']
}
function version(file) {
  const stat = fs.statSync(file)
  return { file, bytes: stat.size, modified: stat.mtime.toISOString() }
}
function html(entries) {
  const sections = entries
    .filter((e) => e.pair)
    .map((e) => {
      const [label, pic, proof] = scenarios[e.scene]
      const href = (p) => e.scene + '/' + p
      const shot = (side, title) =>
        '<figure><figcaption>' +
        title +
        '</figcaption><a href="' +
        href(side + '-' + pic + '.png') +
        '"><img loading="lazy" alt="' +
        title +
        '：' +
        label +
        '" src="' +
        href(side + '-' + pic + '.png') +
        '"></a></figure>'
      return (
        '<section><h2>' +
        label +
        '</h2><p><a href="' +
        href(proof) +
        '">查看操作记录</a></p><div class="pair">' +
        shot('electron', 'Electron 原版') +
        shot('gpui', 'GPUI 移植') +
        '</div></section>'
      )
    })
  return (
    '<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Twilight Echo · 双端验收</title><style>html{color-scheme:dark}body{margin:32px auto;padding:0 22px;max-width:1700px;background:#141518;color:#f3f3f5;font:15px/1.5 system-ui,sans-serif}h1{font-size:28px}h2{margin:0}section{border-top:1px solid #42434b;padding:22px 0}section p{margin:4px 0 12px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:14px}figure{margin:0}figcaption{color:#bbbcc6;margin-bottom:5px}img{display:block;width:100%;height:auto}a{color:#bbc8ff}@media(max-width:740px){.pair{grid-template-columns:1fr}}</style><h1>Twilight Echo · 双端验收</h1><p><a href="review.json">候选版本与场景结果</a> · 点图查看原始尺寸</p>' +
    sections.join('') +
    '</html>'
  )
}
function run(out, exe, chosen) {
  if (
    !out ||
    !exe ||
    chosen.some((s) => !Object.hasOwn(scenarios, s)) ||
    new Set(chosen).size !== chosen.length
  )
    throw Error(
      'Usage: node scripts/gpui-desktop-batch.cjs NEW_DIRECTORY EXE [playlist-shelf manual-members external-import artist-profile ncm-playlists ncm-sections hifi-signal hifi-output hifi-dsp]'
    )
  const root = path.join(__dirname, '..'),
    dir = path.resolve(out),
    native = fs.realpathSync(exe)
  if (fs.existsSync(dir)) throw Error('Evidence directory already exists: ' + dir)
  if (!chosen.length) chosen = Object.keys(scenarios)
  const candidate = () =>
    [
      native,
      path.join(path.dirname(native), 'twilight-audio-engine.dll'),
      path.join(path.dirname(native), 'libtwilight-soxr.dll')
    ].map(version)
  const record = { candidate: candidate(), started: new Date().toISOString(), scenes: [] }
  fs.mkdirSync(dir, { recursive: true })
  const save = () => {
    fs.writeFileSync(path.join(dir, 'review.json'), JSON.stringify(record, null, 2))
    fs.writeFileSync(path.join(dir, 'review.html'), html(record.scenes))
  }
  save()
  for (const scene of chosen) {
    if (JSON.stringify(candidate()) !== JSON.stringify(record.candidate))
      throw Error('Native candidate changed; start a fresh review directory.')
    const sub = path.join(dir, scene),
      [label, pic, receipt] = scenarios[scene],
      log = fs.openSync(path.join(dir, scene + '.log'), 'wx'),
      begin = Date.now()
    let result
    try {
      result = spawnSync(process.execPath, [path.join(__dirname, 'gpui-app-parity.cjs'), sub], {
        cwd: root,
        windowsHide: true,
        env: {
          ...process.env,
          TWILIGHT_GPUI_PARITY_SCENES: scene,
          TWILIGHT_GPUI_EXECUTABLE: native,
          TWILIGHT_GPUI_STREAM_INPUT_ONLY: '0'
        },
        stdio: ['ignore', log, log]
      })
    } finally {
      fs.closeSync(log)
    }
    const pair = ['electron', 'gpui'].every((k) =>
      fs.existsSync(path.join(sub, k + '-' + pic + '.png'))
    )
    const confirmed = fs.existsSync(path.join(sub, receipt))
    const unchanged = JSON.stringify(candidate()) === JSON.stringify(record.candidate)
    const ok = result.status === 0 && pair && confirmed && unchanged
    record.scenes.push({
      scene,
      label,
      ok,
      exit: result.status,
      pair,
      receipt: confirmed ? scene + '/' + receipt : null,
      elapsedSeconds: Math.round((Date.now() - begin) / 1000)
    })
    save()
    console.log((ok ? 'PASS' : 'FAIL') + ' ' + scene + ' · ' + path.join(dir, scene + '.log'))
    if (!unchanged) throw Error('The executable or native libraries changed during ' + scene)
    if (result.error || result.signal) throw result.error || Error('Interrupted: ' + result.signal)
  }
  record.finished = new Date().toISOString()
  save()
  return record.scenes.every((s) => s.ok)
}
if (require.main === module) {
  try {
    if (!run(process.argv[2], process.argv[3], process.argv.slice(4))) process.exitCode = 1
  } catch (e) {
    console.error(e.message)
    process.exitCode = 1
  }
}
