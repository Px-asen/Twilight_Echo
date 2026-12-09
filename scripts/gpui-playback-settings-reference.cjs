'use strict'
const fs = require('node:fs'),
  path = require('node:path'),
  { execFileSync } = require('node:child_process')
const { buildReference } = require('./gpui-lyrics-settings-reference.cjs')
async function main() {
  const [reference, output] = process.argv.slice(2).map((p) => path.resolve(p))
  const req = await buildReference(reference, output, { playback: true })
  const runner = path.join(output, 'capture.cjs')
  fs.writeFileSync(
    runner,
    `
const {app,BrowserWindow}=require('electron'),fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict')
app.setPath('userData',path.join(__dirname,'profile'));app.disableHardwareAcceleration();app.commandLine.appendSwitch('force-device-scale-factor','1');app.commandLine.appendSwitch('disable-renderer-backgrounding');app.commandLine.appendSwitch('disable-background-timer-throttling')
app.whenReady().then(async()=>{
const win=new BrowserWindow({show:false,focusable:false,skipTaskbar:true,frame:false,width:1264,height:727,useContentSize:true,webPreferences:{offscreen:true,contextIsolation:false,backgroundThrottling:false}});win.webContents.setAudioMuted(true)
const js=s=>win.webContents.executeJavaScript(s),wait=()=>new Promise(r=>setTimeout(r,300)),records=[]
await win.loadFile(path.join(__dirname,'index.html'));await js('document.fonts.ready');await js("window.prepareSettingsEvidence('dark','playback','solid')");await js('document.documentElement.removeAttribute("style");document.body.style.background="#121212"');await wait()
const snap=async name=>{await wait();assert(!win.isVisible()&&!win.isFocused());fs.writeFileSync(path.join(__dirname,'electron-'+name+'.png'),(await win.webContents.capturePage()).toPNG());records.push({name,settings:await js('lyricSettings()'),audio:await js('playbackEvidence()')})}
const select=async(id,value)=>{await js('(()=>{const s=document.querySelector('+JSON.stringify('#setting-'+id+' select')+');s.value='+JSON.stringify(value)+';s.dispatchEvent(new Event("change",{bubbles:true}))})()');await wait()}
await snap('daily');await select('playback-resume','trackAndPosition');await select('previous-action','previous');await select('streaming-quality','hires')
await js('(()=>{const i=document.querySelector("#setting-sleep-timer input");i.value="45";i.dispatchEvent(new Event("input",{bubbles:true}))})()');await wait();const s=await js('lyricSettings()');assert.equal(s.sleepTimer.defaultMinutes,45);assert.equal(s.playbackResumeMode,'trackAndPosition');assert.equal(s.previousButtonAction,'previous');assert.equal(s.ncmPlaybackQuality,'hires');await snap('edited')
await select('playback-resume','track');await js('document.querySelector("#output-advanced > button").click()');await wait();await js('document.querySelector("#setting-audio-output").scrollIntoView({block:"start"})');await snap('output')
await js('document.querySelector("#playback-transitions > button").click()');await wait();await js('document.querySelector("#setting-gapless").scrollIntoView({block:"start"})');await snap('transitions')
const transitionSelect=async(label,value)=>{await js('(()=>{const s=document.querySelector('+JSON.stringify('select[aria-label="'+label+'"]')+');s.value='+JSON.stringify(value)+';s.dispatchEvent(new Event("change",{bubbles:true}))})()');await wait()}
await js('(()=>{const i=document.querySelector("#setting-gapless input");i.value="4.5";i.dispatchEvent(new Event("input",{bubbles:true}));document.querySelector("#setting-gapless button").click()})()');await wait()
await transitionSelect('交叉淡化曲线','equal-power');await transitionSelect('交叉淡化内容规则','all');await transitionSelect('连续播放策略','continuity-first');await transitionSelect('连续播放目标采样率','96000');await js('document.querySelector("#setting-gapless").scrollIntoView({block:"start"})');await snap('transitions-edited')
const audio=await js('playbackEvidence()');assert.equal(audio.processing.gapless,false);assert.equal(audio.processing.crossfadeSeconds,4.5);assert.equal(audio.output.continuitySampleRate,96000)
await transitionSelect('连续播放策略','bit-perfect-first');await js('prepareDsdEvidence();document.querySelector("#playback-transitions > button").click();document.querySelector("#dsd-routing > button").click()');await wait();await js('document.querySelector("#dsd-routing").scrollIntoView({block:"start"})');await snap('dsd')
await js('document.querySelector("#setting-dsd-output-mode button:last-child").click()');await wait();await js('document.querySelector("#setting-dsd-compatible-route button").click()');await wait();await js('document.querySelector("#dsd-routing").scrollIntoView({block:"start"})');await snap('dsd-enabled')
await js('document.querySelector("#setting-dsd-route-upsampling button").click()');await wait();await js('document.querySelector("#setting-dsd-route-strict button").click()');await wait()
await js('(()=>{const s=document.querySelector("#dsd-routing [data-setting-id=pcm-to-dsd] select");s.value="dsd128";s.dispatchEvent(new Event("change",{bubbles:true}))})()');await wait();await js('document.querySelector("#setting-dsd-route-upsampling").scrollIntoView({block:"start"})');await snap('dsd-edited')
const dsd=await js('playbackEvidence()');assert.equal(dsd.processing.dsdOutputMode,'native');assert.deepEqual(dsd.processing.dsdRoute,{enabled:true,backend:'',device:'',applyToPcmToDsd:false,strictPassthrough:true});assert.equal(dsd.output.pcmToDsdMode,'dsd128')
await js('document.querySelector("#dsd-routing > button").click();document.querySelector("#advanced-engine-parameters > button").click()');await wait();await js('document.querySelector("#advanced-engine-parameters").scrollIntoView({block:"start"})');await snap('engine')
const engineSelect=async(id,value)=>{await js('(()=>{const s=document.querySelector('+JSON.stringify('#advanced-engine-parameters [data-setting-id="'+id+'"] select')+');s.value='+JSON.stringify(value)+';s.dispatchEvent(new Event("change",{bubbles:true}))})()');await wait()}
await engineSelect('buffer-size','1024');await engineSelect('channel-routing','stereo-to-7.1');await js('document.querySelector("#advanced-engine-parameters").scrollIntoView({block:"start"})');await snap('engine-upmix')
for(const [index,value] of ['0.8','0.6','160','0.7','0.4','8.3'].entries()){await js('(()=>{const i=document.querySelectorAll("#advanced-engine-parameters .number-input")['+index+'];i.value='+JSON.stringify(value)+';i.dispatchEvent(new Event("input",{bubbles:true}))})()');await wait()}
await js('document.querySelector("#advanced-engine-parameters").scrollIntoView({block:"start"})');await snap('engine-edited');assert.equal((await js('playbackEvidence()')).output.upmixSurroundDelayMs,8.3)
await js('(()=>{const i=document.querySelectorAll("#advanced-engine-parameters .number-input")[1];i.value="0.9";i.dispatchEvent(new Event("input",{bubbles:true}));prepareEngineDisplay("asio",false)})()');await snap('engine-asio')
await js('(()=>{const i=document.querySelector("[data-setting-id=asio-output-channel-start] input");i.value="16";i.dispatchEvent(new Event("change",{bubbles:true}))})()');await snap('engine-asio-edited')
await js('prepareEngineDisplay("wasapi",true)');await snap('engine-wasapi');await js('document.querySelector("#setting-wasapi-push button").click()');await snap('engine-wasapi-edited')
fs.writeFileSync(path.join(__dirname,'reference.json'),JSON.stringify({hidden:true,hardwareExercised:false,records},null,2));win.destroy();app.quit()
}).catch(e=>{console.error(e);app.exit(1)})`
  )
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  execFileSync(req('electron'), ['--no-sandbox', runner], {
    cwd: output,
    windowsHide: true,
    stdio: 'inherit',
    env,
    timeout: 60000
  })
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
