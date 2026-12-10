import {createApp,h,ref} from 'vue'
import Home from '@renderer/components/StreamingHome.vue'
import '@renderer/assets/base.css'
import 'primeicons/primeicons.css'
import {TWILIGHT_DEFAULT_THEME,createThemeAccentTokenOverrides,themeTokensToCssVariables} from '@shared-fixture/theme.ts'
import {resolveAppAccentColor} from '@shared-fixture/appAccent.ts'
import {activate} from '@flow-provider'
// The isolated full-shell fixture is fixed at Wednesday November 25.
const SystemDate=Date
window.Date=class FixtureDate extends SystemDate{constructor(...args){super(...(args.length?args:['2026-11-25T14:30:00+08:00']))}static now(){return SystemDate.parse('2026-11-25T14:30:00+08:00')}}
function tone(t){document.documentElement.dataset.theme=t;const token=TWILIGHT_DEFAULT_THEME.variants[t].tokens;for(const [k,v]of Object.entries(themeTokensToCssVariables({...token,...createThemeAccentTokenOverrides(resolveAppAccentColor('blue'),t,token['surface.app'])})))document.documentElement.style.setProperty(k,v,'important')};tone('pureWhite')
const show=ref(true),sparse=ref(false),opened=ref('');let provider
async function mount(){
 await activate({twilight:{providers:{register:p=>{provider=p}}}})
 const recSections=await Promise.all(provider.ui.streamingSections.map(async s=>({...s,key:s.id,tracks:await provider[s.method]()})))
 if(window.flowStationEmpty){for(const s of recSections){if(s.key!=='daily')s.tracks=s.tracks.map(t=>({...t,cover:null,coverSmall:null,coverSource:null,coverSmallSource:null}))}}
 const events=[];if(window.flowCredits){const t=recSections[0].tracks[0];t.artists=[{name:'Meridian Ensemble'},{name:'Helena Tide',id:'credit-42'}]}
 const playlists=await provider.fetchRecommendPlaylists()
 createApp({render(){return show.value?h(Home,{providerLabel:provider.name,providerColor:provider.ui.color,presentation:window.flowMode==='presentation'?provider.ui.streamingHome:undefined,isLoggedIn:true,recsLoading:false,recsError:'',recSections:sparse.value?recSections.slice(0,1):recSections,recommendPlaylists:playlists,onPlayStream:key=>events.push({type:'stream',key}),onOpenArtist:(track,artist)=>{events.push({type:'artist',track:track.id,artist});show.value=false},onPlayTrack:(track,rows)=>{events.push({type:'play',track:track.id,total:rows.length})},onOpenRecSection:section=>{opened.value=section.key;show.value=false},onOpenPlaylist:p=>{opened.value=p.id;show.value=false}}):h('button',{id:'back',onClick:()=>{show.value=true}},'返回')}}).mount('#app')
 window.flowFixture={tone,events:()=>events,sparse:()=>{sparse.value=true},opened:()=>opened.value}
}
mount()
