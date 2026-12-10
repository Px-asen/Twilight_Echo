'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const fixture = require('./rhine-reference-host.cjs')

function readContent() {
  const selectors = ['.album-about', '.album-about>p', '.introduction-sources', '.introduction-sources li', '.introduction-sources a', '.introduction-sources small', '.introduction-actions', '.introduction-feedback', '.source-note', '.genre-tags', '.producer-section', '.producer-heading', '.producer-heading h3', '.producer-overview', '.producer-list', '.producer-person', '.producer-name', '.producer-roles', '.producer-source', '.producer-track-note', '.producer-tracks', '.producer-tracks summary', '.producer-tracks li', '.credits-feedback']
  const properties = ['fontFamily', 'fontSize', 'fontWeight', 'lineHeight', 'letterSpacing', 'color', 'paddingTop', 'paddingBottom', 'marginTop', 'marginBottom', 'rowGap', 'columnGap', 'gridTemplateColumns', 'whiteSpace']
  const read = e => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return { text: e.textContent, box: [r.x, r.y, r.width, r.height], style: Object.fromEntries(properties.map(k => [k, s[k]])), open: e.open, href: e.href, disabled: e.disabled } }
  return { viewport: [innerWidth, innerHeight], selected: window.rhineMusic.selectedAlbum.id, scroll: document.querySelector('#album-detail-content').scrollTop, active: document.activeElement?.outerHTML, open: [...document.querySelectorAll('.producer-tracks[open]')].map(e => e.dataset.creditGroup), links: [...document.querySelectorAll('#album-tab-content a')].map(e => ({ text: e.textContent, href: e.href, target: e.target, rel: e.rel })), elements: Object.fromEntries(selectors.map(s => [s, [...document.querySelectorAll(s)].map(read)])) }
}
module.exports = async function (openCase, sleep, out) {
  const library = fixture.library(12)
  const covers = path.resolve(__dirname, '../../.cache/parity/batch75-20261128/rhine-transport-reference-r3/fixtures')
  for (let i = 0; i < 12; i++) fs.copyFileSync(path.join(covers, `cover-${i}.png`), path.join(out, 'fixtures', `cover-${i}.png`))
  library.albums.forEach((a, i) => { a.coverUrl = `/fixtures/cover-${i}.png` })
  const album = library.albums[0]
  album.description = '这份档案保留了录音中的空间与呼吸。细小的声响沿着时间展开，留下可以重新发现的细节。\n\nThe recording follows light across a quiet room. Every instrument leaves a distinct place in the archive.'
  album.descriptionSource = { method: 'external-ai', references: [
    { name: 'Archive Notes', url: 'https://example.org/album/notes', kind: 'official', author: '林渡', publishedAt: '2026-11-20', license: '隔离测试原创文字' },
    { name: 'Listening Journal', url: 'https://example.org/review', kind: 'editorial', author: 'Echo Editor', license: '用户提供' },
    { name: 'Invalid HTTP', url: 'http://example.org/invalid' },
    { name: 'Invalid Credentials', url: 'https://user:password@example.org/invalid' }
  ] }
  album.rawGenres = ['Ambient', 'Chamber', 'Experimental']
  album.producers = [
    { name: 'Ａｌｅｘ', role: '作曲', source: 'QQ Music', trackId: album.tracks[0].id, url: 'https://example.org/track/0' },
    { name: 'Alex', role: '编曲', source: 'QQ Music', trackTitle: album.tracks[1].title, url: 'https://example.org/track/1' },
    { name: 'alex', role: '制作人', source: 'QQ Music' },
    { name: 'Alex', role: '录音', source: 'local', trackId: album.tracks[0].id },
    { name: '林渡', role: '混音', source: 'manual', trackTitle: album.tracks[2].title, url: 'javascript:invalid' },
    { name: '林渡', role: '监制', source: 'manual' },
    { name: 'Echo Ensemble', role: '演奏', source: 'MusicBrainz' }
  ]
  album.online = { sourceUrl: 'https://musicbrainz.org/release/fixture' }
  album.creditsLookup = { status: 'partial', matchedTracks: 2, totalTracks: 3, error: '第三首仍待核对。' }
  fs.writeFileSync(path.join(out, 'fixtures', 'library-album-content.json'), JSON.stringify(library, null, 2))
  const c = await openCase('album-content', { library, reduced: true, settings: true, albumContent: true }, [390, 844])
  const records = []
  const shot = async name => { c.w.webContents.invalidate(); await sleep(500); records.push({ name, ...await c.js(`(${readContent.toString()})()`) }); await c.shot(name) }
  const jump = async selector => { await c.js(`document.querySelector(${JSON.stringify(selector)}).scrollIntoView({block:'start'})`); await sleep(200) }
  const replace = async patch => { Object.assign(album, patch); library.revision++; await c.parent(`reference.replaceLibrary(${JSON.stringify(library)})`); await c.until(`rhineMusic.library.revision===${library.revision}`); await sleep(800) }
  await c.key('.rhine-loading', 'Enter'); await c.ready(); await c.click('[data-action="open"]')
  await c.until('rhineMusic.presentation.phase==="detail" && document.querySelector("#music-detail").dataset.transition==="open"')
  await c.click('#tab-about'); await shot('portrait-day-about')
  await jump('.introduction-sources'); await shot('portrait-day-sources')
  assert.equal(await c.js('document.querySelectorAll(".introduction-sources a").length'), 2)
  assert.equal(await c.js('!!document.querySelector("[data-action=introduction-album]")'), false)
  await jump('.producer-section'); await shot('portrait-day-credits')
  assert.equal(await c.js('document.querySelectorAll(".producer-person").length'), 4)
  await c.click('.producer-tracks summary'); await shot('portrait-day-credits-expanded')
  assert.equal(await c.js('document.querySelector(".producer-tracks").open'), true)
  await c.click('.theme-switch button[data-theme="night"]'); await shot('portrait-night-credits-expanded')
  const before = await c.js(`(${readContent.toString()})()`)
  await c.js('document.querySelector(".producer-tracks summary").focus({preventScroll:true})')
  await replace({ creditsLookup: { status: 'matched', matchedTracks: 3, totalTracks: 3 } })
  const refreshed = await c.js(`(${readContent.toString()})()`)
  assert.deepEqual(refreshed.open, before.open); assert.ok(Math.abs(refreshed.scroll - before.scroll) < 2)
  assert.match(refreshed.active, /summary/); await shot('portrait-night-credits-refreshed')
  await c.click('#open-lyrics'); await c.until('document.querySelector("#music-lyrics").dataset.transition==="open"')
  await c.click('[data-action="close-lyrics"]'); await c.until('rhineMusic.presentation.content==="album" && rhineMusic.presentation.phase==="detail"')
  await shot('portrait-night-about-return')
  const returned = await c.js(`(${readContent.toString()})()`)
  assert.ok(Math.abs(returned.scroll - refreshed.scroll) < 2)
  // Expansion retention across Lyrics is recorded from the actual source.
  c.w.setContentSize(1440, 960); await c.js('document.querySelector("#album-detail-content").scrollTop=0'); await shot('desktop-night-about')
  await jump('.producer-section'); await shot('desktop-night-credits')
  await replace({ creditsLookup: { status: 'error', error: '受控资料暂不可用', retryAt: '2099-01-02T03:04:05Z' } })
  await jump('.producer-section'); await shot('desktop-night-cooldown')
  assert.equal(await c.js('document.querySelector("[data-action=credits-retry]").disabled'), true)
  await replace({ description: null, descriptionSource: null, introduction: { status: 'not-found' }, producers: [], creditsLookup: { status: 'unqueried' } })
  await c.js('document.querySelector("#album-detail-content").scrollTop=0'); await shot('desktop-night-empty')
  await c.parent('reference.config.holdMetadata=true'); await c.click('[data-action=introduction-album]'); await sleep(100)
  assert.equal(await c.js('document.querySelector("[data-action=introduction-album]").disabled'), true)
  await c.parent('reference.releaseMetadata()'); await sleep(1000)
  await c.parent('reference.config.failMetadataOperation="受控提交失败"'); await c.click('[data-action=credits-album]'); await sleep(500)
  await jump('.producer-section'); await shot('desktop-night-query-failure')
  await c.parent('reference.config.failMetadataOperation=null')
  const calls = await c.parent('reference.snapshot().calls')
  const intro = calls.find(c => c.method === 'music.metadata.operate' && c.args.operation === 'introductions')
  const credits = calls.find(c => c.method === 'music.metadata.operate' && c.args.operation === 'credits')
  assert.deepEqual(intro.args.body, { albumIds: [album.id], force: true })
  assert.deepEqual(credits.args.body, { albumIds: [album.id], force: false })
  assert.ok(!calls.some(c => ['player.play', 'player.toggle'].includes(c.method)))
  await c.click('[data-action=introduction-ai]'); await sleep(500)
  assert.equal(await c.js('document.querySelector("#introduction-ai-details").open'), true)
  assert.equal(await c.js('document.querySelector("[data-intro-scope]").value'), 'selected')
  await c.finish({ records, checks: { secureReferences: true, groupedCredits: true, expandedRefresh: true, scrollRefresh: true, summaryFocusRefresh: true, lyricsScrollReturn: true, lyricsOpenReturn: JSON.stringify(returned.open) === JSON.stringify(refreshed.open), cooldown: true, scopedRequests: true, busy: true, failedSubmission: true, aiSelectedEntry: true }, noAudioPlayback: true, hidden: true })
}
