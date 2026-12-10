'use strict'
const assert = require('node:assert/strict')
const fs = require('node:fs')
exports.run = async ({ win, js, wait, sleep, file, settings, settingsSnapshot }) => {
  win.setContentSize(1280,800)
  const results = {}
  const capture = async (name) => {
    await sleep(650) // Vue changes the section before the outgoing opacity transition has painted.
    assert(!win.isVisible() && !win.isFocused())
    const state = await js(`(() => {
      const bar = document.querySelector('.title-bar')
      const settingsStyle = {}
      for (const [key, selector] of Object.entries({canvas:'.settings-preview-page',aside:'.settings-side-nav',search:'.settings-nav-search',selectedNav:'.preview-nav-item.active',general:'#general',segment:'.segmented-control',selected:'#setting-track-activation .segmented-control button.active'})) {
        const e=document.querySelector(selector); if (!e || !e.getBoundingClientRect().height) continue
        const c=getComputedStyle(e);settingsStyle[key]=[c.backgroundColor,c.backgroundImage,c.boxShadow,c.borderTopColor,c.borderTopWidth,c.borderRadius,e.getBoundingClientRect().top]
      }
      return {settingsStyle,locale:document.documentElement.lang,width:innerWidth,buttons:[...bar.querySelectorAll('button')].map(b => {
        const label=b.querySelector('.page-dock-action-label')
        return {name:b.getAttribute('aria-label'),title:b.title,expanded:b.getAttribute('aria-expanded'),
          pressed:b.getAttribute('aria-pressed'),disabled:b.disabled,id:b.dataset.dockAction,
          textVisible:label?getComputedStyle(label).display!=='none':null}
      })}
    })()`)
    results[name] = state
    fs.writeFileSync(file(name + '.png'), (await win.webContents.capturePage()).toPNG())
    return state
  }
  async function lang(code, expected) {
    settings.language = code
    await js('window.compactFixture.settings(' + JSON.stringify(settingsSnapshot()) + ')')
    await wait('document.querySelector(\'.title-bar button.settings-btn[aria-label="' + expected + '"]\')')
  }
  await lang('zh-CN','设置')
  await js("document.querySelector('.title-bar button[aria-label=设置]').click()")
  await wait("document.querySelector('.settings-category-select')")
  await js("(()=>{const e=document.querySelector('.settings-category-select');e.value='general';e.dispatchEvent(new Event('change',{bubbles:true}));})()")
  await wait("document.querySelector('#setting-language select')")
  const zh=await capture('01-zh')
  await js("(()=>{const e=document.querySelector('#setting-language select');e.value='en-US';e.dispatchEvent(new Event('change',{bubbles:true}));})()")
  await wait("document.querySelector('.title-bar button[aria-label=Settings]')")
  const en=await capture('02-en')
  assert(zh.buttons.some(b=>b.title==='设置')&&en.buttons.some(b=>b.title==='Maximize Window'))
  await js("document.querySelector('.title-bar .appearance-btn').click()")
  await wait("document.querySelector('[data-dock-action=reset-preview]')")
  win.setContentSize(1280,800);await sleep(500)
  let dock=await capture('03-dock-wide')
  assert(dock.buttons.filter(b=>b.id).every(b=>b.textVisible))
  await js("document.querySelector('[data-dock-action=preview-3d]').click()")
  await wait("document.querySelector('[data-dock-action=preview-3d]').title==='2D 预览'")
  dock=await capture('04-layered')
  assert(dock.buttons.some(b=>b.id==='preview-3d'&&b.pressed==='true'))
  await js("document.querySelector('[data-dock-action=reset-preview]').click()")
  await sleep(250)
  assert.equal(await js("document.querySelector('[data-dock-action=preview-3d]').title"),"2D 预览")
  win.setContentSize(1020,800);await sleep(500)
  dock=await capture('05-dock-compact')
  assert(dock.width===1020&&dock.buttons.filter(b=>b.id).every(b=>!b.textVisible))
  await lang('zh-CN','设置')
  await capture('06-return-zh')
  fs.writeFileSync(file('chrome.json'), JSON.stringify({hidden:true,states:results},null,2))
}
