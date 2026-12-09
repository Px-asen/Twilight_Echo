import {createApp,h,ref,nextTick} from 'vue'
import {createPinia,setActivePinia} from 'pinia'
import {TWILIGHT_DEFAULT_THEME,themeTokensToCssVariables,createThemeAccentTokenOverrides} from '@source-shared/theme.ts'
import {resolveAppAccentColor} from '@source-shared/appAccent.ts'
import LoginPage from '@renderer/components/LoginPage.vue'
import StreamingLibrary from '@renderer/components/StreamingLibrary.vue'
import StreamingSearch from '@renderer/components/StreamingSearch.vue'
import {installMusicCoreFixture} from '@renderer/components/musicCore.fixture.mjs'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import '@renderer/assets/icon-fonts.ts'
window.ready=(async()=>{
 const base=TWILIGHT_DEFAULT_THEME.variants.dark.tokens;for(const[k,v]of Object.entries(themeTokensToCssVariables({...base,...createThemeAccentTokenOverrides(resolveAppAccentColor('blue'),'dark',base['surface.app'])})))document.documentElement.style.setProperty(k,v);
 window.api??={};const pinia=createPinia();setActivePinia(pinia);await installMusicCoreFixture({revision:1,authoritative:[],localTracks:[]});
 const original=window.api.core.request;
 window.api.core.request=async(s,r)=>['providers.list','providers.call'].includes(r.name)?await window.wire(r.name,r.payload):original(s,r);
 const page=ref('login'),gen=ref(1),id=await window.wire('source'),label=id==='jellyfin'?'Jellyfin':'Navidrome',rows=ref([]),lib=ref({}),current=ref(null),profile=ref(null);
 window.showLogin=()=>{page.value='login';gen.value++};
 window.showLibrary=async()=>{profile.value=await window.wire('profile');lib.value=await window.wire('library');page.value='library';await nextTick()};
 window.search=async()=>{rows.value=(await window.wire('search')).items;page.value='rows';await nextTick()};
 const play=async(t)=>{if(await window.wire('play',{id:t.id,title:t.title,artist:t.artist,source:t.source})){current.value=t;window.selected=t.id.endsWith('r106')&&t.artist==='林澄'}};
 createApp({render:()=>page.value==='login'?h(LoginPage,{key:gen.value,forceProfile:true,initialProviderId:id}):page.value==='library'?h(StreamingLibrary,{isLoggedIn:true,providerLabel:label,profile:profile.value,profileSignature:'',likedSummary:{name:'',trackCount:0,cover:null},libraryLoaded:true,userPlaylistEntries:lib.value.playlists,showSocialStats:false,showFeatureCards:false,showLikedPanel:false,activeProvider:id,availableProviders:[{id,name:label,icon:'pi pi-server',loggedIn:true}]}):h(StreamingSearch,{searchType:'songs',searchResults:rows.value,searchPlaylistsResults:[],searchArtistsResults:[],searchTotal:rows.value.length,searchOffset:0,searchLoading:false,searchError:'',currentTrack:current.value,trackActivationMode:'singleClick',likingTracks:new Set(),isTrackLiked:()=>false,formatTime:()=> '0:02',onSearchTrackClick:play,onSearchTrackActivate:play})}).use(pinia).mount('#app')
})()
