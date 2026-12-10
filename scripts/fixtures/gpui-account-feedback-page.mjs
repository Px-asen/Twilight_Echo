// Focused renderer reference: the real Vue account page and ProviderStore,
// with only their portable-core and NCM boundaries replaced for this local provider.
import { createApp, h, ref } from 'vue'
import LoginPage from '@renderer/components/LoginPage.vue'
import '@renderer/assets/base.css'
import 'primeicons/primeicons.css'
import { TWILIGHT_DEFAULT_THEME, createThemeAccentTokenOverrides, themeTokensToCssVariables } from '@account-shared/theme.ts'
import { resolveAppAccentColor } from '@account-shared/appAccent.ts'
const tokens = TWILIGHT_DEFAULT_THEME.variants.dark.tokens
const tone = themeTokensToCssVariables({...tokens,...createThemeAccentTokenOverrides(resolveAppAccentColor('blue'), 'dark', tokens['surface.app'])})
for(const [k,v] of Object.entries(tone))document.documentElement.style.setProperty(k,v,'important')
const visible = ref(true)
createApp({ render: () => visible.value ? h(LoginPage, { onLoginSuccess: () => { visible.value = false } }) : h('div', 'returned') }).mount('#app')
