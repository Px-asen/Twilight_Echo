'use strict'
// node --experimental-strip-types scripts/gpui-desktop-lyrics-parity.cjs REFERENCE NEW_OUTPUT
// Build desktop_lyrics_states with the visual-tests feature before running.
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const { pathToFileURL } = require('node:url')
const { compareFiles } = require('./gpui-pixel-diff.cjs')

async function main() {
  const [referenceArg, outputArg, mode] = process.argv.slice(2)
  if (!referenceArg || !outputArg) throw Error('Expected REFERENCE NEW_OUTPUT')
  const reference = path.resolve(referenceArg),
    output = path.resolve(outputArg)
  if (fs.existsSync(output)) throw Error('Output already exists: ' + output)
  fs.mkdirSync(output, { recursive: true })
  const { DEFAULT_DESKTOP_LYRICS_SETTINGS: defaults } = await import(
    pathToFileURL(path.join(reference, 'src/shared/desktopLyrics.ts'))
  )
  const session = {
    schemaVersion: 1,
    sessionId: 'lyric-render',
    contentRevision: 1,
    track: { id: 'fixture', title: 'Night Bloom', artist: 'Echo Quartet' },
    status: 'ready',
    lyricOffsetMs: 0,
    lines: [
      {
        id: 'a',
        startMs: 1000,
        endMs: 5000,
        text: '晚风拂过回响',
        translation: 'The evening wind carries the echo',
        romanization: 'Wan feng fu guo hui xiang',
        words: []
      },
      {
        id: 'b',
        startMs: 5000,
        endMs: 10000,
        text: '下一句落在星光里',
        translation: 'The next line rests in starlight',
        romanization: 'Xia yi ju luo zai xing guang li',
        words: []
      }
    ]
  }
  const clock = {
    schemaVersion: 1,
    sessionId: session.sessionId,
    sequence: 1,
    epoch: 1,
    positionMs: 2000,
    durationMs: 12000,
    rate: 1,
    state: 'paused',
    capturedAtMs: 0
  }
  const scenes = [
    ['double', {}, false],
    ['toolbar', {}, true],
    ['palette', {}, true],
    ['keyboard', {}, true],
    ['bilingual', { translationVisible: true, romanizationVisible: true }, false],
    ['vertical', { writingMode: 'vertical', windowWidth: 176, windowHeight: 610 }, false]
  ].map(([name, patch, hover]) => ({
    name,
    settings: {
      ...defaults,
      enabled: true,
      resolvedFontFamily: 'MiSans',
      windowX: 0,
      windowY: 0,
      ...patch
    },
    session,
    clock,
    hover
  }))
  for (const [name, text] of [
    ['long-fit', '晚风掠过静静回响的无边星河'],
    ['long-clipped', '晚风掠过静静回响的无边星河，越过远山与海岸，留下仍未唱完的漫长诗篇']
  ]) {
    const long = structuredClone(scenes[0])
    long.name = name
    long.settings.windowWidth = 480
    long.settings.displayMode = 'single'
    long.session.lines[0].text = text
    scenes.push(long)
  }
  for (const [name, patch] of [
    ['inactive-clear', { textOutline: false, shadowStrength: 0 }],
    ['outline-shadow', { textOutline: true, shadowStrength: 100 }],
    [
      'vertical-mixed',
      { writingMode: 'vertical', displayMode: 'single', windowWidth: 176, windowHeight: 610 }
    ],
    [
      'vertical-bilingual',
      {
        writingMode: 'vertical',
        displayMode: 'single',
        windowWidth: 240,
        windowHeight: 610,
        translationVisible: true,
        romanizationVisible: true
      }
    ],
    [
      'vertical-long',
      { writingMode: 'vertical', displayMode: 'single', windowWidth: 176, windowHeight: 610 }
    ],
    ['karaoke', {}]
  ]) {
    const extra = structuredClone(scenes[0])
    extra.name = name
    Object.assign(extra.settings, patch)
    if (name.startsWith('vertical-')) {
      extra.session.lines[0].text =
        name === 'vertical-long'
          ? '晚风Echo 2026星光，沿着遥远的海岸回到有你的地方，留下仍未唱完的诗篇'
          : '晚风Echo 2026星光'
      extra.session.lines[0].translation = 'Evening Echo 2026'
      extra.session.lines[0].romanization = 'Wan feng xing guang'
    }
    if (name === 'karaoke') {
      extra.session.lines[0].words = [
        { text: '晚风', startMs: 1000, endMs: 1600 },
        { text: '拂过', startMs: 1600, endMs: 2500 },
        { text: '回响', startMs: 2500, endMs: 5000 }
      ]
    }
    scenes.push(extra)
  }
  const annotation = structuredClone(scenes.find((scene) => scene.name === 'vertical-bilingual'))
  annotation.name = 'vertical-annotation'
  annotation.session.lines[0].text = '晚风'
  scenes.push(annotation)
  const emoji = structuredClone(scenes[0])
  emoji.name = 'emoji'
  emoji.session.lines[0].text = '晚风 🌙 Echo'
  scenes.push(emoji)
  const input = path.join(output, 'scenes.json')
  fs.writeFileSync(input, JSON.stringify(scenes, null, 2))
  const root = path.resolve(__dirname, '..'),
    env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  // Cargo examples live one directory below the staged native runtime.
  env.PATH = [path.join(root, 'target/debug'), process.env.PATH].join(path.delimiter)
  delete env.Path
  const run = (exe, args, label) => {
    const log = fs.openSync(path.join(output, label + '.txt'), 'wx')
    try {
      execFileSync(exe, args, {
        cwd: root,
        env,
        windowsHide: true,
        stdio: ['ignore', log, log],
        timeout: 60000
      })
    } finally {
      fs.closeSync(log)
    }
  }
  if (mode !== '--reference-only')
    run(
      path.join(root, 'target/debug/examples/desktop_lyrics_states.exe'),
      [input, output],
      'native'
    )
  run(
    path.join(reference, 'node_modules/electron/dist/electron.exe'),
    [path.join(__dirname, 'gpui-desktop-lyrics-reference.cjs'), reference, input, output],
    'reference'
  )
  if (mode === '--reference-only') return
  const records = scenes.map(({ name }) => ({
    name,
    ...compareFiles(
      path.join(output, 'electron-' + name + '.png'),
      path.join(output, 'gpui-' + name + '.png'),
      path.join(output, 'diff-' + name)
    )
  }))
  fs.writeFileSync(path.join(output, 'comparison.json'), JSON.stringify(records, null, 2))
  fs.writeFileSync(
    path.join(output, 'review.html'),
    '<!doctype html><meta charset="utf-8"><title>桌面歌词后台对照</title><style>body{background:#15181f;color:#eee;font:16px system-ui;margin:24px}img{max-width:100%;height:auto;display:block}section{margin-bottom:32px}figure{margin:12px 0}</style><h1>桌面歌词 · 隐藏窗口渲染</h1><p>Electron 在上，GPUI 在下；原始像素差分保留在各 diff 目录。DX11 预乘颜色原图一并保留。</p>' +
      scenes
        .map(
          ({ name }) =>
            '<section><h2>' +
            name +
            '</h2><figure><figcaption>Electron</figcaption><img src="electron-' +
            name +
            '.png"></figure><figure><figcaption>GPUI</figcaption><img src="gpui-' +
            name +
            '.png"></figure></section>'
        )
        .join('')
  )
  console.log('Rendered ' + scenes.length + ' hidden pairs with toolbar receipts: ' + output)
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
