import { connectExperience } from './bridge.js'
const kind=document.body.dataset.kind
const state=window.probe={ready:false,kind,count:0,appearance:null,denied:false,persisted:false}
try {
  const client=await connectExperience()
  client.on('appearance',value=>{state.appearance=value;document.body.dataset.theme=value.theme;document.querySelector('#theme').textContent=value.theme})
  state.capabilities=await client.call('host.capabilities')
  const saved=await client.call('preferences.read')
  state.count=Number(saved[kind]||0)
  try {await client.call('player.pause')} catch(error){state.denied=/denied|permission|权限/i.test(error.message)}
  const draw=()=>{document.querySelector('#count').textContent=state.count}
  draw()
  document.querySelector('#increment').onclick=async()=>{
    const current=await client.call('preferences.read')
    state.count++;await client.call('preferences.write',{value:{...current,[kind]:state.count}})
    draw();state.persisted=true
  }
  document.querySelector('#exit').onclick=()=>client.call('host.exit')
  document.querySelector('#status').textContent='已连接 · 修改通过宿主保存'
  state.ready=true
} catch(error) {state.error=error.message;document.querySelector('#status').textContent=error.message}
