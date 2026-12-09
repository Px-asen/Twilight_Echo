'use strict'
const fs=require('node:fs'),path=require('node:path'),{createRequire}=require('node:module'),{execFileSync}=require('node:child_process')
const [source,base,out]=process.argv.slice(2,5).map(p=>path.resolve(p)),req=createRequire(path.join(source,'package.json'))
fs.mkdirSync(out,{recursive:true})
for(const n of ['service.cjs','workshop-service.cjs','gpui-workshop-blur-checker.json','compiler.cjs','album-services.cjs','album-exercise.cjs','tracks.json','collection-tracks.json','base-project.json','capture.cjs'])fs.copyFileSync(path.join(base,n),path.join(out,n))
for(const [name,to]of [['gpui-titlebar-css.cjs','titlebar-source.cjs'],['gpui-workshop-nesting.cjs','advanced-exercise.cjs']])fs.copyFileSync(path.join(__dirname,'fixtures',name),path.join(out,to))
fs.copyFileSync(path.join(__dirname,'fixtures/gpui-workshop-conic.cjs'),path.join(out,'conic-author.cjs'))
const env={...process.env,TWILIGHT_WORKSHOP_REFERENCE_SOURCE:source,NODE_PATH:path.join(source,'node_modules'),TWILIGHT_GPUI_DEFAULT_HOME_PROBE:'library'}
delete env.ELECTRON_RUN_AS_NODE
execFileSync(req('electron'),['--no-sandbox',path.join(out,'capture.cjs'),'--toolbar-declared'],{cwd:out,env,windowsHide:true,stdio:'inherit',timeout:160000})
