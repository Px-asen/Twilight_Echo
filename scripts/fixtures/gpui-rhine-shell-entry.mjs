
// Mount the original terminal as a body-level overlay, just like ExperienceView's
// Teleport. Keep the shipping app, its theme cascade and its Pinia stores alive.
import { createApp, h, reactive } from 'vue'
import ExperienceConsole from '@renderer/components/experience/ExperienceConsole.vue'
window.openReferenceConsole = (tone, managePlugins = true) => {
  const host = document.createElement('div')
  host.style.cssText = 'position:fixed;inset:0;z-index:1500'
  document.body.appendChild(host)
  const state = reactive({panel:'settings', tone})
  const app = createApp({render:()=>h(ExperienceConsole,{
    panel:state.panel, tone:state.tone, managePlugins,
    onNavigate:panel=>{state.panel=panel}, onClose:()=>{app.unmount();host.remove()}
  })})
  app.use(document.querySelector('#app').__vue_app__.config.globalProperties.$pinia)
  app.mount(host)
}
