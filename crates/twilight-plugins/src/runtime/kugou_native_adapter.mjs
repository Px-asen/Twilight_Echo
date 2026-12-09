// Transport for the pinned package. Keep its original provider, pagination, account and quality logic.
// The API recipes in kugou_api.mjs are from the package's pinned KuGouMusicApi revision.
export function createNativeKugouAdapter({
  createHash,
  createCipheriv,
  createDecipheriv,
  randomBytes,
  randomUUID,
  createKugouRoutes,
  readDevice,
  readAuth,
  readConfig,
  requireContext,
  DEVICE_KEY,
  REQUEST_TIMEOUT_MS,
  fetchJsonWithTimeout,
  parseSetCookieHeader,
  persistAdapterCookies,
  assertAdapterSuccess,
  abortError,
  kugouExternalRequest
}) {
  const kugouMd5 = (value) => createHash('md5').update(value).digest('hex')
  const kugouRandomString = (size) => {
    const alphabet = '1234567890ABCDEFGHIJKLMNOPQRSTUVWXYZ'
    return Array.from(randomBytes(size), (value) => alphabet[value % alphabet.length]).join('')
  }
  const kugouAes = (value, key, encrypt) => {
    const digest = kugouMd5(key)
    const cipher = (encrypt ? createCipheriv : createDecipheriv)(
      'aes-128-cbc',
      Buffer.from(digest.slice(0, 16)),
      Buffer.from(digest.slice(16))
    )
    return Buffer.concat([cipher.update(value), cipher.final()])
  }
  const kugouRoutes = createKugouRoutes({
    randomString: kugouRandomString,
    playlistAesEncrypt(value) {
      const key = kugouRandomString(6).toLowerCase()
      return {
        key,
        str: kugouAes(
          Buffer.from(typeof value === 'object' ? JSON.stringify(value) : value),
          key,
          true
        ).toString('base64')
      }
    },
    playlistAesDecrypt({ str, key }) {
      const text = kugouAes(Buffer.from(str, 'base64'), key, false).toString('utf8')
      try {
        return JSON.parse(text)
      } catch {
        return text
      }
    },
    rsaEncrypt2: (value) => globalThis.__twilight_kugou_rsa(JSON.stringify(value), false),
    cryptoRSAEncrypt: (value) => globalThis.__twilight_kugou_rsa(JSON.stringify(value), true),
    signParamsKey: (value) => kugouMd5('3116LnT6xpN3khm36zse0QzvmgTZ3waWdRSA11440' + value),
    decodeLyrics: (value) => globalThis.__twilight_kugou_krc(value)
  })

  let kugouDeviceWrite = Promise.resolve()
  async function kugouDeviceCookies() {
    // Concurrent discovery requests must share one persisted identity.
    const pending = kugouDeviceWrite.then(async () => {
      const previous = await readDevice()
      const device = { ...previous, cookies: { ...previous.cookies } }
      if (!device.guid) device.guid = randomUUID()
      if (!device.dev) device.dev = randomBytes(5).toString('hex')
      if (!device.mac)
        device.mac = Array.from(randomBytes(6), (x) => x.toString(16).padStart(2, '0')).join(':')
      const guid = /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/i.test(device.guid)
        ? kugouMd5(device.guid)
        : device.guid
      const defaults = {
        KUGOU_API_PLATFORM: 'lite',
        KUGOU_API_GUID: guid,
        KUGOU_API_MID: BigInt('0x' + kugouMd5(guid)).toString(),
        KUGOU_API_DEV: device.dev.toUpperCase(),
        KUGOU_API_MAC: device.mac.toUpperCase(),
        KUGOU_API_WEBGL: BigInt('0x' + randomBytes(8).toString('hex')).toString()
      }
      for (const [key, value] of Object.entries(defaults))
        if (!device.cookies[key]) device.cookies[key] = value
      if (JSON.stringify(device) !== JSON.stringify(previous))
        await requireContext().settings.set(DEVICE_KEY, device)
      const auth = await readAuth()
      return {
        ...device.cookies,
        ...(device.dfid ? { dfid: device.dfid } : {}),
        ...(auth ? { token: auth.token, userid: auth.userid } : {})
      }
    })
    kugouDeviceWrite = pending.catch(() => {})
    return pending
  }

  async function kugouRequest(recipe, signal) {
    if (signal?.aborted) throw abortError()
    const cookie = recipe.cookie || {}
    const defaults = {
      dfid: cookie.dfid || '-',
      mid: String(cookie.KUGOU_API_MID),
      uuid: '-',
      appid: 3116,
      clientver: 11440,
      clienttime: Math.floor(Date.now() / 1000)
    }
    if (cookie.token) defaults.token = cookie.token
    if (cookie.userid && cookie.userid !== 0) defaults.userid = cookie.userid
    const params = recipe.clearDefaultParams
      ? { ...recipe.params }
      : { ...defaults, ...recipe.params }
    if (recipe.encryptKey)
      params.key = kugouMd5(
        `${params.hash}185672dd44712f60bb1736df5a377e82${params.appid || 1005}${params.mid}${params.userid || 0}`
      )
    const body = typeof recipe.data === 'object' ? JSON.stringify(recipe.data) : recipe.data || ''
    if (!params.signature && !recipe.notSignature) {
      const web = recipe.encryptType === 'web'
      const salt = web ? 'NVPh5oo715z5DIWAeQlhMDsWXXQV4hwt' : 'LnT6xpN3khm36zse0QzvmgTZ3waWdRSA'
      const values = web
        ? Object.keys(params)
            .map((key) => `${key}=${params[key]}`)
            .sort()
            .join('')
        : Object.keys(params)
            .sort()
            .map(
              (key) =>
                `${key}=${typeof params[key] === 'object' ? JSON.stringify(params[key]) : params[key]}`
            )
            .join('')
      params.signature = kugouMd5(salt + values + (web ? '' : body) + salt)
    }
    const url = new URL(recipe.url, recipe.baseURL || 'https://gateway.kugou.com')
    for (const [key, value] of Object.entries(params))
      if (value !== undefined && value !== null) url.searchParams.set(key, String(value))
    const headers = {
      'User-Agent': 'Android15-1070-11083-46-0-DiscoveryDRADProtocol-wifi',
      ...recipe.headers,
      dfid: cookie.dfid || '-',
      clienttime: params.clienttime,
      mid: String(cookie.KUGOU_API_MID),
      'kg-rc': '1',
      'kg-thash': '5d816a0',
      'kg-rec': '1',
      'kg-rf': 'B9EDA08A64250DEFFBCADDEE00F8F25F'
    }
    const method = recipe.method.toUpperCase()
    if (body)
      headers['Content-Type'] =
        typeof recipe.data === 'object' ? 'application/json' : 'application/x-www-form-urlencoded'
    const response = await fetchJsonWithTimeout(
      url,
      { method, headers, body: method === 'GET' ? undefined : body, signal },
      REQUEST_TIMEOUT_MS
    )
    const cookies = Object.entries(parseSetCookieHeader(response.headers)).map(
      ([k, v]) => k + '=' + v
    )
    const payload =
      recipe.responseType === 'arraybuffer'
        ? Buffer.from(await response.arrayBuffer())
        : await response.json()
    if (!response.ok) {
      if (payload && typeof payload === 'object' && !Buffer.isBuffer(payload))
        assertAdapterSuccess(payload)
      throw new Error('酷狗服务 HTTP ' + response.status)
    }
    if (payload && !Buffer.isBuffer(payload)) {
      assertAdapterSuccess(payload)
      if (payload.status === 0) throw new Error(payload.msg || payload.error || '酷狗请求失败')
    }
    return { status: response.status, body: payload, cookie: cookies, headers: {} }
  }

  async function adapterRequest(pathname, params = {}, options = {}) {
    if (options.signal?.aborted) throw abortError()
    const config = await readConfig()
    if (config.externalBaseUrl)
      return kugouExternalRequest(pathname, params, options, config.externalBaseUrl)
    if (pathname === '/login/qr/create') {
      const url =
        'https://h5.kugou.com/apps/loginQRCode/html/index.html?qrcode=' +
        encodeURIComponent(params.key)
      return { code: 200, data: { url, base64: globalThis.__twilight_kugou_qr(url) } }
    }
    const route = kugouRoutes[pathname]
    if (!route) throw new Error('未知酷狗接口：' + pathname)
    const cookie = await kugouDeviceCookies()
    const response = await route({ ...params, cookie }, (recipe) =>
      kugouRequest(recipe, options.signal)
    )
    await persistAdapterCookies({ getSetCookie: () => response.cookie || [] })
    assertAdapterSuccess(response.body)
    return response.body
  }

  async function kugouExternalFetch(url, options, timeout) {
    const signal = options.signal
    if (signal?.aborted) throw abortError()
    const id = globalThis.__twilight_internal.nextFetchId++
    let aborted = false
    const abort = () => {
      aborted = true
      globalThis.__twilight_native_fetch_abort(id)
    }
    signal?.addEventListener('abort', abort, { once: true })
    const timer = setTimeout(abort, timeout)
    try {
      const result = JSON.parse(
        await globalThis.__twilight_kugou_external_fetch(
          id,
          String(url),
          options.method,
          JSON.stringify(options.headers || {}),
          options.body ?? null
        )
      )
      if (aborted) throw abortError()
      if (result.__twilightError) throw new Error(result.message || '本机酷狗服务请求失败')
      return new Response(Buffer.from(result.bodyB64, 'base64'), {
        status: result.status,
        headers: result.headers
      })
    } finally {
      clearTimeout(timer)
      signal?.removeEventListener('abort', abort)
    }
  }
  return { adapterRequest, kugouExternalFetch }
}
