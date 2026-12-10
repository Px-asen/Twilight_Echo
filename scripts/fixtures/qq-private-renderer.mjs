import {createApp,h,ref,nextTick} from 'vue'
import {createPinia,setActivePinia} from 'pinia'
import {TWILIGHT_DEFAULT_THEME,themeTokensToCssVariables,createThemeAccentTokenOverrides} from '@source-shared/theme.ts'
import {resolveAppAccentColor} from '@source-shared/appAccent.ts'
import StreamingLibrary from '@renderer/components/StreamingLibrary.vue'
import StreamingDetailStage from '@renderer/components/streaming-page/StreamingDetailStage.vue'
import {installMusicCoreFixture} from '@renderer/components/musicCore.fixture.mjs'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import '@renderer/assets/icon-fonts.ts'
window.ready=(async()=>{
 const base=TWILIGHT_DEFAULT_THEME.variants.dark.tokens;for(const[k,v]of Object.entries(themeTokensToCssVariables({...base,...createThemeAccentTokenOverrides(resolveAppAccentColor('blue'),'dark',base['surface.app'])})))document.documentElement.style.setProperty(k,v)
 window.api??={};const pinia=createPinia();setActivePinia(pinia);await installMusicCoreFixture({revision:1,authoritative:[],localTracks:[]});
 const original=window.api.core.request;window.api.core.request=async(s,r)=>r.name==='providers.list'?{ok:true,value:await window.wire('providers')}:original(s,r);
 const library=await window.wire('library'),profile=await window.wire('profile'),card=ref(null),rows=ref([]),current=ref(null);
 const open=async c=>{rows.value=await window.wire('members',String(c.id));card.value=c;await nextTick()};
 const play=async r=>{const id=String(r.id);if(await window.wire('play',{id,playlist:String(card.value.id)})){current.value=id;window.selected=id}};
 window.backToLibrary=()=>{card.value=null};
 createApp({render:()=>!card.value?h(StreamingLibrary,{isLoggedIn:true,profile,providerLabel:'QQ 音乐',profileSignature:'',likedSummary:library.likedPlaylist,libraryLoaded:true,userPlaylistEntries:library.playlists,showSocialStats:false,showFeatureCards:false,showLikedPanel:true,activeProvider:'qq',availableProviders:[{id:'qq',name:'QQ 音乐',icon:'pi pi-music',loggedIn:true}],onOpenLikedTracks:()=>open(library.likedPlaylist),onPlayLikedSongs:async()=>{await open(library.likedPlaylist);await play(rows.value[0]);window.favoritePlayed=true},onOpenPlaylist:open}):h(StreamingDetailStage,{kind:'playlist',title:card.value.name,trackCountLabel:rows.value.length+' 首',tracks:rows.value,totalTracks:rows.value.length,duration:rows.value.length,isExternal:true,showTrackLikes:false,currentTrackId:current.value,trackActivationMode:'singleClick',isSelected:()=>false,isTrackLiked:()=>false,isLiking:()=>false,formatTime:()=> '0:01',onPlayTrack:play,onTrackClick:play})}).use(pinia).mount('#app')
})()
