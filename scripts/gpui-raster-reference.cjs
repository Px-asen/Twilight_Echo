'use strict'
const { app, BrowserWindow } = require('electron')
const { join } = require('node:path')
const { writeFileSync } = require('node:fs')
const report = process.env.TWILIGHT_RASTER_REPORT
// This executable is only a test fixture, always using an isolated profile.
app.setPath(
  'userData',
  process.env.TWILIGHT_RASTER_PROFILE || join(__dirname, '../.cache/parity/electron-probe-profile')
)
app.whenReady().then(async () => {
  const window = new BrowserWindow({
    width: 640,
    height: 480,
    useContentSize: true,
    frame: false,
    resizable: true,
    title: 'Electron Raster Probe',
    backgroundColor: '#17181a',
    show: false,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false }
  })
  await window.loadURL(
    'data:text/html;charset=utf-8,' +
      encodeURIComponent(`<!doctype html>
<html><head><meta charset="utf-8"><title>Electron Raster Probe</title><style>
*{box-sizing:border-box}html,body{margin:0;width:100%;height:100%;overflow:hidden;background:#17181a;color:#f5f5f5;font-family:"Segoe UI"}
.item{position:absolute}.title{left:32px;top:32px;width:576px;height:40px;font-size:24px;line-height:40px;font-weight:400}
.chinese{left:32px;top:88px;width:576px;height:32px;font:18px/32px "Microsoft YaHei UI"}
.box{left:32px;top:152px;width:260px;height:104px;border-radius:16px;background:#24262a;border:1px solid #41434a}
.gradient{left:320px;top:152px;width:288px;height:104px;border-radius:16px;background:linear-gradient(90deg,#1d3459,#574275)}
.button{left:32px;top:296px;width:160px;height:48px;border-radius:24px;background:#2563eb;display:flex;align-items:center;justify-content:center;font-size:14px;line-height:20px}
.shadow{left:232px;top:296px;width:376px;height:48px;border-radius:12px;background:#25272b;box-shadow:0 6px 16px 0 #0006}
.line{left:32px;top:392px;width:576px;height:1px;background:#41434a}
</style></head><body><div class="item title">Twilight Echo · Native rendering</div><div class="item chinese">音乐库 · 播放列表 · 声音与输出</div><div class="item box"></div><div class="item gradient"></div><div class="item button">Play / Pause</div><div class="item shadow"></div><div class="item line"></div></body></html>`)
  )
  window.showInactive()
  await window.webContents.executeJavaScript(
    'document.fonts.ready.then(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))'
  )
  if (report) {
    const handle = window.getNativeWindowHandle()
    const layout = await window.webContents.executeJavaScript(`({
      scale: devicePixelRatio, width: innerWidth, height: innerHeight,
      items: Array.from(document.querySelectorAll('.item')).map(element => {
        const style = getComputedStyle(element)
        return {kind: element.className, rect: element.getBoundingClientRect().toJSON(),
          fontFamily: style.fontFamily, fontSize: style.fontSize, fontWeight: style.fontWeight,
          lineHeight: style.lineHeight, background: style.background, boxShadow: style.boxShadow}
      })
    })`)
    writeFileSync(
      report,
      JSON.stringify(
        {
          pid: process.pid,
          hwnd: handle.readBigUInt64LE().toString(),
          fixture: 'native-primitives-v1',
          ...layout
        },
        null,
        2
      )
    )
  }
})
app.on('window-all-closed', () => app.quit())
