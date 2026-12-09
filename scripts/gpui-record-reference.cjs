'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,out]=process.argv.slice(2,5).map(p=>path.resolve(p)),req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(out,{recursive:false});for(const f of ['service.cjs','tracks.json'])fs.copyFileSync(path.join(base,f),path.join(out,f))
fs.writeFileSync(path.join(out,'hero.cjs'),fs.readFileSync(path.join(__dirname,'fixtures/gpui-home-hero-electron.cjs'),'utf8').replace('else{queue.index=',"else{playback.state='playing';queue.index="));fs.copyFileSync(path.join(__dirname,'fixtures/gpui-record-electron.cjs'),path.join(out,'record.cjs'));fs.copyFileSync(path.join(__dirname,'fixtures/local-record-jacket.png'),path.join(out,'jacket.png'))
let code=fs.readFileSync(path.join(__dirname,'fixtures/gpui-preset-shell-electron.cjs'),'utf8')
code=code.replace("win.loadFile(file('bundle/fixture.html'))",'win.loadFile('+JSON.stringify(path.join(base,'bundle/fixture.html'))+')').replace('    cover: null,',"    cover: id==='a2'?'data:image/png;base64,'+fs.readFileSync(path.join(__dirname,'jacket.png')).toString('base64'):null,")
code=code.replace("  protocolVersion: 1,","  protocolVersion: 1, presentationRevision: (heroHost?.seq??0)+1,").replace("    case 'library.artwork':","    case 'player.presentation':return {current:tracks[queue.index]?{trackId:tracks[queue.index].id,occurrenceId:queue.occurrenceId}:null,cover:tracks[queue.index]?.cover??null,coverSource:null,favorite:{available:false,liked:false,loading:false}};\n    case 'library.artwork':");
code=code.replace('({ id, cover: null })','({ id, cover: tracks.find(t=>t.id===id)?.cover??null })');
code=code.replace("  if(heroHost?.handles(n))",`  if(['playback.toggle','playback.togglePlayPause','playback.play','playback.pause','playback.resume'].includes(n)){
  playback.state=n==='playback.pause'?'paused':n==='playback.play'||n==='playback.resume'?'playing':playback.state==='playing'?'paused':'playing';
  heroHost.seq++;await win.webContents.executeJavaScript('window.compactFixture.publish('+JSON.stringify(snap())+')');return snap();
  }
  if(heroHost?.handles(n))`)
code=code.replace("if(heroHost){await heroHost.exercise({win,js,wait,sleep,file,queue,db});","if(heroHost){await require('./record.cjs').run({win,js,wait,sleep,file,queue,db,playback,heroHost,snap,settings,tone});")
code=code.replace("tone = (heroHost ||","tone = process.env.TWILIGHT_GPUI_RECORD_DARK?'dark':(heroHost ||")
fs.writeFileSync(path.join(out,'capture.cjs'),code);
for(const dark of [false,true]){const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'hero-hidden'};if(dark)env.TWILIGHT_GPUI_RECORD_DARK='1';else delete env.TWILIGHT_GPUI_RECORD_DARK;delete env.ELECTRON_RUN_AS_NODE;execFileSync(req('electron'),['--no-sandbox',path.join(out,'capture.cjs')],{cwd:out,windowsHide:true,stdio:'inherit',timeout:180000,env})}
