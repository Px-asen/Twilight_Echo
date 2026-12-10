import test from 'node:test'
import assert from 'node:assert/strict'
import { createGateway } from '../echo-assistant/gateway.mjs'
import { createHistory } from '../echo-assistant/agent/history.mjs'
import { createUsageTracker } from '../echo-assistant/agent/usage.mjs'
import { adaptLibrary } from '../echo-assistant/agent/library.mjs'
import { scanLibrary } from '../echo-assistant/agent/scans.mjs'

function store() {
  const map=new Map()
  return { async get(k){return structuredClone(map.get(k))},async set(k,v){map.set(k,structuredClone(v))} }
}

test('private sessions keep independent writes, image redaction, the latest 400 messages and 60-entry list',async()=>{
  const storage=store(), history=createHistory({storage})
  const sessions=await Promise.all(Array.from({length:61},()=>history.createSession()))
  await Promise.all(sessions.slice(0,2).map((s,i)=>history.saveSession({...s,title:'Session '+i,
    messages:[...Array.from({length:401},(_,j)=>({role:'user',content:String(j)})),{role:'user',content:[{type:'image',dataUrl:'data:omitted'}]}]})))
  const cold=createHistory({storage})
  assert.equal((await cold.listSessions()).length,60)
  for(const [i,s] of sessions.slice(0,2).entries()){
    const r=await cold.loadSession(s.id);assert.equal(r.title,'Session '+i);assert.equal(r.messages.length,400)
    assert.deepEqual(r.messages.at(-1),{role:'user',hadImage:true,content:[{type:'text',text:'[图片已省略]'}]})
  }
  await cold.deleteSession(sessions[0].id);assert.equal(await cold.loadSession(sessions[0].id),null)
  assert.equal((await cold.loadSession(sessions[1].id)).title,'Session 1')
  await assert.rejects(cold.deleteSession('../x'),/无效/)
})

test('GPUI paginated arrays produce honest totals, metadata and query results',async()=>{
  const list=Array.from({length:425},(_,i)=>({id:String(i),artist:i%2?'A':'B',genre:'Jazz',title:'L '+i,
    codec:'FLAC',bitsPerSample:24,sampleRate:96000,coverRef:'cover',duration:i}))
  const calls=[]
  const api=adaptLibrary({async queryTracks({offset,limit}){calls.push(offset);return list.slice(offset,offset+limit)}})
  const result=await scanLibrary({library:api,kind:'quality'})
  assert.deepEqual(calls,[0,200,400]);assert.equal(result.scanned,425);assert.equal(result.libraryTotal,425)
  assert.equal(result.lossless,425);assert.equal(result.missingCover,0);assert.equal(result.missingBpm,null)
  assert.equal(result.coverage.bpm,null);assert.equal(result.freshnessUnknown,true)
  const bounded=await scanLibrary({library:api,kind:'quality',maxPages:1})
  assert.equal(bounded.complete,false);assert.equal(bounded.scanned,200);assert.equal(bounded.libraryTotal,null)
  const selected=await api.queryTracks({artist:'a',sort:'duration',direction:'desc',offset:2,limit:2})
  assert.equal(selected.total,212);assert.deepEqual(selected.tracks.map(x=>x.id),['419','417'])
  await assert.rejects(api.patchTracks([{id:'0',patch:{lyrics:'text'}}]),/不能写入/)
})

test('usage records all concurrent calls and totals are private and persistent',async()=>{
  const storage=store(), meter=createUsageTracker({storage})
  await Promise.all(Array.from({length:16},()=>meter.record({profileId:'solo',model:'fixture',usage:{inputTokens:100,outputTokens:50},pricing:{inputPerMillion:1,outputPerMillion:2}})))
  const u=await createUsageTracker({storage}).summary()
  assert.deepEqual([u.calls,u.inputTokens,u.outputTokens,u.cost],[16,1600,800,0.0032])
})

test('a simulated provider tool request cannot write before user confirmation',async(t)=>{
  const settings=store(),storage=store(),events=[],writes=[]
  const context={settings,storage,logger:{info(){},warn(){},error(){}},twilight:{
    experience:{emit:(_,v)=>events.push(v)},library:{},
    player:{},appSettings:{async update(patch){writes.push(patch);return patch}}}}
  const gateway=createGateway(context)
  const until=async(fn)=>{for(let i=0;i<100;i++){const found=fn();if(found)return found;await new Promise(r=>setTimeout(r,10))}throw Error('timed out')}
  const response=payload=>new Response('data: '+JSON.stringify(payload)+'\n\ndata: [DONE]\n\n')
  let calls=0
  t.mock.method(globalThis,'fetch',async()=>{
    calls++
    if(calls===1)return response({choices:[{delta:{tool_calls:[{index:0,id:'card-1',function:{name:'update_app_settings',arguments:JSON.stringify({patch:{locale:'en'},reason:'test'})}}]}}]})
    return response({choices:[{delta:{content:'已处理'}}],usage:{prompt_tokens:4,completion_tokens:1}})
  })
  try {
    await gateway.initialize()
    await gateway.handleRequest({type:'profile.save',profile:{id:'fixture',protocol:'openai-chat',model:'fixture',baseUrl:'https://offline.invalid/v1',apiKey:'not-a-secret'}})
    const sent=await gateway.handleRequest({type:'chat.send',text:'测试确认'})
    const card=await until(()=>events.find(v=>v.type==='card'))
    assert.deepEqual(writes,[])
    assert.equal((await gateway.handleRequest({type:'session.load',id:sent.sessionId})).run.phase,'confirming')
    await gateway.handleRequest({type:'chat.confirm',cardId:card.card.id,approved:false})
    const done=await until(()=>events.find(v=>v.type==='done'))
    assert.equal(done.run.phase,'done');assert.equal(done.run.hadWrites,false);assert.deepEqual(writes,[])
    assert.equal(done.session.messages.at(-1).content[0].text,'已处理')
  } finally {await gateway.dispose()}
})
