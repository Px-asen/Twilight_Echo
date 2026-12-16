// GPUI adapter for the pinned QQ Music 0.3.2 entry. The names below share its module scope.
const QR_ERRORS = {
  ticket: '未收到完整的 QQ 音乐登录凭据，请刷新二维码后重新扫码',
  login: 'QQ 音乐登录请求失败，请查看手机端提示后重新扫码',
  profile: 'QQ 音乐账号验证失败，请检查网络后重新扫码',
  save: '无法保存 QQ 音乐登录信息，请检查本机存储空间后重试',
  rejected: '手机端未批准本次登录，请确认后重新扫码',
  listener: 'QQ 音乐二维码连接已断开，请刷新二维码后重试'
}

// QuickJS exposes the original JSON token. Some music IDs exceed Number.MAX_SAFE_INTEGER.
function reviveQrNumber(key, value, context) {
  return typeof value === 'number' && !Number.isSafeInteger(value) ? context.source : value
}

function qrTicket(payload) {
  const field = (...names) => {
    for (const name of names) {
      const value =
        nativeCredentialValue(payload?.cookies?.[name]) || nativeCredentialValue(payload?.[name])
      if (value) return value
    }
    return ''
  }
  const uin = normalizeUin(field('str_musicid', 'qqmusic_uin', 'uin', 'musicid'))
  const token = field('qqmusic_key', 'qm_keyst', 'musickey')
  if (!uin || uin.length > 20 || !token || /[;\r\n]/.test(token)) return null
  return { uin, token, loginType: field('tmeLoginType', 'loginType') === '1' ? 1 : 6 }
}

async function checkQrLogin(key) {
  await assertConsent()
  if (typeof key !== 'string' || !key.trim()) throw new Error('QQ 二维码 key 无效')
  const session = qrSessions.get(key.trim())
  if (!session) return { code: 65, message: '二维码不存在或已过期' }
  if (session.state === 'exchanging') return { code: 67, message: '正在建立登录会话' }
  if (session.state === 'success') {
    closeQrSession(session.key)
    return { code: 0, message: '登录成功' }
  }
  if (session.state === 'ticket' && Date.now() >= session.ticketDeadline) failQr(session, 'ticket')
  if (session.state === 'failed') {
    closeQrSession(session.key)
    return { code: 502, message: session.errorMessage }
  }
  if (session.state === 'expired' || Date.now() >= session.expiresAt) {
    closeQrSession(session.key)
    return { code: 65, message: '二维码已过期' }
  }
  if (session.state === 'ticket') return { code: 67, message: '正在接收登录凭据' }
  if (session.state === 'scanned') return { code: 67, message: '已扫描二维码' }
  return { code: 66, message: '等待扫描二维码' }
}

function listening(session) {
  return session && ['connecting', 'waiting', 'scanned', 'ticket'].includes(session.state)
}

function handleNativeQrListenerFailure(key) {
  const session = qrSessions.get(key)
  if (listening(session)) failQr(session, session.state === 'ticket' ? 'ticket' : 'listener')
}

function failQr(session, stage, error) {
  if (qrSessions.get(session.key) !== session) return
  const code =
    Number.isSafeInteger(error?.businessCode) && error.businessCode !== 0
      ? `业务码 ${error.businessCode}`
      : Number.isInteger(error?.httpStatus)
        ? `HTTP ${error.httpStatus}`
        : ''
  session.state = 'failed'
  session.errorMessage = QR_ERRORS[stage] + (code ? `（${code}）` : '')
  logWarn(`QQ native QR failed: ${stage} ${code}`)
  session.listener?.close()
}

function handleNativeQrEvent(key, event) {
  const session = qrSessions.get(key)
  if (!listening(session)) return
  const type = String(event?.type || '')
    .trim()
    .toLowerCase()
  if (
    Date.now() >= session.expiresAt ||
    ['expired', 'timeout', 'cancel', 'canceled'].includes(type)
  ) {
    session.state = 'expired'
    session.listener?.close()
    return
  }
  if (['failed', 'loginfailed', 'error'].includes(type)) return failQr(session, 'rejected')
  if (session.state === 'ticket' && Date.now() >= session.ticketDeadline)
    return failQr(session, 'ticket')
  if (['scanned', 'scan', 'scanning'].includes(type) && session.state !== 'ticket')
    session.state = 'scanned'
  if (!['cookies', 'authorized', 'login', 'success'].includes(type)) return
  const ticket = qrTicket(event.payload)
  if (!ticket) {
    // Phone approval may be followed by a separate cookies publication.
    if (type === 'cookies') return failQr(session, 'ticket')
    session.state = 'ticket'
    session.ticketDeadline ??= Date.now() + 15000
    return
  }
  // The ticket is single-use. Neither a late notification nor socket close owns the HTTP exchange.
  session.state = 'exchanging'
  session.listener.close()
  session.exchangePromise = completeNativeQrLogin(session, ticket).catch((error) =>
    failQr(session, session.stage, error)
  )
}

async function completeNativeQrLogin(session, ticket) {
  const current = () => qrSessions.get(session.key) === session
  session.stage = 'login'
  const exchanged = await callNativeMusicu(
    'music.login.LoginServer',
    'Login',
    {
      musicid: JSON.rawJSON(ticket.uin.replace(/^0+(?=\d)/, '')),
      qrCodeID: session.qrcodeId,
      token: ticket.token
    },
    { device: session.device, commOverrides: { tmeLoginType: 6 } }
  )
  if (!current()) return
  const credential = normalizeNativeCredential({
    musicid: findNestedValue(exchanged, ['str_musicid']) || ticket.uin,
    musickey: findNestedValue(exchanged, ['musickey', 'qqmusic_key', 'qm_keyst']),
    loginType: findNestedValue(exchanged, ['loginType', 'tmeLoginType']) || ticket.loginType,
    encryptUin: findNestedValue(exchanged, ['encryptUin', 'encrypt_uin'])
  })
  if (!credential) return failQr(session, 'login')
  session.stage = 'profile'
  const verify = () =>
    callNativeMusicu(
      'music.UserInfo.userInfoServer',
      'GetLoginUserInfo',
      {},
      { device: session.device, credential }
    )
  const data = await verify().catch((error) => {
    if (!current() || !(error?.httpStatus >= 500 || error?.name === 'AbortError')) throw error
    return verify()
  })
  if (!current()) return
  if (!Object.keys(data).length) return failQr(session, 'profile')
  const profile = mapNativeProfile(data, credential.musicid)
  session.stage = 'save'
  await requireContext().settings.set(AUTH_KEY, {
    version: 2,
    uin: credential.musicid,
    credential,
    profile,
    updatedAt: new Date().toISOString()
  })
  if (!current()) return
  loginCache = {
    cookie: buildNativeAuthCookie(credential.musicid, credential.musickey),
    profile,
    expiresAt: Date.now() + LOGIN_CACHE_TTL_MS
  }
  session.state = 'success'
}
