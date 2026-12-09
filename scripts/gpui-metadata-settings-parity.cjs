'use strict'
// From the same confirmed release, verify where the source-unavailable hint directs a listener.
const assert = require('node:assert/strict'),
  { readFileSync, writeFileSync } = require('node:fs'),
  { join } = require('node:path')
module.exports = async ({
  rr,
  reference,
  rclick,
  referenceWindow,
  wait,
  state,
  click,
  btn,
  scrollTo,
  candidateWindow,
  captureOne,
  output
}) => {
  const src = '#setting-metadata-sources',
    labels = src + ' label.metadata-source',
    selector = (s) => JSON.stringify(s)
  if (await reference('document.querySelector(\x27#app-notice-history\x27)?.offsetHeight>0'))
    await rclick('#app-notice-history button[aria-label="关闭任务与通知"]')
  await rclick('.title-bar button[aria-label="设置"]')
  await rr("!!document.querySelector('[data-settings-category=library]')", 'settings navigation')
  await rclick('[data-settings-category=library]')
  await rr(
    "!!document.querySelector('#music-metadata .settings-group-trigger')",
    'library source settings'
  )
  await rclick('#music-metadata .settings-group-trigger')
  const read = () =>
    reference(
      'Array.from(document.querySelectorAll(' +
        selector(labels) +
        ")).map(e=>({label:e.querySelector('strong').innerText,checked:e.querySelector('input').checked,disabled:e.querySelector('input').disabled,descriptions:[...e.querySelectorAll('.metadata-source-detail')].map(x=>x.innerText)}))"
    )
  await rr(
    'document.querySelector(' + selector(src) + ")?.innerText.includes('此版本未启用在线资料')",
    'reference deployment policy'
  )
  const original = await read()
  if (state().releaseBrowser) {
    await btn('close')
    await wait((s) => !s.releaseBrowser, 'close native album')
  }
  await click('tb-settings')
  await wait((s) => s.tool === 'Settings', 'native settings')
  if (state().settingsSection !== 'library') await click('settings-nav-library')
  await wait((s) => s.settingsSection === 'library', 'library settings')
  await scrollTo('music-metadata-toggle', 440)
  await click('music-metadata-toggle')
  const model = () => state().metadataSettings
  await wait(
    (s) =>
      s.metadataSettings?.open &&
      !s.metadataSettings.policyLoading &&
      s.metadataSettings.sourceOptions.length >= 5,
    'real metadata capabilities'
  )
  const project = () =>
    model().sourceOptions.map((o) => ({
      label: o.label,
      checked: model().sources.includes(o.provider),
      disabled: !model().sources.includes(o.provider) && !o.available,
      descriptions: o.descriptions
    }))
  const order = (rows) => rows.sort((a, b) => a.label.localeCompare(b.label))
  assert.deepEqual(order(project()), order(original))
  await scrollTo('metadata-check-availability', 220)
  await click('metadata-check-availability')
  await wait((s) => !s.metadataSettings.policyLoading, 'availability read')
  const nativeTop = state().elements['metadata-check-availability'][0][1]
  await reference(
    '(()=>{const e=document.querySelector(' +
      selector(src + ' button') +
      ');for(let p=e.parentElement;p;p=p.parentElement){if(/auto|scroll/.test(getComputedStyle(p).overflowY)&&p.scrollHeight>p.clientHeight){p.scrollTop+=e.getBoundingClientRect().top-' +
      JSON.stringify(nativeTop) +
      ';break}}})()'
  )
  await reference('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))')
  captureOne(referenceWindow, 'electron-identity-settings')
  captureOne(candidateWindow, 'gpui-identity-settings')
  const target =
    'Array.from(document.querySelectorAll(' +
    selector(labels) +
    ")).find(e=>e.querySelector('strong').innerText==='Discogs').querySelector('input')"
  await reference(target + '.click()')
  await rr(target + '.disabled && !' + target + '.checked', 'reference retains unavailable option')
  await scrollTo('metadata-source-discogs')
  await click('metadata-source-discogs')
  await wait(
    (s) => !s.metadataSettings.sources.includes('discogs') && !s.metadataSettings.policyLoading,
    'removed blocked source'
  )
  assert.deepEqual(order(project()), order(await read()))
  const prefs = JSON.parse(
    readFileSync(join(output, 'gpui-profile/data/settings.json'), 'utf8')
  ).musicIdentification
  assert.ok(!prefs.sources.includes('discogs'))
  writeFileSync(
    join(output, 'metadata-settings.json'),
    JSON.stringify(
      { reason: model().policyMessage, original, afterRemoving: project(), sources: prefs.sources },
      null,
      2
    )
  )
}
