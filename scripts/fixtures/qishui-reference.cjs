'use strict'
const { app, BrowserWindow, ipcMain } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  { pathToFileURL } = require('node:url'),
  assert = require('node:assert/strict')
const root = __dirname,
  settings = new Map(),
  commands = new Map(),
  calls = []
app.setPath('userData', path.join(root, 'profile'))
app.disableHardwareAcceleration()
app.on('window-all-closed', () => {})
const discard = () => undefined
const pause = (t) => new Promise((r) => setTimeout(r, t))
let provider,
  w,
  phoneStage = 'waiting',
  issued = 0
const js = (code) => w.webContents.executeJavaScript(code)
async function wait(cond) {
  const until = Date.now() + 18000
  for (;;) {
    if (await js(cond)) return
    if (Date.now() > until)
      throw Error('timeout: ' + cond + '; ' + (await js('document.body.innerText')))
    await pause(60)
  }
}
async function shot(name) {
  await js('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))')
  await pause(450)
  assert(!w.isVisible() && !w.isFocused())
  fs.writeFileSync(
    path.join(root, name + '.png'),
    (await w.webContents.capturePage(undefined, { stayHidden: true })).toPNG()
  )
}
global.fetch = async (raw, o = {}) => {
  const u = new URL(raw)
  calls.push(u.pathname)
  const ok = (v) =>
    new Response(JSON.stringify(v), { headers: { 'content-type': 'application/json' } })
  if (u.protocol !== 'https:') throw Error('no external network')
  switch (u.hostname + u.pathname) {
    case 'api.qishui.com/passport/web/get_qrcode/':
      assert.equal(o.method, 'GET')
      phoneStage = 'waiting'
      issued++
      return ok({
        message: 'success',
        data: {
          token: 'offline-qr-' + issued,
          qrcode: 'urn:twilight:offline:qishui:' + issued,
          expire_time: 160,
          error_code: 0
        }
      })
    case 'api.qishui.com/passport/web/check_qrconnect/':
      assert.equal(o.method, 'POST')
      assert.equal(new URLSearchParams(o.body).get('token'), 'offline-qr-' + issued)
      return ok({
        message: 'success',
        data:
          phoneStage === 'reject'
            ? { error_code: 10001, description: '手机端未同意' }
            : phoneStage === 'approve'
              ? { status: '3', sessionid: 'qishui-local-only' }
              : { status: phoneStage === 'scan' ? '1' : '0' }
      })
    case 'api.qishui.com/luna/pc/me':
      assert.equal(new Headers(o.headers).get('cookie'), 'sessionid=qishui-local-only')
      return ok({ my_info: { id: '461', nickname: '离线听众' } })
    case 'api.qishui.com/luna/search/track': {
      const start = Number(u.searchParams.get('cursor')),
        end = Math.min(67, start + Math.min(12, Number(u.searchParams.get('count'))))
      return ok({
        total: 67,
        tracks: Array.from({ length: end - start }, (_, i) => ({
          id: '874' + String(start + i + 1).padStart(5, '0'),
          name: '月光练习曲 ' + String(start + i + 1).padStart(2, '0'),
          artists: [{ id: '51', name: '回声实验室' }],
          duration_ms: 18000
        })),
        result_groups: [{ has_more: end < 67, next_cursor: end }]
      })
    }
    case 'beta-luna.douyin.com/luna/h5/seo_track':
      return ok({ lyric: { content: '[00:00.00]夜色轻轻落下\n[00:02.00]风从海面来' } })
    default:
      throw Error('Offline reference does not implement ' + u.pathname)
  }
}
async function main() {
  const dir = process.env.TWILIGHT_QISHUI_REFERENCE,
    manifest = JSON.parse(fs.readFileSync(path.join(dir, 'plugin.json')))
  assert.equal(manifest.version, '0.4.6')
  const mod = await import(pathToFileURL(path.join(dir, 'index.mjs')).href)
  await mod.activate({
    settings: {
      get: async (k) => settings.get(k),
      set: async (k, v) => settings.set(k, v),
      delete: async (k) => settings.delete(k)
    },
    logger: { info: discard, debug: discard, warn: discard, error: discard },
    twilight: {
      providers: {
        register: async (p) => {
          provider = p
        }
      },
      ui: { register: async () => {}, onCommand: (k, v) => commands.set(k, v) }
    }
  })
  const first = await provider.searchSongs('月光', 30, 0),
    next = await provider.searchSongs('月光', 30, 30),
    last = await provider.searchSongs('月光', 30, 60)
  assert.equal(first.items[0].id, 'qishui:87400001')
  assert.equal(next.items[0].id, 'qishui:87400031')
  assert.equal(last.items.length, 7)
  const denied = await provider.getPlaybackUrl(first.items[0]).then(
    () => false,
    (e) => e.message
  )
  assert.match(denied, /未登录/)
  const anon = await commands.get('qishui.settings')()
  assert.equal(anon.fields[0].value, '未登录')
  ipcMain.handle('qr-account', async (_, op, args) => {
    if (op === 'source') return 'qishui'
    if (op === 'providers.list')
      return {
        ok: true,
        value: [
          {
            id: 'qishui',
            pluginId: manifest.id,
            name: provider.name,
            ui: provider.ui,
            capabilities: provider.capabilities,
            supportedMethods: Object.keys(provider).filter((k) => typeof provider[k] === 'function')
          }
        ]
      }
    if (op === 'providers.call') {
      try {
        return { ok: true, value: await provider[args.method](...args.args) }
      } catch (e) {
        return { ok: false, error: { code: 'ACCOUNT_ERROR', message: e.message } }
      }
    }
    throw Error(op)
  })
  w = new BrowserWindow({
    show: false,
    focusable: false,
    skipTaskbar: true,
    frame: false,
    width: 1120,
    height: 680,
    webPreferences: {
      offscreen: true,
      backgroundThrottling: false,
      nodeIntegration: true,
      contextIsolation: false,
      sandbox: false
    }
  })
  w.webContents.setAudioMuted(true)
  w.webContents.session.webRequest.onBeforeRequest(
    { urls: ['http://*/*', 'https://*/*', 'ws://*/*', 'wss://*/*'] },
    (_, done) => done({ cancel: true })
  )
  await w.loadFile(path.join(root, 'bundle/index.html'))
  await js('window.ready')
  await wait(
    "document.querySelector('.disclaimer-accept')||document.body.innerText.includes('离线听众')"
  )
  if (await js("!!document.querySelector('.disclaimer-accept')")) {
    await shot('account-consent')
    await js("document.querySelector('.disclaimer-accept').click()")
  }
  await wait("!!document.querySelector('.qr-image')")
  await shot('qr-ready')
  phoneStage = 'reject'
  await wait("!!document.querySelector('.qr-expired-overlay')")
  await shot('qr-refused')
  assert(!settings.has('auth'))
  await js("document.querySelector('.qr-expired-overlay').click()")
  await wait("!!document.querySelector('.qr-scanline')")
  phoneStage = 'scan'
  await wait("!!document.querySelector('.qr-status.scanned')")
  await shot('qr-scanned')
  assert(!settings.has('auth'))
  phoneStage = 'approve'
  for (let i = 0; i < 200 && !settings.has('auth'); i++) await pause(100)
  assert(settings.has('auth'))
  await js('window.reopen()')
  await wait("document.body.innerText.includes('离线听众')")
  await shot('account')
  const form = await commands.get('qishui.settings')(),
    lyrics = await provider.getLyrics(first.items[0])
  assert.equal(form.fields[0].value, '已登录：离线听众')
  await js(`window.mountSettings(${JSON.stringify(form)})`)
  await wait("document.querySelector('.plugin-settings-form input')?.value === '已登录：离线听众'")
  await shot('settings')
  await provider.logout()
  assert.equal((await provider.checkLogin()).loggedIn, false)
  fs.writeFileSync(
    path.join(root, 'source.json'),
    JSON.stringify(
      {
        pages: [first.items.length, next.items.length, last.items.length],
        total: first.total,
        first: first.items[0].id,
        next: next.items[0].id,
        last: last.items.at(-1).id,
        denied,
        lyrics,
        anonymous: anon.fields,
        signedIn: form.fields,
        passportStates: ['waiting', 'rejected', 'refreshed', 'scanned', 'approved', 'profile'],
        signedOut: true,
        calls
      },
      null,
      2
    )
  )
  w.destroy()
  app.quit()
}
app
  .whenReady()
  .then(main)
  .catch((e) => {
    console.error(e)
    if (w) w.destroy()
    app.exit(1)
  })
