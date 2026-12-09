import {test} from 'node:test'
import assert from 'node:assert/strict'
import {activate} from '../../plugins/compat/powerpulse/index.mjs'
async function boot(saved={}) {
  const values=new Map(Object.entries(saved)), commands=new Map(), entries=[], notices=[]
  let request
  await activate({settings:{get:k=>values.get(k),set:(k,v)=>values.set(k,v)},twilight:{
    ui:{onCommand:(id,h)=>commands.set(id,h),register:e=>entries.push(e),notify:n=>notices.push(n)},
    experience:{onRequest:fn=>{request=fn}}
  }})
  return {entries,notices,values,command:(p)=>commands.get('powerpulse.overview')(p),request:(refresh=false)=>request({command:'powerpulse.overview',args:[{refresh}]}),toast:()=>commands.get('powerpulse.toast')()}
}
test('PowerPulse compatibility: explicit consent gates all readings, refresh bypasses the cache, empty/failed states never fabricate batteries',async()=>{
  const api=await boot()
  let n=0
  const result=()=>({devices:[{id:'system',kind:'system',charging:false,plugged:true,name:'PC',level:5},{id:'bt-0',kind:'bluetooth',name:'Headphones',level:18}],updatedAt:'2026-12-02T08:00:00.000Z'})
  globalThis.__twilight_read_powerpulse=async()=>{n++;return JSON.stringify(result())}
  try {
    assert.deepEqual(api.entries.map(x=>x.kind),['titleBarButton','settingsPanel','playerBarButton'])
    assert.match((await api.request()).error,/尚未允许/); assert.equal(n,0)
    const approved=await api.command({readBattery:'true',lowThreshold:'20',showSystem:'on',intervalSec:'60'})
    assert.equal(n,1);assert.deepEqual(approved.form.devices.map(d=>[d.level,d.low]),[[5,false],[18,true]])
    await api.request();assert.equal(n,1);await api.request(true);assert.equal(n,2)
    const reload=await boot(Object.fromEntries(api.values));assert.equal((await reload.request()).config.intervalSec,60)
    await api.toast();assert.equal(api.notices[0].kind,'warning')
    globalThis.__twilight_read_powerpulse=async()=>JSON.stringify({devices:[],updatedAt:'2026-12-02T08:00:00.000Z'});assert.deepEqual((await api.request(true)).devices,[])
    globalThis.__twilight_read_powerpulse=async()=>JSON.stringify({error:'Windows 拒绝读取蓝牙电量'});assert.equal((await api.request(true)).error,'Windows 拒绝读取蓝牙电量')
    const revoke=await api.command({readBattery:'false'});assert.match(revoke.form.error,/尚未允许/)
    assert.match((await api.request(true)).error,/尚未允许/)
  }finally {delete globalThis.__twilight_read_powerpulse}
})
test('revoking access also discards a read that was already in flight',async()=>{
  const api=await boot({config:{readBattery:true}})
  let deliver
  globalThis.__twilight_read_powerpulse=()=>new Promise(resolve=>{deliver=resolve})
  try{
    const pending=api.request(true)
    await api.command({readBattery:false})
    deliver(JSON.stringify({devices:[{kind:'system',name:'old',level:63}],updatedAt:new Date().toISOString()}))
    const actual=await pending
    assert.deepEqual(actual.devices,[]);assert.match(actual.error,/尚未允许/)
  }finally {delete globalThis.__twilight_read_powerpulse}
})
