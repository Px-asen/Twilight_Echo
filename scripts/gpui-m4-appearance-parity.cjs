'use strict'

const { spawn, spawnSync, execFileSync } = require('node:child_process')
const {
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
  openSync,
  closeSync
} = require('node:fs')
const { resolve, join, delimiter } = require('node:path')
const { once } = require('node:events')
const assert = require('node:assert/strict')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function main(argv = process.argv.slice(2)) {
  const electronOnly = argv.includes('--electron-only')
  const outArg = argv.find((a) => !a.startsWith('--'))
  const root = resolve(__dirname, '..')
  const referenceRoot = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  const output = resolve(outArg || join(root, '.cache/parity', `m4-appearance-${Date.now()}`))
  if (existsSync(output)) throw new Error(`Evidence directory already exists: ${output}`)
  mkdirSync(output, { recursive: true })

  const referenceProfile = join(output, 'electron-profile')
  const nativeProfile = join(output, 'gpui-profile')
  mkdirSync(referenceProfile, { recursive: true })
  mkdirSync(join(nativeProfile, 'data'), { recursive: true })

  const initialSettings = {
    onboardingCompleted: true,
    language: 'zh-CN',
    theme: 'dark',
    homePageMode: 'local',
    startupHomePage: 'local',
    libraryFolders: [],
    watchLibrary: false,
    windowTransparency: false,
    launchAtLogin: false,
    smtcEnabled: false,
    remoteControlEnabled: false,
    softwareVolume: 0
  }
  writeFileSync(join(referenceProfile, 'settings.json'), JSON.stringify(initialSettings, null, 2))
  writeFileSync(join(nativeProfile, 'data/settings.json'), JSON.stringify(initialSettings, null, 2))

  const capture = join(root, 'target/debug/examples/capture_client.exe')
  const native = resolve(
    process.env.TWILIGHT_GPUI_EXECUTABLE || join(root, 'target/release/twilight-echo-gpui.exe')
  )
  const electron = join(referenceRoot, 'node_modules/electron/dist/electron.exe')
  for (const bin of electronOnly ? [capture, electron] : [capture, native, electron]) {
    if (!existsSync(bin)) throw new Error(`Missing required executable: ${bin}`)
  }

  const env = {
    ...process.env,
    PATH: [join(root, 'target/debug'), process.env.PATH].join(delimiter),
    TWILIGHT_CAPTURE_KEEP_POINTER: '1'
  }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_RENDERER_URL

  const children = []
  const childMeta = []
  let cdp
  let mainCdp

  const bounded = async (operation, label, timeout = 8000) => {
    let timer
    try {
      return await Promise.race([
        operation,
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(new Error(`Timed out: ${label}`)), timeout)
        })
      ])
    } finally {
      clearTimeout(timer)
    }
  }

  const launch = (exe, args, name, cwd, extra) => {
    const log = openSync(join(output, `${name}.log`), 'w')
    const child = spawn(exe, args, {
      cwd,
      env: { ...env, ...extra },
      windowsHide: false,
      stdio: ['ignore', log, log]
    })
    closeSync(log)
    children.push(child)
    const meta = { name, pid: child.pid, child, exitCode: null, signalCode: null }
    childMeta.push(meta)
    child.once('exit', (code, signal) => {
      meta.exitCode = code
      meta.signalCode = signal
    })
    return child
  }

  const until = async (read, label, timeout = 45000) => {
    const deadline = Date.now() + timeout
    while (Date.now() < deadline) {
      const value = await bounded(Promise.resolve().then(read), label)
      if (value) return value
      await sleep(200)
    }
    const exited = childMeta
      .filter((m) => m.child.exitCode !== null)
      .map((m) => `${m.name}(pid=${m.pid},exit=${m.child.exitCode})`)
    throw new Error(
      exited.length ? `Timed out: ${label} [exited: ${exited.join('; ')}]` : `Timed out: ${label}`
    )
  }

  const findWindow = (child) =>
    until(() => {
      if (child.exitCode !== null) throw new Error(`Process ${child.pid} exited (${child.exitCode})`)
      const windows = JSON.parse(
        execFileSync(capture, ['--list', String(child.pid)], {
          env,
          encoding: 'utf8',
          windowsHide: true
        })
      )
      return windows.find(
        (w) => /^Twilight\s?Echo(?:\sGPUI)?$/i.test(w.title) && w.width > 500 && w.height > 400
      )
    }, `main window for pid ${child.pid}`)

  const elevated =
    process.platform === 'win32' &&
    spawnSync('net', ['session'], { stdio: 'ignore', windowsHide: true }).status === 0
  const referenceArgs = [
    referenceRoot,
    '--mute-audio',
    '--inspect=127.0.0.1:0',
    '--remote-debugging-port=0',
    '--remote-debugging-address=127.0.0.1'
  ]
  if (elevated || process.env.DSH_SESSION_ID) referenceArgs.push('--no-sandbox')

  const report = {
    schemaVersion: 1,
    output,
    comparisons: [],
    assertions: {}
  }

  try {
    const reference = launch(electron, referenceArgs, 'electron', referenceRoot, {
      TWILIGHT_DEV_USER_DATA_DIR: referenceProfile,
      TWILIGHT_LOG_DIRECTORY: join(output, 'reference-logs')
    })

    const portFile = join(referenceProfile, 'DevToolsActivePort')
    const mainInspectorUrl = await until(
      () =>
        existsSync(join(output, 'electron.log')) &&
        readFileSync(join(output, 'electron.log'), 'utf8').match(
          /Debugger listening on (ws:\/\/127\.0\.0\.1:\d+\/[^\s]+)/
        )?.[1],
      'Electron main inspector'
    )
    mainCdp = new CdpClient(mainInspectorUrl)
    await bounded(mainCdp.connect(), 'Electron main CDP')

    const port = await until(
      () => existsSync(portFile) && Number(readFileSync(portFile, 'utf8').split('\n')[0]),
      'Electron DevTools port'
    )
    const target = await until(async () => {
      const pages = await (
        await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(4000) })
      ).json()
      return pages.find((p) => p.type === 'page' && p.url.includes('/out/renderer/index.html'))
    }, 'Electron renderer target')

    cdp = new CdpClient(target.webSocketDebuggerUrl)
    await bounded(cdp.connect(), 'Electron renderer CDP')
    await cdp.send('Page.enable')
    await until(
      async () => (await evaluate(cdp, 'document.body?.innerText?.length || 0')) > 40,
      'Electron rendered body'
    )
    await bounded(evaluate(cdp, 'document.fonts.ready.then(()=>true)'), 'Electron fonts')

    const referenceWindow = await findWindow(reference)
    await bounded(
      evaluate(
        mainCdp,
        `(()=>{const {BrowserWindow}=process.mainModule.require('electron');
        const w=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Twilight Echo');
        if(!w)throw new Error('Reference main window missing');
        w.webContents.setAudioMuted(true);w.webContents.setBackgroundThrottling(false);w.showInactive();return w.id})()`
      ),
      'show reference window'
    )

    const launchCandidate = (name) =>
      launch(native, [], name, root, {
        TWILIGHT_GPUI_PROFILE: nativeProfile,
        TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: '0',
        TWILIGHT_GPUI_AUDIT_STATE: join(nativeProfile, 'audit-state.json')
      })

    let candidate = electronOnly ? null : launchCandidate('gpui')
    let candidateWindow = electronOnly ? null : await findWindow(candidate)

    let lastAudit = null
    const readState = () => {
      if (electronOnly) return null
      try {
        lastAudit = JSON.parse(readFileSync(join(nativeProfile, 'audit-state.json'), 'utf8'))
        return lastAudit
      } catch {
        return lastAudit
      }
    }

    if (!electronOnly) {
      await until(() => {
        const s = readState()
        return s?.pid === candidate.pid && s.tool === null && s
      }, 'GPUI initial home state')
    }

    const width = Math.round((1200 * referenceWindow.dpi) / 96)
    const height = Math.round((800 * referenceWindow.dpi) / 96)
    const scale = candidateWindow && candidateWindow.dpi > 0 ? candidateWindow.dpi / 96 : 1.0

    const captureOne = (win, name, prepare = false) => {
      const args = [win.hwnd, String(win.pid), String(width), String(height), join(output, `${name}.png`)]
      if (prepare) args.push('--prepare')
      return JSON.parse(execFileSync(capture, args, { env, encoding: 'utf8', windowsHide: true, timeout: 15000 }))
    }

    const box = (id) => readState()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
    const assertInsideViewport = (label, rect, minW = 1, minH = 1) => {
      assert.ok(rect && rect[2] >= minW && rect[3] >= minH, `${label}: expected rect >= ${minW}x${minH}, got ${JSON.stringify(rect)}`)
      assert.ok(rect[0] >= -0.5 && rect[1] >= -0.5, `${label}: clipped at top/left: ${JSON.stringify(rect)}`)
      assert.ok(rect[0] + rect[2] <= 1200.5 && rect[1] + rect[3] <= 800.5, `${label}: clipped at right/bottom: ${JSON.stringify(rect)}`)
    }
    const assertStageDisjointFromInspector = (scene, stageRect, inspectorRect, toggle3dRect) => {
      assertInsideViewport(`${scene}:stage`, stageRect, 100, 100)
      assertInsideViewport(`${scene}:inspector`, inspectorRect, 200, 100)
      const hOverlap = Math.max(0, Math.min(stageRect[0] + stageRect[2], inspectorRect[0] + inspectorRect[2]) - Math.max(stageRect[0], inspectorRect[0]))
      const vOverlap = Math.max(0, Math.min(stageRect[1] + stageRect[3], inspectorRect[1] + inspectorRect[3]) - Math.max(stageRect[1], inspectorRect[1]))
      assert.equal(hOverlap > 0.5 && vOverlap > 0.5, false, `${scene}: preview stage ${JSON.stringify(stageRect)} overlaps inspector ${JSON.stringify(inspectorRect)}`)
      assert.ok(stageRect[0] + stageRect[2] <= inspectorRect[0] + 0.5, `${scene}: stage right edge ${stageRect[0] + stageRect[2]} exceeds inspector left edge ${inspectorRect[0]}`)
      if (toggle3dRect) {
        assertInsideViewport(`${scene}:toggle3d`, toggle3dRect, 40, 20)
        const tH = Math.max(0, Math.min(toggle3dRect[0] + toggle3dRect[2], inspectorRect[0] + inspectorRect[2]) - Math.max(toggle3dRect[0], inspectorRect[0]))
        const tV = Math.max(0, Math.min(toggle3dRect[1] + toggle3dRect[3], inspectorRect[1] + inspectorRect[3]) - Math.max(toggle3dRect[1], inspectorRect[1]))
        assert.equal(tH > 0.5 && tV > 0.5, false, `${scene}: 3D toggle ${JSON.stringify(toggle3dRect)} overlaps inspector ${JSON.stringify(inspectorRect)}`)
      }
      return { stageRect, inspectorRect, toggle3dRect, hOverlap, vOverlap }
    }
    const clickNative = async (id, fraction = 0.5) => {
      if (electronOnly) return
      const b = await until(() => box(id), `native element ${id}`, 10000)
      const x = Math.round((b[0] + b[2] * fraction) * scale)
      const y = Math.round((b[1] + b[3] * 0.5) * scale)
      execFileSync(capture, ['--client-click', candidateWindow.hwnd, String(candidateWindow.pid), String(x), String(y)], {
        env,
        windowsHide: true,
        timeout: 8000
      })
      await sleep(220)
    }

    const capturePair = async (tag) => {
      await sleep(350)
      captureOne(referenceWindow, `electron-${tag}`)
      if (electronOnly) {
        report.comparisons.push({ scene: tag, electronCaptured: true })
        return { scene: tag, electronCaptured: true }
      }
      captureOne(candidateWindow, `gpui-${tag}`)
      const diff = compareFiles(
        join(output, `electron-${tag}.png`),
        join(output, `gpui-${tag}.png`),
        join(output, `${tag}-diff`)
      )
      report.comparisons.push({ scene: tag, ...diff })
      return diff
    }

    // 1. Initial Home
    captureOne(referenceWindow, 'electron-home', true)
    if (!electronOnly) {
      captureOne(candidateWindow, 'gpui-home', true)
      report.comparisons.push({
        scene: 'home',
        ...compareFiles(join(output, 'electron-home.png'), join(output, 'gpui-home.png'), join(output, 'home-diff'))
      })
    } else {
      report.comparisons.push({ scene: 'home', electronCaptured: true })
    }

    // 2. Settings -> Appearance
    await evaluate(
      cdp,
      'document.querySelector("button.settings-btn:not(.plugin-titlebar-btn):not(.dsp-btn):not(.zones-btn):not(.appearance-btn)")?.click()'
    )
    await until(() => evaluate(cdp, '!!document.querySelector("[data-settings-category=\\"appearance\\"]")'), 'Electron settings nav')
    await evaluate(cdp, 'document.querySelector("[data-settings-category=\\"appearance\\"]").click()')
    await until(() => evaluate(cdp, '!!document.querySelector("#appearance")'), 'Electron appearance settings section')

    if (!electronOnly) {
      await clickNative('tb-settings')
      await until(() => readState()?.tool === 'Settings', 'GPUI Settings open')
      await clickNative('settings-nav-appearance')
      await until(() => readState()?.settingsSection === 'appearance', 'GPUI Appearance settings section')

      // Verify tone change in Settings -> Appearance (`settings-appearance-tone-light` -> back to `dark`)
      await clickNative('settings-appearance-tone-light')
      await until(() => readState()?.appearanceRuntime?.tone === 'pureWhite', 'GPUI tone switched to pureWhite')
      await clickNative('settings-appearance-tone-dark')
      await until(() => readState()?.appearanceRuntime?.tone === 'dark', 'GPUI tone switched back to dark')
      report.assertions.settingsAppearance = {
        toneSwitched: true,
        settingsModel: readState()?.settingsAppearance,
        auditBounds: [
          'settings-appearance-open-studio',
          'settings-appearance-tone-system',
          'settings-appearance-tone-light',
          'settings-appearance-tone-dark',
          'settings-appearance-bg-edit',
          'settings-appearance-accent-disc',
          'settings-appearance-wt-disc'
        ].map((k) => {
          const b = box(k)
          assert.ok(b && b[2] > 0 && b[3] > 0, `expected non-zero audit bounds for ${k}, got ${JSON.stringify(b)}`)
          if (k.startsWith('settings-appearance-tone-')) {
            assert.ok(b[2] > 24 && b[3] > 20, `expected full pill bounds (>24x20) for ${k}, got ${JSON.stringify(b)}`)
          }
          return { key: k, rect: b }
        })
      }
    }
    await capturePair('settings-appearance')

    // 3. Open Appearance Workspace -> Adjust Tab (2D)
    await evaluate(cdp, 'document.querySelector(".appearance-btn")?.click()')
    await until(
      () => evaluate(cdp, '!!document.querySelector("[data-appearance-workspace=\\"customize\\"]")'),
      'Electron appearance workspace'
    )
    if (!electronOnly) {
      await clickNative('tb-appearance')
      await until(
        () => readState()?.tool === 'Appearance' && readState()?.appearanceWorkspace?.activeTab === 'Adjust',
        'GPUI Appearance Adjust tab'
      )
      await sleep(250)
      report.assertions.adjustBounds = [
        'appearance-tab-adjust',
        'appearance-tab-studio',
        'appearance-tab-workshop',
        'appearance-adjust-inspector',
        'appearance-preview-stage',
        'appearance-preview-part-material',
        'appearance-toggle-3d',
        'appearance-dock-part-overview',
        'appearance-dock-part-material',
        'appearance-undo',
        'appearance-redo'
      ].map((k) => {
        const b = box(k)
        assert.ok(b && b[2] > 0 && b[3] > 0, `expected non-zero audit bounds for ${k}, got ${JSON.stringify(b)}`)
        return { key: k, rect: b }
      })
      const mat2d = box('appearance-preview-part-material')
      assertInsideViewport('adjust-2d:titleBar', mat2d, 120, 20)
      report.assertions.layoutChecks = {
        adjust2d: {
          titleBarRect: mat2d,
          ...assertStageDisjointFromInspector(
            'adjust-2d',
            box('appearance-preview-stage'),
            box('appearance-adjust-inspector'),
            box('appearance-toggle-3d')
          )
        }
      }
    }
    await capturePair('appearance-adjust-2d')

    // 4. Toggle 3D Preview
    if (!electronOnly) {
      await clickNative('appearance-toggle-3d')
      await until(() => readState()?.appearanceWorkspace?.is3dPreview === true, 'GPUI 3D preview active')
      await sleep(250)
      const angleRect = await until(() => box('appearance-view-angle-control'), '3D angle control bounds', 5000)
      assertInsideViewport('adjust-3d:angleControl', angleRect, 120, 24)
      const mat3d = await until(() => box('appearance-preview-part-material'), '3D titleBar bounds', 5000)
      assertInsideViewport('adjust-3d:titleBar', mat3d, 120, 20)
      report.assertions.layoutChecks.adjust3d = {
        titleBarRect: mat3d,
        angleControlRect: angleRect,
        ...assertStageDisjointFromInspector(
          'adjust-3d',
          box('appearance-preview-stage'),
          box('appearance-adjust-inspector'),
          box('appearance-toggle-3d')
        )
      }
    }
    await evaluate(
      cdp,
      'Array.from(document.querySelectorAll("button")).find(b=>/3D|立体/i.test((b.textContent||"")+" "+(b.title||"")+" "+(b.getAttribute("aria-label")||"")))?.click()'
    )
    await until(
      () => evaluate(cdp, '!!document.querySelector(".appearance-view-angle-controls")'),
      'Electron 3D angle control mounted'
    )
    await capturePair('appearance-adjust-3d')
    if (!electronOnly) {
      await clickNative('appearance-toggle-3d')
      await until(() => readState()?.appearanceWorkspace?.is3dPreview === false, 'GPUI returned to 2D preview')
    }

    // 5. Switch to Theme Studio Tab + Save & Persistence
    if (!electronOnly) {
      await clickNative('appearance-tab-studio')
      await until(
        () => readState()?.appearanceWorkspace?.activeTab === 'Studio',
        'GPUI Theme Studio tab'
      )
      await sleep(250)
      const studioRect = await until(() => box('appearance-studio-inspector'), 'studio inspector bounds', 5000)
      assert.ok(studioRect[2] > 0 && studioRect[3] > 0, `expected non-zero studio inspector bounds, got ${JSON.stringify(studioRect)}`)
      report.assertions.layoutChecks.studio = assertStageDisjointFromInspector(
        'studio',
        box('appearance-preview-stage'),
        studioRect,
        box('appearance-toggle-3d')
      )
    }
    await evaluate(
      cdp,
      'document.querySelector(".appearance-theme-tools summary")?.click(); setTimeout(()=>document.querySelector("[data-setting-id=\\"theme-studio\\"]")?.click(), 80)'
    )
    await until(
      () => evaluate(cdp, '!!document.querySelector("[data-appearance-context]")'),
      'Electron Theme Studio context tools'
    )
    await capturePair('appearance-studio')

    if (!electronOnly) {
      // Switch part via dock & Save if dirty
      await clickNative('appearance-dock-part-material')
      await until(
        () => readState()?.appearanceWorkspace?.activePart === 'Material',
        'GPUI Studio part switched to Material'
      )
      if (readState()?.appearanceWorkspace?.dirty) {
        for (const k of ['appearance-save', 'appearance-discard']) {
          const b = box(k)
          assert.ok(b && b[2] > 0 && b[3] > 0, `expected non-zero audit bounds for ${k}, got ${JSON.stringify(b)}`)
        }
        await clickNative('appearance-save')
        await sleep(300)
      }

      // 6. Switch to Theme Workshop Tab
      await clickNative('appearance-tab-workshop')
      await until(
        () => readState()?.appearanceWorkspace?.activeTab === 'Workshop',
        'GPUI Theme Workshop tab'
      )
      await sleep(250)
      const wsRect = await until(() => box('appearance-workshop-inspector'), 'workshop inspector bounds', 5000)
      assert.ok(wsRect[2] > 0 && wsRect[3] > 0, `expected non-zero workshop inspector bounds, got ${JSON.stringify(wsRect)}`)
      report.assertions.layoutChecks.workshop = assertStageDisjointFromInspector(
        'workshop',
        box('appearance-preview-stage'),
        wsRect,
        box('appearance-toggle-3d')
      )
    }
    await evaluate(
      cdp,
      'document.querySelector(".appearance-theme-tools summary")?.click(); setTimeout(()=>{const d=document.querySelector(".appearance-advanced-tools"); if(d){d.open=true; d.querySelector("button")?.click()}}, 80)'
    )
    await sleep(500)
    await capturePair('appearance-workshop')

    if (!electronOnly) {
      const storedBeforeRestart = JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8'))
      assert.equal(storedBeforeRestart.theme, 'dark', 'persisted dark theme before restart')

      // 7. Restart persistence verification
      execFileSync(capture, ['--close', candidateWindow.hwnd, String(candidate.pid)], { env, windowsHide: true })
      await until(() => candidate.exitCode !== null, 'GPUI clean shutdown', 15000)

      candidate = launchCandidate('gpui-restarted')
      candidateWindow = await findWindow(candidate)
      const restartedState = await until(() => {
        const s = readState()
        return s?.pid === candidate.pid && s
      }, 'GPUI restarted hydration')
      const storedAfterRestart = JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8'))

      report.assertions.restartPersistence = {
        themeBefore: storedBeforeRestart.theme,
        themeAfter: storedAfterRestart.theme,
        activeThemeAfter: storedAfterRestart.activeTheme,
        restartedRuntimeTone: restartedState?.appearanceRuntime?.tone,
        restartedWorkspacePreset: restartedState?.appearanceWorkspace?.selectedPresetId
      }
      assert.equal(storedAfterRestart.theme, storedBeforeRestart.theme)
    }

    writeFileSync(join(output, 'm4-appearance-report.json'), JSON.stringify(report, null, 2))
    console.log(JSON.stringify({ ok: true, electronOnly, output, scenes: report.comparisons.map((c) => ({ scene: c.scene, width: c.width, height: c.height, changedPixels: c.changedPixels, meanChannelDelta: c.meanChannelDelta, electronCaptured: c.electronCaptured })), assertions: report.assertions }, null, 2))
  } finally {
    cdp?.close()
    mainCdp?.close()
    for (const child of children.reverse()) {
      if (child.exitCode === null) {
        if (process.platform === 'win32') {
          spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], {
            windowsHide: true,
            stdio: 'ignore',
            timeout: 10000
          })
        } else {
          child.kill()
        }
        await Promise.race([once(child, 'exit'), sleep(2000)])
      }
    }
  }
}

if (require.main === module) {
  main(process.argv.slice(2)).catch((err) => {
    console.error(err.stack || err.message)
    process.exitCode = 2
  })
}
