// Bundled only into tests. Install through each program's normal plugin discovery.
export async function activate(ctx) {
  const register = (p) => ctx.twilight.providers.register({ capabilities: ['login'], ...p })
  const profile = {
    nickname: 'Harbor Listener',
    userId: 81023,
    signature: '听潮，也听旧唱片。',
    follows: 12,
    followeds: 34
  }
  const account = (loggedIn) => ({ loggedIn, profile: loggedIn ? profile : null })
  let server = false,
    qr = false,
    wave = 0,
    polls = 0,
    official = false,
    cancelled = false
  await register({
    id: 'harbor-server',
    name: 'Harbor Server',
    ui: {
      icon: 'pi pi-server',
      color: '#428679',
      description: '连接你的音乐服务器',
      authType: 'settings'
    },
    async checkLogin() {
      return account(server)
    },
    async loginWithServer(url, name, password) {
      if (
        url !== 'https://music.example.test/jellyfin' ||
        name !== 'listener' ||
        password !== 'demo-only'
      )
        return { loggedIn: false }
      server = true
      return account(true)
    },
    async logout() {
      server = false
    }
  })
  await register({
    id: 'harbor-scan',
    name: 'Tide Radio',
    ui: {
      icon: 'pi pi-qrcode',
      color: '#53789f',
      description: '用手机连接 Tide Radio',
      authType: 'qr',
      loginInstructions: '使用 Tide Radio 扫码连接',
      qrStatusCodes: { waiting: 10, scanned: 11, expired: 12, denied: 13, success: 14 },
      loginExtraActions: [
        { label: '使用官方网页登录', icon: 'pi pi-external-link', method: 'openOfficialLogin' }
      ]
    },
    async checkLogin() {
      return account(qr)
    },
    async getQrLogin() {
      wave++
      polls = 0
      return { key: 'demo-key-' + wave, qrContent: 'https://music.example.test/tide/' + wave }
    },
    async checkQrLogin(key) {
      if (key !== 'demo-key-' + wave) return { code: 13 }
      polls++
      if (wave === 1) return { code: 12 }
      if (polls === 1) return { code: 11 }
      qr = true
      return { code: 14 }
    },
    async openOfficialLogin(_context) {
      qr = true
      return account(true)
    },
    async logout() {
      qr = false
    }
  })
  await register({
    id: 'harbor-pass',
    name: 'Lighthouse',
    ui: {
      icon: 'pi pi-compass',
      color: '#a07e4d',
      description: '在官方窗口授权',
      loginExtraActions: [
        {
          label: '官方授权',
          icon: 'pi pi-external-link',
          method: 'openOfficialLogin',
          primary: true
        }
      ]
    },
    async checkLogin() {
      return account(official)
    },
    async openOfficialLogin({ signal }) {
      return new Promise((resolve, reject) => {
        const stop = () => {
          cancelled = true
          clearTimeout(timer)
          reject(new Error('窗口已关闭'))
        }
        const timer = setTimeout(() => {
          signal?.removeEventListener('abort', stop)
          official = true
          resolve(account(true))
        }, 1800)
        signal?.addEventListener('abort', stop, { once: true })
      })
    },
    async getProfile() {
      return { cancelled, official }
    },
    async logout() {
      official = false
    }
  })
  await register({
    id: 'harbor-config',
    name: 'Plugin Settings',
    ui: {
      icon: 'pi pi-sliders-h',
      authType: 'settings',
      loginInstructions: '在连接设置中配置平台'
    },
    async checkLogin() {
      return account(false)
    }
  })
  await register({
    id: 'harbor-device',
    name: 'Tide Device',
    ui: { icon: 'pi pi-desktop', authType: 'qr', showBrowserButton: true },
    async checkLogin() {
      return account(false)
    },
    async getQrLogin() {
      return { key: 'synthetic-device', qrContent: 'https://music.example.test/activate' }
    },
    async checkQrLogin() {
      return { code: 801 }
    }
  })
}
