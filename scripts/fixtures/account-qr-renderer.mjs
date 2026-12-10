import {createApp,h,ref} from 'vue'
import {createPinia,setActivePinia} from 'pinia'
import {TWILIGHT_DEFAULT_THEME,themeTokensToCssVariables,createThemeAccentTokenOverrides} from '@source-shared/theme.ts'
import {resolveAppAccentColor} from '@source-shared/appAccent.ts'
import LoginPage from '@renderer/components/LoginPage.vue'
import {installMusicCoreFixture} from '@renderer/components/musicCore.fixture.mjs'
import '@renderer/assets/base.css'
import '@renderer/assets/primeicons.css'
import '@renderer/assets/icon-fonts.ts'
window.ready=(async()=>{
 const base=TWILIGHT_DEFAULT_THEME.variants.dark.tokens;for(const[k,v]of Object.entries(themeTokensToCssVariables({...base,...createThemeAccentTokenOverrides(resolveAppAccentColor('blue'),'dark',base['surface.app'])})))document.documentElement.style.setProperty(k,v)
 window.api??={};const pinia=createPinia();setActivePinia(pinia);await installMusicCoreFixture({revision:1,authoritative:[],localTracks:[]});
 const original=window.api.core.request;window.api.core.request=async(s,r)=>['providers.list','providers.call'].includes(r.name)?await window.wire(r.name,r.payload):original(s,r);
 const generation=ref(0),provider=await window.wire('source');window.reopen=()=>{generation.value++};
 createApp({render:()=>h(LoginPage,{key:generation.value,initialProviderId:provider,forceProfile:true})}).use(pinia).mount('#app')
})()
