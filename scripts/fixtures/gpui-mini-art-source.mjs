import { createApp } from 'vue'
import Mini from '@renderer/mini-player/MiniPlayerApp.vue'
import {EMPTY_MINI_PLAYER_STATE,DEFAULT_MINI_PLAYER_SETTINGS} from '@fixture-shared/miniPlayer.ts'
import '@renderer/assets/base.css'
const listeners={}, commands=[]
const state=(id,url)=>({...EMPTY_MINI_PLAYER_STATE,track:{id,title:'Signal '+id,artist:'Meridian Radio',album:'Form',cover:url},isPlaying:true,duration:100,currentTime:10,queueLength:3,queueIndex:0,dominantColor:'#484d68'})
const mini={getBootstrap:()=>Promise.resolve({settings:DEFAULT_MINI_PLAYER_SETTINGS,state:state('A',window.jackets[0]),motionPreference:'off'}),returnToMain(){commands.push('return')}}
for(const key of ['State','Settings','MotionPreference'])mini['on'+key]=f=>{listeners[key]=f;return ()=>{}}
window.api={miniPlayer:mini}
window.fixture={push:(id,i,mode)=>{listeners.MotionPreference(mode);listeners.State(state(id,window.jackets[i]||null));return true},lock:()=>{listeners.Settings({...DEFAULT_MINI_PLAYER_SETTINGS,positionLocked:true});return true},commands}
createApp(Mini).mount('#app')
