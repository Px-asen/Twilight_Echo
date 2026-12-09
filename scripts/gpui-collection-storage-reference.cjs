'use strict'
// Create a real Chromium Local Storage fixture without touching a user profile.
const fs = require('node:fs')
const path = require('node:path')
const { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
const source = path.resolve(process.argv[2])
const out = path.resolve(process.argv[3])
fs.mkdirSync(out, { recursive: true })
const preferences = { albums: { sort: 'added-newest', genre: '华语' }, artists: { sort: 'name-desc', genre: 'Jazz' } }
fs.writeFileSync(path.join(out, 'preferences.json'), JSON.stringify(preferences))
fs.writeFileSync(path.join(out, 'index.html'), '<!doctype html><meta charset="utf-8"><title>Collection preference fixture</title>')
fs.writeFileSync(path.join(out, 'capture.cjs'), '(' + capture.toString() + ')()')
const req = createRequire(path.join(source, 'package.json'))
const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'), ['--no-sandbox', path.join(out, 'capture.cjs')], { env, windowsHide: true, stdio: 'inherit', timeout: 45000 })
function capture() {
  const { app, BrowserWindow, session } = require('electron')
  const fs = require('node:fs'), path = require('node:path'), assert = require('node:assert/strict')
  const profile = fs.mkdtempSync(path.join(__dirname, 'profile-'))
  app.setPath('userData', profile)
  app.whenReady().then(async () => {
    const w = new BrowserWindow({ show: false, focusable: false, skipTaskbar: true, webPreferences: { offscreen: true, backgroundThrottling: false } })
    await w.loadFile(path.join(__dirname, 'index.html'))
    const value = JSON.parse(fs.readFileSync(path.join(__dirname, 'preferences.json'), 'utf8'))
    const raw = JSON.stringify(value)
    const readback = await w.webContents.executeJavaScript(`(()=>{localStorage.setItem('unrelated-private-value','do not import');localStorage.setItem('twilight-echo:library-collection-view:v1',${JSON.stringify(raw)});return {origin:location.origin,value:localStorage.getItem('twilight-echo:library-collection-view:v1')}})()`)
    assert.equal(readback.value, raw); assert(!w.isVisible() && !w.isFocused())
    session.defaultSession.flushStorageData()
    fs.writeFileSync(path.join(__dirname, 'profile-path.txt'), profile)
    fs.writeFileSync(path.join(__dirname, 'readback.json'), JSON.stringify(readback, null, 2))
    w.destroy(); app.quit()
  }).catch(error => { console.error(error); app.exit(1) })
}
