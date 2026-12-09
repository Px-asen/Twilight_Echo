'use strict'
const { app, BrowserWindow, ipcMain, safeStorage } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  crypto = require('node:crypto'),
  core = require('./core.cjs')
const out = __dirname,
  pause = (ms) => new Promise((r) => setTimeout(r, ms))
app.setPath('userData', path.join(out, 'profile'))
app.disableHardwareAcceleration()
app
  .whenReady()
  .then(async () => {
    const cache = path.join(out, 'audio-cache')
    fs.mkdirSync(cache)
    const cryptoCodec = {
      encrypt: (p) => safeStorage.encryptString(p).toString('base64'),
      decrypt: (p) => safeStorage.decryptString(Buffer.from(p, 'base64'))
    }
    const store = core.createNetworkProfileStore({
      filePath: path.join(out, 'nas-profiles.json'),
      codec: cryptoCodec,
      newId: crypto.randomUUID
    })
    const library = core.createNetworkLibrary({ filePath: path.join(out, 'nas-library.json') })
    const svc = new core.CoreNetworkService({
      store,
      library,
      getAdapter: async () => core.createWebDavAdapter(),
      cacheRoot: cache,
      coverCacheRoot: path.join(out, 'covers'),
      newId: crypto.randomUUID,
      now: Date.now,
      changed: () => undefined
    })
    await svc.initialize()
    const queueCalls = []
    let actionCount = 0
    ipcMain.handle('nas', async (_, name, q = {}) => {
      switch (name) {
        case 'network.state':
          return svc.state()
        case 'network.profiles':
          return svc.listProfiles(q)
        case 'network.directory':
          return svc.directory(q)
        case 'network.library':
          return svc.library(q)
        case 'network.cacheInfo':
          return svc.cacheInfo()
        case 'network.cover':
          return null
        case 'network.test':
          return svc.test(q.profileId)
        case 'network.profiles.edit': {
          actionCount++
          const v = await svc.edit(q)
          return v.state
        }
        case 'network.removeEntry':
          return svc.removeEntry(q)
        case 'network.clearCache': {
          actionCount++
          return svc.clearCache((f) => f([]))
        }
        case 'network.job': {
          const start = svc.job(q)
          const id = start.jobs.at(-1).id
          for (let i = 0; i < 200; i++) {
            const a = svc.state()
            if (a.jobs.find((j) => j.id === id)?.state !== 'running') return a
            await pause(20)
          }
          throw Error('source scan timeout')
        }
        case 'network.play': {
          const t = await svc.playback(q)
          queueCalls.push({ kind: 'network.play', title: t.title, artist: t.artist, id: t.id })
          return null
        }
        case 'player.append':
          queueCalls.push({ kind: 'enqueue', title: q.track.title })
          return null
        case 'player.replace':
          queueCalls.push({ kind: 'playAll', count: q.all.length })
          return null
        default:
          throw Error('Unexpected source UI operation: ' + name)
      }
    })
    const w = new BrowserWindow({
      show: false,
      focusable: false,
      skipTaskbar: true,
      width: 1200,
      height: 810,
      frame: false,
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
      { urls: ['http://*/*', 'https://*/*'] },
      (_, respond) => respond({ cancel: true })
    )
    const js = async (s) => {
      try {
        return await w.webContents.executeJavaScript(s)
      } catch (e) {
        console.error(
          'offscreen DOM',
          await w.webContents.executeJavaScript(
            `Array.from(document.querySelectorAll('input,button,select')).map(e=>[e.tagName,e.getAttribute('type'),e.getAttribute('placeholder'),e.closest('label')?.innerText?.slice(0,25),e.tagName==='BUTTON'?e.textContent.trim().slice(0,16):''])`
          )
        )
        throw e
      }
    }
    w.webContents.on('console-message', (e) => {
      if (e.level === 'error') console.error('source renderer:', e.message)
    })
    const wait = async (pred) => {
      const start = Date.now()
      while (!(await js(pred))) {
        if (Date.now() - start > 10000)
          throw Error(
            'timeout ' + pred + ': ' + (await js('document.body.innerText')).slice(0, 900)
          )
        await pause(50)
      }
    }
    const shot = async (id) => {
      await pause(200)
      assert(!w.isVisible() && !w.isFocused())
      fs.writeFileSync(
        path.join(out, id + '.png'),
        (await w.webContents.capturePage(undefined, { stayHidden: true })).toPNG()
      )
    }
    await w.loadFile(path.join(out, 'bundle/index.html'))
    await js(
      `window.clickText=(txt,root=document)=>{const e=[...root.querySelectorAll('button')].find(b=>b.innerText.includes(txt)&&!b.disabled);if(!e)throw Error('no button: '+txt);e.click()};window.type=(e,v,n='input')=>{e.value=v;e.dispatchEvent(new Event(n,{bubbles:true}))};void 0`
    )
    const click = (txt) => js('clickText(' + JSON.stringify(txt) + ')')
    await wait("document.body.innerText.includes('添加网络源')")
    await click('添加网络源')
    await wait("!!document.querySelector('form input[type=password], form input[placeholder]')")
    await js(
      `(()=>{const f=document.querySelector('form');type(f.querySelector('input[placeholder="我的 NAS"]'),'海边音乐库');type(f.querySelector('input[placeholder^="nas.local"]'),'127.0.0.1');type(f.querySelector('input[placeholder^="默认"]'),'${process.env.TWILIGHT_NAS_PORT}');type([...f.querySelectorAll('select')].at(-1),'password','change')})()`
    )
    await wait("!!document.querySelector('input[type=password]')")
    await js(
      `(()=>{const f=document.querySelector('form');type(f.querySelector('input[autocomplete=username]'),'nas-fixture');type(f.querySelector('input[type=password]'),'only-for-local-nas');f.requestSubmit()})()`
    )
    await wait("document.body.innerText.includes('海边音乐库')&&!document.querySelector('form')")
    await shot('profile')
    await click('浏览')
    const openFolder = async (name) => {
      await wait('document.body.innerText.includes(' + JSON.stringify(name) + ')')
      await js(
        `(()=>{const n=[...document.querySelectorAll('.network-entry-name,.network-entry-title,strong,button')].find(x=>x.textContent.trim()===${JSON.stringify(name)});if(!n)throw Error('missing folder');const row=n.closest('[class*=row],li')||n.parentElement.parentElement;const b=n.closest('button')||row.querySelector('button');if(!b)throw Error(row.outerHTML.slice(0,500));b.click()})()`
      )
    }
    await openFolder('Archive')
    await wait("document.body.innerText.includes('Track_001')")
    await shot('first-page')
    await click('播放全部')
    for (let i = 0; i < 150 && !queueCalls.length; i++) await pause(30)
    assert.equal(queueCalls.find((q) => q.kind === 'playAll')?.count, 205)
    await click('入库此目录')
    await wait("document.body.innerText.includes('入库完成')")
    assert.equal(
      (await svc.library({ revision: svc.state().revision, query: '', offset: 0, limit: 500 }))
        .total,
      206
    )
    await js(
      `(()=>{const ls=[...document.querySelectorAll('button.pill-action')];const play=ls.find(x=>x.innerText.trim()==='播放');if(!play)throw Error(ls.map(x=>x.innerText).slice(0,6));play.click();const en=ls.find(x=>x.innerText.includes('队列'));en.click()})()`
    )
    await pause(200)
    await click('返回')
    await wait("document.body.innerText.includes('删除')")
    await click('浏览')
    await openFolder('Other')
    await wait("document.body.innerText.includes('Other.wav')")
    await click('入库此目录')
    await wait("document.body.innerText.includes('207')")
    const libBefore = (await svc.library({ revision: svc.state().revision, offset: 0, limit: 500 }))
      .total
    assert.equal(libBefore, 207)
    const back = await js(
      "Array.from(document.querySelectorAll('button')).map(x=>x.innerText).filter(s=>s.includes('返回'))"
    )
    if (back.length) await click('返回')
    await click('媒体库')
    await wait("!!document.querySelector('input[placeholder*=搜索歌曲]')")
    await js("type(document.querySelector('input[placeholder*=搜索歌曲]'),'201')")
    await wait("document.body.innerText.includes('Track_201')")
    await shot('filtered')
    await click('网络源')
    await wait("document.body.innerText.includes('删除')")
    const before = actionCount
    await click('删除')
    assert.equal(actionCount, before)
    assert.equal((await store.listProfiles()).length, 1)
    const allBefore = await js('window.allConfirm')
    assert.match(allBefore.at(-1), /不会删除远程文件/)
    await js('window.scrollTo(0,0)')
    await click('清理缓存')
    assert.equal(actionCount, before)
    await js('window.allowNext=true')
    await click('清理缓存')
    await pause(100)
    assert.equal(
      (await svc.library({ revision: svc.state().revision, offset: 0, limit: 500 })).total,
      libBefore
    )
    await shot('retained')
    await js('window.allowNext=true')
    await click('删除')
    await wait("!document.body.innerText.includes('海边音乐库')")
    assert.equal((await store.listProfiles()).length, 0)
    assert.equal(
      (await svc.library({ revision: svc.state().revision, offset: 0, limit: 500 })).total,
      0
    )
    await shot('deleted')
    fs.writeFileSync(
      path.join(out, 'receipt.json'),
      JSON.stringify(
        {
          queueCalls,
          confirmationText: await js('window.allConfirm'),
          beforeIndex: libBefore,
          afterIndex: 0
        },
        null,
        2
      )
    )
    await svc.shutdown()
    w.destroy()
    app.quit()
  })
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
