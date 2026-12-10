import { mkdirSync } from 'node:fs'
import { join } from 'node:path'
const FIXED_DATE = '2026-04-01T12:00:00+08:00'

async function waitGpuiLibraryReady(gpui, minCount, timeoutMs = 30000) {
  const autoDeadline = Date.now() + 2500
  while (Date.now() < autoDeadline) {
    const u = gpui.readUi()
    if ((u?.libraryCount ?? 0) >= minCount && isScanSettled(u?.scan)) {
      return u
    }
    await sleep(100)
  }

  await gpui.clickElement('tb-settings')
  await gpui.waitUntil(() => gpui.readUi()?.tool === 'Settings', 'Settings opened')
  await gpui.clickElement('settings-nav-library')
  await gpui.waitForElement('settings-scan-toggle', 10000)
  if (!gpui.readUi()?.diagnosticsOpen) {
    await gpui.clickElement('settings-scan-toggle')
  }
  await gpui.waitForElement('settings-scan-library', 10000)
  for (let i = 0; i < 8; i += 1) {
    const u = gpui.readUi()
    const rect = u?.elements?.['settings-scan-library']?.[0]
    if (rect && rect[1] >= 40 && rect[1] + rect[3] <= (u.height || 880) - 16) break
    await gpui.scrollLogical(Math.round((u?.width || 1200) * 0.65), Math.round((u?.height || 800) * 0.5), -360)
    await sleep(150)
  }
  await gpui.clickElement('settings-scan-library')
  const ready = await gpui.waitUntil(() => {
    const u = gpui.readUi()
    return isScanSettled(u?.scan) && (u?.libraryCount ?? 0) >= minCount ? u : null
  }, `GPUI libraryCount >= ${minCount}`, timeoutMs)

  if (gpui.readUi()?.tool === 'Settings') {
    await gpui.clickElement('tb-settings')
    await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'Settings closed')
  }
  return ready
}

export function registerTests(suite) {
  suite.test({
    id: 'F21-T2-01',
    feature: 'F21',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    foreground: true,
    tags: ['visual-parity', 'responsive', '1280x720', '1920x1080', 'png-guard'],
    title: 'Responsive layout (1280x720 vs 1920x1080) launches real GPUI process and validates rendered PNGs via visual-parity.mjs',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f21-t2-01')
      mkdirSync(workDir, { recursive: true })
      const profileDir = join(workDir, 'gpui')
      const musicDir = join(workDir, 'music')
      ctx.fixtures.writeTaggedWavFixture(join(musicDir, 'Layout Check.wav'), {
        title: 'Layout Check',
        artist: 'Responsive Artist',
        album: 'Viewport Suite',
        seconds: 4
      })
      ctx.fixtures.writeGpuiSettings(
        profileDir,
        { theme: 'dark', language: 'zh-CN', libraryFolders: [musicDir], softwareVolume: 0 },
        { includeHiddenPages: true }
      )

      const gpui = await ctx.gpui.launchDesktop({
        profileDir,
        visualDate: FIXED_DATE,
        visualFrameSeconds: 0,
        foreground: true,
        viewport: { width: 1280, height: 720, logical: false }
      })
      await waitGpuiLibraryReady(gpui, 1)

      const png720 = join(workDir, 'f21-t2-01-1280x720.gpui.png')
      gpui.captureWindow(png720, {
        width: 1280,
        height: 720,
        logical: false,
        prepare: true,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      ctx.assert.assertPngValid(png720)
      const info720 = ctx.visual.inspectPng(png720)
      ctx.assert.equal(info720.isBlankBlack, false)
      ctx.assert.ok(info720.width >= 1200 && info720.height >= 680, `Expected ~1280x720 capture, got ${info720.width}x${info720.height}`)

      gpui.prepareWindow(1920, 1080, false)
      const png1080 = join(workDir, 'f21-t2-01-1920x1080.gpui.png')
      gpui.captureWindow(png1080, {
        width: 1920,
        height: 1080,
        logical: false,
        prepare: false,
        foreground: true,
        captureMethod: 'copyFromScreen'
      })
      ctx.assert.assertPngValid(png1080)
      const info1080 = ctx.visual.inspectPng(png1080)
      ctx.assert.equal(info1080.isBlankBlack, false)
      ctx.assert.ok(
        info1080.width > info720.width && info1080.height > info720.height,
        `Expected 1920x1080 capture (${info1080.width}x${info1080.height}) to exceed 1280x720 (${info720.width}x${info720.height})`
      )
      await gpui.close()
    }
  })
}
