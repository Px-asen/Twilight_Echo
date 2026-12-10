export async function activate(ctx) {
  let polls = 0
  await ctx.twilight.providers.register({
    id: 'tide-motion', name: 'Tide Radio', capabilities: ['login'],
    ui: { icon: 'pi pi-qrcode', color: '#53789f', description: '用手机连接 Tide Radio', authType: 'qr',
      loginInstructions: '使用 Tide Radio 扫码连接', qrStatusCodes: { waiting: 10, scanned: 11, expired: 12, denied: 13, success: 14 } },
    async checkLogin() { return { loggedIn: false, profile: null } },
    async getQrLogin() { polls = 0; return { key: 'tide-visual', qrContent: 'https://music.example.test/tide/1' } },
    async checkQrLogin() { return { code: ++polls >= 1 ? 11 : 10 } }
  })
}
