'use strict'
const fs=require('node:fs'),path=require('node:path'),{execFileSync}=require('node:child_process')
const [ref,existing,out]=process.argv.slice(2).map(v=>path.resolve(v))
fs.mkdirSync(out,{recursive:true})
const text=['Signal before the night','Across the water','The next light','Silver trees','Towers and stars','Under low clouds','Our footsteps','East again','A quiet station','Daybreak']
const ttml='<tt xmlns="http://www.w3.org/ns/ttml"><body><div>'+text.map((t,i)=>{const start=i===0?24:48+(i-1)*4;return '<p begin="'+start+'" end="'+(start+3)+'"><span begin="'+start+'" end="'+(start+3)+'">'+t+'</span></p>'}).join('')+'</div></body></tt>'
const fixture=JSON.parse(fs.readFileSync(path.join(existing,'playing-lyrics-css-cases.json')))
fixture.seed.lrc={original:ttml,translation:null,romanization:null}
fs.writeFileSync(path.join(out,'native-cases.json'),JSON.stringify({seed:fixture.seed}))
for(const name of ['service.cjs','tracks.json','workshop-service.cjs','gpui-workshop-blur-checker.json','compiler.cjs','capture.cjs','presentation.cjs','standard-contract.cjs'])fs.copyFileSync(path.join(existing,name),path.join(out,name))
fs.copyFileSync(path.join(__dirname,'fixtures/gpui-playing-interlude.cjs'),path.join(out,'advanced-exercise.cjs'))
fs.writeFileSync(path.join(out,'compact-contract.cjs'),fs.readFileSync(path.join(__dirname,'fixtures/gpui-playing-lyrics-css-wire.cjs'),'utf8')+'\nexports.seed.lrc='+JSON.stringify(fixture.seed.lrc)+'\n')
const env={...process.env,NODE_PATH:path.join(ref,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library',TWILIGHT_GPUI_COMPACT_CONTRACT:'1'}
delete env.ELECTRON_RUN_AS_NODE
execFileSync(require('node:module').createRequire(path.join(ref,'package.json'))('electron'),['--no-sandbox',path.join(out,'capture.cjs'),'--toolbar-declared'],{cwd:out,env,windowsHide:true,stdio:'inherit',timeout:120000})
