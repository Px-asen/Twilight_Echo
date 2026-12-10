// One offline provider installed through each normal discovery directory. No app hooks:
// search, retry, arbitration and cancellation all run in the actual player.
const fs = require('node:fs'),
  path = require('node:path'),
  assert = require('node:assert/strict'),
  { execFileSync } = require('node:child_process')
const { evaluate } = require('./theme-visual-regression.cjs')
const fixtureId = 'com.example.lyric-parity',
  pluginSource = `
const tries = Object.create(null)
export async function activate(ctx){
 await ctx.twilight.providers.register({id:'lyricfixture',name:'Lyric Fixture',capabilities:['lyrics','search'],
   async searchSongs(query,limit,offset){
     const title=['Night Bloom','Night Rain','Night Crossing','Night Ferry','Night Radio','Night Letter'].find(t=>query.includes(t))
     if(!title)return {items:[],total:0}
     const artist=query.slice(query.indexOf(title)+title.length).trim()
     return {items:[
       {id:'lyricfixture:wrong',title,artist:'Different artist',duration:360,source:'lyricfixture'},
       {id:'lyricfixture:'+title,title,artist,duration:40,source:'lyricfixture'}],total:2}
   },
   async getLyrics(track){
     if(track.id==='lyricfixture:wrong')return {lyrics:'[00:00]Wrong recording'}
     const n=tries[track.title]=(tries[track.title]||0)+1
     if(track.title==='Night Bloom'){
       if(n<=2)throw Error('disposable source busy')
       return {lyrics:'[00:00.00]Providing the wrong plain layer',wordLyrics:'[0,4000](0,1500,0)Night (1500,2500,0)returns\\n[5000,2000](5000,750,0)Soft (5750,1250,0)rain',translatedLyrics:'[00:00.00]夜色归来'}
     }
     if(track.title==='Night Rain')return {lyrics:'[00:00.00]Remote version of the rain',translatedLyrics:'[00:00.00]Not the local translation'}
     if(track.title==='Night Crossing') {throw Error('disposable source offline')}
     if(track.title==='Night Ferry'){await new Promise(resolve=>setTimeout(resolve,1400));return {lyrics:'[00:00.00]A late result for Night Ferry'}}
     return {lyrics:null,translatedLyrics:null}
   }
 })
}
`
function prepare(referenceProfile, nativeProfile, root) {
  const state = (enabled, source) => ({
    enabled,
    source,
    installedAt: '2026-11-21T00:00:00Z',
    updatedAt: '2026-11-21T00:00:00Z',
    activeVersion: '1.0.0'
  })
  const states = {}
  for (const dir of fs
    .readdirSync(path.join(root, 'resources/plugins'), { withFileTypes: true })
    .filter((e) => e.isDirectory())) {
    const manifest = path.join(root, 'resources/plugins', dir.name, 'plugin.json')
    if (fs.existsSync(manifest))
      states[JSON.parse(fs.readFileSync(manifest, 'utf8')).id] = state(false, 'bundled')
  }
  states[fixtureId] = state(true, 'directory')
  for (const [profile, isNative] of [
    [referenceProfile, false],
    [path.join(nativeProfile, 'data'), true]
  ]) {
    const dir = path.join(profile, 'plugins', fixtureId, ...(isNative ? [] : ['1.0.0']))
    fs.mkdirSync(dir, { recursive: true })
    fs.writeFileSync(
      path.join(dir, 'plugin.json'),
      JSON.stringify({
        id: fixtureId,
        name: 'Lyric Source Fixture',
        version: '1.0.0',
        description: 'Isolated playback verification',
        author: 'Twilight QA',
        license: 'MIT',
        type: ['provider'],
        main: 'index.mjs',
        engines: { twilightEcho: '>=0.20.0' },
        apiVersion: 4,
        permissions: ['network']
      })
    )
    fs.writeFileSync(path.join(dir, 'index.mjs'), pluginSource)
    const dest = isNative
      ? path.join(profile, 'plugin-data', 'plugin-states.json')
      : path.join(profile, 'plugin-state.json')
    fs.mkdirSync(path.dirname(dest), { recursive: true })
    fs.writeFileSync(dest, JSON.stringify(isNative ? { version: 1, plugins: states } : states))
  }
}
async function check({
  cdp,
  referenceWindow: sw,
  candidateWindow: nw,
  nativeProfile,
  readCandidateState: state,
  env,
  capture,
  captureOne,
  until,
  output
}) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)),
    ref = (s) => evaluate(cdp, s)
  const record = (n, v) =>
      fs.writeFileSync(path.join(output, n + '.json'), JSON.stringify(v, null, 2)),
    engine = () => {
      try {
        return JSON.parse(
          fs.readFileSync(path.join(nativeProfile, 'audit-state.session.json'), 'utf8')
        )
      } catch {
        return {}
      }
    }
  const call = (...args) =>
    execFileSync(capture, args.map(String), {
      env,
      windowsHide: true,
      timeout: 12000,
      encoding: 'utf8'
    })
  const el = (id) => state()?.elements?.[id]?.find((b) => b[2] > 0 && b[3] > 0)
  const hit = async (id) => {
    const b = await until(() => el(id), id, 6000),
      z = nw.dpi / 96
    call(
      '--client-click',
      nw.hwnd,
      nw.pid,
      Math.round((b[0] + b[2] / 2) * z),
      Math.round((b[1] + b[3] / 2) * z)
    )
  }
  const click = async (sel) => {
    await until(() => ref('!!document.querySelector(' + JSON.stringify(sel) + ')'), sel, 6000)
    await ref('document.querySelector(' + JSON.stringify(sel) + ').click()')
  }
  const source = () =>
    ref(
      "(()=>{const q=s=>document.querySelector('.playing-music '+s);return {title:q('.track-title')?.textContent.trim(),status:q('.lyrics-pending')?.textContent.trim(),single:!!q('.layout--single'),words:q('.lyric-row')?.innerText.trim(),count:document.querySelectorAll('.playing-music .lyric-row').length}})()"
    )
  const log = []
  let timer,
    reading = false
  async function sample() {
    if (reading) return
    reading = true
    try {
      const s = await source(),
        n = state()?.playingStage
      const curr = {
        source: s,
        native: n
          ? {
              title: n.title,
              read: n.read,
              source: n.source,
              attempt: n.attempt,
              generation: n.generation,
              desktop: n.desktopRead,
              word: n.firstLines?.[0]?.text
            }
          : null
      }
      let key = JSON.stringify(curr)
      if (!log.length || log.at(-1).key !== key) {
        log.push({ ms: Date.now(), key, ...curr })
        record(
          'timeline',
          log.map(({ key: _key, ...e }) => e)
        )
      }
    } finally {
      reading = false
    }
  }
  try {
    await ref("document.querySelector('dialog.metadata-setup[open] button')?.click()")
    if (el('consent-decline')) await hit('consent-decline')

    await click('.hero-actions .transport-play')
    await hit('home-hero-play')
    await click('.app-shell-player [title=打开播放页面]')
    await hit('pb-cover')
    timer = setInterval(() => sample().catch(() => {}), 80)
    const waitPair = async (title, fn, label) =>
      until(
        async () => {
          const s = await source(),
            n = state()?.playingStage
          return s.title === title && n?.title === title && fn(s, n) && { s, n }
        },
        label,
        15000
      )
    const first = await waitPair(
      'Night Bloom',
      (s, n) =>
        s.words?.includes('Night') &&
        s.words.includes('returns') &&
        n.firstLines?.[0]?.text?.includes('returns'),
      'word-timed provider recovery'
    )
    assert.equal(first.n.source, 'provider')
    assert.equal(first.n.attempt, 2)
    assert.equal(first.n.firstLines[0].translation, '夜色归来')
    record('provider-recovery', first)
    // Freeze the same word in both transports; screenshots taken serially during play can straddle its end.
    await click('.app-shell-player [aria-label=暂停]')
    await hit('pb-play-pause')
    await until(() => engine().transport === 'Paused', 'paused provider comparison', 6000)
    await ref(
      "[...document.querySelectorAll('.playing-music .lyric-row')].find(r=>r.textContent.includes('Soft')).click()"
    )
    await hit('pm-lrc-row-1')
    await until(
      async () =>
        Math.abs(engine().position - 5) < 0.05 &&
        (await ref(
          "document.querySelector('.playing-music .playback-time')?.textContent.trim().startsWith('0:05')"
        )),
      'matched paused lyric clocks',
      7500
    )
    record('recovery-clock', {
      native: engine().position,
      source: await ref(
        "document.querySelector('.playing-music .playback-time').textContent.trim()"
      )
    })
    if (process.env.TWILIGHT_GPUI_LYRIC_SOURCE_INPUT_ONLY !== '1') {
      await sleep(240)
      captureOne(sw, 'electron-provider-recovery')
      captureOne(nw, 'gpui-provider-recovery')
    }
    await click('.app-shell-player .btn-play[aria-label=播放]')
    await hit('pb-play-pause')
    const next = async () => {
      await click('.app-shell-player [aria-label=下一首]')
      await hit('pb-next')
    }
    await next()
    const local = await waitPair(
      'Night Rain',
      (s, n) => s.words?.includes('纸窗的影子') && n.firstLines?.[0]?.text === '纸窗的影子',
      'local wins'
    )
    assert.equal(local.n.source, 'local')
    record('local-precedence', local)
    await next()
    const failed = await waitPair(
      'Night Crossing',
      (s, n) =>
        s.status === '歌词加载失败' && n.read.startsWith('Failed') && n.desktopRead === 'error',
      'source failure projected'
    )
    record('failed', failed)
    const exhausted = await waitPair(
      'Night Crossing',
      (s, n) => s.status === '歌词加载失败' && n.read.startsWith('Failed') && n.attempt === 3,
      'bounded provider retry exhaustion'
    )
    record('attempt-limit', exhausted)
    if (process.env.TWILIGHT_GPUI_LYRIC_SOURCE_INPUT_ONLY !== '1') {
      captureOne(sw, 'electron-provider-error')
      captureOne(nw, 'gpui-provider-error')
    }
    // Leave during the new source read. Neither its late result nor a previous retry can replace the current song.
    await next()
    await until(
      () =>
        state()?.playingStage?.title === 'Night Ferry' && state()?.playingStage?.read === 'Loading',
      'pending native read',
      4500
    )
    await next()
    const empty = await waitPair(
      'Night Radio',
      (s, n) => s.single && n.read === 'Ready' && n.lineCount === 0 && n.desktopRead === 'empty',
      'empty after cancelled read'
    )
    await sleep(2300)
    const after = state().playingStage
    assert.equal(after.title, 'Night Radio')
    assert.equal(after.lineCount, 0)
    assert.equal(after.generation, empty.n.generation)
    assert.equal(after.attempt, 0)
    if (process.env.TWILIGHT_GPUI_LYRIC_SOURCE_INPUT_ONLY !== '1') {
      captureOne(sw, 'electron-provider-empty')
      captureOne(nw, 'gpui-provider-empty')
    }
    await sample()
    record('cancelled', { after, engine: engine().track?.title })
    assert(
      log.some((e) => e.native?.title === 'Night Bloom' && e.native.read.startsWith('Failed')),
      'native real failure observed before retry'
    )
    if (process.env.TWILIGHT_GPUI_VERIFY_LYRIC_DECK === '1')
      await require('./gpui-lyric-deck-parity.cjs')({
        ref,
        click,
        hit,
        el,
        call,
        sw,
        nw,
        state,
        record,
        until,
        captureOne,
        sleep,
        nativeProfile,
        output
      })
  } finally {
    clearInterval(timer)
  }
}
module.exports = { prepare, check }
