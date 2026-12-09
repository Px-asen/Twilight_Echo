// Test-only boundary for the real sandbox worker: the production gateway, SSE
// parsers, abort signals, Message bridge and storage run without a network.
// Only the final model response byte stream is supplied by this fixture.
let toolOffered = false
globalThis.fetch = async (url, init = {}) => {
  if (!String(url).startsWith('https://model-fixture.invalid/v1/')) throw Error('fixture forbids external connections')
  const text = value => new Response(new TextEncoder().encode(value))
  if (url.endsWith('/models')) return text(JSON.stringify({data:[{id:'chat-fixture'}]}))
  const body=JSON.parse(init.body)
  function sse(...events) {
    return text(events.map(e=>'data: '+JSON.stringify(e)+'\n\n').join('')+'data: [DONE]\n\n')
  }
  if (body.model==='wait-fixture')return new Promise((_,reject)=>{
    init.signal.addEventListener('abort',()=>reject(init.signal.reason),{once:true})
  })
  if (body.model==='tool-fixture' && !toolOffered) {
    toolOffered = true
    return sse({choices:[{delta:{tool_calls:[{index:0,id:'write1',function:{name:'update_app_settings',arguments:'{"patch":{"locale":"en"},"reason":"fixture"}'}}]}}]})
  }
  if(url.endsWith('/chat/completions'))return sse({choices:[{delta:{content:'夜航 🎵'}}],usage:{prompt_tokens:7,completion_tokens:2}})
  if(url.endsWith('/responses'))return sse({type:'response.output_text.delta',delta:'回应 🎵'},{type:'response.completed',response:{usage:{input_tokens:9,output_tokens:3}}})
  if(url.endsWith('/messages'))return sse({type:'message_start',message:{usage:{input_tokens:5}}},{type:'content_block_delta',delta:{type:'text_delta',text:'声波 🎵'}},{type:'message_delta',usage:{output_tokens:4}},{type:'message_stop'})
  throw Error('Unexpected model endpoint: '+url)
}
export { activate, deactivate } from './gateway.mjs'
