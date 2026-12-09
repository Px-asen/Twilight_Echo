'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { app, BrowserWindow } = require('electron')
const { ProviderDownloadManager } = require('./core.cjs'),
  root = __dirname,
  raw = fs.readFileSync(path.join(root, 'package/sample.flac')),
  lyrics = require('./lyrics.json')
const audio = path.join(root, 'audio')
fs.mkdirSync(audio)
app.setPath('userData', path.join(root, 'profile'))
app.disableHardwareAcceleration()
const pause = (ms) => new Promise((r) => setTimeout(r, ms))
app
  .whenReady()
  .then(async () => {
    const w = new BrowserWindow({
      show: false,
      focusable: false,
      skipTaskbar: true,
      width: 1280,
      height: 900,
      frame: false,
      webPreferences: { offscreen: true, backgroundThrottling: false }
    })
    w.webContents.setAudioMuted(true)
    w.webContents.session.webRequest.onBeforeRequest(
      { urls: ['http://*/*', 'https://*/*'] },
      (_, respond) => respond({ cancel: true })
    )
    const js = (v) => w.webContents.executeJavaScript(v)
    const shot = async (name) => {
      await pause(250)
      assert(!w.isVisible() && !w.isFocused())
      fs.writeFileSync(
        path.join(root, name + '.png'),
        (await w.webContents.capturePage(undefined, { stayHidden: true })).toPNG()
      )
    }
    await w.loadFile(path.join(root, 'index.html'))
    await js('document.fonts.ready')
    await js("window.prepareSettingsEvidence('dark','storage','solid')")
    await js("document.getElementById('setting-download-naming').scrollIntoView({block:'center'})")
    await js(`window.setTestDownloadFolder(${JSON.stringify(audio)})`)
    let pref = await js('lyricSettings().downloadPreferences'),
      calls = 0
    const manager = new ProviderDownloadManager({
      getPreferences: () => pref,
      fetchCover: async (handle) => {
        assert.equal(handle, 'twilight-media://image/test-jacket')
        return { bytes: fs.readFileSync(path.join(root, 'package/cover.png')), mime: 'image/png' }
      },
      authorizedRoots: async () => ({ libraryRoots: [], downloadRoot: audio }),
      grant: async (p) => p,
      onChanged: () => undefined,
      pluginManager: {
        callProvider: async (_p, op, args) => {
          if (op === 'createDownload')
            return {
              jobId: args[0].track.id,
              status: 'ready',
              requestedQuality: 'lossless',
              actualQuality: 'hi-res',
              progress: 0
            }
          if (op === 'getDownloadFile')
            return {
              url: 'http://127.0.0.1/fixture.flac',
              fileName: '来自音源.flac',
              fileSize: raw.length
            }
          if (op === 'getLyrics') {
            calls++
            return lyrics
          }
          throw Error(op)
        }
      },
      fetch: async () =>
        new Response(raw, { status: 200, headers: { 'content-length': String(raw.length) } })
    })
    const run = async (id) => {
      const t = await manager.create({
        providerId: 'outputfixture',
        track: {
          id,
          title: '夜曲',
          artist: '海边',
          album: '月光',
          cover: 'twilight-media://image/test-jacket'
        },
        quality: 'lossless'
      })
      for (let i = 0; i < 300; i++) {
        const s = manager.get(t.id)
        if (s.status === 'completed') return s
        if (s.status === 'failed') throw Error(s.error)
        await pause(40)
      }
      throw Error('download timed out')
    }
    assert.deepEqual(pref, { naming: 'provider', embedMetadata: false, saveLyrics: false })
    await shot('default')
    const plain = await run('plain')
    assert.equal(path.basename(plain.targetPath), '来自音源.flac')
    assert.deepEqual(fs.readFileSync(plain.targetPath), raw)
    assert.equal(calls, 0)
    await js(
      "(()=>{const s=document.querySelector('#setting-download-naming select');s.value='title-artist';s.dispatchEvent(new Event('change',{bubbles:true}));})()"
    )
    await pause(100)
    await js("document.querySelector('#setting-download-metadata button').click()")
    await pause(100)
    await js("document.querySelector('#setting-download-lyrics button').click()")
    await pause(100)
    pref = await js('lyricSettings().downloadPreferences')
    assert.deepEqual(pref, { naming: 'title-artist', embedMetadata: true, saveLyrics: true })
    await shot('configured')
    // The native capture is 1280 physical pixels on this 150%-DPI desktop.
    // Also capture the original component at its corresponding logical width.
    w.setContentSize(853, 692)
    await js("document.getElementById('setting-download-naming').scrollIntoView({block:'center'})")
    await shot('configured-compact')
    const rich = await run('rich')
    assert.equal(path.basename(rich.targetPath), '夜曲 - 海边.flac')
    for (const [s, t] of [
      ['lrc', lyrics.lyrics],
      ['translated.lrc', lyrics.translatedLyrics],
      ['yrc', lyrics.wordLyrics]
    ])
      assert.equal(fs.readFileSync(path.join(audio, '夜曲 - 海边.' + s), 'utf8'), t)
    fs.writeFileSync(path.join(audio, '夜曲 - 海边 (1).lrc'), '自己的歌词')
    const collision = await run('collision')
    assert.match(collision.warning, /已有文件已保留/)
    assert.equal(fs.readFileSync(path.join(audio, '夜曲 - 海边 (1).lrc'), 'utf8'), '自己的歌词')
    fs.writeFileSync(
      path.join(root, 'receipt.json'),
      JSON.stringify({ default: plain, configured: rich, collision, pref, calls }, null, 2)
    )
    await manager.shutdown()
    w.destroy()
    app.quit()
  })
  .catch((e) => {
    console.error(e)
    app.exit(1)
  })
