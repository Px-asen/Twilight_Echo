'use strict'
const fs = require('node:fs'), path = require('node:path'), {createRequire} = require('node:module'), {pathToFileURL} = require('node:url'), {execFileSync} = require('node:child_process')
async function main() {
  const [ref,out]=process.argv.slice(2).map(v=>path.resolve(v)); fs.mkdirSync(out,{recursive:true})
  const req=createRequire(path.join(ref,'package.json')), root=path.join(ref,'src/renderer/src')
  const {build}=await import(pathToFileURL(req.resolve('vite'))),vue=(await import(pathToFileURL(req.resolve('@vitejs/plugin-vue')))).default
  const entry=path.join(out,'entry.mjs'),fixture=path.join(out,'core.mjs')
  fs.writeFileSync(entry,`import {createApp,h} from 'vue';import Dialog from '@renderer/components/TrackInfoDialog.vue';createApp({render:()=>h(Dialog,{track:{id:'chamber-1',source:'local',filePath:'D:/fixture/Nocturne.flac',title:'Nocturne',artist:'Twilight Quartet',album:'Night Sessions',duration:187}})}).mount('#app')`)
  fs.copyFileSync(path.join(__dirname,'fixtures/recording-personal-transport.mjs'),fixture)
  await build({configFile:false,logLevel:'error',root:ref,plugins:[{name:'boundaries',enforce:'pre',resolveId(id){
    if(/\/coreConnection(?:\.ts)?$/.test(id))return fixture
    if(/\/(MusicVersionsHost|TrackCreditsPanel|LocalLibraryTagManager)\.vue$/.test(id))return '\0unopened'
    if(/\/useMusicStore(?:\.ts)?$/.test(id))return '\0music'
    if(id.includes('app/useDismissLayer'))return '\0escape'
    },load(id){if(id==='\0unopened')return 'export default {render(){return null}}';if(id==='\0music')return 'export const useMusicStore=()=>({})';if(id==='\0escape')return 'export const useEscapeToClose=()=>{}'}},vue()],resolve:{alias:{'@renderer':root,vue:req.resolve('vue/dist/vue.esm-bundler.js')}},define:{'process.env.NODE_ENV':'"production"'},build:{outDir:path.join(out,'bundle'),emptyOutDir:false,minify:false,lib:{entry,name:'RecordingDetailReference',formats:['iife'],fileName:'reference'}}})
  const files=fs.readdirSync(path.join(out,'bundle'))
  fs.copyFileSync(path.join(root,'assets/base.css'),path.join(out,'base.css'))
  fs.writeFileSync(path.join(out,'index.html'),`<!doctype html><html data-theme="dark"><meta charset="utf-8"><link rel="stylesheet" href="base.css"><link rel="stylesheet" href="bundle/${files.find(f=>f.endsWith('.css'))}"><style>*{box-sizing:border-box}body{margin:0;background:#121212;color:#eee;font:14px 'Segoe UI','Microsoft YaHei UI',sans-serif}</style><div id="app"></div><script>window.api={}</script><script src="bundle/${files.find(f=>f.endsWith('.js'))}"></script></html>`)
  const runner=path.join(out,'electron.cjs')
  fs.copyFileSync(path.join(__dirname,'fixtures/recording-personal-capture.cjs'),runner)
  const env={...process.env};delete env.ELECTRON_RUN_AS_NODE;execFileSync(req('electron'),['--no-sandbox',runner,...process.argv.slice(4)],{env,cwd:out,windowsHide:true,stdio:'inherit',timeout:45000})
}
main().catch(e=>{console.error(e);process.exitCode=1})
