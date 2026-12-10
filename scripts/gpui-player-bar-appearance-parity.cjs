'use strict'
const { execFileSync } = require('node:child_process'),
  { join } = require('node:path'),
  { readFileSync, writeFileSync } = require('node:fs'),
  assert = require('node:assert/strict')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
module.exports = async (ctx) => {
  const {
    capture,
    candidateWindow: w,
    readCandidateState: state,
    captureOne,
    nativeProfile,
    env,
    until,
    output
  } = ctx
  const call = (...a) =>
    execFileSync(capture, a.map(String), {
      env,
      windowsHide: true,
      encoding: 'utf8',
      timeout: 12000
    })
  const stored = () => JSON.parse(readFileSync(join(nativeProfile, 'data/settings.json'), 'utf8'))
  const prefs = () => ({
    bar: stored().playerBar?.mode || 'standard',
    mini: stored().miniPlayer?.activeStyleId || 'aurora-glass'
  })
  const element = (id) => state()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
  const snap = (tag) => captureOne(w, 'gpui-' + tag)
  const save = (tag, v) => writeFileSync(join(output, tag + '.json'), JSON.stringify(v, null, 2))
  async function hit(id, inside = false, fraction = 0.5) {
    for (let n = 0; n < 28; n++) {
      const z = w.dpi / 96,
        b = await until(() => element(id), id, 5000),
        x = b[0] + b[2] * fraction,
        y = b[1] + b[3] / 2
      const panel = element('bar-detail-close'),
        footer = element('appearance-apply')
      const top = (panel?.[1] || 25) + 42,
        bottom = (footer?.[1] || w.height / z) - 20
      if (inside && (y < top || y > bottom)) {
        call(
          '--scroll',
          w.hwnd,
          w.pid,
          Math.round((b[0] + Math.min(b[2] * 0.5, 100)) * z),
          Math.round((top + bottom) * 0.5 * z),
          y < top ? 300 : -300
        )
        await sleep(170)
        continue
      }
      call('--client-click', w.hwnd, w.pid, Math.round(x * z), Math.round(y * z))
      await sleep(170)
      return
    }
    throw new Error('cannot reveal ' + id)
  }
  const before = prefs()
  await hit('tb-appearance')
  await hit('appearance-part-player-bar')
  await hit('bar-parameters')
  await until(() => element('bar-more'), 'bar parameters open')
  snap('appearance-bar-parameters')
  await hit('bar-more')
  await until(() => element('bar-mode-standard'), 'native detail inspector')
  snap('appearance-bar-details')
  await hit('bar-appearance-mini', true)
  await until(() => element('settings-mini-disclosure'), 'mini group mounted')
  if (!element('mp-style-porcelain')) await hit('settings-mini-disclosure', true)
  await hit('mp-style-porcelain', true)
  await until(() => prefs().mini === 'porcelain', 'immediate nested skin')
  await hit('bar-appearance-mini', true)
  await hit('bar-mode-mini', true)
  await until(() => state()?.barDraft?.mode === 'mini', 'preview mode updated')
  const during = prefs()
  assert.equal(during.bar, before.bar)
  assert.equal(state().barRuntime.mode, 'standard')
  await hit('bar-detail-close')
  await hit('appearance-apply')
  await until(
    () => prefs().bar === 'mini' && state()?.barRuntime?.mode === 'mini',
    'native applied'
  )
  const result = { before, during, after: prefs() }
  assert.deepEqual(
    result,
    JSON.parse(readFileSync(join(output, 'appearance-bar-commit.json'), 'utf8'))
  )
  save('appearance-bar-paired', result)
  await hit('bar-material-frosted')
  await until(() => state()?.barDraft?.material?.mode === 'frosted', 'frosted draft')
  await hit('bar-mat-slider-blur', false, 0.4)
  await until(() => Math.abs((state()?.barDraft?.material?.blur ?? -100) - 16) <= 2, 'frosted blur')
  assert.notEqual(
    stored().appearanceLayers?.scopes?.['player-bar']?.dark?.material?.mode,
    'frosted'
  )
  await hit('appearance-discard')
  await until(() => state()?.barDraft?.material?.mode === 'theme', 'abandoned material')
  await hit('bar-material-solid')
  if (process.env.TWILIGHT_GPUI_VERIFY_BAR_MATERIAL === '1') {
    await hit('bar-material-color-source')
    await hit('bar-material-color-source-opt-1')
    await hit('bar-material-color')
    const dlg = await until(
      () =>
        JSON.parse(call('--list', w.pid)).find(
          (d) => d.visible && d.hwnd !== w.hwnd && d.width > 240 && d.height > 175 && d.title
        ),
      'native RGB dialog',
      7000
    )
    call('--color-choice', dlg.hwnd, dlg.pid, '376a9d')
    await until(
      () => state()?.barDraft?.material?.color === '#376a9d',
      'native chose custom pigment'
    )
    assert.notEqual(
      stored().appearanceLayers?.scopes?.['player-bar']?.dark?.material?.color,
      '#376a9d'
    )
  }
  await hit('appearance-apply')
  await until(
    () => stored().appearanceLayers?.scopes?.['player-bar']?.dark?.material?.mode === 'solid',
    'applied material'
  )
  if (process.env.TWILIGHT_GPUI_VERIFY_BAR_MATERIAL === '1')
    assert.deepEqual(
      stored().appearanceLayers.scopes['player-bar'].dark.material,
      JSON.parse(readFileSync(join(output, 'appearance-bar-material-reference.json'), 'utf8'))
    )
  save('appearance-bar-material', {
    mode: stored().appearanceLayers.scopes['player-bar'].dark.material.mode,
    otherTone: stored().appearanceLayers.scopes['player-bar'].light.material.mode,
    discardedBlur: true
  })
}
