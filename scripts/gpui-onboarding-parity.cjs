'use strict'
const { evaluate } = require('./theme-visual-regression.cjs')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const assert = require('node:assert/strict')
module.exports = async (context) => {
  if (process.env.TWILIGHT_GPUI_ONBOARDING_MINI_ONLY === '1') {
    await require('./gpui-onboarding-original-mini.cjs')(context)
    return require('./gpui-onboarding-native.cjs')(context, null)
  }
  const { cdp, referenceWindow, referenceProfile, captureOne, until, output } = context
  const read = (js) => evaluate(cdp, js),
    scenes = []
  const current = () => read("document.querySelector('.onb-dot[aria-current=step]')?.title")
  const next = () => read("document.querySelector('.onb-btn-primary').click()")
  const scene = async (key, name) => {
    await until(async () => (await current()) === name, 'reference ' + name)
    await until(
      () =>
        read(
          "!!document.querySelector('.onb-viewport > :first-child')&&!document.querySelector('.onb-viewport [class*=leave-active],.onb-viewport [class*=enter-active]')"
        ),
      'transition'
    )
    const info = await read(
      "(()=>{const w=document.querySelector('.onboarding-wizard');const copy=w.querySelector('.onb-viewport').innerText;return {copy, steps:[...w.querySelectorAll('.onb-dot')].map(d=>({title:d.title,disabled:d.disabled})), primary:w.querySelector('.onb-btn-primary').innerText, enabled:!w.querySelector('.onb-btn-primary').disabled}})()"
    )
    scenes.push({ key, ...info })
    captureOne(referenceWindow, 'electron-onboarding-' + key)
    return info
  }
  const branch = process.env.TWILIGHT_GPUI_ONBOARDING_BRANCH === '1'
  const radio = async (group, index) => {
    const selector = '[aria-label="' + group + '"] [role=radio]'
    const q = 'document.querySelectorAll(' + JSON.stringify(selector) + ')[' + index + ']'
    await read(q + '.click()')
    await until(() => read(q + ".getAttribute('aria-checked')==='true'"), group)
  }
  await scene('welcome', '欢迎')
  if (branch) {
    await radio('外观模式', 1)
    await radio('主题色', 2)
    await radio('外观模式', 2)
    await radio('主题色', 0)
    await radio('界面密度', 0)
    await radio('应用背景', 3)
    captureOne(referenceWindow, 'electron-welcome-custom')
  }
  await next()
  const usage = await scene('usage', '听歌习惯')
  assert(!usage.enabled)
  await read("document.querySelectorAll('.onb-viewport [role=radio]')[2].click()")
  await next()
  await scene('local', '本地曲库')
  // Draft changes are revisitable before Save. No account, device or OS integration is enabled.
  const toggle = '.onb-viewport [role=switch]'
  const before = await read(
    'document.querySelectorAll(' + JSON.stringify(toggle) + ")[1].getAttribute('aria-checked')"
  )
  await read('document.querySelectorAll(' + JSON.stringify(toggle) + ')[1].click()')
  await next()
  await scene('streaming', '流媒体')
  if (branch) await radio('在线播放音质', 4)
  await read("document.querySelector('.onb-dot[title=本地曲库]').click()")
  await until(
    async () =>
      (await current()) === '本地曲库' &&
      (await read(
        'document.querySelectorAll(' + JSON.stringify(toggle) + ")[1]?.getAttribute('aria-checked')"
      )) === (before === 'true' ? 'false' : 'true'),
    'local draft survives returning'
  )
  await read("document.querySelector('.onb-dot[title=流媒体]').click()")
  await until(async () => (await current()) === '流媒体', 'return to streaming')
  await next()
  await scene('player', '播放器形态')
  if (branch) {
    await radio('播放栏形态', 1)
    await radio('播放栏可见性', 1)
    await radio('设置页面', 1)
    await radio('播放栏形态', 2)
    await radio('播放栏可见性', 2)
    await read("document.querySelector('.onb-player-extras summary').click()")
    await read("document.querySelector('.onb-player-extras [role=switch]').click()")
    captureOne(referenceWindow, 'electron-player-custom')
  }
  await next()
  await scene('audio', '声音输出')
  await next()
  await scene('system', '任务栏与后台')
  await next()
  await scene('finish', '完成')
  await next()
  await until(() => read("!document.querySelector('.onboarding-wizard')"), 'saved onboarding exits')
  const saved = JSON.parse(readFileSync(join(referenceProfile, 'settings.json'), 'utf8'))
  assert.equal(saved.onboardingCompleted, true)
  assert.equal(saved.autoAnalyzeBpm, before !== 'true')
  writeFileSync(
    join(output, 'onboarding-original.json'),
    JSON.stringify(
      {
        scenes,
        choice: { usage: 'both', autoAnalyzeBpm: saved.autoAnalyzeBpm },
        saved: {
          onboardingCompleted: saved.onboardingCompleted,
          startupHomePage: saved.startupHomePage,
          playerBar: saved.playerBar,
          closeWindowBehavior: saved.closeWindowBehavior
        }
      },
      null,
      2
    )
  )
  if (branch) {
    const uiClick = async (selector) => {
      await until(
        () => read('!!document.querySelector(' + JSON.stringify(selector) + ')'),
        selector
      )
      await read('document.querySelector(' + JSON.stringify(selector) + ').click()')
    }
    await uiClick('.settings-btn[aria-label="设置"]')
    await uiClick('[data-settings-category="general"]')
    await uiClick('#setting-onboarding button')
    await until(async () => (await current()) === '欢迎', 'reopen original wizard')
    await require('./gpui-onboarding-original-mini.cjs')(context)
  }
  await require('./gpui-onboarding-native.cjs')(context, saved)
}
