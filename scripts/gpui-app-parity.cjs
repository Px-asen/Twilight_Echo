'use strict'

const { spawn, spawnSync, execFileSync } = require('node:child_process')
const {
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
  openSync,
  closeSync
} = require('node:fs')
const { resolve, join, delimiter } = require('node:path')
const { once } = require('node:events')
const { CdpClient, evaluate } = require('./theme-visual-regression.cjs')
const { compareFiles, comparePixels } = require('./gpui-pixel-diff.cjs')
const { PNG } = require('pngjs')
const sleep = (ms) => new Promise((done) => setTimeout(done, ms))

async function main(output) {
  const root = resolve(__dirname, '..')
  const referenceRoot = resolve(process.env.TWILIGHT_REFERENCE_ROOT || 'D:/Project/Twilight_Echo')
  output = resolve(output || join(root, '.cache/parity', `application-${Date.now()}`))
  if (existsSync(output)) throw new Error(`Evidence directory already exists: ${output}`)
  mkdirSync(output, { recursive: true })
  const referenceProfile = join(output, 'electron-profile')
  const nativeProfile = join(output, 'gpui-profile')
  const fixedDate = '2026-11-20T01:00:00+08:00'
  mkdirSync(referenceProfile)
  mkdirSync(join(nativeProfile, 'data'), { recursive: true })
  const onboarding=process.env.TWILIGHT_GPUI_PARITY_SCENES==='onboarding'
  const miniTrack = process.env.TWILIGHT_GPUI_PARITY_SCENES === 'mini-track'
  const barRuntime=process.env.TWILIGHT_GPUI_PARITY_SCENES==='player-bar-runtime'
  const playingStage=process.env.TWILIGHT_GPUI_PARITY_SCENES==='playing-stage'
  const visualizer=playingStage && ['reference','paired'].includes(process.env.TWILIGHT_GPUI_VERIFY_VISUALIZER)
  const shelfScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='playlist-shelf'
  const sectionsScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='ncm-sections'
  const editsScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='ncm-playlists'
  const cloudScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='provider-cloud'
  const accountScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='provider-accounts'
  const discovery=playingStage && process.env.TWILIGHT_GPUI_VERIFY_DISCOVERY==='1'
  const streaming=playingStage && process.env.TWILIGHT_GPUI_VERIFY_STREAMING==='1'
  const movie=playingStage && process.env.TWILIGHT_GPUI_VERIFY_MV==='1'
  const singing=playingStage && process.env.TWILIGHT_GPUI_VERIFY_SINGING==='1'
  const lyricSources=playingStage && process.env.TWILIGHT_GPUI_VERIFY_LYRIC_SOURCES==='1'
  if(lyricSources||singing) require('./gpui-lyric-source-parity.cjs').prepare(referenceProfile,nativeProfile,root)
  const dspScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='hifi-dsp'
  const outputScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='hifi-output'
  const signalScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='hifi-signal'
  const manualScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='manual-members'
  const importScene=process.env.TWILIGHT_GPUI_PARITY_SCENES==='external-import'
  const artistProfile=process.env.TWILIGHT_GPUI_PARITY_SCENES==='artist-profile'
  const hifiTools = manualScene || dspScene || outputScene || signalScene || importScene || artistProfile || playingStage || barRuntime || miniTrack || process.env.TWILIGHT_GPUI_PARITY_SCENES === 'hifi-tools'
  const settings = {
    onboardingCompleted: !onboarding,
    ...((movie||streaming||discovery||accountScene||cloudScene||shelfScene||sectionsScene||editsScene)?{nowPlayingBackground:'solid',musicIdentification:{setup:'declined'}}:{}),
    ...(visualizer?{nowPlayingBackground:'solid',autoAnalyzeBpm:process.env.TWILIGHT_GPUI_VIS_LIVE!=='1',musicIdentification:{setup:'declined',newImports:false,history:false}}:{}),
    ...(singing?{motionPreference:process.env.TWILIGHT_GPUI_WORD_MOTION||'full',nowPlayingBackground:'solid',...(process.env.TWILIGHT_GPUI_WORD_KARAOKE==='0'?{lyricsAppearance:{schemaVersion:6,karaokeEnabled:false}}:{})}:{}),
    ...(playingStage && ['solid','blur'].includes(process.env.TWILIGHT_GPUI_STAGE_BACKDROP)?{nowPlayingBackground:process.env.TWILIGHT_GPUI_STAGE_BACKDROP}:{}),
    ...(barRuntime?{playerBar:{mode:'standard',modeSource:'user',playingPageMode:'compact',visibility:'visible',playingPageVisibility:'autoHide',compactVisualizerEnabled:true,revealThresholdPx:120,hideDelayMs:500}}:{}),
    ...(hifiTools && process.env.TWILIGHT_GPUI_HIFI_DSP === '1' ? {audioProcessing: {dspEnabled:true,directMode:false}} : {}),
    language: 'zh-CN',
    ...((onboarding&&process.env.TWILIGHT_GPUI_ONBOARDING_BRANCH==='1')||process.env.TWILIGHT_GPUI_PARITY_SCENES === 'player-bar-settings'||process.env.TWILIGHT_GPUI_PARITY_SCENES === 'album-actions' ? { closeWindowBehavior: 'quit' } : {}),
    theme: 'dark',
    homePageMode: 'local',
    startupHomePage: 'local',
    // Playback checks use the application's normal configured-library grant,
    // scoped to the audio files generated for this one disposable session.
    libraryFolders: hifiTools || process.env.TWILIGHT_GPUI_IDENTITY_REFERENCE_ONLY !== '1' && process.env.TWILIGHT_GPUI_VERIFY_IDENTITY !== '1' && process.env.TWILIGHT_GPUI_VERIFY_INTRO_GROUPS !== '1' && process.env.TWILIGHT_GPUI_PARITY_SCENES === 'album-actions' &&
      (process.env.TWILIGHT_GPUI_RELEASE_BROWSE_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_BROWSE === '1' || process.env.TWILIGHT_GPUI_VERIFY_VERSIONS === '1' || process.env.TWILIGHT_GPUI_VERSIONS_REFERENCE_ONLY === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_PREFERENCE === '1' || process.env.TWILIGHT_GPUI_VERIFY_RELEASE_TAGS === '1') ? [join(output, 'fixture-music')] : [],
    watchLibrary: false,
    windowTransparency: false,
    launchAtLogin: false,
    smtcEnabled: false,
    remoteControlEnabled: false
  }
  writeFileSync(join(referenceProfile, 'settings.json'), JSON.stringify(settings))
  writeFileSync(join(nativeProfile, 'data/settings.json'), JSON.stringify(settings))
  const albumActions = process.env.TWILIGHT_GPUI_PARITY_SCENES === 'album-actions'
  const searchScene = albumActions || process.env.TWILIGHT_GPUI_PARITY_SCENES === 'search'
  const searchFixture = hifiTools || albumActions || (searchScene && process.env.TWILIGHT_GPUI_SEARCH_FIXTURE === '1')
  if (searchFixture) {
    execFileSync(process.execPath, [
      '--experimental-transform-types',
      '--import',
      './scripts/register-renderer-aliases.mjs',
      join(root, 'scripts/gpui-search-visual-fixture.cjs'),
      referenceRoot,
      output
    ], { cwd: referenceRoot, windowsHide: true })
  }
  if(artistProfile)execFileSync(process.execPath,['--experimental-transform-types','--import','./scripts/register-renderer-aliases.mjs',join(root,'scripts/gpui-artist-profile-fixture.cjs'),referenceRoot,output],{cwd:referenceRoot,windowsHide:true})
  if(visualizer)require('./gpui-visualizer-parity.cjs').prepare(output)
  if(singing)require('./gpui-singing-parity.cjs').prepare(output)
  const capture = join(root, 'target/debug/examples/capture_client.exe')
  const native = resolve(
    process.env.TWILIGHT_GPUI_EXECUTABLE || join(root, 'target/release/twilight-echo-gpui.exe')
  )
  const electron = join(referenceRoot, 'node_modules/electron/dist/electron.exe')
  const env = {
    ...process.env,
    PATH: [join(root, 'target/debug'), process.env.PATH].join(delimiter)
  }
  if (searchScene || hifiTools) env.TWILIGHT_CAPTURE_KEEP_POINTER = '1'
  const cloud=(cloudScene||sectionsScene||editsScene)?await (sectionsScene?require('./gpui-ncm-sections-parity.cjs'):editsScene?require('./gpui-ncm-playlists-parity.cjs'):require('./gpui-cloud-parity.cjs')).prepare({root,referenceRoot,output,native,env,referenceProfile,nativeProfile}):null
  if(manualScene)await require('./gpui-manual-members-parity.cjs').prepare({root,output,referenceProfile,nativeProfile})
  if(importScene)await require('./gpui-external-import-parity.cjs').prepare({root,output,referenceProfile,nativeProfile})
  if(accountScene) require('./gpui-provider-accounts-parity.cjs').prepare({root,referenceProfile,nativeProfile})
  const closeMovie=(movie||streaming||discovery)?await require('./gpui-movie-parity.cjs').prepare({root,output,referenceProfile,nativeProfile,env,catalog:streaming||discovery,discovery}):null
  delete env.ELECTRON_RUN_AS_NODE
  delete env.ELECTRON_RENDERER_URL
  const children = []
  const childMeta = []
  let cdp
  let mainCdp
  const bounded = async (operation, label, timeout = 5000) => {
    let timer
    try {
      return await Promise.race([
        operation,
        new Promise((_, reject) => {
          timer = setTimeout(() => reject(new Error(`Timed out: ${label}`)), timeout)
        })
      ])
    } finally {
      clearTimeout(timer)
    }
  }
  const launch = (exe, args, name, cwd, extra) => {
    const log = openSync(join(output, `${name}.log`), 'w')
    const child = spawn(exe, args, {
      cwd,
      env: { ...env, ...extra },
      windowsHide: false,
      stdio: ['ignore', log, log]
    })
    closeSync(log)
    children.push(child)
    const meta = { name, pid: child.pid, child, exitCode: null, signalCode: null, exitedAt: null }
    childMeta.push(meta)
    child.once('exit', (code, signal) => {
      meta.exitCode = code
      meta.signalCode = signal
      meta.exitedAt = new Date().toISOString()
    })
    return child
  }
  const exitedChildrenSummary = () =>
    childMeta
      .filter((m) => m.child.exitCode !== null || m.child.signalCode !== null)
      .map(
        (m) =>
          `${m.name}(pid=${m.pid}, exitCode=${m.child.exitCode}, signalCode=${m.child.signalCode ?? 'none'})`
      )
  const logChildExits = (contextLabel) => {
    const exited = exitedChildrenSummary()
    if (exited.length) {
      console.error(`[gpui-app-parity] child exit detected at ${contextLabel}: ${exited.join('; ')}`)
    }
    return exited
  }
  const until = async (read, label, timeout = 45000) => {
    const deadline = Date.now() + timeout
    while (Date.now() < deadline) {
      const value = await bounded(Promise.resolve().then(read), label)
      if (value) return value
      await sleep(200)
    }
    const exited = logChildExits(`until(${label})`)
    throw new Error(
      exited.length ? `Timed out: ${label} [exited: ${exited.join('; ')}]` : `Timed out: ${label}`
    )
  }
  const findWindow = (child) =>
    until(() => {
      if (child.exitCode !== null)
        throw new Error(`Application PID ${child.pid} exited: ${child.exitCode}`)
      const windows = JSON.parse(
        execFileSync(capture, ['--list', String(child.pid)], {
          env,
          encoding: 'utf8',
          windowsHide: true
        })
      )
      writeFileSync(join(output, `windows-${child.pid}.json`), JSON.stringify(windows, null, 2))
      const main = windows.filter(
        (window) =>
          /^Twilight\s?Echo(?: GPUI)?$/i.test(window.title) &&
          window.width > 500 &&
          window.height > 400
      )
      if (main.length > 1) throw new Error(`Ambiguous application windows for PID ${child.pid}`)
      return main[0]
    }, 'application main window')
  // Match the original project's development launcher in elevated Windows sessions.
  const elevated =
    process.platform === 'win32' &&
    spawnSync('net', ['session'], { stdio: 'ignore', windowsHide: true }).status === 0
  const referenceArgs = [
    cloud?.referenceCwd||referenceRoot,
    '--inspect=127.0.0.1:0',
    '--remote-debugging-port=0',
    '--remote-debugging-address=127.0.0.1'
  ]
  if (elevated || process.env.DSH_SESSION_ID) referenceArgs.push('--no-sandbox')
  const referenceCommit = execFileSync('git', ['rev-parse', 'HEAD'], {
    cwd: referenceRoot,
    encoding: 'utf8'
  }).trim()
  if (referenceCommit !== '14834fe4e5ab2e80b83f3ca98cfc0d43e3bab864')
    throw new Error(`Unexpected reference commit: ${referenceCommit}`)
  try {
    const reference = launch(electron, referenceArgs, 'electron', cloud?.referenceCwd||referenceRoot, {
      TWILIGHT_DEV_USER_DATA_DIR: referenceProfile,
      TWILIGHT_LOG_DIRECTORY: join(output, 'reference-logs')
    })
    writeFileSync(
      join(output, 'launch.json'),
      JSON.stringify(
        {
          reference: {
            exe: electron,
            args: referenceArgs,
            pid: reference.pid,
            commit: referenceCommit
          }
        },
        null,
        2
      )
    )
    const portFile = join(referenceProfile, 'DevToolsActivePort')
    const mainInspectorUrl = await until(
      () =>
        readFileSync(join(output, 'electron.log'), 'utf8').match(
          /Debugger listening on (ws:\/\/127\.0\.0\.1:\d+\/[^\s]+)/
        )?.[1],
      'Electron main inspector'
    )
    mainCdp = new CdpClient(mainInspectorUrl)
    await bounded(mainCdp.connect(), 'Electron main connection')
    const port = await until(
      () => existsSync(portFile) && Number(readFileSync(portFile, 'utf8').split('\n')[0]),
      'Electron CDP'
    )
    const target = await until(async () => {
      const pages = await (
        await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(4000) })
      ).json()
      return pages.find(
        (page) => page.type === 'page' && page.url.includes('/out/renderer/index.html')
      )
    }, 'original renderer document')
    cdp = new CdpClient(target.webSocketDebuggerUrl)
    await bounded(cdp.connect(), 'CDP connection')
    await cdp.send('Page.enable')
    await until(
      async () => (await evaluate(cdp, 'document.body?.innerText || ""')).length > 50,
      'original rendered content'
    )
    if (!hifiTools) await cdp.send('Page.addScriptToEvaluateOnNewDocument', {
      runImmediately: true,
      source: `{
      const NativeDate=Date;globalThis.__twilightReferenceDate=NativeDate;const fixed=${JSON.stringify(fixedDate)};
      globalThis.Date=class extends NativeDate { constructor(...args){super(...(args.length?args:[fixed]))} static now(){return new NativeDate(fixed).getTime()} };
    }`
    })
    await cdp.send('Page.reload')
    await until(async () => {
      try {
        return await evaluate(
          cdp,
          `(globalThis.__twilightReferenceDate !== undefined || ${hifiTools}) && document.querySelector("${onboarding ? '.onboarding-wizard' : searchFixture ? '.local-home-layout' : '.empty-cta'}") !== null && document.readyState === "complete"`
        )
      } catch {
        return false
      }
    }, 'reloaded application home')
    await bounded(evaluate(cdp, 'document.fonts.ready.then(()=>true)'), 'application fonts')
    const referenceWindow = await findWindow(reference)
    await bounded(
      evaluate(
        mainCdp,
        `(()=>{const {BrowserWindow}=process.mainModule.require('electron');
      const w=BrowserWindow.getAllWindows().find(w=>w.getTitle()==='Twilight Echo');
      if(!w)throw new Error('Reference main window missing');w.webContents.setBackgroundThrottling(false);w.showInactive();return w.id})()`
      ),
      'show reference window'
    )
    const launchCandidate = (name) => launch(cloud?.native||native, [], name, root, {
      TWILIGHT_GPUI_PROFILE: nativeProfile,
      ...(searchFixture ? { TWILIGHT_GPUI_TEST_LEGACY_PROFILE: join(output, 'fixture-legacy') } : {}),
      ...(!hifiTools ? { TWILIGHT_GPUI_VISUAL_DATE: fixedDate } : {}),
      TWILIGHT_GPUI_VISUAL_FRAME_SECONDS: '0',
      TWILIGHT_GPUI_AUDIT_STATE: join(nativeProfile, 'audit-state.json')
    })
    const candidate = launchCandidate('gpui')
    const candidateWindow = await findWindow(candidate)
    let lastFrame = null
    const readCandidateState = () => {
      try {
        lastFrame = JSON.parse(readFileSync(join(nativeProfile, 'audit-state.json'), 'utf8'))
        return lastFrame
      } catch (error) {
        // Older native builds publish a frame in place; a partially written JSON is not a new state.
        return error instanceof SyntaxError ? lastFrame : null
      }
    }
    const candidateState = await until(() => {
      const state = readCandidateState()
      return state?.pid === candidate.pid && state.tool === null && (searchFixture ? state.libraryCount === (albumActions ? 405 : 6) : state.homeEmpty) && state
    }, 'native application home state')
    writeFileSync(join(output, 'native-home-state.json'), JSON.stringify(candidateState, null, 2))
    if (referenceWindow.dpi !== candidateWindow.dpi) throw new Error('Application DPI mismatch')
    const largePanel=visualizer && process.env.TWILIGHT_GPUI_VIS_LARGE==='1'
    const width = Math.round(((largePanel?1496:1200) * referenceWindow.dpi) / 96)
    const height = Math.round(((largePanel?884:800) * referenceWindow.dpi) / 96)
    const captureOne = (window, name, prepare = false) => {
      if (((streaming||discovery||accountScene||cloudScene||shelfScene||sectionsScene||editsScene||manualScene||dspScene||outputScene||signalScene||artistProfile||importScene) && process.env.TWILIGHT_GPUI_STREAM_INPUT_ONLY === '1') ||
          (movie && process.env.TWILIGHT_GPUI_MV_INPUT_ONLY === '1')) {
        if (prepare) execFileSync(capture, ['--prepare-only',window.hwnd,String(window.pid),String(width),String(height)],{env,windowsHide:true,timeout:10000})
        return
      }
      if(visualizer&&process.env.TWILIGHT_GPUI_VIS_INPUT_ONLY==='1')return
      if(singing&&process.env.TWILIGHT_GPUI_WORD_INPUT_ONLY==='1')return
      if(playingStage && (process.env.TWILIGHT_GPUI_LYRIC_EDITOR_INPUT_ONLY==='1'||(lyricSources&&process.env.TWILIGHT_GPUI_LYRIC_SOURCE_INPUT_ONLY==='1')))return;
      const args = [
        window.hwnd,
        String(window.pid),
        String(width),
        String(height),
        join(output, `${name}.png`)
      ]
      if (prepare) args.push('--prepare')
      try {
        return JSON.parse(
          execFileSync(capture, args, { env, encoding: 'utf8', windowsHide: true, timeout: 15000 })
        )
      } catch (err) {
        const exited = logChildExits(`captureOne(${name})`)
        if (exited.length) {
          err.message = `${err.message} [exited: ${exited.join('; ')}]`
        }
        throw err
      }
    }
    captureOne(referenceWindow, 'electron-initial', true)
    captureOne(candidateWindow, 'gpui-initial', true)
    if(process.env.TWILIGHT_GPUI_PARITY_SCENES==='player-bar-settings'){
      await require('./gpui-player-bar-settings-parity.cjs')({cdp,referenceProfile,referenceWindow,candidateWindow,nativeProfile,readCandidateState,capture,captureOne,until,output,env,restart:async()=>{
        execFileSync(capture,['--close',candidateWindow.hwnd,String(candidate.pid)],{env,windowsHide:true})
        await until(()=>candidate.exitCode===0,'clean shutdown with saved bar')
        const child=launchCandidate('gpui-restored'),next=await findWindow(child)
        await until(()=>readCandidateState()?.pid===child.pid,'restarted bar');return next
      }})
      return
    }
    if(process.env.TWILIGHT_GPUI_PARITY_SCENES==='player-bar-reference'){
      await require('./gpui-player-bar-reference.cjs')({cdp,referenceWindow,referenceProfile,captureOne,until,output})
      if(process.env.TWILIGHT_GPUI_VERIFY_BAR_APPEARANCE==='1')await require('./gpui-player-bar-appearance-parity.cjs')({capture,candidateWindow,readCandidateState,captureOne,nativeProfile,env,until,output})
      return
    }
    if(onboarding){
      await require('./gpui-onboarding-parity.cjs')({cdp,mainCdp,referenceWindow,referenceProfile,capture,candidateWindow,nativeProfile,readCandidateState,captureOne,until,output,env,restartNative:async()=>{
        execFileSync(capture,['--close',candidateWindow.hwnd,String(candidate.pid)],{env,windowsHide:true})
        await until(()=>candidate.exitCode===0,'normal shutdown after onboarding')
        const child=launchCandidate('gpui-reopen');const win=await findWindow(child)
        await until(()=>readCandidateState()?.pid===child.pid,'fresh window reading saved setup');Object.assign(candidateWindow,win)
        captureOne(candidateWindow,'gpui-onboarding-restarted',true)
      }})
      return
    }
    if (process.env.TWILIGHT_GPUI_METADATA_SETUP_PROBE) {
      await require('./gpui-metadata-setup-parity.cjs')({cdp,capture,captureOne,referenceWindow,referenceProfile,readCandidateState,candidateWindow,nativeProfile,env,until,output})
      return
    }
    if(accountScene||discovery||cloudScene||shelfScene||sectionsScene||editsScene){
      const inputs={root,output,cdp,capture,candidateWindow,referenceWindow,referenceProfile,nativeProfile,readCandidateState,env,captureOne,until}
      if(editsScene)inputs.restartNative=async()=>{
        execFileSync(capture,['--close',String(candidateWindow.hwnd),String(candidateWindow.pid)],{env,windowsHide:true})
        await until(()=>!children.some(child=>child.pid===candidateWindow.pid&&child.exitCode===null),'isolated NCM session closed',12000)
        const child=launchCandidate('gpui-ncm-restored'),win=await findWindow(child)
        Object.assign(candidateWindow,win)
        await until(()=>readCandidateState()?.pid===child.pid,'reopened NCM library')
        captureOne(candidateWindow,'gpui-ncm-restored',true)
      }
      if(shelfScene)await require('./gpui-playlist-shelf-parity.cjs').check(inputs)
      else if(sectionsScene)await require('./gpui-ncm-sections-parity.cjs').check(inputs)
      else if(editsScene)await require('./gpui-ncm-playlists-parity.cjs').check(inputs)
      else if(cloudScene)await require('./gpui-cloud-parity.cjs').check(inputs)
      else if(accountScene)await require('./gpui-provider-accounts-parity.cjs').check(inputs)
      else await require('./gpui-streaming-discovery-parity.cjs')(inputs)
      return
    }
    if(streaming){await require('./gpui-streaming-detail-parity.cjs')({root,output,cdp,capture,candidateWindow,referenceWindow,nativeProfile,readCandidateState,env,captureOne,until});return}
    if(movie){await require('./gpui-movie-parity.cjs').check({root,cdp,capture,candidateWindow,referenceWindow,nativeProfile,readCandidateState,env,captureOne,until,output});return}
    if(visualizer){
      await require('./gpui-visualizer-parity.cjs').check({cdp,capture,candidateWindow,referenceWindow,nativeProfile,readCandidateState,env,captureOne,until,output});return
    }
    if(singing){
      await require('./gpui-singing-parity.cjs').check({cdp,capture,candidateWindow,referenceWindow,nativeProfile,readCandidateState,env,captureOne,until,output});return
    }
    if(lyricSources){
      await require('./gpui-lyric-source-parity.cjs').check({cdp,referenceWindow,candidateWindow,nativeProfile,readCandidateState,env,capture,captureOne,until,output});return
    }
    if(playingStage){
      await require('./gpui-playing-stage-parity.cjs')({cdp,referenceProfile,referenceWindow,candidateWindow,nativeProfile,readCandidateState,env,capture,captureOne,until,output})
      return
    }
    if(barRuntime){
      await require('./gpui-player-bar-runtime-parity.cjs')({cdp,referenceWindow,candidateWindow,readCandidateState,nativeProfile,env,capture,captureOne,until,output})
      return
    }
    if (miniTrack) {
      await require('./gpui-mini-track-parity.cjs')({ cdp, mainCdp, capture, candidateWindow, referenceWindow, readCandidateState, nativeProfile, until, output, env })
      return
    }
    if(manualScene||dspScene||outputScene||signalScene||artistProfile||importScene){
      const run=manualScene?require('./gpui-manual-members-parity.cjs'):dspScene?require('./gpui-dsp-deck-parity.cjs'):outputScene?require('./gpui-output-deck-parity.cjs'):signalScene?require('./gpui-signal-path-parity.cjs'):artistProfile?require('./gpui-artist-profile-parity.cjs'):require('./gpui-external-import-parity.cjs')
      await (run.check||run)({root,output,cdp,capture,candidateWindow,referenceWindow,readCandidateState,captureOne,until,env})
      return
    }
    if (process.env.TWILIGHT_GPUI_PARITY_SCENES === 'hifi-tools') {
      await require('./gpui-hifi-tools-parity.cjs')({cdp,capture,candidateWindow,referenceWindow,readCandidateState,captureOne,until,output,env})
      return
    }
    if (searchScene) {
      await require('./gpui-search-parity.cjs')({
        cdp, capture, candidateWindow, referenceWindow, readCandidateState, captureOne, until, output, env,
        restartNative: async () => {
          execFileSync(capture,['--close',candidateWindow.hwnd,String(candidate.pid)],{env,windowsHide:true})
          await until(()=>candidate.exitCode===0, 'normal GPUI shutdown')
          const restarted=launchCandidate('gpui-restart')
          const win=await findWindow(restarted)
          await until(()=>readCandidateState()?.pid===restarted.pid && readCandidateState()?.libraryCount===405,'reopened isolated library')
          Object.assign(candidateWindow,win)
        }
      })
      return
    }
    if (process.env.TWILIGHT_GPUI_PARITY_SCENES === 'playlists') {
      await require('./gpui-playlist-parity.cjs')({cdp,capture,candidateWindow,referenceWindow,readCandidateState,captureOne,until,output,env})
      return
    }
    if (process.env.TWILIGHT_GPUI_PARITY_SCENES === 'palette') {
      await require('./gpui-palette-parity.cjs')({cdp,capture,candidateWindow,referenceWindow,readCandidateState,captureOne,until,output,env})
      return
    }
    await evaluate(
      cdp,
      'document.getAnimations().forEach(animation=>{animation.pause();animation.currentTime=0})'
    )
    await sleep(2000)
    const referenceCapture = captureOne(referenceWindow, 'electron')
    const candidateCapture = captureOne(candidateWindow, 'gpui')
    if (readCandidateState()?.tool !== null) throw new Error('Native home changed during capture')
    await sleep(200)
    captureOne(referenceWindow, 'electron-repeat')
    captureOne(candidateWindow, 'gpui-repeat')
    const stable = (name) =>
      comparePixels(
        PNG.sync.read(readFileSync(join(output, `${name}.png`))),
        PNG.sync.read(readFileSync(join(output, `${name}-repeat.png`)))
      ).passed
    const layout = await evaluate(
      cdp,
      `({title:document.title,url:location.href,width:innerWidth,height:innerHeight,
      scale:devicePixelRatio,text:document.body.innerText,
      buttons:Array.from(document.querySelectorAll('button')).map(e=>({text:e.innerText,title:e.title,aria:e.getAttribute('aria-label'),rect:e.getBoundingClientRect().toJSON()})),
      elements:Object.fromEntries(['body','.home','.home-inner','.masthead','.masthead-kicker','.masthead-title','.empty-stage','.empty-badge','.empty-title','.empty-cta','.empty-cta-content','.empty-chips','.empty-chips span','.player-bar','.play-btn','.track-title','.track-artist'].map(selector=>{const e=document.querySelector(selector);if(!e)return[selector,null];const s=getComputedStyle(e);return[selector,{rect:e.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['fontFamily','fontSize','fontWeight','lineHeight','letterSpacing','color','background','border','borderRadius','padding','margin','gap','boxShadow'].map(k=>[k,s[k]]))}]})),
      font:getComputedStyle(document.body).fontFamily})`
    )
    await cdp.send('DOM.enable')
    await cdp.send('CSS.enable')
    const document = await cdp.send('DOM.getDocument')
    layout.platformFonts = {}
    for (const selector of [
      '.masthead-kicker',
      '.masthead-title',
      '.empty-title',
      '.empty-cta-content'
    ]) {
      const { nodeId } = await cdp.send('DOM.querySelector', {
        nodeId: document.root.nodeId,
        selector
      })
      if (nodeId)
        layout.platformFonts[selector] = await cdp.send('CSS.getPlatformFontsForNode', { nodeId })
    }
    const result = compareFiles(
      join(output, 'electron.png'),
      join(output, 'gpui.png'),
      join(output, 'comparison')
    )
    const report = {
      status: 'observed-application-difference',
      strictAcceptance: false,
      reason:
        'Real application capture; full network, DPI and rendering acceptance matrix remains incomplete.',
      environment: {
        fixedDate,
        animationSeconds: 0,
        referenceBackgroundThrottling: false,
        navigationCapture: 'finite transitions completed before destination capture',
        electronStable: stable('electron'),
        gpuiStable: stable('gpui')
      },
      reference: {
        root: referenceRoot,
        commit: referenceCommit,
        exe: electron,
        args: referenceArgs,
        initialWindow: referenceWindow,
        window: { ...referenceWindow, ...referenceCapture, visible: true },
        capture: referenceCapture
      },
      candidate: {
        root,
        exe: native,
        initialWindow: candidateWindow,
        window: { ...candidateWindow, ...candidateCapture, visible: true },
        capture: candidateCapture
      },
      settings,
      layout,
      result
    }
    writeFileSync(join(output, 'application-report.json'), JSON.stringify(report, null, 2))
    // Exercise the real entry point on both applications, then retain that page.
    const cta = layout.elements['.empty-cta']?.rect
    if (!cta) throw new Error('Reference home changed during capture: import button missing')
    if (cta) {
      await evaluate(
        cdp,
        'globalThis.Date=globalThis.__twilightReferenceDate;delete globalThis.__twilightReferenceDate;document.getAnimations().forEach(animation=>animation.play())'
      )
      const click = [
        String(Math.round((cta.x + cta.width / 2) * layout.scale)),
        String(Math.round((cta.y + cta.height / 2) * layout.scale))
      ]
      captureOne(referenceWindow, 'electron-before-click')
      await evaluate(cdp, 'document.querySelector(".empty-cta").click()')
      await until(async () => {
        // Settle finite transitions for the destination-page screenshot.
        await evaluate(
          cdp,
          'document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())'
        )
        return await evaluate(
          cdp,
          'document.querySelector(".settings-preview-page") !== null && document.body.innerText.includes("本地媒体库")'
        )
      }, 'library settings after click')
      await until(
        async () =>
          await evaluate(
            cdp,
            `(()=>{
        let e=document.querySelector('.settings-preview-page');
        if(!e || e.getBoundingClientRect().height < 20) return false;
        while(e){const s=getComputedStyle(e);if(Number(s.opacity)<0.99 || s.visibility==='hidden')return false;e=e.parentElement}
        return true;
      })()`
          ),
        'visible library settings'
      )
      await bounded(
        evaluate(
          cdp,
          'new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))'
        ),
        'settings rendered frames'
      )
      captureOne(referenceWindow, 'electron-library-settings')
      writeFileSync(join(output, 'settings-layout.json'), JSON.stringify(await evaluate(cdp, `(()=>{
        const selectors=['.settings-preview-page','.settings-preview-layout','.settings-preview-nav','.settings-nav-categories','.settings-nav-search','.preview-nav-item','.settings-preview-stack','.settings-command-bar','.settings-page-title','.settings-page-description','#library','.section-block h3','#setting-library-folders','.setting-copy strong','.setting-copy span','.folder-list','.folder-empty-hint','.dashed-button','#setting-watch-library','.toggle-switch','#music-metadata','#music-metadata .settings-group-trigger','.settings-group-title','.settings-group-summary','#scan-diagnostics'];
        return {width:innerWidth,height:innerHeight,scale:devicePixelRatio,elements:Object.fromEntries(selectors.map(selector=>{
          const e=document.querySelector(selector);if(!e)return [selector,null];const s=getComputedStyle(e);
          return [selector,{rect:e.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['fontFamily','fontSize','fontWeight','lineHeight','color','backgroundColor','borderColor','borderRadius','boxShadow','padding','margin','gap','width','height','transform'].map(k=>[k,s[k]]))}];
        }))};
      })()`), null, 2))
      captureOne(candidateWindow, 'gpui-before-click')
      execFileSync(
        capture,
        ['--click', candidateWindow.hwnd, String(candidateWindow.pid), ...click],
        {
          env,
          windowsHide: true,
          timeout: 5000
        }
      )
      await sleep(500)
      const libraryState = await until(() => {
        const state = readCandidateState()
        return state?.pid === candidate.pid && state.tool === 'Settings' && state.settingsSection === 'library' && state
      }, 'native library settings state', 5000)
      writeFileSync(join(output, 'native-library-settings-state.json'), JSON.stringify(libraryState, null, 2))
      captureOne(candidateWindow, 'gpui-library-settings')
      const afterSettingsCapture = readCandidateState()
      if (afterSettingsCapture?.tool !== 'Settings' || afterSettingsCapture?.settingsSection !== 'library') {
        throw new Error('Native settings changed during capture')
      }
      report.settingsComparison = compareFiles(join(output, 'electron-library-settings.png'), join(output, 'gpui-library-settings.png'), join(output, 'settings-comparison'))
      await evaluate(cdp, 'document.querySelector("#scan-diagnostics .settings-group-trigger").click()')
      await until(async () => {
        await evaluate(cdp, 'document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())')
        return await evaluate(cdp, 'document.querySelector("#setting-genre-separators input")?.getBoundingClientRect().height > 0')
      }, 'original scan diagnostics expanded')
      const toggle = readCandidateState()?.elements?.['settings-scan-toggle']?.[0]
      if (!toggle) throw new Error('Native scan disclosure bounds unavailable')
      execFileSync(capture, ['--click', candidateWindow.hwnd, String(candidateWindow.pid),
        String(Math.round((toggle[0] + toggle[2] / 2) * layout.scale)),
        String(Math.round((toggle[1] + toggle[3] / 2) * layout.scale))], { env, windowsHide: true, timeout: 5000 })
      await until(() => readCandidateState()?.diagnosticsOpen, 'native scan diagnostics expanded')
      await sleep(300)
      captureOne(referenceWindow, 'electron-library-diagnostics')
      captureOne(candidateWindow, 'gpui-library-diagnostics')
      captureOne(referenceWindow, 'electron-library-diagnostics-repeat')
      captureOne(candidateWindow, 'gpui-library-diagnostics-repeat')
      report.diagnosticsComparison = compareFiles(join(output, 'electron-library-diagnostics.png'), join(output, 'gpui-library-diagnostics.png'), join(output, 'diagnostics-comparison'))
      report.diagnosticsReferenceStable = compareFiles(join(output, 'electron-library-diagnostics.png'), join(output, 'electron-library-diagnostics-repeat.png'), join(output, 'diagnostics-reference-stability')).passed
      report.diagnosticsCandidateStable = compareFiles(join(output, 'gpui-library-diagnostics.png'), join(output, 'gpui-library-diagnostics-repeat.png'), join(output, 'diagnostics-candidate-stability')).passed
      writeFileSync(join(output, 'native-diagnostics-state.json'), JSON.stringify(readCandidateState(), null, 2))
      writeFileSync(join(output, 'diagnostics-layout.json'), JSON.stringify(await evaluate(cdp, `(()=>{
        const selectors=['#scan-diagnostics','#setting-genre-separators','#setting-genre-separators input','#setting-library-rescan','[data-testid="settings-library-reset"]'];
        return Object.fromEntries(selectors.map(selector=>{const e=document.querySelector(selector);if(!e)return [selector,null];const s=getComputedStyle(e);return [selector,{rect:e.getBoundingClientRect().toJSON(),text:e.textContent,styles:Object.fromEntries(['fontFamily','fontSize','lineHeight','color','backgroundColor','borderColor','borderRadius','padding','gap'].map(k=>[k,s[k]]))}]}));
      })()`), null, 2))
      writeFileSync(join(output, 'application-report.json'), JSON.stringify(report, null, 2))
      writeFileSync(
        join(output, 'interaction.json'),
        JSON.stringify(
          {
            action: 'home-empty-import',
            click,
            referenceText: await evaluate(cdp, 'document.body.innerText'),
            candidateEvidence: 'gpui-library-settings.png'
          },
          null,
          2
        )
      )
    }
    report.additionalComparisons = []
    for (const section of ['general']) {
      await evaluate(cdp, `document.querySelector('[data-settings-category="${section}"]').click()`)
      await sleep(300)
      await evaluate(cdp,'document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())')
      const native = readCandidateState()
      const rect = native.elements[`settings-nav-${section}`]?.find(r=>r[2]>0&&r[3]>0)
      if(!rect)throw new Error('Missing actual native section '+section)
      const scale = candidateWindow.dpi > 0 ? candidateWindow.dpi / 96 : 1.5
      execFileSync(capture,['--click',candidateWindow.hwnd,String(candidateWindow.pid),String(Math.round((rect[0]+rect[2]/2)*scale)),String(Math.round((rect[1]+rect[3]/2)*scale))],{env,windowsHide:true,timeout:5000})
      await until(()=>readCandidateState()?.settingsSection===section,'native '+section)
      await sleep(300)
      captureOne(referenceWindow, 'electron-'+section)
      captureOne(candidateWindow, 'gpui-'+section)
      captureOne(referenceWindow, 'electron-'+section+'-repeat')
      captureOne(candidateWindow, 'gpui-'+section+'-repeat')
      report.additionalComparisons.push({
        ...compareFiles(join(output,'electron-'+section+'.png'),join(output,'gpui-'+section+'.png'),join(output,section+'-comparison')),
        referenceStable: compareFiles(join(output,'electron-'+section+'.png'),join(output,'electron-'+section+'-repeat.png'),join(output,section+'-reference-stability')).passed,
        candidateStable: compareFiles(join(output,'gpui-'+section+'.png'),join(output,'gpui-'+section+'-repeat.png'),join(output,section+'-candidate-stability')).passed
      })
      writeFileSync(join(output,section+'-layout.json'),JSON.stringify(await evaluate(cdp,`(()=>{const selectors=['#${section}','#${section} .section-block','#setting-track-activation','#setting-track-activation .setting-copy strong','#setting-track-activation .setting-copy span','#setting-track-activation .segmented-control','#setting-home-page-mode','#setting-language','#setting-close-window'];return Object.fromEntries(selectors.map(key=>{const el=document.querySelector(key);if(!el)return [key,null];const style=getComputedStyle(el);return [key,{rect:el.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['fontSize','fontWeight','color','backgroundColor','lineHeight','margin','padding','gap','borderRadius','boxShadow'].map(k=>[k,style[k]]))}]}))})()`),null,2))
    }
    await evaluate(cdp, `(()=>{const input=document.querySelector('#settings-search-input');input.focus();input.value='播放';input.dispatchEvent(new Event('input',{bubbles:true}));input.blur()})()`)
    const searchRect = readCandidateState().elements['settings-workspace-search']?.find(r=>r[2]>0&&r[3]>0)
    if(!searchRect)throw new Error('Missing native settings input')
    execFileSync(capture,['--click',candidateWindow.hwnd,String(candidateWindow.pid),String(Math.round((searchRect[0]+searchRect[2]/2)*layout.scale)),String(Math.round((searchRect[1]+searchRect[3]/2)*layout.scale))],{env,windowsHide:true,timeout:5000})
    execFileSync(capture,['--text',candidateWindow.hwnd,String(candidateWindow.pid),'播放'],{env,windowsHide:true,timeout:5000})
    await until(()=>readCandidateState()?.settingsSearch==='播放','native search popup')
    execFileSync(capture,['--click',candidateWindow.hwnd,String(candidateWindow.pid),String(Math.round(layout.width*0.96*layout.scale)),String(Math.round(70*layout.scale))],{env,windowsHide:true,timeout:5000})
    await sleep(300)
    await evaluate(cdp,'document.getAnimations().filter(a=>Number.isFinite(a.effect.getComputedTiming().endTime)).forEach(a=>a.finish())')
    for(const suffix of ['', '-repeat']) {
      captureOne(referenceWindow,'electron-settings-search'+suffix)
      captureOne(candidateWindow,'gpui-settings-search'+suffix)
    }
    report.additionalComparisons.push({
      ...compareFiles(join(output,'electron-settings-search.png'),join(output,'gpui-settings-search.png'),join(output,'settings-search-comparison')),
      referenceStable:compareFiles(join(output,'electron-settings-search.png'),join(output,'electron-settings-search-repeat.png'),join(output,'settings-search-reference-stability')).passed,
      candidateStable:compareFiles(join(output,'gpui-settings-search.png'),join(output,'gpui-settings-search-repeat.png'),join(output,'settings-search-candidate-stability')).passed
    })
    writeFileSync(join(output,'settings-search-layout.json'),JSON.stringify(await evaluate(cdp,`(()=>{return Object.fromEntries(['.settings-nav-search-wrap','#settings-search-input','#settings-search-results','#settings-search-result-0'].map(selector=>{const e=document.querySelector(selector);if(!e)return[selector,null];const s=getComputedStyle(e);return[selector,{text:e.innerText,rect:e.getBoundingClientRect().toJSON(),styles:Object.fromEntries(['width','maxHeight','top','left','padding','fontSize','fontWeight','color','backgroundColor','boxShadow'].map(k=>[k,s[k]]))}]}))})()`),null,2))
    writeFileSync(join(output,'application-report.json'),JSON.stringify(report,null,2))
    console.log(
      JSON.stringify(
        {
          output,
          reference: report.reference.window,
          candidate: report.candidate.window,
          changedPixels: result.changedPixels,
          page: layout.text.slice(0, 1800),
          strictAcceptance: false
        },
        null,
        2
      )
    )
    // A captured mismatch is a failing visual case, even if collection succeeded.
    process.exitCode =
      !report.environment.electronStable || !report.environment.gpuiStable || !report.diagnosticsReferenceStable || !report.diagnosticsCandidateStable || report.additionalComparisons.some(result=>!result.referenceStable||!result.candidateStable)
        ? 2
        : result.passed && report.settingsComparison.passed && report.diagnosticsComparison.passed && report.additionalComparisons.every(result=>result.passed)
          ? 0
          : 1
  } catch (error) {
    if (cdp) {
      try {
        const state = await bounded(
          evaluate(
            cdp,
            `({text:document.body.innerText,
          visibility:document.visibilityState,
          sections:Array.from(document.querySelectorAll('main,section')).map(e=>({tag:e.tagName,id:e.id,class:e.className,opacity:getComputedStyle(e).opacity,rect:e.getBoundingClientRect().toJSON()})),
          animations:document.getAnimations().map(a=>({state:a.playState,time:a.currentTime,timing:a.effect.getComputedTiming()}))})`
          ),
          'failure diagnosis'
        )
        writeFileSync(join(output, 'failure-state.json'), JSON.stringify(state, null, 2))
      } catch {
        /* Keep the original launch/capture error when CDP is unavailable. */
      }
    }
    logChildExits('run failure')
    writeFileSync(
      join(output, 'invalid.json'),
      JSON.stringify(
        {
          status: 'invalid',
          error: error.message,
          processes: childMeta.map((m) => ({
            name: m.name,
            pid: m.pid,
            exitCode: m.child.exitCode,
            signalCode: m.child.signalCode,
            exitedAt: m.exitedAt
          }))
        },
        null,
        2
      )
    )
    throw error
  } finally {
    closeMovie?.()
    await cloud?.close()
    cdp?.close()
    mainCdp?.close()
    for (const child of children.reverse())
      if (child.exitCode === null) {
        if (process.platform === 'win32')
          spawnSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], {
            windowsHide: true,
            stdio: 'ignore',
            timeout: 10000
          })
        else child.kill()
        await Promise.race([once(child, 'exit'), sleep(2000)])
      }
  }
}

if (require.main === module)
  main(process.argv[2]).catch((error) => {
    console.error(error.stack || error.message)
    process.exitCode = 2
  })
