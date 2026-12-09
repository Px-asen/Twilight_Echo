'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,output]=process.argv.slice(2,5).map(p=>path.resolve(p))
const req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(path.dirname(output),{recursive:true});fs.mkdirSync(output)
for(const name of ['service.cjs','workshop-service.cjs','gpui-workshop-blur-checker.json','compiler.cjs','album-services.cjs','tracks.json','base-project.json','capture.cjs'])fs.copyFileSync(path.join(base,name),path.join(output,name))
fs.copyFileSync(path.join(base,'advanced-exercise.cjs'),path.join(output,'album-exercise.cjs'))
fs.copyFileSync(path.join(__dirname,'fixtures/gpui-titlebar-css.cjs'),path.join(output,'advanced-exercise.cjs'))
if(process.argv[5])fs.writeFileSync(path.join(output,'reuse-source.txt'),path.resolve(process.argv[5]))
const env={...process.env,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'}
for(const name of Object.keys(env))if(name.startsWith('TWILIGHT_GPUI_ALBUM_'))delete env[name]
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(output,'capture.cjs'),'--toolbar-declared'],{cwd:output,env,windowsHide:true,stdio:'inherit',timeout:240000})
