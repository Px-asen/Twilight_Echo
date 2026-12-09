'use strict'
const fs = require('node:fs'),
  path = require('node:path')
const { pathToFileURL } = require('node:url'),
  { createRequire } = require('node:module')
const { execFileSync } = require('node:child_process')
async function buildReference(reference, output, { playback = false, recoveryCore, about = false, entrySuffix = '', consoleSettingsOnly = false } = {}) {
  fs.mkdirSync(output, { recursive: true })
  const req = createRequire(path.join(reference, 'package.json'))
  const { build } = await import(pathToFileURL(req.resolve('vite')).href)
  const vue = (await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')).href)).default
  const { parse } = req('@vue/compiler-sfc')
  const root = path.join(reference, 'src/renderer/src')
  const fixture = path.join(root, 'components/settingsOrganization.fixture.mjs')
  const entry = path.join(output, 'reference-entry.mjs')
  fs.writeFileSync(
    entry,
    `import { settings, useAudioOutputDspStore } from ${JSON.stringify(fixture)}; window.lyricSettings=()=>JSON.parse(JSON.stringify(settings.value));${playback ? 'const audio=useAudioOutputDspStore(); window.prepareDspTelemetry=(info)=>{audio.playbackInfo=info;audio.outputInfo=info?.outputInfo??null}; window.prepareDspCrossfeedEvidence=(crossfeedStrength)=>audio.setAudioProcessing({crossfeedStrength}); window.prepareDsdEvidence=()=>{audio.audioOutput="bridge-pcm"}; window.prepareEngineDisplay=(backend,exclusive)=>{audio.audioOutput=backend;audio.exclusiveMode=exclusive}; window.playbackEvidence=()=>JSON.parse(JSON.stringify({backend:audio.audioOutput,processing:audio.audioProcessing,output:audio.audioOutputConfig}));' : ''}`
  )
  const app = parse(fs.readFileSync(path.join(root, 'App.vue'), 'utf8'))
  if (entrySuffix) fs.appendFileSync(entry, '\n' + entrySuffix)
  fs.writeFileSync(
    path.join(output, 'app.css'),
    app.descriptor.styles.map((s) => s.content).join('\n')
  )
  await build({
    configFile: false,
    root: reference,
    logLevel: 'error',
    plugins: [
      {
        name: 'source-settings-boundaries',
        enforce: 'pre',
        resolveId(source, importer) {
          // The console reference mounts only Settings. Keep its wrapper unchanged,
          // without initializing unrelated Appearance/EQ/DSP/plugin test services.
          if (consoleSettingsOnly && importer?.split('?')[0].endsWith('ExperienceConsole.vue') &&
              /\/(AppearancePage|EqualizerPage|DspRackPage|PluginPage)\.vue$/.test(source))
            return '\0unrelated-panel'
          if (source === '/icon.png') return '\0icon'
          if (
            source.endsWith('/useSettingsStore.ts') &&
            importer?.endsWith('settingsOrganization.fixture.mjs')
          )
            return null
          const name = source.match(
            /\/(useSettingsStore|useMusicStore|useThemeStore|useAudioOutputDspStore|usePlayerStore|useListeningStatsStore|coreConnection|registry)(?:\.ts)?$/
          )?.[1]
          if (name) return '\0store:' + name
          if (
            source.endsWith('/AudioDeviceProfilesPanel.vue') ||
            (!about && source.endsWith('/AppUpdatePanel.vue'))
          )
            return '\0unrelated-panel'
          return null
        },
        transform(code, id) {
          if (playback && id.replaceAll('\\', '/').endsWith('/settingsOrganization.fixture.mjs')) {
            if (!code.includes('toggleGapless: noop'))
              throw new Error('Source audio fixture changed')
            code = code.replace(
              'toggleGapless: noop',
              'toggleGapless: async () => { processing.value = { ...processing.value, gapless: !processing.value.gapless } }'
            )
            if (
              !code.includes('const config = ref(settings.value.audioOutputConfig)') ||
              !code.includes('config.value = { ...config.value, ...patch }')
            )
              throw new Error('Source output fixture changed')
            return (
              `import { normalizeOutputConfig as normalizePlaybackOutput } from ${JSON.stringify(path.join(reference, 'src/shared/audioOutputConfig.ts'))};\n` +
              code
                .replace(
                  'const config = ref(settings.value.audioOutputConfig)',
                  'const config = ref(normalizePlaybackOutput(settings.value.audioOutputConfig))'
                )
                .replace(
                  'config.value = { ...config.value, ...patch }',
                  'config.value = normalizePlaybackOutput({ ...config.value, ...patch })'
                )
            )
          }
        },
        load(id) {
          if (id === '\0icon')
            return (
              'export default ' +
              JSON.stringify(
                about
                  ? 'data:image/png;base64,' +
                      fs
                        .readFileSync(path.join(reference, 'out/renderer/icon.png'))
                        .toString('base64')
                  : ''
              )
            )
          if (id === '\0unrelated-panel') return 'export default {render:()=>null}'
          if (id === '\0store:coreConnection' && recoveryCore) return recoveryCore
          if (id === '\0store:coreConnection')
            return 'export function useCoreConnection(){return {state:{value:{phase:"ready",epoch:"fixture",lyricsRevision:1,lyricsContentRevision:1,track:null,queue:null}},status:{value:null},attach:async()=>{},query:async name=>name==="lyrics.state"?{revision:1,preferences:{globalOffsetMs:0,showOriginal:true,showTranslation:true,showRomanization:false}}:name==="lyrics.current"?{current:null,override:null}:null,command:async()=>null}}'
          if (id === '\0store:usePlayerStore')
            return 'import {ref} from "vue"; export function usePlayerStore(){return {currentTrack:ref(null),volume:ref(0.7),queueWorkspace:{flush:async()=>{}},setVolume:async()=>{},setUnityVolume:async()=>{}}}'
          if (id.startsWith('\0store:')) {
            const name = id.split(':')[1]
            return `export {${name === 'registry' ? 'useExtensionRegistry' : name}${name === 'useListeningStatsStore' ? ', waitForListeningStatsReady' : ''}} from ${JSON.stringify(fixture)};${name === 'useThemeStore' ? 'export const syncThemeSettingsAppearance=()=>{};' : ''}`
          }
        }
      },
      vue()
    ],
    resolve: {
      alias: {
        '@renderer': root,
        vue: req.resolve('vue/dist/vue.esm-bundler.js'),
        pinia: path.join(path.dirname(req.resolve('pinia/package.json')), 'dist/pinia.mjs')
      }
    },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      outDir: path.join(output, 'bundle'),
      emptyOutDir: false,
      minify: false,
      lib: { entry, name: 'LyricsSettingsReference', formats: ['iife'], fileName: 'reference' }
    }
  })
  const files = fs.readdirSync(path.join(output, 'bundle'))
  fs.writeFileSync(
    path.join(output, 'index.html'),
    `<!doctype html><html data-theme="dark" data-te-motion="off"><head><meta charset="utf-8">${files
      .filter((f) => f.endsWith('.css'))
      .map((f) => `<link rel="stylesheet" href="bundle/${f}">`)
      .join(
        ''
      )}<link rel="stylesheet" href="app.css"><style>body{margin:0;background:#121212;font:14px system-ui}*{box-sizing:border-box}.settings-preview-page{scroll-behavior:auto}.glass-card{background:var(--te-card-bg,#181818);border:1px solid var(--te-card-border,#333);border-radius:20px}</style></head><body><div id="app"></div><script>window.api=new Proxy({}, {get:(_target,_service)=>new Proxy({}, {get:(_module,method)=>String(method).startsWith('on')?()=>()=>{}:async()=>method==='listInstalled'||method==='getShortcutStatuses'?[]:null})});</script><script src="bundle/${files.find((f) => f.endsWith('.js'))}"></script></body></html>`
  )
  return req
}
async function run() {
  const [reference, output] = process.argv.slice(2).map((p) => path.resolve(p))
  const req = await buildReference(reference, output)
  const runner = path.join(output, 'capture.cjs')
  fs.writeFileSync(
    runner,
    `
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');
app.commandLine.appendSwitch('disable-renderer-backgrounding');app.commandLine.appendSwitch('disable-background-timer-throttling')
app.whenReady().then(async()=>{
 const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,contextIsolation:false,backgroundThrottling:false}})
 win.webContents.setAudioMuted(true);const js=s=>win.webContents.executeJavaScript(s),wait=()=>new Promise(r=>setTimeout(r,250)),records=[]
 win.webContents.on('console-message',e=>{if(e.level==='error')console.error(e.message)})
 await win.loadFile(path.join(__dirname,'index.html'));await js('document.fonts.ready');await js("window.prepareSettingsEvidence('dark','lyrics','solid')");await js('document.documentElement.removeAttribute("style");document.body.style.background="#121212"');await wait()
 const snap=async name=>{await wait();assert(!win.isVisible()&&!win.isFocused());fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push(await js('({name:'+JSON.stringify(name)+',settings:lyricSettings(),rows:[...document.querySelectorAll("#lyrics [data-setting-id]")].filter(e=>e.checkVisibility()).map(e=>({id:e.dataset.settingId,rect:[e.getBoundingClientRect().x,e.getBoundingClientRect().y,e.offsetWidth,e.offsetHeight]}))})'))}
 await snap('quick')
 await js('document.querySelector("#setting-lyrics-align button:last-child").click()');await wait();assert.equal((await js('lyricSettings()')).lyricsAppearance.align,'right')
 await js('document.querySelector("#setting-lyrics-word-highlight button").click()');await wait();assert.equal((await js('lyricSettings()')).lyricsAppearance.karaokeEnabled,false)
 await js('document.querySelector("#setting-lyrics-fallback button").click()');await wait();assert.equal((await js('lyricSettings()')).onlineLyricsFallback,true)
 await js('(()=>{const i=document.querySelector("#setting-lyrics-size .editable-range-value input");i.dispatchEvent(new FocusEvent("focus"));i.value="31";i.dispatchEvent(new Event("input",{bubbles:true}));i.dispatchEvent(new FocusEvent("blur"))})()');await wait();assert.equal((await js('lyricSettings()')).lyricsAppearance.styles.translation.fontSize,31)
 await snap('edited')
 await js('document.querySelector("#lyrics-style-details > button").click()');await wait()
 await js('document.querySelector("#setting-lyrics-weight").scrollIntoView({block:"start"})');await snap('details')
 await js('(()=>{const i=document.querySelector("#setting-lyrics-line-gap .editable-range-value input");i.dispatchEvent(new FocusEvent("focus"));i.value="2.33";i.dispatchEvent(new Event("input",{bubbles:true}));i.dispatchEvent(new FocusEvent("blur"))})()');await wait();assert.equal((await js('lyricSettings()')).lyricsAppearance.lineHeight,2.35)
 await js('document.querySelector("#setting-lyrics-focus button:nth-child(3)").click()');await wait();assert.equal((await js('lyricSettings()')).lyricsAppearance.focusLineCount,3)
 await js('document.querySelector("#setting-lyrics-color button:last-child").click()');await wait()
 await js('document.querySelector("#setting-lyrics-customizer").scrollIntoView({block:"end"})');await snap('custom')
 await js('document.querySelector("#setting-lyrics-customizer button").click()');await wait();assert(await js('!!document.querySelector(".lyrics-customizer")'));await snap('editor')
 fs.writeFileSync(path.join(__dirname,'reference.json'),JSON.stringify({hidden:true,records},null,2));win.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: output,
    windowsHide: true,
    env,
    stdio: 'inherit',
    timeout: 60000
  })
}
module.exports = { buildReference }
if (require.main === module)
  run().catch((e) => {
    console.error(e)
    process.exitCode = 1
  })
