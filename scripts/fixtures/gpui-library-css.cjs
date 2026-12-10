'use strict'
const fs = require('node:fs'), assert = require('node:assert/strict')
const original = require('./compiler.cjs')
const NORMAL = '.song-list{background-color:#ddebe6}.track-row{background-color:#f0afbd;color:#a30a41;border-radius:4px}.track-title{color:#a30a41;font-size:21px}'
const AUTHOR = `.song-list{--library-test-title:#28564e;background-color:#edf5f5!important}
.song-list .track-table-wrapper{background-color:#f5faf7!important;border-color:#90b4a4!important;border-radius:16px!important;backdrop-filter:none!important}
.track-table thead{background-color:#c9dfd7!important}
.track-table th{color:#294c44!important}
.track-row{background-color:#e0eae6!important;border-radius:8px!important}
.track-row .track-title{color:var(--library-test-title)!important;font-size:17px!important}
.track-row .track-artist{color:#864467!important}
.track-row .col-album .metadata-link{color:#5264a0!important}
.track-row .duration-time{color:#8c542c!important}
.track-row:hover{background-color:#c9dae8!important}
.track-row.track-selected{background-color:#e9cad8!important}
.track-row.track-playing{background-color:#d4c9ed!important}
.track-row.track-selected.track-playing{background-color:#edcea8!important}
.track-row:focus-visible{background-color:#b8dccc!important}
.selection-toolbar{background-color:#e3edcf!important;border-color:#aabf83!important}
.selection-toolbar .selection-count{color:#455b26!important}
.selection-toolbar .selection-btn{background-color:#f5f8eb!important;color:#455b26!important}`
const CONTAINER = '.song-list{background-color:#edf5f5!important}.track-row{background-color:#edf5f5!important}@container te-song-list (max-width:800px){.track-row{background-color:#ee7187!important}}@container te-song-list (min-width:1100px){.track-row{background-color:#5ab5cb!important}}'
const HEIGHT = AUTHOR + '\n.track-row{height:84px!important}'
const variants = { baseline: '', normal: NORMAL, authored: AUTHOR, container: CONTAINER, height: HEIGHT }
exports.prepareProject = project => {
  project.name = '歌曲列表 CSS 入口验收'
  project.base.css = ''
  project.base.structured = undefined
  project.base.variables = {}
  project.base.editor = undefined
  project.editor = undefined
  project.tokens = { pureWhite: {}, dark: {} }
  project.values = { pureWhite: {}, dark: {} }
  project.css = ''
  return project
}
exports.importAsset = () => { throw Error('This fixture has no asset import') }
exports.run = async ({win, js, wait, sleep, file, settings, tracks, queue, playback, db, snap}) => {
  const records = [], projects = {}, beforeSettings = JSON.stringify(settings)
  const visible = "e=>e.getClientRects().length&&getComputedStyle(e).visibility!=='hidden'"
  const click = async sel => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(sel)});e.click()})()`); await sleep(280) }
  const button = async (label, scope = 'document') => { await js(`(()=>{const e=[...${scope}.querySelectorAll('button,summary')].find(e=>(${visible})(e)&&e.textContent.trim()===${JSON.stringify(label)});if(!e||e.disabled)throw Error('missing enabled '+${JSON.stringify(label)});e.click()})()`); await sleep(300) }
  const input = async (sel, value, event = 'change') => { await js(`(()=>{const e=document.querySelector(${JSON.stringify(sel)});if(!e||e.disabled)throw Error('missing enabled field '+${JSON.stringify(sel)});e.value=${JSON.stringify(value)};e.dispatchEvent(new Event(${JSON.stringify(event)},{bubbles:true}))})()`); await sleep(350) }
  const close = async () => { if (await js('!!document.querySelector(".workshop-workspace:popover-open")')) await click('[data-workshop-context-close]') }
  const more = async () => {
    await click('[data-creator-part="inner-panel"]')
    await wait('document.querySelector(".workshop-context-bar")')
    await button('更多', 'document.querySelector(".workshop-context-bar")')
  }
  const stored = () => {
    const profile = fs.readdirSync(file('.')).find(n => n.startsWith('profile-'))
    const folder = file(profile + '/appearance-workshop')
    if (!fs.existsSync(folder)) return null
    return fs.readdirSync(folder).filter(n => /^[a-f0-9-]{36}\.json$/.test(n)).map(n => JSON.parse(fs.readFileSync(folder + '/' + n))).sort((a, b) => b.revision - a.revision)[0] || null
  }
  const saved = async predicate => { for (let i = 0; i < 80; i++) { const p = stored(); if (p && predicate(p)) return p; await sleep(100) } throw Error('Saved project predicate failed') }
  const writeCss = async key => {
    await more(); await input('[aria-label="调整分组"]', '高级 CSS'); await input('[aria-label="高级 CSS"]', variants[key], 'input')
    const project = await saved(p => p.css === variants[key]); await close(); await sleep(500)
    projects[key] = project
  }
  const options = async ({width = 1180, state = 'normal'} = {}) => {
    await more(); await button('预览选项'); await input('[aria-label="页面"]', 'library')
    await input('[aria-label="预览宽度"]', String(width)); await input('[aria-label="预览状态"]', state); await close(); await sleep(650)
    await wait('document.querySelector(".appearance-window-preview iframe")?.contentDocument?.querySelector(".song-list")')
  }
  const describe = `(()=>{
    const f=document.querySelector('.appearance-window-preview iframe'),d=PREVIEW?f.contentDocument:document,w=PREVIEW?f.contentWindow:window;
    const desc=e=>{if(!e)return null;const c=w.getComputedStyle(e),r=e.getBoundingClientRect();return{tag:e.tagName,classes:e.className,text:e.textContent.trim(),rect:[r.x,r.y,r.width,r.height],color:c.color,background:c.backgroundColor,border:c.borderTopColor,borderWidth:c.borderTopWidth,radius:c.borderTopLeftRadius,font:c.fontSize,fontWeight:c.fontWeight,padding:[c.paddingTop,c.paddingRight,c.paddingBottom,c.paddingLeft],margin:[c.marginTop,c.marginRight,c.marginBottom,c.marginLeft],name:c.containerName,type:c.containerType,outline:c.outline,hover:e.matches(':hover'),selected:e.getAttribute('aria-selected'),current:e.getAttribute('aria-current')}};
    const rows=[...d.querySelectorAll('.track-row')],list=d.querySelector('.song-list');
    return {viewport:[w.innerWidth,w.innerHeight],rootFont:w.getComputedStyle(d.documentElement).fontSize,list:desc(list),scrollTop:list?.scrollTop,scrollHeight:list?.scrollHeight,wrapper:desc(d.querySelector('.track-table-wrapper')),table:desc(d.querySelector('.track-table')),thead:desc(d.querySelector('.track-table thead')),tbody:desc(d.querySelector('.track-table tbody')),header:desc(d.querySelector('.song-list-header')),selection:desc(d.querySelector('.selection-toolbar')),empty:desc(d.querySelector('.empty-state')),rows:rows.map(e=>({row:desc(e),index:e.querySelector('.col-index')?.textContent.trim(),label:e.getAttribute('aria-label'),title:desc(e.querySelector('.track-title')),artist:desc(e.querySelector('.track-artist')),album:desc(e.querySelector('.col-album .metadata-link')),duration:desc(e.querySelector('.duration-time'))})),sideOpen:d.querySelector('.side-menu')?.classList.contains('open')??null,focused:desc(d.activeElement)};
  })()`
  const capture = async (name, preview, projectKey, extra = {}) => {
    // The selected inner-panel part intentionally masks foreground content.
    // Capture the real overview so list pixels accompany computed evidence.
    if(preview)await click('[data-creator-part="overview"]')
    await sleep(450); assert(!win.isVisible() && !win.isFocused())
    const computed = await js(describe.replaceAll('PREVIEW', String(preview)))
    assert(computed.list, name + ' real SongList absent')
    const record = {name, preview, projectKey, project: projects[projectKey], computed, ...extra}
    records.push(record); fs.writeFileSync(file(name + '.json'), JSON.stringify(record, null, 2)); fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(file('library-css-cases.json'), JSON.stringify({variants, projects, records}, null, 2))
    return record
  }
  const point = selector => js('(()=>{const e=document.querySelector(' + JSON.stringify(selector) + ');if(!e)throw Error("missing input target");const r=e.getBoundingClientRect();return{x:Math.round(r.x+Math.min(20,r.width/2)),y:Math.round(r.y+r.height/2)}})()')
  const move = async selector => { win.webContents.sendInputEvent({type:'mouseMove', ...(selector ? await point(selector) : {x:630,y:15})}); await sleep(350) }
  const mouse = async (selector, modifiers = []) => { const p = await point(selector); win.webContents.sendInputEvent({type:'mouseMove',...p}); for (const type of ['mouseDown','mouseUp']) win.webContents.sendInputEvent({type,...p,button:'left',clickCount:1,modifiers}); await sleep(350) }
  const publish = async () => { const state = snap(); await js('window.compactFixture.publish(' + JSON.stringify(state) + ')'); await sleep(350) }
  const style = async key => { const css = original.compileWorkshopTheme(projects[key]).css; await js('(()=>{let s=document.getElementById("library-css-original");if(!s){s=document.createElement("style");s.id="library-css-original";document.head.append(s)}s.textContent=' + JSON.stringify(css) + '})()'); await sleep(500) }
  try {
    if(fs.existsSync(file('reuse-preview.json'))) {
      const previous=JSON.parse(fs.readFileSync(file('reuse-preview.json')))
      assert.deepEqual(previous.variants,variants,'reuse requires identical authored CSS')
      Object.assign(projects,previous.projects)
      const origin=fs.readFileSync(file('reuse-preview-origin.txt'),'utf8')
      for(const record of previous.records.filter(r=>r.preview)) {
        records.push({...record,reusedFrom:origin})
        for(const ext of ['png','json'])fs.copyFileSync(origin+'/'+record.name+'.'+ext,file(record.name+'.'+ext))
      }
      assert.equal(records.length,10,'all ten previous previews must exist')
    }else{
    await js('window.previewBoundary=true');await click('.appearance-btn'); await wait('document.querySelector(".appearance-page")')
    await click('[aria-label="主题选项"]'); await button('高级工具'); await button('项目与发布'); await close(); await saved(() => true)
    await click('[data-creator-part="inner-panel"]'); await wait('document.querySelector(".workshop-context-bar")')
    await options()
    for (const key of ['baseline','normal','authored']) { await writeCss(key); await capture('preview-' + key, true, key) }
    await writeCss('container')
    for (const width of [640,1180,1600]) { await options({width}); await capture('preview-container-' + width, true, 'container') }
    await options(); await writeCss('height'); await capture('preview-height', true, 'height')
    await js('(()=>{const d=document.querySelector(".appearance-window-preview iframe").contentDocument,e=d.querySelector(".song-list");e.scrollTop=1000;e.dispatchEvent(new Event("scroll"))})()'); await sleep(350); await capture('preview-height-scroll', true, 'height')
    await options({state:'empty'}); await writeCss('authored'); await capture('preview-empty', true, 'authored')
    await options(); await writeCss('baseline'); await capture('preview-restored', true, 'baseline')
    await button('整窗试用', 'document.querySelector(".appearance-creation-actions")'); await wait('document.getElementById("workshop-trial")'); await button('退出主题试用 · Esc'); await wait('!document.getElementById("workshop-trial")')
    // The original editor is inert for list interaction; leave through its actual
    // host button and use the live production SongList for state/input evidence.
    await click('.appearance-btn');await wait('!document.querySelector(".appearance-creation-actions")');await click('.back-btn'); await wait('!document.querySelector(".appearance-page")')
    }
    if (!await js('document.querySelector(".side-menu")?.classList.contains("open")')) await mouse('.menu-btn')
    await js('(()=>{const target=document.querySelector(".side-menu [data-page-id=allSongs]");if(!target)throw Error("allSongs navigation entry absent");const toggle=target.closest(".menu-group")?.querySelector(".menu-group-toggle");if(toggle?.getAttribute("aria-expanded")==="false")toggle.click()})()')
    await wait('document.querySelector(".side-menu [data-page-id=allSongs]")?.getClientRects().length')
    await mouse('.side-menu [data-page-id=allSongs]'); await wait('document.querySelector(".song-list .track-row")')
    if (await js('document.querySelector(".side-menu")?.classList.contains("open")')) await mouse('.menu-btn')
    await move(null); await capture('production-baseline', false, 'baseline')
    await style('normal'); await capture('production-normal', false, 'normal')
    await style('authored'); await capture('production-authored', false, 'authored')
    await js('window.shellWire("switchTone","dark").then(window.compactFixture.settings)');await sleep(450);await capture('production-dark',false,'authored')
    await js('window.shellWire("switchTone","pureWhite").then(window.compactFixture.settings)');await sleep(450)
    await move('.track-row:nth-of-type(3)'); await capture('production-hover', false, 'authored')
    await mouse('.track-row:nth-of-type(3)', ['control']); await move(null); await capture('production-selected', false, 'authored')
    await move('.track-row.track-selected'); await capture('production-selected-hover', false, 'authored')
    const selectedLabel = await js('document.querySelector(".track-row.track-selected").getAttribute("aria-label")')
    const selected = tracks.find(t => selectedLabel.startsWith(t.title + ' · ' + t.artist))
    assert(selected, 'selected row must resolve to an actual fixture ID')
    queue.index = tracks.findIndex(t => t.id === selected.id); queue.occurrenceId = 'css-' + selected.id; playback.state = 'playing'; await publish(); await move(null)
    await capture('production-selected-playing', false, 'authored', {selectedId:selected.id})
    await button('取消', 'document.querySelector(".selection-toolbar")'); await move(null); await capture('production-playing', false, 'authored', {playingId:selected.id})
    await js('document.querySelector(".track-row").focus()'); win.webContents.sendInputEvent({type:'keyDown',keyCode:'Space'}); win.webContents.sendInputEvent({type:'keyUp',keyCode:'Space'}); await sleep(300); await capture('production-key-selected', false, 'authored')
    if (await js('!!document.querySelector(".selection-toolbar")')) await button('取消', 'document.querySelector(".selection-toolbar")')
    await style('container')
    for (const width of [760,1180,1600]) {win.setContentSize(width,727);await sleep(500);await move(null);await capture('production-container-' + width,false,'container')}
    win.setContentSize(1180,727);await sleep(350);await mouse('.menu-btn');await move(null);await capture('production-sidebar',false,'container');await mouse('.menu-btn');await move(null);await capture('production-sidebar-closed',false,'container')
    await style('height');await capture('production-height',false,'height');await js('(()=>{const e=document.querySelector(".song-list");e.scrollTop=1000;e.dispatchEvent(new Event("scroll"))})()');await sleep(400);await capture('production-height-scroll',false,'height')
    const first = await js('(()=>{const list=document.querySelector(".song-list").getBoundingClientRect();const e=[...document.querySelectorAll(".track-row")].find(e=>{const r=e.getBoundingClientRect();return r.top>=Math.max(50,list.top)&&r.bottom<Math.min(innerHeight-110,list.bottom)});if(!e)throw Error("no fully visible row");e.focus();return {label:e.getAttribute("aria-label"),rect:[e.getBoundingClientRect().x,e.getBoundingClientRect().y]}})()')
    win.webContents.sendInputEvent({type:'keyDown',keyCode:'Return'});win.webContents.sendInputEvent({type:'keyUp',keyCode:'Return'});await sleep(500)
    const played = tracks.find(t => first.label.startsWith(t.title + ' · ' + t.artist));assert(played,'scroll row ID');const logs=JSON.parse(fs.readFileSync(file('queue-log.json')));assert.equal(logs.at(-1).selected,played.id);assert.equal(db.queryTracks({offset:0,limit:100}).total,tracks.length)
    await capture('production-height-activation',false,'height',{visibleRow:first,activatedId:played.id,queue:logs.at(-1)})
    await style('baseline');await js('document.querySelector(".song-list").scrollTop=0');win.setContentSize(1264,727);await sleep(400);await move(null);await capture('production-restored',false,'baseline')
    fs.writeFileSync(file('receipt.json'),JSON.stringify({hidden:true,component:'original SongList.vue',records:records.map(({project,...r})=>({...r,storedRevision:project?.revision})),checks:{editorSaveReadback:true,trialExit:true,productionCompiledCss:true,actualSelection:true,actualPlaying:true,actualScrollActivation:true},settingsBefore:JSON.parse(beforeSettings),settingsAfter:settings,installation:'Production original uses compileWorkshopTheme output on its mounted SongList; native must separately verify Apply/reopen/Uninstall.'},null,2))
  } catch (error) {
    fs.writeFileSync(file('failure.json'),JSON.stringify({error:String(error),states:records.map(r=>r.name),text:await js('document.body.innerText')},null,2))
    fs.writeFileSync(file('failure.png'),(await win.webContents.capturePage()).toPNG());throw error
  }
}
