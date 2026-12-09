'use strict'
// Original renderer, parser, controller and saved Workshop projects; only the
// offline lyrics/playback boundary is supplied by this isolated fixture.
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p)),req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(path.dirname(output),{recursive:true});fs.mkdirSync(output)
for(const name of ['service.cjs','tracks.json','workshop-service.cjs','gpui-workshop-blur-checker.json','compiler.cjs'])fs.copyFileSync(path.join(base,name),path.join(output,name))
req('esbuild').buildSync({stdin:{contents:'export {CorePlayerPresentationService} from '+JSON.stringify(path.join(source,'src/core/playback/presentationService.ts')),resolveDir:source},bundle:true,platform:'node',target:'es2022',format:'cjs',external:['electron','node:*'],outfile:path.join(output,'presentation.cjs')})
for(const [from,to]of [['gpui-standard-player-contract.cjs','standard-contract.cjs'],['gpui-playing-lyrics-css.cjs','advanced-exercise.cjs'],['gpui-playing-lyrics-css-wire.cjs','compact-contract.cjs']])fs.copyFileSync(path.join(__dirname,'fixtures',from),path.join(output,to))
let host=fs.readFileSync(path.join(base,'capture.cjs'),'utf8')
const original='.run({win,js,wait,sleep,file,settings,tracks,queue,playback,db,snap})'
if(!host.includes(original))throw Error('Original Workshop host boundary moved')
host=host.replace(original,'.run({win,js,wait,sleep,file,settings,tracks,queue,playback,db,snap,projection:()=>compactContract.projection(),unknown,rendererErrors})')
fs.writeFileSync(path.join(output,'capture.cjs'),host)
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library',TWILIGHT_GPUI_COMPACT_CONTRACT:'1'}
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs'),'--toolbar-declared'],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:300000})
