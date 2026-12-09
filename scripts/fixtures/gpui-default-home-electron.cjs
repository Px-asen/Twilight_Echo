'use strict'
const assert = require('node:assert/strict'),
  fs = require('node:fs')
exports.exercise = async ({
  stage,
  db,
  win,
  settings,
  js,
  sleep,
  wait,
  file,
  measure,
  debug,
  unknown,
  rendererErrors
}) => {
  const visible = (sel) =>
    `document.querySelector(${JSON.stringify(sel)})?.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})`
  const focus = () =>
    js(
      '(()=>{const e=document.activeElement;return {tag:e?.tagName,id:e?.dataset?.pageId,label:e?.ariaLabel||e?.title,group:e?.className}})()'
    )
  const shot = async (name) => {
    await sleep(450)
    const meta = db.getMetadata(),
      state = await js('(' + measure.toString() + ')()')
    state.materials = await js(
      `(()=>{const out={};for(const [k,el] of Object.entries({html:document.documentElement,body:document.body,content:document.querySelector('.main-content'),home:document.querySelector('.home'),nav:document.querySelector('.side-menu'),ambient:document.querySelector('.app-background-ambient'),indicator:document.querySelector('.navigation-indicator'),active:document.querySelector('.side-menu .menu-item.active')})){if(!el)continue;out[k]=['','::before','::after'].map(p=>{const c=getComputedStyle(el,p||null);return {fill:c.backgroundColor,image:c.backgroundImage,opacity:c.opacity,content:c.content,blur:c.filter,shadow:c.boxShadow,bounds:[c.left,c.top,c.width,c.height],variables:Object.fromEntries(['--te-primary-500','--te-accent-cyan','--te-navigation-active','--te-navigation-active-text','--te-navigation-text'].map(n=>[n,c.getPropertyValue(n).trim()]))}})}return out})()`
    )
    state.fixture = stage
    state.mode = settings.homePageMode
    state.metadata = meta
    state.focus = await focus()
    state.folders = settings.libraryFolders
    state.unprovidedFixtureReads = Array.from(new Set(unknown))
    state.rendererDiagnostics = rendererErrors.slice()
    assert(!win.isVisible() && !win.isFocused())
    fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG())
    fs.writeFileSync(file(name + '.json'), JSON.stringify(state, null, 2))
    return state
  }
  const click = async (sel) => {
    await wait(visible(sel))
    await js(
      `(()=>{const el=document.querySelector(${JSON.stringify(sel)});el.focus();el.click()})()`
    )
  }
  const key = async (k) => {
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: k })
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: k })
    await sleep(240)
  }
  const meta = db.getMetadata()
  if (stage === 'empty-local') {
    await wait(visible('.empty-cta'))
    assert.equal(meta.total ?? meta.trackCount, 0)
    await shot('00-empty-local')
    await click('.empty-cta')
    await wait(visible('#setting-library-folders'))
    await shot('00-library-settings')
    assert.deepEqual(db.getMetadata(), meta)
    assert.deepEqual(settings.libraryFolders, [])
    await key('Escape')
    await wait(visible('.empty-cta'))
    await shot('00-return')
  } else if (stage === 'empty-auto') {
    await wait(visible('.online-home'))
    await shot('00-empty-auto')
  } else {
    await wait(visible('.dashboard-wrapper .masthead-title'))
    await wait("document.querySelector('.dashboard-wrapper')?.innerText.includes('01 · Daybreak')")
    await shot('02-light')
    await click('.menu-btn')
    await wait("document.querySelector('.menu-btn').getAttribute('aria-expanded')==='true'")
    await shot('03-sidebar')
    const album = '[data-page-id=albums]'
    if (!(await js(visible(album))))
      await click('.menu-group:has([data-page-id=albums]) .menu-group-toggle')
    await click(album)
    await wait(
      "document.querySelector('[data-page-id=albums]')?.getAttribute('aria-current')==='page'"
    )
    await shot('03-albums')
    await key('Escape')
    assert.equal((await focus()).id, 'albums')
    await shot('03-root-escape')
    await click('[data-page-id=local-home]')
    await wait(visible('.dashboard-wrapper .masthead-title'))
    await shot('03-return')
    // Original group keyboard semantics: Right enters the first child; Left restores the group toggle.
    if (await js("document.querySelector('.menu-btn').getAttribute('aria-expanded')!=='true'"))
      await click('.menu-btn')
    const group = '.menu-group:has([data-page-id=albums])'
    await js(`document.querySelector('${group} .menu-group-toggle').focus()`)
    await key('Right')
    const child = await focus()
    await shot('03-first-child')
    await key('Left')
    const parent = await focus()
    await shot('03-focus-return')
    assert(child.id && !parent.id)
    assert(parent.group.includes('menu-group-toggle'))
    fs.writeFileSync(file('03-keyboard.json'), JSON.stringify({ child, parent }, null, 2))
  }
  await debug()
}
