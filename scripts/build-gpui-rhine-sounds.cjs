'use strict'
// CPU-only OfflineAudioContext render of the MIT Rhine synthesis program.
const fs = require('node:fs'), path = require('node:path')
const { execFileSync } = require('node:child_process')
const sourceRepo = path.resolve(process.argv[2] || '../Twilight-Echo-plugins')
const revision = '08f3719'
const output = path.resolve(__dirname, '../crates/twilight-app/src/rhine_audio/assets')
const scratch = path.resolve(__dirname, '../.cache/rhine-sounds')
fs.mkdirSync(output, { recursive: true }); fs.mkdirSync(scratch, { recursive: true })
const read = name => execFileSync('git', ['-C', sourceRepo, 'show', `${revision}:plugins/rhine-lab/${name}`], { encoding: 'utf8', windowsHide: true })
const source = read('src/audio.ts')
fs.writeFileSync(path.join(output, 'LICENSE'), read('LICENSE'))
fs.writeFileSync(path.join(output, 'NOTICE.md'), '# Rhine interface sounds\n\nGenerated from Twilight-Echo-plugins commit 08f3719, plugins/rhine-lab/src/audio.ts, synthesizeSound. Copyright (c) 2026 LBEILC and RonaldDeng. MIT license is included in LICENSE.\n\nThese six generated float32 mono PCM assets contain the source oscillator/noise envelopes before the effects volume, stereo panner and master gain. They contain no recorded samples. BGM is loaded separately from the installed package dist/audio/atmosphere.ogg.\n\nRegenerate with `node scripts/build-gpui-rhine-sounds.cjs <plugin-repository>` using a hidden, hardware-acceleration-disabled OfflineAudioContext.\n')
const synth = source.slice(0, source.indexOf('export class TerminalAudio')).replace(/^import .*;\r?\n/gm, '')
const js = require('esbuild').transformSync(synth, { loader: 'ts', format: 'iife', globalName: 'RhineSynth' }).code
// Mono destination removes the equal-power center pan attenuation; runtime pans once.
const script = `${js}\n(async()=>{const out={};for(const cue of ['tick','column','open','back','ui-tick','page-open']){const c=new OfflineAudioContext(1,48000,48000);const sound=RhineSynth.synthesizeSound(c,c.destination,cue,0,0);const b=await c.startRendering();const f=b.getChannelData(0);out[cue]=Array.from(f.subarray(0,Math.ceil(sound.end*48000)),v=>v*Math.SQRT2);}return out;})()`
fs.writeFileSync(path.join(scratch, 'render.js'), script)
const host = path.join(scratch, 'host.cjs')
fs.writeFileSync(host, `const{app,BrowserWindow}=require('electron');const fs=require('node:fs');app.disableHardwareAcceleration();app.commandLine.appendSwitch('disable-gpu');app.whenReady().then(async()=>{const w=new BrowserWindow({show:false,focusable:false,webPreferences:{offscreen:true,backgroundThrottling:false}});await w.loadURL('data:text/html,<html></html>');try{const rows=await w.webContents.executeJavaScript(fs.readFileSync(${JSON.stringify(path.join(scratch,'render.js'))},'utf8'));const manifest={source:'Twilight-Echo-plugins@08f3719/plugins/rhine-lab/src/audio.ts',sampleRate:48000,channels:1,format:'f32le',offline:true,cues:{}};for(const[cue,values]of Object.entries(rows)){const data=Buffer.alloc(values.length*4);values.forEach((v,i)=>data.writeFloatLE(v,i*4));fs.writeFileSync(${JSON.stringify(output)}+'/'+cue+'.f32',data);manifest.cues[cue]={frames:values.length,duration:values.length/48000,peak:values.reduce((m,v)=>Math.max(m,Math.abs(v)),0)};}fs.writeFileSync(${JSON.stringify(output)}+'/manifest.json',JSON.stringify(manifest,null,2));app.exit(0);}catch(e){console.error(e);app.exit(1);}});`)
const env = { ...process.env }; delete env.ELECTRON_RUN_AS_NODE
execFileSync(require('electron'), [host], { env, windowsHide: true, stdio: 'inherit' })
