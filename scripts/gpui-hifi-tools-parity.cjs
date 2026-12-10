const { execFileSync } = require('node:child_process')
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
const { evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

module.exports = async ({
  cdp,
  capture,
  candidateWindow: win,
  referenceWindow,
  readCandidateState: ui,
  captureOne,
  until,
  output,
  env
}) => {
  const click = async (id) => {
    const rect = await until(() => ui()?.elements?.[id]?.find((r) => r[2] > 0 && r[3] > 0), id)
    execFileSync(
      capture,
      [
        '--client-click',
        win.hwnd,
        String(win.pid),
        ...rect
          .slice(0, 2)
          .map((x, i) => String(Math.round(((x + rect[i + 2] / 2) * win.dpi) / 96)))
      ],
      { env, windowsHide: true }
    )
    await sleep(180)
  }
  const ref = (js) => evaluate(cdp, js)
  await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
  const {DatabaseSync}=require('node:sqlite')
  const catalog=new DatabaseSync(join(output,'gpui-profile/data/twilight.sqlite'),{readOnly:true})
  const published=catalog.prepare("SELECT 1 FROM catalog_memberships m JOIN catalog_native_bindings b ON b.id=m.source_id JOIN catalog_entities e ON e.id=b.recording WHERE e.kind='recording' LIMIT 1").get()
  catalog.close()
  if(published)await click('consent-decline')
  await until(
    () => ref("!!document.querySelector('.hero-actions .transport-play')"),
    'reference playable album'
  )
  await ref("document.querySelector('.hero-actions .transport-play').click()")
  await until(
    () => ref("!!document.querySelector('.player-bar .btn-play[aria-label=暂停]')"),
    'reference playback'
  )
  await ref("document.querySelector('.player-bar .btn-play[aria-label=暂停]').click()")
  await click('home-hero-play')
  await until(() => ui()?.elements?.['pb-hifi']?.length, 'native playing bar')
  await click('pb-play-pause')
  await ref("document.querySelector('.hifi-toggle-button').click()")
  await until(
    () =>
      ref(
        "Array.from(document.querySelectorAll('.deck-rail-btn')).some(b=>b.textContent.trim()==='工具')"
      ),
    'reference tools tab'
  )
  await ref(
    "Array.from(document.querySelectorAll('.deck-rail-btn')).find(b=>b.textContent.trim()==='工具').click()"
  )
  const selector = '.deck-select[title="睡眠定时器"]'
  const note = () =>
    ref(
      'document.querySelector(' +
        JSON.stringify(selector) +
        ')?.closest(".deck-card")?.querySelector(".deck-note")?.textContent?.trim()'
    )
  await until(note, 'reference timer')
  await click('pb-hifi')
  await click('hifi-tab-tools')
  const observations = []
  for (const [state, id, index, label] of [
    ['off', 'off', 0, '关闭后保持播放'],
    ['trackEnd', 'trackEnd', 4, '当前曲结束后停止'],
    ['queueEnd', 'queueEnd', 5, '队列结束后停止'],
    ['minutes', '15', 1, '15 分钟后停止'],
    ['cancel', 'off', 0, '关闭后保持播放']
  ]) {
    if (state !== 'off') {
      await ref(
        '(()=>{const el=document.querySelector(' +
          JSON.stringify(selector) +
          '); el.value=' +
          JSON.stringify(id) +
          '; el.dispatchEvent(new Event("change",{bubbles:true}));})()'
      )
      await click('hifi-sleep-trigger')
      await click('hifi-sleep-opt-' + index)
    }
    await until(async () => (await note())?.includes(label), 'reference ' + state)
    await until(() => {
      const h = ui()?.hifi
      return (
        h?.open &&
        h.active_tab === 'tools' &&
        (id === 'off'
          ? h.sleep_timer == null
          : h.sleep_timer?.mode === (id === '15' ? 'minutes' : id) &&
            h.sleep_timer.active &&
            (id !== '15' || h.sleep_timer.minutes === 15))
      )
    }, 'native ' + state)
    await sleep(350)
    captureOne(referenceWindow, 'electron-sleep-' + state)
    captureOne(win, 'gpui-sleep-' + state)
    observations.push({
      state,
      reference: await note(),
      native: ui().hifi.sleep_timer,
      comparison: compareFiles(
        join(output, 'electron-sleep-' + state + '.png'),
        join(output, 'gpui-sleep-' + state + '.png'),
        join(output, 'sleep-' + state + '-comparison')
      )
    })
  }
  const source = await ref(
    "Array.from(document.querySelector('.deck-display').querySelectorAll('.deck-rate-num,.deck-format-plate,.deck-tier,.deck-display-sub')).map(el=>el.innerText.trim())"
  )
  const h = ui().hifi
  require('node:assert/strict').deepEqual(
    source.map((s) => s.toLowerCase()),
    [
      (h.sample_rate_hz / 1000).toFixed(1),
      h.codec,
      h.source_tier,
      h.bit_depth + ' bit · ' + h.bitrate_kbps + ' kbps',
      h.source_label
    ].map((s) => s.toLowerCase())
  )
  for (const rate of env.TWILIGHT_GPUI_HIFI_DSP === '1' ? [1.25, 1.5, 2, 0.75, 1] : [1]) {
    await ref(
      "Array.from(document.querySelectorAll('.deck-card')).find(card=>card.innerText.includes('PLAYBACK RATE')).querySelector('button').click()"
    )
    await click('hifi-rate-cycle')
    await until(
      () =>
        ref(
          "Array.from(document.querySelectorAll('.deck-card')).find(card=>card.innerText.includes('PLAYBACK RATE')).querySelector('.deck-module-copy span').innerText"
        ).then((s) => s === '播放倍速 ' + rate + 'x'),
      'reference rate ' + rate
    )
    await until(() => ui()?.hifi?.playback_rate === rate, 'native rate ' + rate)
    if (rate === 1.25) {
      captureOne(referenceWindow, 'electron-rate')
      captureOne(win, 'gpui-rate')
    }
    observations.push({ rate, sourceReadout: source, nativeRate: ui().hifi.playback_rate })
  }
  await ref("document.querySelector('.deck-rail-btn[title=播放设置]').click()")
  await click('hifi-rail-settings')
  await until(
    () => ui()?.tool === 'Settings' && ui()?.settingsSection === 'playback' && !ui()?.hifi?.open,
    'native playback settings from deck'
  )
  await until(
    () => ref("!!document.querySelector('#setting-sleep-timer input')"),
    'reference playback settings from deck'
  )
  const nativeKey = (key, value) =>
    execFileSync(capture, [key, win.hwnd, String(win.pid), value], { env, windowsHide: true })
  const readPrefs = (who) =>
    JSON.parse(
      require('node:fs').readFileSync(
        join(
          output,
          who === 'native' ? 'gpui-profile/data/settings.json' : 'electron-profile/settings.json'
        ),
        'utf8'
      )
    ).sleepTimer
  for (const [idx, id, key, value] of [
    [0, 'settings-sleep-minutes', 'defaultMinutes', 42],
    [1, 'settings-sleep-fade', 'fadeSeconds', 4]
  ]) {
    await ref(
      "(()=>{const f=document.querySelectorAll('#setting-sleep-timer input')[" +
        idx +
        '];f.value=' +
        JSON.stringify(String(value)) +
        ";f.dispatchEvent(new Event('input',{bubbles:true}))})()"
    )
    await click(id)
    nativeKey('--key', 'end')
    for (
      let n = 0;
      n < String(readPrefs('reference')?.[key] ?? (idx === 0 ? 30 : 10)).length + 1;
      n++
    )
      nativeKey('--key', 'backspace')
    nativeKey('--text', String(value))
    await until(
      () => readPrefs('native')?.[key] === value && readPrefs('reference')?.[key] === value,
      'durable ' + key
    )
    nativeKey('--key', 'enter')
  }
  captureOne(win, 'gpui-timer-settings')
  captureOne(referenceWindow, 'electron-timer-settings')
  observations.push({
    settings: { reference: readPrefs('reference'), native: readPrefs('native') }
  })
  await ref("document.querySelector('.title-bar .back-btn').click()")
  await click('tb-settings')
  await until(() => ui()?.tool == null, 'return to player')
  await ref("document.querySelector('.hifi-toggle-button').click()")
  await until(() => ref("!!document.querySelector('.deck-rail-btn')"), 'reference console reopened')
  await ref(
    "Array.from(document.querySelectorAll('.deck-rail-btn')).find(b=>b.textContent.trim()==='工具').click()"
  )
  await click('pb-hifi')
  if (ui()?.hifi?.active_tab !== 'tools') await click('hifi-tab-tools')
  await until(
    () =>
      ref("Array.from(document.querySelectorAll('.deck-select option')).some(o=>o.value==='42')"),
    'reference custom default'
  )
  await ref(
    "(()=>{const el=document.querySelector('.deck-select[title=睡眠定时器]');el.value='42';el.dispatchEvent(new Event('change',{bubbles:true}));})()"
  )
  await click('hifi-sleep-trigger')
  await click('hifi-sleep-opt-1')
  await until(
    () => ui()?.hifi?.sleep_timer?.minutes === 42 && ui()?.hifi?.sleep_timer?.fadeSeconds === 4,
    'custom deadline and fade'
  )
  await until(async () => (await note()) === '42 分钟后停止', 'reference custom countdown')
  observations.push({ customDefault: { native: ui().hifi.sleep_timer, reference: await note() } })
  writeFileSync(join(output, 'hifi-tools.json'), JSON.stringify(observations, null, 2))
}
