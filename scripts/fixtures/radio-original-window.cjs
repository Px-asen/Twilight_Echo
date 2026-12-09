'use strict'
// The original page/store/repository + bounded directory client; this port only supplies
// typed IPC, isolated disk and the shipped native audio backend instead of a personal profile.
const { app, BrowserWindow, ipcMain } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  { pathToFileURL } = require('node:url'),
  assert = require('node:assert/strict')
const base = process.env.TWILIGHT_TEST_RADIO_BASE
assert(/^http:\/\/127\.0\.0\.1:\d+$/.test(base))
app.setPath('userData', path.join(__dirname, 'profile'))
app.disableHardwareAcceleration()
app.commandLine.appendSwitch('force-device-scale-factor', '1')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
app
  .whenReady()
  .then(async () => {
    const original = await import(pathToFileURL(path.join(__dirname, 'streams.mjs')).href)
    const { CoreStreamsService, RadioMediaService, searchRadioBrowserStations } = original
    const storage = path.join(__dirname, 'data')
    fs.mkdirSync(storage)
    const repo = new RadioMediaService({ userDataPath: storage })
    const core = new CoreStreamsService({
      repository: repo,
      preferences: {
        coreStateRead: async () => ({ revision: 0, rows: [] }),
        coreStateWrite: async () => 1
      },
      now: () => Date.now(),
      newId: () => require('node:crypto').randomUUID(),
      timers: { setInterval: () => 0, clearInterval: () => {} },
      changed: () => undefined,
      failed(e) {
        console.error(e)
      }
    })
    await core.initialize()
    await core.activate()
    const audio = require(process.env.TWILIGHT_ORIGINAL_AUDIO)
    audio.SetOutputBackend('bridge-pcm')
    audio.SetOutputDevice('48000/2')
    const info = () => JSON.parse(audio.GetPlaybackInfo())
    assert.equal(info().outputInfo.actualBackend, 'bridge-pcm')
    const playback = await require('./session.cjs')(original, audio, storage, base)
    const calls = [],
      played = []
    ipcMain.handle('radio-fixture', async (_, m, n, p) => {
      let v = null
      if (m === 'query') {
        if (n === 'radio.stations') v = core.stations(p)
        else if (n === 'podcasts.subscriptions') v = core.subscriptions(p)
        else if (n === 'radio.directory') {
          v = await searchRadioBrowserStations({ ...p, baseUrl: base })
          calls.push({ query: p.query, count: v.length, limit: p.limit })
        } else throw Error(n)
      }
      if (m === 'command') {
        if (n === 'radio.edit') v = await core.radioEdit(p)
        else if (n === 'streams.play') {
          const { track } = core.playback(p)
          assert(track.streamUrl.startsWith(base + '/'))
          await playback.session.fromTrack(track, 0, true, undefined, () => core.playback(p))
          assert.equal(playback.session.snapshot().queue.total, 1)
          assert.equal(playback.session.snapshot().track.id, track.id)
          const pcm = audio.PullBridgeAudio(2048)
          assert.equal(pcm.sampleRate, 48000)
          assert(pcm.playing && pcm.frames > 0)
          played.push({
            id: p.id,
            queue: playback.session.snapshot().queue,
            source: info().source,
            output: info().outputInfo.actualBackend,
            frames: pcm.frames
          })
        } else throw Error(n)
      }
      return { value: v, status: core.state() }
    })
    const w = new BrowserWindow({
      show: false,
      focusable: false,
      skipTaskbar: true,
      frame: false,
      width: 1300,
      height: 800,
      useContentSize: true,
      webPreferences: {
        offscreen: true,
        backgroundThrottling: false,
        sandbox: true,
        preload: path.join(__dirname, 'preload.cjs')
      }
    })
    w.webContents.setAudioMuted(true)
    const js = (s) => w.webContents.executeJavaScript(s),
      sub = (sel) => 'document.querySelector(' + JSON.stringify(sel) + ')',
      all = (sel) => 'Array.from(document.querySelectorAll(' + JSON.stringify(sel) + '))',
      click = (sel) => js(sub(sel) + '.click()'),
      fill = (sel, value) =>
        js(
          '(()=>{const e=' +
            sub(sel) +
            ';e.value=' +
            JSON.stringify(value) +
            ';e.dispatchEvent(new Event("input",{bubbles:true}))})()'
        )
    const wait = async (s) => {
      const deadline = Date.now() + 8000
      while (Date.now() < deadline) {
        try {
          if (await js(s)) return
        } catch {}
        await sleep(45)
      }
      throw Error('timeout ' + s + ' ' + (await js('document.body.innerText')))
    }
    const snap = async (tag) => {
      assert(!w.isVisible() && !w.isFocused())
      await sleep(150)
      fs.writeFileSync(
        path.join(__dirname, 'electron-' + tag + '.png'),
        (await w.webContents.capturePage(undefined, { stayHidden: true })).toPNG()
      )
    }
    await w.loadURL(pathToFileURL(path.join(__dirname, 'index.html')).href)
    const q = 'input[type=search]',
      search = '.inline-search button',
      add = '.directory-results button',
      check = 'input[type=checkbox]',
      imp = '.tool-card-muted button',
      txt = 'textarea',
      cards = '.station-card',
      names = all(cards) + ' .map(e=>e.querySelector("strong").textContent)'
    await wait(sub(q))
    await fill(q, 'slow')
    await click(search)
    await fill(q, 'coast')
    await click(search)
    await wait(sub(add))
    await sleep(3400)
    assert(!(await js('document.body.innerText')).includes('迟到的旧结果'))
    await js(sub(add) + '.scrollIntoView({block:"nearest"})')
    await snap('directory')
    await click(add)
    await wait(sub('.page-error') + '?.textContent.includes("HTTP")')
    await js('document.querySelector(".radio-podcast-page").scrollTop=0')
    await snap('consent')
    await click(check)
    await click(add)
    await wait(all(cards) + '.length===1')
    const m3u =
      '#EXTM3U\n#EXTINF:-1,同名海岸 FM\n' +
      base +
      '/Coast.wav\n#EXTINF:-1,同名海岸 FM\n' +
      base +
      '/coast.wav\nfile:///not-a-radio'
    const pls =
      '[playlist]\nFile1=' +
      base +
      '/coast.wav\nTitle1=重复\nFile2=' +
      base +
      '/spare.wav\nTitle2=港口备用\nFile3=file:///invalid'
    await fill(txt, m3u)
    await click(imp)
    await wait(all(cards) + '.length===2')
    await fill(txt, pls)
    await click(imp)
    await wait(all(cards) + '.length===3')
    await fill(txt, pls)
    await click(imp)
    await wait(sub('.page-error') + '?.textContent.includes("没有新增")')
    await snap('import')
    await fill('input[type=text]', '离线的电台')
    await fill('input[type=url]', base + '/broken.wav')
    await click('.wide-action')
    await wait(all(cards) + '.length===4')
    assert(!(await js(sub(check) + '.checked')))
    const play = (i) => js(all(cards) + '[' + i + '].querySelector(".primary").click()')
    await play(3)
    await wait('true')
    for (let n = 0; n < 100 && played.length < 1; n++) await sleep(40)
    assert(played.length === 1, await js('document.body.innerText'))
    await play(2)
    for (let n = 0; n < 100 && played.length < 2; n++) await sleep(40)
    assert(played.length === 2, await js('document.body.innerText'))
    assert.notEqual(played[0].id, played[1].id)
    assert.equal(played[0].source, base + '/Coast.wav')
    assert.equal(played[1].source, base + '/coast.wav')
    await snap('playing')
    await play(0)
    await wait(sub('.page-error') + '?.textContent.length>0')
    await snap('rejected')
    const attempted = playback.session.snapshot()
    assert.equal(attempted.track.id, (await repo.loadRadioStations()).data.stations[0].id)
    assert.equal(attempted.playback.state, 'stopped')
    assert.equal(info().state, 'stopped')
    await playback.session.flush()
    const durable = JSON.parse(fs.readFileSync(path.join(storage, 'source-session.json'))).data
    assert.equal(durable.track.id, played[1].id)
    assert.equal(durable.libraryQueue.id, played[1].queue.id)
    const originalError = await js(sub('.page-error') + '.textContent')
    await fill(q, 'slow-tab')
    await click(search)
    await js('document.querySelectorAll(".tabs button")[1].click()')
    await js('document.querySelectorAll(".tabs button")[0].click()')
    await sleep(3400)
    assert.equal(await js(all('.directory-results li') + '.length'), 0)
    await fill(q, 'empty')
    await click(search)
    await wait(sub('.page-error') + '?.textContent.includes("未找到")')
    const stored = await repo.loadRadioStations()
    assert.equal(stored.data.stations.length, 4)
    fs.writeFileSync(
      path.join(__dirname, 'receipt.json'),
      JSON.stringify(
        {
          calls,
          played,
          originalError,
          failedQueue: attempted.queue,
          failedTrack: attempted.track.id,
          failedState: attempted.playback.state,
          durable,
          cards: await js(names),
          stored
        },
        null,
        2
      )
    )
    await playback.session.shutdown()
    playback.db.close()
    audio.Stop()
    w.destroy()
    app.exit(0)
  })
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
