'use strict'

const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { run } = require('./package-gpui-windows.cjs')

// The same per-version ownership list is compiled into the uninstaller and the
// registry-free sandbox probe. Old uninstallers retire the files THEY installed.
function writeOwnedInventory(file, paths, uninstaller) {
  const quoted = (p) => p.replaceAll('$', () => '$$')
  const files = [...paths, uninstaller]
  const dirs = new Set()
  for (const p of files) {
    assert(!path.isAbsolute(p) && !p.split(path.sep).includes('..') && !/[\r\n"]/.test(p))
    for (let d = path.dirname(p); d !== '.'; d = path.dirname(d)) dirs.add(d)
  }
  const deepFirst = [...dirs].sort((a, b) => b.split(path.sep).length - a.split(path.sep).length)
  const operations = [
    '!macro gpuiRetireOwnedFiles',
    '  InitPluginsDir',
    '  SetOutPath "$PLUGINSDIR"',
    '  CreateDirectory "$PLUGINSDIR\\gpui-old"'
  ]
  for (const d of deepFirst)
    operations.push(`  CreateDirectory "$PLUGINSDIR\\gpui-old\\${quoted(d)}"`)
  for (const p of files.map(quoted))
    operations.push(
      `  IfFileExists "$INSTDIR\\${p}" 0 +4`,
      '  ClearErrors',
      `  Rename "$INSTDIR\\${p}" "$PLUGINSDIR\\gpui-old\\${p}"`,
      '  IfErrors gpui_restore_files'
    )
  for (const d of deepFirst) operations.push(`  RMDir "$INSTDIR\\${quoted(d)}"`)
  operations.push('  RMDir "$INSTDIR"', '  Goto gpui_files_done', '  gpui_restore_files:')
  // Directories are removed only after ALL file moves succeeded, so they still
  // exist if a lock interrupted the operation.
  for (const p of files.toReversed().map(quoted))
    operations.push(
      `  IfFileExists "$PLUGINSDIR\\gpui-old\\${p}" 0 +2`,
      `  Rename "$PLUGINSDIR\\gpui-old\\${p}" "$INSTDIR\\${p}"`
    )
  operations.push(
    '  MessageBox MB_OK|MB_ICONSTOP "Could not replace a GPUI program file. Close the player and retry." /SD IDOK',
    '  SetErrorLevel 2',
    '  Quit',
    '  gpui_files_done:',
    '!macroend'
  )
  fs.writeFileSync(file, operations.join('\r\n'))
}

function exerciseRetentionPolicy({
  scratch,
  installed,
  projectDir,
  hook,
  appId,
  appName,
  owned,
  referenceFile,
  compiler
}) {
  // Compile no installer, uninstaller, registry, shortcut or process-control instructions.
  // Exercise only the actual policy/retirement macros on an extraction inside mkdtemp.
  const probe = path.join(scratch, 'policy-probe.exe'),
    fixture = path.join(scratch, 'probe.nsi')
  const literal = (p) => p.replaceAll('$', () => '$$')
  const lockedFile = path.join(installed, 'resources/remote/remote.js')
  const sentinels = [
    path.join(scratch, 'local/TwilightEchoGPUI/data/library.db'),
    path.join(scratch, 'local/TwilightEchoGPUI/cache/settings.json'),
    path.join(scratch, 'local/TwilightEchoGPUI/portable-preview/data/settings.json'),
    path.join(scratch, 'roaming/TwilightEcho/library.db'),
    path.join(scratch, 'per-user Programs/TwilightEcho/TwilightEcho.exe'),
    path.join(installed, 'my export.m3u'),
    path.join(installed, 'resources/remote/my file.txt')
  ]
  for (const p of sentinels) {
    fs.mkdirSync(path.dirname(p), { recursive: true })
    fs.writeFileSync(p, 'user-owned sentinel', { flag: 'wx' })
  }
  const unowned = path.join(scratch, 'unowned/twilight-echo-gpui')
  fs.mkdirSync(unowned, { recursive: true })
  fs.writeFileSync(path.join(unowned, 'some-file'), 'unrelated')
  const empty = path.join(scratch, '自选 安装位置', appName)
  fs.mkdirSync(empty, { recursive: true })
  const linked = path.join(scratch, 'junction')
  fs.symlinkSync(empty, linked, 'junction')
  const caseMap = {
    emptyInstall: ['', empty, 'install', true],
    changeLocation: [installed, empty, 'install', true],
    registeredUpgrade: [installed, installed, 'install', true],
    unregisteredPayload: ['', installed, 'install', false],
    movedUninstaller: [empty, installed, 'remove', false],
    driveRoot: ['', path.parse(scratch).root, 'install', false],
    linkedFolder: ['', linked, 'install', false],
    linkedParent: ['', path.join(linked, 'child'), 'install', false],
    managedRemove: [installed, installed, 'remove', true],
    newInstall: [
      path.join(scratch, 'blank', appName),
      path.join(scratch, 'blank', appName),
      'install',
      true
    ],
    newRemove: [
      path.join(scratch, 'blank', appName),
      path.join(scratch, 'blank', appName),
      'remove',
      false
    ],
    unknownTree: [unowned, unowned, 'install', false],
    portableData: [installed, path.dirname(sentinels[2]), 'remove', false],
    managedData: [installed, path.dirname(sentinels[0]), 'install', false],
    electronInstall: [installed, path.dirname(sentinels[4]), 'remove', false]
  }
  const policy = Object.values(caseMap).flatMap(([expected, actual, mode, ok], i) => [
    `  StrCpy $INSTDIR "${literal(actual)}"`,
    `  !insertmacro gpuiValidateRoot "${literal(expected)}" "${mode}"`,
    `  StrCmp $R8 ${ok ? 1 : 0} +3`,
    `  SetErrorLevel ${20 + i}`,
    '  Quit'
  ])
  const content = `Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "${literal(probe)}"
!include LogicLib.nsh
!define APP_ID "${appId}"
!include "${literal(hook)}"
!include "${literal(path.join(projectDir, 'gpui-owned-files.nsh'))}"
Section
${policy.join('\n')}
  StrCpy $INSTDIR "${literal(installed)}"
  ReadEnvStr $0 "GPUI_TEST_LOCK"
  StrCmp $0 "1" 0 +2
  FileOpen $9 "${literal(lockedFile)}" a
  !insertmacro gpuiRetireOwnedFiles
  SetErrorLevel 0
SectionEnd
`
  fs.writeFileSync(fixture, content)
  run(compiler, ['-V1', '-INPUTCHARSET', 'UTF8', fixture])
  for (const [lock, expected] of [
    [true, 2],
    [false, 0]
  ]) {
    const result = spawnSync(probe, [], {
      windowsHide: true,
      timeout: 30000,
      env: { ...process.env, GPUI_TEST_LOCK: lock ? '1' : '0' }
    })
    if (result.error) throw result.error
    assert.equal(result.status, expected, `NSIS scope/retirement probe (lock=${lock})`)
    for (const p of owned) {
      const restored = path.join(installed, p)
      if (lock)
        assert(
          fs.readFileSync(restored).equals(fs.readFileSync(referenceFile(p))),
          `not fully restored: ${p}`
        )
      else assert(!fs.existsSync(restored), `not retired: ${p}`)
    }
    for (const p of sentinels) assert.equal(fs.readFileSync(p, 'utf8'), 'user-owned sentinel')
  }
  return {
    policyCases: Object.keys(caseMap),
    lockedFileRollback: true,
    restoredBytesMatchStaging: true,
    ownedFilesRetired: owned.length,
    retainedUserFiles: sentinels.map((p) => path.relative(scratch, p)),
    scope: 'Actual NSIS macros in a disposable fixture, without shell or registry registration.'
  }
}
module.exports = { writeOwnedInventory, exerciseRetentionPolicy }
