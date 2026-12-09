process.on('uncaughtException', (e) => {
  console.error(e)
  require('electron').app.exit(1)
})
const { app, BrowserWindow, ipcMain } = require('electron'),
  fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict')
const {
  LibraryDatabase,
  CoreUnifiedPlaybackService,
  versionSourceKey
} = require('./source-service.cjs')
const corpus = require('./fixture.json'),
  profile = fs.mkdtempSync(path.join(__dirname, 'electron-genre-'))
app.setPath('userData', profile)
app.disableHardwareAcceleration()
app.commandLine.appendSwitch('force-device-scale-factor', '1')
app.commandLine.appendSwitch('disable-renderer-backgrounding')
app.commandLine.appendSwitch('disable-background-timer-throttling')
app
  .whenReady()
  .then(async () => {
    const db = new LibraryDatabase(path.join(profile, 'corpus.sqlite'))
    const rows = corpus.sources.map((s) => {
      const e = corpus.entities.find((e) => e.id === s.entity)
      const v = {
        id: s.track,
        source: s.provider,
        title: e.title,
        artist: e.artist,
        album: 'Cassette Atlas',
        albumId: 'cassette',
        format: s.format,
        bitDepth: s.depth,
        sampleRate: 48000,
        genre: s.genre,
        releaseDate: String(s.year),
        duration: 180,
        ...(s.provider === 'local' ? { filePath: path.join(profile, s.id + '.wav') } : {})
      }
      return { s, v, key: versionSourceKey(v) }
    })
    const size = 8000 * 2 * 180,
      wav = Buffer.alloc(44 + size)
    wav.write('RIFF')
    wav.writeUInt32LE(size + 36, 4)
    wav.write('WAVEfmt ', 8)
    wav.writeUInt32LE(16, 16)
    wav.writeUInt16LE(1, 20)
    wav.writeUInt16LE(1, 22)
    wav.writeUInt32LE(8000, 24)
    wav.writeUInt32LE(16000, 28)
    wav.writeUInt16LE(2, 32)
    wav.writeUInt16LE(16, 34)
    wav.write('data', 36)
    wav.writeUInt32LE(size, 40)
    fs.writeFileSync(path.join(profile, 'source-good.wav'), wav)
    db.replaceDocument({
      version: 2,
      revision: 0,
      tracks: rows.filter((r) => r.s.provider === 'local').map((r) => r.v),
      exclusions: [],
      folders: [profile]
    })
    const sql = db.sql
    for (const e of corpus.entities)
      sql
        .prepare('INSERT INTO catalog_entities(id,kind,title,artist,identity) VALUES(?,?,?,?,?)')
        .run(e.id, e.kind, e.title, e.artist, e.identity)
    for (const { s, v, key } of rows) {
      sql
        .prepare(
          "INSERT INTO catalog_sources(id,source_key,provider,track_id,recording_id,release_id,album_key,payload,availability) VALUES(?,?,?,?,?,'cassette',?,?,?)"
        )
        .run(
          s.id,
          key,
          s.provider,
          s.track,
          s.entity,
          s.provider + ':cassette',
          JSON.stringify(v),
          s.availability
        )
      sql.prepare("INSERT INTO catalog_memberships(owner,source_id) VALUES('library',?)").run(s.id)
    }
    sql.exec('DELETE FROM catalog_pending')
    db.genresTree({})
    while (db.genresAdvance(200, ';/').pending) {
      // Process the next original catalog batch before the first browse request.
    }
    const good = rows.find((r) => r.s.id === 'source-good'),
      old = rows.find((r) => r.s.id === 'source-old')
    const version = {
      id: 'cut',
      label: '明确等价版本',
      sources: [good.key, old.key],
      preferredSource: old.key
    }
    const playback = new CoreUnifiedPlaybackService({
      database: { catalogPlaybackSources: (q) => Promise.resolve(db.catalogPlaybackSources(q)) },
      versions: {
        getRevision: () => 1,
        snapshot: () => ({ tracks: { versions: [version], families: [] } })
      },
      assertScope: (req, ids) => Promise.resolve(db.genresContainsSources(req.scope, ids)),
      restore: async (t) => {
        if (t.source === 'local' && !fs.existsSync(t.filePath))
          throw Object.assign(Error('文件不可用'), { code: 'SOURCE_MISSING' })
        return t
      },
      playback: {
        fromUnifiedTrack: async (work, signal, verify) => {
          const controller = new AbortController()
          const p = await work(signal ?? controller.signal, async (track) => ({
            track,
            confirm: () => {}
          }))
          if (p.prepared) {
            await verify?.()
            p.prepared.confirm?.()
          }
          return p.result
        }
      }
    })
    const calls = []
    ipcMain.handle('genres', async (_, op, q) => {
      let value
      switch (op) {
        case 'genres.browse':
          value = db.genresBrowse(q)
          break
        case 'genres.tree':
          value = db.genresTree(q)
          break
        case 'genres.members':
          value = db.genresMembers(q)
          break
        case 'genres.evidence':
          value = db.genresEvidence(q)
          break
        case 'genres.facets':
          value = db.genresFacets(q)
          break
        case 'genres.override':
          value = db.genresOverride(q)
          break
        case 'catalog.play': {
          const page = db.catalogPlaybackSources({
            sourceId: q.sourceId,
            revision: q.revision,
            limit: 1
          })
          assert(page.items.some((r) => r.inLibrary && r.sourceId === q.sourceId))
          value = true
          break
        }
        case 'catalog.playUnified':
          value = await playback.play(q)
          break
        default:
          throw Error(op)
      }
      calls.push({ op, args: q, ...(op.startsWith('catalog.play') ? { value } : {}) })
      return value
    })
    const win = new BrowserWindow({
      width: 1264,
      height: 727,
      show: false,
      frame: false,
      focusable: false,
      skipTaskbar: true,
      useContentSize: true,
      webPreferences: {
        offscreen: true,
        nodeIntegration: true,
        contextIsolation: false,
        sandbox: false,
        backgroundThrottling: false
      }
    })
    win.webContents.setAudioMuted(true)
    await win.loadFile(path.join(__dirname, 'index.html'))
    const js = async (s) => {
        try {
          return await win.webContents.executeJavaScript(s)
        } catch (e) {
          const d = await win.webContents.executeJavaScript(
            "JSON.stringify({buttons:[...document.querySelectorAll('button')].map(b=>b.innerText).slice(-28),error:genreView?.state?.value?.error,play:genreView?.state?.value?.playError})"
          )
          throw Error(s + ' · ' + d + ' · ' + e)
        }
      },
      pause = () => new Promise((r) => setTimeout(r, 80))
    await js('document.fonts.ready')
    const settle = async () => {
      for (let i = 0; i < 100; i++) {
        await pause()
        if (await js('!genreView.busy.value&&!genreView.state.value.playingId')) return
      }
      throw Error('renderer busy')
    }
    const find = async (label, i = 0) => {
      await js(
        `(()=>{const b=[...document.querySelectorAll('button')].filter(b=>b.textContent.trim()===${JSON.stringify(label)})[${i}];if(!b||b.disabled)throw Error('disabled/missing '+${JSON.stringify(label)});b.click()})()`
      )
      await settle()
    }
    const edit = async (sel, v) => {
      await js(
        `(()=>{const n=document.querySelector(${JSON.stringify(sel)});n.value=${JSON.stringify(v)};n.dispatchEvent(new Event('input',{bubbles:true}))})()`
      )
      await pause()
    }
    const select = async (sel, v) => {
      await js(
        `(()=>{const n=document.querySelector(${JSON.stringify(sel)});n.value=${JSON.stringify(v)};n.dispatchEvent(new Event('change',{bubbles:true}))})()`
      )
      await settle()
    }
    const snap = async (n, sel) => {
      if (sel)
        await js(`document.querySelector(${JSON.stringify(sel)}).scrollIntoView({block:'center'})`)
      else await js('window.scrollTo(0,0)')
      await pause()
      assert(!win.isVisible() && !win.isFocused())
      fs.writeFileSync(
        path.join(__dirname, 'electron-' + n + '.png'),
        (await win.webContents.capturePage()).toPNG()
      )
      fs.writeFileSync(
        path.join(__dirname, 'source-' + n + '.json'),
        JSON.stringify(await js('JSON.parse(JSON.stringify(genreView.state.value))'), null, 2)
      )
    }
    const member = async (id) =>
      await js(
        `genreView.state.value.members.items.findIndex(m=>m.sourceId===${JSON.stringify(id)})`
      )
    await settle()
    assert.equal(await js('genreView.state.value.page.total'), 24)
    await snap('browse')
    await find('下一页音乐')
    await find('上一页音乐')
    await edit('.result-search input', 'Night Drive')
    await find('查找音乐')
    assert.equal(await js('genreView.state.value.page.total'), 2)
    await snap('namesakes', '.result-search')
    await select('.dimension-controls select', 'language')
    await snap('unknown', '.dimension-controls')
    await select('.dimension-controls select', 'format')
    await js(
      "[...document.querySelectorAll('.facet-values label')].find(l=>l.innerText.includes('WAV')).querySelector('input').click()"
    )
    await settle()
    await find('应用所选条件')
    assert.equal(await js('genreView.state.value.page.total'), 1)
    await snap('facet', '.filter-chips')
    await js("document.querySelector('.filter-chips button').click()")
    await settle()
    await select('.dimension-controls select', '')
    await js(
      "document.querySelectorAll('.entity-list .entity-name')[genreView.state.value.page.items.findIndex(i=>i.id==='night')].click()"
    )
    await settle()
    await find('下一页来源')
    await snap('members', '.member-section .pagination')
    await find('歌曲分类出处', await member('source-ncm'))
    await snap('evidence', '.evidence-section')
    await js(
      "[...document.querySelectorAll('.evidence-section button')].find(b=>b.innerText.includes('空')).click()"
    )
    await settle()
    await snap('empty', '.evidence-section')
    if ((await member('source-ncm')) < 0) await find('下一页来源')
    await find('歌曲分类出处', await member('source-ncm'))
    await find('恢复自动分类')
    assert.equal(await js('genreView.state.value.evidence.selection.override'), null)
    if ((await member('source-qq')) < 0) await find('下一页来源')
    await find('专辑分类出处', await member('source-qq'))
    await snap('collection', '.evidence-section')
    await find('播放此来源', await member('source-good'))
    await snap('direct', '.member-section .pagination')
    await find('按偏好选源播放', await member('source-old'))
    await snap('playback', '.member-section [role=status]')
    assert.equal(await js('genreView.state.value.unifiedResult.sourceId'), 'source-good')
    await snap('return', '.member-section .pagination')
    const rev = db.genresTree({ limit: 1 }).revision
    db.genresEdit({ action: 'create', revision: rev, name: '新的流派', nameEn: 'Another Genre' })
    await js('window.genreObserve({genresRevision:' + (rev + 1) + '})')
    await settle()
    await snap('stale')
    fs.writeFileSync(path.join(__dirname, 'source-calls.json'), JSON.stringify(calls, null, 2))
    db.close()
    win.destroy()
    app.quit()
  })
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
