'use strict'
const fs=require('node:fs'),path=require('node:path'),{spawn}=require('node:child_process'),assert=require('node:assert/strict')
const {receiver}=require('./fixtures/gpui-cast-loopback.cjs')
;(async()=>{
  const [exe,out]=process.argv.slice(2).map(p=>path.resolve(p));fs.mkdirSync(out,{recursive:true})
  const rc=await receiver(out)
  try{
    const proc=spawn(exe,[out,'twilight-echo-default'],{windowsHide:true,stdio:'inherit',env:{...process.env,TWILIGHT_GPUI_CAST_SEGMENT:'1',TWILIGHT_GPUI_CAST_RECEIVER:rc.endpoint,TWILIGHT_GPUI_CAST_FAIL_FILE:path.join(out,'fail-stop')}})
    const status=await new Promise((ok,reject)=>{proc.on('error',reject);proc.once('exit',ok)})
    if(status!==0)throw Error('Hidden GPUI receiver workflow failed: '+status)
    const log=rc.state()
    assert.equal(log.frames,Math.round(1.7*48000))
    assert.equal(log.actions.filter(a=>a==='Stop').length,4)
    assert.equal(log.loads,3);assert.equal(log.mediaPathOpaque,true);assert.equal(log.state,'STOPPED')
    fs.writeFileSync(path.join(out,'soap-receipt.json'),JSON.stringify(log,null,2))
  }finally{await rc.close()}
})().catch(e=>{console.error(e);process.exitCode=1})
