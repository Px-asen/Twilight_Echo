'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const { pathToFileURL } = require('node:url')
const { execFileSync } = require('node:child_process')
async function main() {
  const reference = path.resolve(process.argv[2]),
    output = path.resolve(process.argv[3])
  assert(!fs.existsSync(output))
  fs.mkdirSync(output, { recursive: true })
  const { createCommandPaletteActions, filterCommandPaletteActions } = await import(
    pathToFileURL(path.join(reference, 'src/renderer/src/app/commandPaletteActions.ts')).href
  )
  const { BUILTIN_NAVIGATION_PAGES } = await import(
    pathToFileURL(path.join(reference, 'src/renderer/src/app/navigationPages.ts')).href
  )
  const raw = execFileSync(
    path.resolve(__dirname, '../target/debug/examples/palette_model_audit.exe'),
    [],
    { encoding: 'utf8', windowsHide: true, maxBuffer: 16 * 1024 * 1024 }
  )
  fs.writeFileSync(path.join(output, 'native.json'), raw)
  const actual = JSON.parse(raw)
  const noop = () => undefined
  const contexts = [
    {
      currentTrack: null,
      playing: false,
      loading: false,
      lyricsVisible: false,
      queue: {
        length: 0,
        canUndo: false,
        undoLabel: '',
        undo: noop,
        clear: noop,
        showSessions: noop,
        showHistory: noop
      }
    },
    {
      currentTrack: { title: 'Test song' },
      playing: true,
      loading: false,
      lyricsVisible: true,
      queue: {
        length: 1207,
        canUndo: true,
        undoLabel: '移除歌曲',
        undo: noop,
        clear: noop,
        showSessions: noop,
        showHistory: noop
      }
    }
  ]
  const nativeRow = (row) => ({
    id: row.id,
    title: row.title,
    description: row.description,
    terms: row.terms,
    group: row.group,
    disabledReason: row.disabled ?? null
  })
  const sourceRow = ({ run: _run, ...row }) => ({
    ...row,
    disabledReason: row.disabledReason ?? null
  })
  let compared = 0
  for (const [index, context] of contexts.entries()) {
    const expected = createCommandPaletteActions({
      ...context,
      navigation: new Proxy({}, { get: () => noop }),
      togglePlay: noop,
      showLyrics: noop
    })
    assert.deepEqual(actual[index].actions.map(nativeRow), expected.map(sourceRow))
    const navigation = BUILTIN_NAVIGATION_PAGES.map((page) => ({
      id: 'page:' + page.id,
      title: '打开' + page.title,
      description: page.description,
      terms: page.title + ' ' + page.description,
      group: '操作',
      disabledReason: null
    }))
    assert.deepEqual(actual[index].navigation.map(nativeRow), navigation)
    compared += navigation.length
    compared += expected.length
    for (const page of actual[index].filtered) {
      const filtered = filterCommandPaletteActions(expected, page.query)
      assert.deepEqual(page.rows.map(nativeRow), filtered.map(sourceRow), page.query)
      compared += filtered.length
    }
  }
  const result = {
    passed: true,
    contexts: contexts.length,
    comparedRows: compared,
    sourceImplementation: '14834fe4'
  }
  fs.writeFileSync(path.join(output, 'result.json'), JSON.stringify(result, null, 2))
  console.log(JSON.stringify({ output, ...result }))
}
main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
