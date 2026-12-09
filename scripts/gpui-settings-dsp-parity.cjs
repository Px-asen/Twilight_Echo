'use strict'
const fs = require('node:fs')
const path = require('node:path')
const { stageDefaultTheme, applyDefaultTheme } = require('./gpui-settings-source-theme.cjs')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
const { compareFiles } = require('./gpui-pixel-diff.cjs')
const root = path.resolve(__dirname, '..')
async function referenceScenes(reference, out) {
  assert(!fs.existsSync(out), 'Use a new reference output directory')
  const available = (name) =>
    ['target/debug/resources/audio-engine', 'resources/audio-engine'].some((dir) =>
      fs.existsSync(path.join(root, dir, name))
    )
  const vst = {
    revision: 1,
    items: [],
    total: 0,
    enabled: true,
    searchPaths: process.env.CommonProgramFiles
      ? [path.join(process.env.CommonProgramFiles, 'VST3')]
      : [],
    helpers: {
      platformSupported: process.arch === 'x64',
      scannerPresent: available('twilight-vst3-scanner.exe'),
      hostPresent: available('twilight-vst3-host.exe')
    }
  }
  const adapter = `export function useCoreConnection(){return {state:{value:null},status:{value:null},query:async n=>n==="audio.vst3"?${JSON.stringify(vst)}:null,command:async()=>null}}`
  const req = await buildReference(reference, out, { playback: true, recoveryCore: adapter })
  stageDefaultTheme(reference, out)
  const runner = path.join(out, 'capture.cjs')
  fs.writeFileSync(
    runner,
    `
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration()
app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-background-timer-throttling')
app.whenReady().then(async()=>{
 const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,contextIsolation:false,backgroundThrottling:false}})
 win.webContents.setAudioMuted(true)
 const js=s=>win.webContents.executeJavaScript(s), wait=()=>new Promise(r=>setTimeout(r,275)), states={}
 await win.loadFile(path.join(__dirname,'index.html'));await js('document.fonts.ready');await js("prepareSettingsEvidence('dark','playback','solid')");await js(${JSON.stringify(applyDefaultTheme(out))});await wait()
 await js('prepareDsdEvidence()')
 const click=async selector=>{await js('document.querySelector('+JSON.stringify(selector)+').click()');await wait()}
 const snap=async(name,selector)=>{
   const actual=path.join(__dirname,'../native/native-'+name+'.json')
   if(fs.existsSync(actual)){const capture=JSON.parse(fs.readFileSync(actual,'utf8'));if(capture.telemetry)await js('prepareDspTelemetry('+JSON.stringify(capture.telemetry)+')')}

   await js('document.querySelector('+JSON.stringify(selector)+').scrollIntoView({block:"start"});document.querySelector(".settings-preview-page").scrollTop-=24');await wait()
   assert(!win.isVisible()&&!win.isFocused());states[name]=await js('({...playbackEvidence().processing,meters:[...document.querySelectorAll("#dsp .dsp-meter")].map(e=>({value:e.querySelector("strong").textContent,detail:e.querySelector("small").textContent}))})')
   fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG())
 }
 const master='#dsp [data-setting-id=dsp-master] button',top='#dsp [data-setting-id=dsp-master]'
 if(await js('playbackEvidence().processing.dspEnabled'))await click(master)
 await snap('dsp-off',top);await click(master);await click('#dsp .signal-node[aria-label="均衡器"]');await snap('dsp-eq',top)
 await click('#dsp .preset-btn:first-child');await snap('dsp-headphone',top)
 await click('#dsp-details > button');await snap('dsp-gain','#setting-volume-normalization')
 await js('(()=>{const s=document.querySelector("#setting-volume-normalization select");s.value="album";s.dispatchEvent(new Event("change",{bubbles:true}))})()')
 // The source fixture has no strength setter, so project the equivalent stored
 // fraction to compare the same state. Native evidence separately exercises real typing.
 await js('(()=>{const a=document.querySelector("#setting-crossfeed input[type=range]");a.value="37";a.dispatchEvent(new Event("input",{bubbles:true}));})()')
 await js('prepareDspCrossfeedEvidence(0.37)')
 await snap('dsp-crossfeed','#setting-crossfeed');await snap('dsp-decode','[data-setting-id=fft-capture]')
 await click('#vst3-settings > button');await snap('dsp-vst','#setting-vst3-enabled')
 fs.writeFileSync(path.join(__dirname,'states.json'),JSON.stringify(states,null,2));win.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: out,
    env,
    windowsHide: true,
    stdio: 'inherit',
    timeout: 60000
  })
}

async function main() {
  const [ref, output, stage = 'all'] = process.argv.slice(2),
    out = path.resolve(output)
  if (stage === 'reference' || stage === 'pair')
    await referenceScenes(path.resolve(ref), path.join(out, 'reference'))
  if (stage === 'reference') return
  const native = path.join(out, 'native')
  if (stage !== 'pair') {
    assert(!fs.existsSync(native), 'Use a fresh native directory')
    execFileSync(
      path.join(root, 'target/debug/examples/playback_settings_states.exe'),
      [native, '--dsp'],
      {
        cwd: root,
        windowsHide: true,
        stdio: 'inherit',
        timeout: 90000,
        env: {
          ...process.env,
          PATH: path.join(root, 'target/debug') + path.delimiter + process.env.PATH
        }
      }
    )
  }
  if (stage === 'all') await referenceScenes(path.resolve(ref), path.join(out, 'reference'))
  const refs = JSON.parse(fs.readFileSync(path.join(out, 'reference/states.json'), 'utf8'))
  const scenes = Object.entries(refs).map(([name, s]) => {
    const n = JSON.parse(fs.readFileSync(path.join(native, 'native-' + name + '.json'), 'utf8'))
    assert(n.hidden)
    for (const key of [
      'dspEnabled',
      'eqEnabled',
      'volumeNormalization',
      'replayGainPreamp',
      'replayGainFallback',
      'replayGainClip',
      'crossfeedDelayMs',
      'crossfeedCutoffHz',
      'convolverEnabled',
      'fftEnabled',
      'fftResolution',
      'sacdProgramMode',
      'dsdRatePolicy',
      'dsdOutputMode'
    ]) {
      assert.equal(n.model.dsp.processing[key], s[key], name + ' presented ' + key)
    }
    if (n.telemetry && s.meters) {
      assert.equal(n.model.dsp.input, s.meters[0].value, name + ' input')
      assert.equal(n.model.dsp.output, s.meters[2].value, name + ' output')
      assert.equal(n.model.dsp.output_format, s.meters[2].detail, name + ' format')
    }
    for (const k of ['dspEnabled', 'eqEnabled', 'crossfeedEnabled', 'volumeNormalization'])
      assert.equal(n.settings.audioProcessing[k], s[k], name + ' ' + k)
    if (['dsp-headphone', 'dsp-gain', 'dsp-crossfeed', 'dsp-decode', 'dsp-vst'].includes(name))
      assert.equal(n.settings.audioProcessing.crossfeedStrength, s.crossfeedStrength)
    return {
      name,
      pixels: compareFiles(
        path.join(out, 'reference/electron-' + name + '.png'),
        path.join(native, 'gpui-' + name + '.png'),
        path.join(out, 'differences', name)
      )
    }
  })
  fs.writeFileSync(
    path.join(out, 'report.json'),
    JSON.stringify(
      {
        realNativeHost: true,
        hardwareExercised: false,
        visualParityPassed: scenes.every((s) => s.pixels.passed),
        scenes
      },
      null,
      2
    )
  )
  fs.writeFileSync(
    path.join(out, 'review.html'),
    `<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>DSP 设置对照</title><style>body{background:#151515;color:#eee;font:16px system-ui;margin:24px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:12px}img{width:100%}</style><h1>播放设置中的 DSP</h1><p>左：Electron 原组件与出货版蓝色主题。右：GPUI 设置、独立音频宿主与内存输出；比较时将同一状态的原生遥测交给原组件。Crossfeed 原版截图为等值的 0.37 存储状态；GPUI 端通过实际键入 37% 达到此状态。</p>${scenes.map((s) => `<h2>${s.name}</h2><div class=pair><img src="reference/electron-${s.name}.png"><img src="native/gpui-${s.name}.png"></div>`).join('')}<h2>从设置打开均衡器</h2><img src="native/gpui-dsp-open-equalizer.png"></html>`
  )
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
