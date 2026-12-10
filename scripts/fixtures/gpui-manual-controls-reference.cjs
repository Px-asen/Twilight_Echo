'use strict'

const assert = require('node:assert/strict')

// Exercise the original controls before the 408-member mutation sequence. Restore
// the stored order and filters so its existing persistence evidence stays valid.
exports.exercise = async ({ js, click, wait, sleep, shot, saved }) => {
  const preferenceKey = 'playlists:playlist:Manual selection'
  const state = () => js(`JSON.parse(localStorage.getItem('twilight-echo:library-view-preferences:v2') || '{}')[${JSON.stringify(preferenceKey)}]`)
  const field = async (name, value) => {
    await js(`(() => {
      const label = [...document.querySelectorAll('.library-view-controls label')].find(e => e.querySelector('span')?.textContent.trim() === ${JSON.stringify(name)})
      const input = label?.querySelector('input,select')
      if (!input) throw Error('missing filter ' + ${JSON.stringify(name)})
      if (input.type === 'checkbox') input.checked = ${JSON.stringify(value)}
      else input.value = ${JSON.stringify(value)}
      input.dispatchEvent(new Event('change', { bubbles: true }))
    })()`)
    await sleep(450)
  }
  const count = async n => {
    await wait(n === 0
      ? '!document.querySelector(".track-row") && !document.querySelector(".view-stats")'
      : `document.querySelector('.view-stats')?.textContent.trim().startsWith('${n} 首')`)
  }
  await click('.library-filter-trigger')
  await field('排序', 'artist')
  await field('顺序', 'desc')
  await field('无损', true); await count(408)
  await field('DSD', true); await count(0)
  await field('DSD', false)
  await field('采样率', '44100'); await count(0)
  await field('采样率', '48000'); await count(408)
  await field('位深', '16'); await count(0)
  await field('位深', '24'); await count(408)
  await field('文件夹', 'C:/Absent'); await count(0)
  await field('文件夹', ''); await count(408)
  await field('来源', 'absent'); await count(0)
  await field('来源', 'mock'); await count(408)
  const active = await state()
  assert.deepEqual(active, {
    sortKey: 'artist', sortDirection: 'desc',
    filters: { lossless: true, dsd: false, sampleRate: 48000, bitDepth: 24, folder: null, provider: 'mock' }
  })
  await shot('manual-filter-panel')
  await click('.library-filter-trigger')
  await click('.side-menu [aria-label="歌单"]')
  await click('[aria-label="打开Manual selection"]')
  await count(408)
  assert.deepEqual(await state(), active)
  await click('.library-filter-trigger')
  await wait('document.querySelector(".library-filter-panel")')
  assert.equal(await js('document.querySelector(".library-view-controls select").value'), 'artist')
  await shot('manual-filter-reopened')
  await click('.library-filter-reset')
  await count(408)
  assert.deepEqual(await state(), {
    sortKey: 'playlist', sortDirection: 'asc',
    filters: { lossless: false, dsd: false, sampleRate: null, bitDepth: null, folder: null, provider: null }
  })
  await click('.library-filter-trigger')
  const formats = await js(`[...document.querySelector('[aria-label="导出歌单格式"]').options].map(o=>({value:o.value,label:o.textContent}))`)
  assert.deepEqual(formats.map(o => o.value), ['m3u', 'm3u8', 'pls'])
  await js(`(()=>{const e=document.querySelector('[aria-label="导出歌单格式"]');e.value="pls";e.dispatchEvent(new Event("change",{bubbles:true}))})()`)
  await wait(`document.querySelector('[aria-label="导出 PLS 歌单"]')`)
  await shot('manual-export-format')
  await js(`(()=>{const e=document.querySelector('[aria-label="导出歌单格式"]');e.value="m3u8";e.dispatchEvent(new Event("change",{bubbles:true}))})()`)
  const drag = async (from, to) => {
    await js(`(() => {
      const rows = [...document.querySelectorAll('.track-row')]
      const dataTransfer = new DataTransfer()
      rows[${from}].dispatchEvent(new DragEvent('dragstart', { bubbles:true, cancelable:true, dataTransfer }))
      rows[${to}].dispatchEvent(new DragEvent('dragover', { bubbles:true, cancelable:true, dataTransfer }))
      rows[${to}].dispatchEvent(new DragEvent('drop', { bubbles:true, cancelable:true, dataTransfer }))
    })()`)
    await sleep(700)
  }
  await drag(0, 2)
  assert.deepEqual(saved().data.find(p => p.id === 'source').trackIds.slice(0, 4), ['mock:1', 'mock:2', 'mock:0', 'mock:3'])
  await shot('manual-dragged')
  await drag(2, 0)
  assert.deepEqual(saved().data.find(p => p.id === 'source').trackIds, Array.from({ length:408 }, (_, i) => `mock:${i}`))
  await shot('manual-controls-restored')
}
