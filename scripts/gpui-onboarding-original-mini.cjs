const { evaluate } = require('./theme-visual-regression.cjs')
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
module.exports = async function originalMini(context) {
  const { cdp, referenceWindow, output, until } = context
  const read = (js) => evaluate(cdp, js),
    next = () => read("document.querySelector('.onb-btn-primary').click()"),
    current = () => read("document.querySelector('.onb-dot[aria-current=step]')?.title")
  const uiClick = async (selector) => {
    await until(() => read('!!document.querySelector(' + JSON.stringify(selector) + ')'), selector)
    await read('document.querySelector(' + JSON.stringify(selector) + ').click()')
  }
  await next()
  await uiClick('.onb-viewport [data-scene="02"] [role=radio]')
  await until(() => read("!document.querySelector('.onb-btn-primary').disabled"), 'local choice')
  await next()
  await until(async () => (await current()) === '本地曲库', 'original local path')
  await next()
  await uiClick('.onb-player-extras summary')
  await uiClick('[aria-label="完成后打开迷你播放器"]')
  await until(
    () =>
      read(
        "document.querySelector('[aria-label=完成后打开迷你播放器]').getAttribute('aria-checked')==='true'"
      ),
    'open mini player'
  )
  await uiClick('.onb-btn-ghost')
  const run = (...a) =>
    require('node:child_process').execFileSync(context.capture, a.map(String), {
      env: context.env,
      windowsHide: true,
      encoding: 'utf8'
    })
  const mini = await until(async () => {
    const hwnd = await evaluate(
      context.mainCdp,
      "(()=>{const E=process.mainModule.require('electron');const w=E.BrowserWindow.getAllWindows().find(w=>!w.isDestroyed()&&w.isVisible()&&new URL(w.webContents.getURL()).searchParams.get('window')==='mini-player');if(!w)return null;const b=w.getNativeWindowHandle();return String(b.length===8?b.readBigUInt64LE():b.readUInt32LE())})()"
    )
    return (
      hwnd &&
      JSON.parse(run('--list', referenceWindow.pid)).find(
        (w) => String(w.hwnd) === hwnd && w.visible
      )
    )
  }, 'visible original mini renderer')
  await new Promise((r) => setTimeout(r, 700))
  run(mini.hwnd, mini.pid, mini.width, mini.height, join(output, 'electron-onboarding-mini.png'))
  const renderer = await evaluate(
    context.mainCdp,
    `(async()=>{const w=process.mainModule.require('electron').BrowserWindow.getAllWindows().find(w=>w.webContents.getURL().includes('window=mini-player'));const css=await w.webContents.executeJavaScript("(()=>Object.fromEntries(['.mini-player-root','.mini-player-surface','.mini-artwork-wrap','.mini-info','.mini-track-row','.mini-title','.mini-artist','.mini-controls','.mini-tools'].map(k=>{const el=document.querySelector(k);if(!el)return [k,null];const b=el.getBoundingClientRect(),s=getComputedStyle(el);return [k,{rect:[b.x,b.y,b.width,b.height],color:s.color,font:s.fontSize,background:s.backgroundColor,container:s.containerType,controls:k==='.mini-tools'?[...el.querySelectorAll('button')].map(b=>b.title):undefined}]})))()");return {bounds:w.getContentBounds(),css}})()`
  )
  writeFileSync(
    join(output, 'onboarding-original-mini.json'),
    JSON.stringify({ ...mini, renderer }, null, 2)
  )
  if (process.env.TWILIGHT_GPUI_MINI_EDITOR_REFERENCE === '1')
    await require('./gpui-mini-editor-reference.cjs')(context, mini)
  if (process.env.TWILIGHT_GPUI_MINI_TOOLS === '1')
    await require('./gpui-mini-tools-parity.cjs').reference(context, mini)
  if(process.env.TWILIGHT_GPUI_MINI_INLINE==='1')await require('./gpui-mini-inline-parity.cjs').reference(context)
  return mini
}
