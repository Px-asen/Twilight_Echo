import {createApp,h,shallowRef} from 'vue'
import QueueWorkspaceDialog from '@renderer/components/player-bar/QueueWorkspaceDialog.vue'
import NativeDialogTransition from '@renderer/components/NativeDialogTransition.vue'
import {createCorePlayerPersonal} from '@renderer/stores/player/corePlayerPersonal.ts'
import {CoreWorkspaceService} from '@core/workspace/service.ts'
const envelope=()=>JSON.parse(localStorage.getItem('qws-fixture-v1'))
let seq=0;const state=shallowRef(null)
localStorage.setItem('qws-fixture-v1',JSON.stringify({version:2,revision:0,savedAt:'2026-12-01T01:00:00Z',data:window.queueFixture}))
const service=new CoreWorkspaceService({
 now:()=>Date.now(),newId:()=> 'source-'+(++seq),timers:{setTimeout,clearTimeout},
 changed(){state.value={phase:'ready',epoch:'comparison',workspaceRevision:service.getRevision(),workspaceContentRevision:service.getContentRevision()}},
 repository:{loadQueueWorkspace:async()=>envelope(),saveQueueWorkspace:async(data,revision)=>{if(revision!==envelope().revision)throw Error('old revision');const v={version:2,revision:revision+1,savedAt:new Date().toISOString(),data};localStorage.setItem('qws-fixture-v1',JSON.stringify(v));return v}},
 failed(e){throw e},capture(){throw Error('capture outside reference')},restore(){throw Error('restore outside reference')}
})
window.boot=async()=>{await service.initialize();const core={state,query:async(method,input)=>{if(method==='workspace.state')return service.state();if(method==='workspace.sessions')return service.sessions(input);if(method==='workspace.history')return service.history(input);throw Error('unknown query '+method)},command:async(method,payload)=>{if(method==='workspace.edit')return service.edit(payload);if(method==='lifecycle.flush')return;throw Error('unknown command '+method)}}
 const {queueWorkspace:workspace,queueSessions:controller}=createCorePlayerPersonal(core,e=>{throw e})
 const open=document.getElementById('opener');open.onclick=()=>controller.show('sessions')
 createApp({render:()=>h(NativeDialogTransition,null,{default:()=>controller.open.value?h(QueueWorkspaceDialog,{workspace,controller,queueLength:12,canUndo:false,undoLabel:'',undo:()=>false,onClose:()=>controller.open.value=false}):null})}).mount('#app')
 window.queueState=()=>({sessions:workspace.sessions.value.length,history:workspace.history.value.length,open:controller.open.value});open.focus()
};window.boot().catch(e=>document.getElementById('error').textContent=e.stack)
