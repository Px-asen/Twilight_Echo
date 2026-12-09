'use strict'
// Regenerate expectations by executing the Electron editor's actual shared functions.
const fs = require('node:fs')
const path = require('node:path')
const { pathToFileURL } = require('node:url')
async function main() {
  const reference = path.resolve(process.argv[2])
  const output = path.resolve(process.argv[3])
  const source = await import(
    pathToFileURL(path.join(reference, 'src/shared/lyricsAppearance.ts')).href
  )
  const baseline = source.cloneLyricsAppearance(source.DEFAULT_LYRICS_APPEARANCE)
  for (const [i, name] of source.LYRICS_STYLE_TARGETS.entries()) {
    Object.assign(baseline.styles[name], {
      fontSize: 14 + i * 4,
      fontWeight: 300 + i * 100,
      lineHeight: 1.2 + i * 0.2,
      customFontFamily: 'Retained layer ' + name,
      letterSpacing: i * 0.03,
      color: ['#123456', '#234567', '#345678', '#456789', '#56789a'][i]
    })
  }
  baseline.coverGap = 72
  baseline.translationSpacing = 7
  const patches = [
    { fontFamily: 'sarasa' },
    { fontFamily: 'custom' },
    { fontSize: 29 },
    { fontSize: 90 },
    { fontWeight: 700 },
    { fontWeight: 650 },
    { lineHeight: 2.35 },
    { align: 'right' },
    { inactiveOpacity: 35 },
    { focusLineCount: 3 },
    { focusLineCount: 'all' },
    { colorMode: 'custom' },
    { textColor: '#76b59a' },
    { activeColor: '#ffabce' },
    { karaokeColor: '#ffc600' },
    { karaokeEnabled: false },
    { fontSize: 23, fontWeight: 400, lineHeight: 1.5, align: 'left' }
  ]
  const legacy = new Set([
    'fontFamily',
    'fontSize',
    'fontWeight',
    'lineHeight',
    'align',
    'colorMode',
    'textColor',
    'activeColor',
    'karaokeColor'
  ])
  const cases = patches.map((patch) => {
    let next = source.cloneLyricsAppearance(baseline)
    for (const [key, value] of Object.entries(patch)) {
      next = legacy.has(key)
        ? source.syncLegacyLyricsAppearance(next, { [key]: value })
        : { ...next, [key]: value }
    }
    return { patch, expected: source.normalizeLyricsAppearance(next) }
  })
  fs.mkdirSync(path.dirname(output), { recursive: true })
  fs.writeFileSync(
    output,
    JSON.stringify(
      {
        source: 'src/shared/lyricsAppearance.ts + useLyricsAppearanceEditor.setGlobal',
        baseline,
        cases
      },
      null,
      2
    ) + '\n'
  )
  console.log(JSON.stringify({ output, cases: cases.length }))
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
