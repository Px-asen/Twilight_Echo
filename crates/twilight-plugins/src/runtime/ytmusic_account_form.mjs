// Embedded into the pinned YouTube provider. No host, file, network or process access.
export function makeYouTubeAccountSettings(api) {
  return async function accountSettings(values) {
    let message = ''
    if (values && values.source !== 'settingsPanel') {
      const raw = String(values.cookie || '').trim()
      const id = String(values.clientId || '').trim()
      const secret = String(values.clientSecret || '').trim()
      if ((id || secret) && !(id && secret)) throw new Error('请同时填写 OAuth 客户端 ID 和密钥')
      if (!raw && !id) throw new Error('请填写 Cookie 或高级 OAuth client 信息')
      if (raw) {
        const cookie = api.normalizeCookieInput(raw)
        if (!cookie || !api.getSapisid(cookie)) throw new Error('Cookie 缺少必要的账户字段')
        await api.saveCookie(cookie)
        await api.invalidateSessionCaches()
      }
      if (id && secret) await api.saveOAuthClient({ client_id: id, client_secret: secret })
      message = '已保存账号设置'
    }
    const form = {
      kind: 'settings-form',
      submitCommand: api.command,
      notice: (await api.getSettingsHelp()).split('\n').slice(0, 3).join('\n'),
      fields: [
        { key: 'cookie', type: 'secret', label: '账号 Cookie', value: '', placeholder: '留空保留当前配置' },
        { key: 'clientId', type: 'text', label: 'OAuth 客户端 ID', value: '' },
        { key: 'clientSecret', type: 'secret', label: 'OAuth 客户端密钥', value: '', placeholder: '留空保留当前配置' }
      ]
    }
    return message ? { message, form } : form
  }
}
