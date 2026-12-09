'use strict'
const { execFileSync } = require('node:child_process')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const assert = require('node:assert/strict')
module.exports = async (
  {
    readCandidateState: state,
    capture,
    candidateWindow: w,
    nativeProfile,
    captureOne,
    until,
    output,
    env,
    restartNative
  },
  reference
) => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    model = () => state()?.onboarding
  const saved = () => JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8'))
  const native = (...args) => execFileSync(capture, args.map(String), { env, windowsHide: true })
  const click = async (id) => {
    for (let i = 0; i < 26; i++) {
      const b = await until(() => state()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
      const x = b[0] + b[2] / 2,
        y = b[1] + b[3] / 2,
        z = w.dpi / 96
      if (
        !['tb-settings', 'onb-primary', 'onb-back', 'onb-skip', 'onb-close'].includes(id) &&
        !id.startsWith('onb-progress-') &&
        (y > 719 || y < 65)
      ) {
        native(
          '--scroll',
          w.hwnd,
          w.pid,
          Math.round(622 * z),
          Math.round(490 * z),
          y < 65 ? 360 : -360
        )
        await sleep(150)
        continue
      }
      native('--client-click', w.hwnd, w.pid, Math.round(x * z), Math.round(y * z))
      await sleep(180)
      return
    }
    throw Error('cannot reach ' + id)
  }
  const branch = process.env.TWILIGHT_GPUI_ONBOARDING_BRANCH === '1'
  const scenes = []
  const scene = async (key) => {
    await until(() => model()?.flow?.scene === key, 'native scene ' + key)
    if (key === 'audio') await until(() => !model()?.discover, 'audio endpoint enumeration')
    await sleep(200)
    captureOne(w, 'gpui-onboarding-' + key)
    scenes.push(key)
  }
  async function verifyMini(quality) {
    await click('onb-primary')
    await click('onb-usage-local')
    await click('onb-primary')
    await until(() => model()?.flow.scene === 'local', 'local only')
    await click('onb-primary')
    await until(() => model()?.flow.scene === 'player', 'streaming step omitted')
    await click('onb-mini')
    await click('onb-openMiniPlayerOnFinish')
    await until(() => model()?.flow.draft.openMiniPlayerOnFinish, 'companion destination selected')
    await click('onb-skip')
    const windows = () => JSON.parse(native('--list', w.pid).toString())
    const mini = await until(
      () =>
        windows().find((m) => m.title === 'Twilight Echo Mini Player' && m.visible && m.width > 0),
      'independent mini window'
    )
    await until(
      () => !windows().some((m) => m.title === 'Twilight Echo' && m.visible),
      'main hidden only after mini opens'
    )
    native(mini.hwnd, mini.pid, mini.width, mini.height, join(output, 'gpui-onboarding-mini.png'))
    if(process.env.TWILIGHT_GPUI_MINI_EDITOR==='1')await require('./gpui-mini-editor-native.cjs')({until,output,nativeProfile,readCandidateState:state,candidateWindow:w,capture,env},mini)
    if (process.env.TWILIGHT_GPUI_MINI_TOOLS === '1')
      await require('./gpui-mini-tools-parity.cjs').native(
        {
          until,
          output,
          nativeProfile,
          readCandidateState: state,
          candidateWindow: w,
          env,
          capture
        },
        mini
      )
    if(process.env.TWILIGHT_GPUI_MINI_INLINE==='1')await require('./gpui-mini-inline-parity.cjs').native({until,output,nativeProfile,readCandidateState:state,candidateWindow:w,capture,env},mini)
    assert.equal(saved().ncmPlaybackQuality, quality)
    const original = JSON.parse(readFileSync(join(output, 'onboarding-original-mini.json'), 'utf8'))
    const dims = saved().miniPlayer
    assert.deepEqual(
      [mini.width, mini.height],
      [
        Math.round((dims.windowWidth * mini.dpi) / 96),
        Math.round((dims.windowHeight * mini.dpi) / 96)
      ],
      'native client has the saved logical size'
    )
    // At fractional Windows DPI Electron rounds opposing edges outward; the GPUI client rounds extent.
    for (const key of ['width', 'height'])
      assert(
        Math.abs(
          original[key] -
            (dims[key === 'width' ? 'windowWidth' : 'windowHeight'] * original.dpi) / 96
        ) <= 1,
        'original client must also match the requested size to a device pixel'
      )
    writeFileSync(
      join(output, 'onboarding-mini.json'),
      JSON.stringify(
        { window: mini, mainVisible: false, preservedQuality: saved().ncmPlaybackQuality },
        null,
        2
      )
    )
  }
  if (reference === null) {
    await until(() => model()?.flow.scene === 'welcome', 'fresh mini path')
    return verifyMini(model().flow.draft.ncmPlaybackQuality)
  }
  await scene('welcome')
  if (branch) {
    for (const id of [
      'theme-pureWhite',
      'accent-emerald',
      'theme-dark',
      'accent-violet',
      'uiDensity-compact',
      'bg-3'
    ])
      await click('onb-' + id)
    await until(
      () => saved().darkAccentColor === 'violet' && saved().lightAccentColor === 'emerald',
      'live tone-specific appearance'
    )
    captureOne(w, 'gpui-welcome-custom')
  }
  await click('onb-primary')
  await scene('usage')
  await click('onb-primary')
  assert.equal(model()?.flow.scene, 'usage')
  await click('onb-usage-both')
  await until(() => model()?.flow.draft.usage === 'both', 'usage choice')
  await click('onb-primary')
  await scene('local')
  const before = model().flow.draft.autoAnalyzeBpm
  await click('onb-autoAnalyzeBpm')
  await click('onb-primary')
  await scene('streaming')
  if (branch) await click('onb-ncmPlaybackQuality-hires')
  await click('onb-progress-2')
  await until(
    () => model()?.flow.scene === 'local' && model().flow.draft.autoAnalyzeBpm === !before,
    'retained draft'
  )
  assert.notEqual(saved().onboardingCompleted, true)
  await click('onb-progress-3')
  await click('onb-primary')
  await scene('player')
  if (branch) {
    for (const id of [
      'mode-mini',
      'playerBar.visibility-autoHide',
      'edit-playing',
      'mode-compact',
      'playerBar.playingPageVisibility-hidden',
      'mini',
      'miniPlayer.showInTaskbar'
    ])
      await click('onb-' + id)
    captureOne(w, 'gpui-player-custom')
  }
  await click('onb-primary')
  await scene('audio')
  const audio = model().devices
  await click('onb-primary')
  await scene('system')
  await click('onb-primary')
  await scene('finish')
  await click('onb-primary')
  await until(() => !model() && saved().onboardingCompleted === true, 'committed setup')
  const settings = saved()
  const keys = [
    'onboardingCompleted',
    'startupHomePage',
    'autoAnalyzeBpm',
    'watchLibrary',
    'onlineLyricsFallback',
    'ncmPlaybackQuality',
    'cachePolicy',
    'playerBar',
    'miniPlayer',
    'closeWindowBehavior',
    'closeToTray',
    'launchAtLogin',
    'taskbarThumbarButtonsEnabled',
    'globalShortcuts',
    'smtcEnabled',
    'discordRpcEnabled',
    'playbackResumeMode'
  ]
  if (branch)
    keys.push(
      'theme',
      'accentColor',
      'lightAccentColor',
      'darkAccentColor',
      'uiDensity',
      'appBackground'
    )
  const actual = Object.fromEntries(keys.map((k) => [k, settings[k]])),
    expected = Object.fromEntries(keys.map((k) => [k, reference[k]]))
  writeFileSync(
    join(output, 'onboarding-paired.json'),
    JSON.stringify({ scenes, actual, expected, audio, page: state()?.page }, null, 2)
  )
  assert.deepEqual(actual, expected)
  if (branch) {
    const checkRuntime = () => {
      const v = state()
      return (
        v?.page === 'local-home' &&
        v.appearanceRuntime.tone === 'dark' &&
        v.appearanceRuntime.accent.toLowerCase() === '#8b5cf6' &&
        v.appearanceRuntime.background === '#0f172a' &&
        v.barRuntime.mode === 'mini' &&
        v.barRuntime.visibility === 'autoHide'
      )
    }
    await until(checkRuntime, 'home shell using saved theme and player')
    captureOne(w, 'gpui-home-custom')
    await restartNative()
    await until(() => !model() && checkRuntime(), 'restarted app uses saved theme and player')
    const scale = w.dpi / 96
    native('--click', w.hwnd, w.pid, Math.round(720 * scale), Math.round(120 * scale))
    await until(() => state()?.barRuntime.revealed === false, 'bar tucks away after delay')
    native('--click', w.hwnd, w.pid, Math.round(1100 * scale), Math.round(788 * scale))
    await until(() => state()?.barRuntime.revealed === true, 'bar revealed at bottom edge')
    const rect = await until(() => state()?.elements?.['tb-settings']?.[0], 'settings entry')
    native(
      '--client-click',
      w.hwnd,
      w.pid,
      Math.round((rect[0] + rect[2] / 2) * scale),
      Math.round((rect[1] + rect[3] / 2) * scale)
    )
    await click('settings-nav-general')
    await until(() => state()?.settingsSection === 'general', 'general preferences')
    await click('settings-target-reopen-onboarding')
    await until(() => model()?.flow.scene === 'welcome', 'reopen in general settings')
    await click('onb-skip')
    await until(() => !model() && checkRuntime(), 'skip reopened wizard without replacing home')
    const after = saved()
    assert.deepEqual(Object.fromEntries(keys.map((k) => [k, after[k]])), actual)
    writeFileSync(
      join(output, 'onboarding-reopen.json'),
      JSON.stringify(
        { theme: state().appearanceRuntime, bar: state().barRuntime, settingsPreserved: true },
        null,
        2
      )
    )
    // A second run takes the short local path. The extra flag must open a real
    // companion window, not just save a preference in the main renderer.
    await click('tb-settings')
    await click('settings-nav-general')
    await click('settings-target-reopen-onboarding')
    await until(() => model()?.flow.scene === 'welcome', 'second setup entry')
    await verifyMini(actual.ncmPlaybackQuality)
  }
}
