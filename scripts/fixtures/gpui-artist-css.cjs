'use strict'
const fs = require('node:fs'), assert = require('node:assert/strict')
const compiler = require('./compiler.cjs')
const variants = {
  baseline: '',
  authored: `.artist-detail-page{--artist-ink:#35665d}.artist-hero h2{color:var(--artist-ink)!important;font-size:46px!important}.artist-biography-text{color:#574d72!important}.artist-portrait{border-radius:23px!important}.artist-play-primary{background-color:#35665d!important;color:white!important}.artist-text-button{color:#a54674!important}.artist-section-tabs button[aria-selected=true]{color:#a54674!important}.artist-section-tabs button[aria-selected=true]::after{background-color:#a54674!important}.artist-manager .update-row h3{color:#775685!important}.artist-identity-entries button[aria-pressed=true]{border-color:#a54674!important}.identity-review,.identity-history{color:#35665d!important}html[data-theme=dark] .artist-detail-page{--artist-ink:#b9d7cd}`,
  layout: `.artist-hero{gap:32px!important;min-height:310px!important}.artist-hero h2{font-size:41px!important;line-height:1.15!important;margin-block:18px 24px!important}.artist-biography-text{font-size:15px!important;line-height:1.85!important}.artist-album-grid{grid-template-columns:repeat(3,minmax(0,1fr))!important;gap:26px 16px!important}.artist-identity-entries{grid-template-columns:repeat(2,minmax(0,1fr))!important;gap:15px!important}`,
  editors: `.introduction-editor textarea{font-size:18px!important;line-height:1.75!important;padding:12px 10px!important;border:3px solid #a678a2!important}.editor-language select{font-size:15px!important;padding:10px 14px!important}.personal-metadata-editor{color:#35665d!important}`,
  container: `@container te-song-list (max-width:800px){.artist-biography h3{color:#955079!important}.artist-album-grid{grid-template-columns:repeat(2,minmax(0,1fr))!important}}`
}
exports.prepareProject = project => {
  project.name = 'Artist detail and independent editors'
  project.base.css = ''; project.base.structured = undefined; project.base.variables = {}; project.base.editor = undefined
  project.editor = undefined; project.tokens = { pureWhite: {}, dark: {} }; project.values = { pureWhite: {}, dark: {} }; project.css = ''
  return project
}
exports.importAsset = () => { throw Error('Artist fixture has no Workshop asset import') }
exports.create = async args => {
  const base = await require('./album-exercise.cjs').create(args)
  const { db, tracks, file, window, snap } = args
  const sql = db.sql, images = JSON.parse(fs.readFileSync(file('artist-images.json'), 'utf8'))
  const a = 'artist-fixture-a', b = 'artist-fixture-b'
  sql.exec("INSERT INTO catalog_entities VALUES('artist-fixture-a','artist','Echo Quartet','','source'),('artist-fixture-b','artist','Echo Quartet','','source');INSERT INTO metadata_entities VALUES('artist-target-a','internal','artist','fixture-a','Echo Quartet'),('artist-target-b','internal','artist','fixture-b','Echo Quartet');INSERT INTO metadata_subjects VALUES('artist-fixture-a',0,'artist-target-a','','confirmed'),('artist-fixture-b',0,'artist-target-b','','confirmed');INSERT INTO metadata_identity_links VALUES('artist-link-a','artist-fixture-a','artist',1,'artist-target-a','confirmed'),('artist-link-b','artist-fixture-b','artist',1,'artist-target-b','confirmed');")
  for (const [index, track] of tracks.entries()) {
    const rows = sql.prepare("SELECT id FROM catalog_sources WHERE provider='local' AND track_id=?").all(track.id)
    for (const { id } of rows) {
      sql.prepare('DELETE FROM catalog_source_artists WHERE source_id=?').run(id)
      sql.prepare('INSERT INTO catalog_source_artists VALUES(?,?)').run(id, index < 26 ? a : b)
    }
  }
  const intro = 'Echo Quartet 从海岸的排练室开始，以弦乐和人声记录潮汐的节奏。来自不同城市的四位音乐人，在海边交换旋律与生活的片段。' + '\n\n' + '他们用温暖的录音捕捉潮声、夜雨和街角的灯光，让古典弦乐与现代电子节奏相遇。每一张专辑都保留一次共同演奏的记忆。'.repeat(6)
  for (const [target, value] of [['artist-target-a', 'Echo Quartet 的公开资料。四位音乐人在海岸相遇，共同探索弦乐、人声与电子声响。'], ['artist-target-b', '另一位同名人物的公开资料。']]) {
    const fact = { field: 'introduction', value, language: 'zh-Hans', attribution: { provider: 'wikipedia', attribution: 'Wikipedia', url: 'https://zh.wikipedia.org/wiki/Example', license: 'CC BY-SA 4.0', licenseUrl: 'https://creativecommons.org/licenses/by-sa/4.0/', revision: '1' } }
    sql.prepare("INSERT INTO metadata_facts VALUES(?,'wikipedia','introduction','zh-Hans',?)").run(target, JSON.stringify(fact))
  }
  db.metadataOverride({ entityId: a, revision: db.metadataDetail(a, 'zh-Hans').revision, language: 'zh-Hans', mode: 'value', value: intro }, 1200)
  db.metadataArtworkOverride({ entityId: a, revision: db.metadataDetail(a, 'zh-Hans').revision, language: 'zh-Hans', mode: 'value', dataUrl: images.portrait }, 1201)
  db.metadataOverride({ entityId: b, revision: db.metadataDetail(b, 'zh-Hans').revision, language: 'zh-Hans', mode: 'value', value: '另一条同名来源的私人笔记。' }, 1202)
  sql.prepare("UPDATE catalog_state SET value=CAST(value AS INTEGER)+1 WHERE key='revision'").run()
  const tables = {}
  for (const name of ['metadata_entities', 'metadata_subjects', 'metadata_identity_links', 'metadata_identity_refs', 'metadata_facts', 'metadata_overrides', 'metadata_artwork_overrides']) tables[name] = sql.prepare('SELECT * FROM ' + name).all()
  fs.writeFileSync(file('artist-seed.json'), JSON.stringify({ a, b, intro, tables, tracks }, null, 2))
  let revision = 1
  const publish = async () => { const w = window(); if (w && !w.isDestroyed()) await w.webContents.executeJavaScript('window.compactFixture.publish(' + JSON.stringify(snap()) + ')') }
  const writes = {
    'metadata.entity.override': q => db.metadataOverride(q, 2000 + revision),
    'metadata.entity.sourcePreference': q => db.metadataSourcePreference(q, 2000 + revision),
    'metadata.entity.artworkOverride': q => db.metadataArtworkOverride(q, 2000 + revision),
    'preferences.set': q => db.preferencesSet(q, 2000 + revision),
    'identification.decide': q => db.identificationDecide(q, 2000 + revision),
    'identification.detach': q => db.identificationDetach(q, 2000 + revision),
    'identification.restore': q => db.identificationRestore(q, 2000 + revision)
  }
  const reads = {
    'metadata.entity.jobs': q => db.metadataJobs(q),
    'identification.history': q => db.identificationHistory(q),
    'identification.preview': q => db.identificationPreview(q),
    'identification.restorePreview': q => db.identificationRestorePreview(q)
  }
  return { ...base, snapshot: () => ({ entityMetadataRevision: revision, entityMetadataContentRevision: revision, catalogRevision: db.catalogStatus().revision, ratingsRevision: db.getRatingsRevision(), preferencesRevision: db.getPreferencesRevision() }),
    handles: n => n in writes || n in reads || base.handles(n),
    async command(n, q) {
      if (n in writes) { const r = writes[n](q); revision++; await publish(); return r }
      if (n in reads) return reads[n](q)
      return base.command(n, q)
    }
  }
}
exports.run = async ({ win, js, wait, sleep, file, db, tracks }) => {
  const records = [], projects = {}, operations = [], seed = JSON.parse(fs.readFileSync(file('artist-seed.json'), 'utf8'))
  const point = selector => js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});if(!e)throw Error('missing '+${JSON.stringify(selector)});const r=e.getBoundingClientRect();return{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()`)
  const move = async selector => { win.webContents.sendInputEvent({ type: 'mouseMove', ...(selector ? await point(selector) : { x: 15, y: 15 }) }); await sleep(220) }
  const click = async selector => { const p = await point(selector); for (const type of ['mouseMove', 'mouseDown', 'mouseUp']) win.webContents.sendInputEvent({ type, ...p, button: 'left', clickCount: 1 }); await sleep(350) }
  const dom = async selector => { await js(`document.querySelector(${JSON.stringify(selector)}).click()`); await sleep(350) }
  const button = async (title, parent = 'document') => { await js(`(()=>{const e=[...${parent}.querySelectorAll('button,summary')].find(e=>e.getClientRects().length&&e.textContent.trim()===${JSON.stringify(title)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(title)});e.click()})()`); await sleep(350) }
  const input = async (selector, value, event = 'input') => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`); await sleep(350) }
  const close = async () => { if (await js('!!document.querySelector(".workshop-workspace:popover-open")')) await dom('[data-workshop-context-close]') }
  const saved = async css => {
    const profile = fs.readdirSync(file('.')).find(name => name.startsWith('profile-'))
    const folder = file(profile + '/appearance-workshop')
    for (let attempt = 0; attempt < 80; attempt++) {
      if (fs.existsSync(folder)) {
        const saved = fs.readdirSync(folder).filter(n => /^[a-f0-9-]{36}\.json$/.test(n)).map(n => JSON.parse(fs.readFileSync(folder + '/' + n))).sort((a, b) => b.revision - a.revision)
        const project = saved.find(p => css === undefined || p.css === css)
        if (project) return project
      }
      await sleep(100)
    }
    throw Error('Workshop draft was not saved')
  }
  const style = async key => { await move(null); await js(`(()=>{let e=document.getElementById('artist-css-original');if(!e){e=document.createElement('style');e.id='artist-css-original';document.head.append(e)}e.textContent=${JSON.stringify(compiler.compileWorkshopTheme(projects[key]).css)}})()`); await sleep(400) }
  const inspect = () => {
    const desc = e => { const c = getComputedStyle(e), r = e.getBoundingClientRect(); return { tag: e.tagName.toLowerCase(), classes: e.className, text: e.textContent.trim(), rect: [r.x, r.y, r.width, r.height], color: c.color, background: c.backgroundColor, image: c.backgroundImage, radius: c.borderTopLeftRadius, border: c.borderTopColor, borderWidth: c.borderTopWidth, font: c.fontSize, weight: c.fontWeight, lineHeight: c.lineHeight, padding: c.padding, margin: c.margin, gap: c.gap, columns: c.gridTemplateColumns, display: c.display, disabled: e.disabled ?? null, focus: e.matches(':focus-visible'), selected: e.getAttribute('aria-selected'), pressed: e.getAttribute('aria-pressed'), natural: e instanceof HTMLImageElement ? [e.naturalWidth, e.naturalHeight] : null, after: { content: getComputedStyle(e, '::after').content, color: getComputedStyle(e, '::after').backgroundColor } } }
    const selectors = ['.song-list', '.artist-detail-page', '.artist-hero', '.artist-hero-copy', '#local-artist-title', '.artist-library-stats', '.artist-hero-actions', '.artist-play-primary', '.artist-portrait', '.artist-portrait img', '.artist-portrait-placeholder', '.artist-section-tabs', '.artist-section-tabs button', '.artist-manage-disclosure', '.artist-manage-disclosure summary', '.artist-manager', '.update-row', '.artist-biography-grid', '.artist-biography', '.artist-biography h3', '.artist-biography-text', '.artist-library-aside', '.artist-album-grid', '.local-album-card', '.local-album-name', '.local-album-meta', '.introduction-editor', '.editor-label', '.editor-label textarea', '.editor-language', '.editor-language select', '.editor-review', '.personal-metadata-editor', '.source-choice', '.artwork-actions', '.draft-actions', '.personal-preferences-panel', '.artist-identity-page', '.artist-identity-entries', '.artist-identity-entries button', '.identity-review', '.identity-history', '.identity-current', '.identity-actions', '.history-items', '.track-row']
    selectors.push('.update-row h3', '.update-row p', '.artist-manager > .hint',
      '.te-scroll-top:not(.te-scroll-companion)[data-te-scroll-top-visible="true"]')
    const list = document.querySelector('.song-list')
    const editor = document.querySelector('.editor-label textarea')
    return { viewport: [innerWidth, innerHeight], scrollTop: list?.scrollTop, scrollHeight: list?.scrollHeight,
      editorFocus: editor && { active: editor === document.activeElement, visible: editor.matches(':focus-visible'), documentFocused: document.hasFocus() },
      nodes: Object.fromEntries(selectors.map(s => [s, [...document.querySelectorAll(s)].filter(e => !e.closest('[data-motion-snapshot]')).map(desc)])) }
  }
  const capture = async (name, projectKey = 'baseline', anchor = null, preserveScroll = false) => {
    await move(null)
    if (!preserveScroll) await js(`(()=>{const sc=document.querySelector('.song-list');sc.scrollTop=0;const e=${anchor ? 'document.querySelector(' + JSON.stringify(anchor) + ')' : 'null'};if(e)sc.scrollTop=e.getBoundingClientRect().top-sc.getBoundingClientRect().top+sc.scrollTop-30})()`)
    await sleep(450); assert(!win.isVisible() && !win.isFocused())
    const computed = await js('(' + inspect.toString() + ')()')
    assert.equal(computed.nodes['.artist-detail-page'].length, 1, 'one live ArtistDetail consumer')
    const r = { name, projectKey, anchor, computed }; records.push(r)
    fs.writeFileSync(file(name + '.json'), JSON.stringify(r, null, 2))
    fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    fs.writeFileSync(file('artist-css-cases.json'), JSON.stringify({ variants, projects, tracks, seed, records, operations }, null, 2))
  }
  const tab = async index => { await dom('.artist-section-tabs button:nth-child(' + (index + 1) + ')'); await sleep(400) }
  try {
    await js('(()=>{const fixed=Date.now(),start=performance.now();Date.now=()=>fixed+Math.floor(performance.now()-start);window.previewBoundary=true})()')
    await dom('.appearance-btn'); await wait('document.querySelector(".appearance-page")')
    await dom('[aria-label="主题选项"]'); await button('高级工具'); await button('项目与发布'); await close(); await saved()
    for (const [key, css] of Object.entries(variants)) {
      await dom('[data-creator-part="inner-panel"]'); await wait('document.querySelector(".workshop-context-bar")')
      await button('更多', 'document.querySelector(".workshop-context-bar")'); await input('[aria-label="调整分组"]', '高级 CSS', 'change')
      await input('[aria-label="高级 CSS"]', css); projects[key] = await saved(css); await close()
    }
    await dom('.appearance-btn'); await wait('!document.querySelector(".appearance-creation-actions")'); await dom('.back-btn'); await wait('!document.querySelector(".appearance-page")')
    win.setContentSize(1180, 800); await style('baseline')
    if (!await js('document.querySelector(".side-menu")?.classList.contains("open")')) await click('.menu-btn')
    await js('(()=>{const e=document.querySelector(".side-menu [data-page-id=artists]").closest(".menu-group").querySelector(".menu-group-toggle");if(e.getAttribute("aria-expanded")==="false")e.click()})()')
    await wait('document.querySelector(".side-menu [data-page-id=artists]")?.getClientRects().length'); await click('.side-menu [data-page-id=artists]')
    await wait('document.querySelector(".artist-card")'); await sleep(500)
    await dom('.artist-card'); await wait('document.querySelector("#local-artist-title")?.textContent==="Echo Quartet"')
    if (await js('document.querySelector(".side-menu")?.classList.contains("open")')) await click('.menu-btn')
    await sleep(700); await capture('artist-shared-overview')
    await dom('.artist-manage-disclosure summary'); await capture('artist-shared-manager', 'baseline', '.artist-manage-disclosure')
    await button('编辑当前条目', 'document.querySelector(".artist-manager")'); await sleep(650)
    await capture('artist-personal-manager', 'baseline', '.artist-manage-disclosure')
    await dom('.artist-manage-disclosure summary'); await capture('artist-personal-overview')
    await button('展开全文', 'document.querySelector(".artist-biography")'); await capture('artist-biography-expanded', 'baseline', '.artist-biography-grid')
    await tab(1); await capture('artist-albums', 'baseline', '.artist-navigation-row')
    await button('下一页专辑'); await capture('artist-albums-next', 'baseline', '.artist-navigation-row')
    await tab(2); await capture('artist-songs', 'baseline', '.artist-navigation-row')
    await tab(3); await capture('artist-participation-unavailable', 'baseline', '.artist-navigation-row')
    await tab(4); await capture('artist-identity', 'baseline', '.artist-navigation-row')
    await dom('.artist-identity-entries li:nth-child(2) button'); await capture('artist-other-identity', 'baseline', '.artist-navigation-row')
    await tab(0); await capture('artist-other-overview')
    await tab(4); await dom('.artist-identity-entries li:nth-child(1) button'); await tab(0)
    await dom('.artist-manage-disclosure summary'); await button('编辑介绍', 'document.querySelector(".introduction-editor")')
    const note = '  独立的介绍草稿\n第二行保留空白与换行。  '
    await input('.editor-label textarea', note)
    await js('(()=>{const e=document.querySelector(".editor-label textarea");e.focus({preventScroll:true});e.setSelectionRange(e.value.length,e.value.length)})()')
    await capture('artist-introduction-draft', 'baseline', '.artist-manage-disclosure')
    await button('隐藏资料图片', 'document.querySelector(".personal-metadata-editor")')
    await capture('artist-two-drafts', 'baseline', '.artist-manage-disclosure')
    await button('保存介绍', 'document.querySelector(".introduction-editor")'); await sleep(600)
    await capture('artist-personal-draft-review', 'baseline', '.artist-manage-disclosure')
    assert(records.at(-1).computed.nodes['.personal-metadata-editor'].some(n => n.text.includes('已核对，保留草稿')), 'the other draft must require explicit review')
    assert.equal(db.metadataDetail(seed.a, 'zh-Hans').override.value, note)
    await button('取消', 'document.querySelector(".personal-metadata-editor")')
    await capture('artist-introduction-saved', 'baseline', '.artist-manage-disclosure')
    operations.push({ name: 'independent-drafts', saved: note, otherDraftRequiresReview: true, cancelKeptSavedIntroduction: true })
    await button('编辑介绍', 'document.querySelector(".introduction-editor")'); await style('editors')
    await capture('artist-css-textarea', 'editors', '.artist-manage-disclosure')
    const backToStart = '.te-scroll-top:not(.te-scroll-companion)[data-te-scroll-top-visible="true"]'
    assert.equal(records.at(-1).computed.nodes[backToStart].length, 1)
    const before = await js('document.querySelector(".editor-label textarea").value')
    await click(backToStart)
    await wait('document.querySelector(".song-list")?.scrollTop === 0')
    assert.equal(await js('document.querySelector(".editor-label textarea").value'), before)
    await capture('artist-back-to-start', 'editors', null, true)
    assert.equal(records.at(-1).computed.nodes[backToStart].length, 0)
    await button('取消', 'document.querySelector(".introduction-editor")'); await dom('.artist-manage-disclosure summary')
    for (const [key, width, dark] of [['authored', 1180, false], ['authored', 1180, true], ['layout', 1180, false], ['container', 760, false], ['container', 600, false]]) {
      await js('window.shellWire("switchTone",' + JSON.stringify(dark ? 'dark' : 'pureWhite') + ').then(window.compactFixture.settings)')
      win.setContentSize(width, 800); await style(key); await capture('artist-' + key + '-' + width + (dark ? '-dark' : ''), key)
    }
    win.setContentSize(1180, 800); await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)'); await style('baseline')
    await capture('artist-restored')
    fs.writeFileSync(file('receipt.json'), JSON.stringify({ completed: true, hidden: true, originalRenderer: true, savedWorkshopProjects: true, records, operations, readback: db.metadataDetail(seed.a, 'zh-Hans'), method: 'Hidden original full renderer; original SQLite owner; independent drafts and UI-saved Workshop CSS. Native behavior runs separately on Bridge PCM.' }, null, 2))
  } catch (error) {
    fs.writeFileSync(file('failure.json'), JSON.stringify({ error: String(error), records: records.map(r => r.name), text: await js('document.body.innerText') }, null, 2))
    fs.writeFileSync(file('failure.png'), (await win.webContents.capturePage(undefined, { stayHidden: true })).toPNG())
    throw error
  }
}
