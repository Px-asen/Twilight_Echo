import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import vm from 'node:vm'
import * as crypto from 'node:crypto'

const recipes = (await readFile(new URL('./kugou_api.mjs', import.meta.url), 'utf8')).replace(
  'export function',
  'function'
)
const adapter = (
  await readFile(new URL('./kugou_native_adapter.mjs', import.meta.url), 'utf8')
).replace('export function', 'function')
const md5 = (text) => crypto.createHash('md5').update(text).digest('hex')
function aes(value, key, encrypt) {
  const digest = md5(key)
  const cipher = (encrypt ? crypto.createCipheriv : crypto.createDecipheriv)(
    'aes-128-cbc',
    Buffer.from(digest.slice(0, 16)),
    Buffer.from(digest.slice(16))
  )
  return Buffer.concat([cipher.update(value), cipher.final()])
}
function setup(fetch) {
  const store = new Map()
  const keys = []
  const ctx = {
    ...crypto,
    Buffer,
    URL,
    console,
    DEVICE_KEY: 'device',
    REQUEST_TIMEOUT_MS: 12000,
    readDevice: async () =>
      structuredClone(
        store.get('device') || {
          platform: 'lite',
          dfid: '',
          cookies: {},
          guid: '',
          dev: '',
          mac: ''
        }
      ),
    readAuth: async () => structuredClone(store.get('auth') || null),
    readConfig: async () => structuredClone(store.get('apiConfig') || {}),
    requireContext: () => ({
      settings: {
        set: async (k, v) => {
          store.set(k, structuredClone(v))
        }
      }
    }),
    parseSetCookieHeader: () => ({}),
    persistAdapterCookies: async (headers) => {
      const device = store.get('device')
      for (const line of headers.getSetCookie())
        if (line.startsWith('dfid=')) device.dfid = line.slice(5)
    },
    assertAdapterSuccess: (value) => {
      if (value.error_code) throw new Error(value.msg || String(value.error_code))
    },
    abortError: () => Object.assign(new Error('Cancelled'), { name: 'AbortError' }),
    __twilight_kugou_rsa: (value) => {
      keys.push(JSON.parse(value))
      return 'fixed-public-key-envelope'
    },
    __twilight_kugou_krc: (value) => value,
    __twilight_kugou_qr: (value) =>
      'data:image/png;base64,' + Buffer.from(value).toString('base64'),
    fetchJsonWithTimeout: (...args) => fetch(...args, keys)
  }
  vm.runInNewContext(
    recipes + '\n' + adapter + '\nthis.call=createNativeKugouAdapter(this).adapterRequest;',
    ctx
  )
  return { ctx, store, keys }
}
test('device registration signs the original encrypted body and saves one stable identity', async () => {
  const requests = []
  const { ctx, store } = setup(async (url, options, timeout, keys) => {
    requests.push({ url, options })
    assert.equal(url.origin, 'https://userservice.kugou.com')
    assert.equal(url.pathname, '/risk/v2/r_register_dev')
    assert.equal(timeout, 12000)
    assert.equal(options.method, 'POST')
    assert.equal(url.searchParams.get('p'), 'fixed-public-key-envelope')
    const { aes: key, uid, token } = keys.at(-1)
    assert.equal(uid, 0)
    assert.equal(token, '')
    const deviceBody = JSON.parse(aes(Buffer.from(options.body, 'base64'), key, false).toString())
    assert.equal(deviceBody.brand, 'Redmi')
    assert.equal(deviceBody.uuid, md5(store.get('device').guid))
    const query = Object.fromEntries(url.searchParams)
    const signature = query.signature
    delete query.signature
    const ordered = Object.keys(query)
      .sort()
      .map((k) => k + '=' + query[k])
      .join('')
    const salt = 'LnT6xpN3khm36zse0QzvmgTZ3waWdRSA'
    assert.equal(signature, md5(salt + ordered + options.body + salt))
    const response = aes(
      Buffer.from(JSON.stringify({ status: 1, data: { dfid: 'registered-native-device' } })),
      key,
      true
    )
    return { ok: true, status: 200, headers: {}, arrayBuffer: async () => response }
  })
  const result = await ctx.call('/register/dev', {}, {})
  assert.equal(result.data.dfid, 'registered-native-device')
  assert.equal(store.get('device').dfid, 'registered-native-device')
  const first = structuredClone(store.get('device'))
  await ctx.call('/register/dev', {}, {})
  assert.deepEqual(store.get('device'), first)
  assert.equal(requests.length, 2)
})
test('parallel catalog requests share device identity, preserve account params and route pagination', async () => {
  const requests = []
  const { ctx, store } = setup(async (url, options) => {
    requests.push({ url, options })
    return {
      ok: true,
      status: 200,
      headers: {},
      json: async () => ({ status: 1, data: { info: [] } })
    }
  })
  store.set('auth', { token: 'test-only', userid: '7' })
  await Promise.all([
    ctx.call('/playlist/track/all', { id: '84', page: 2, pagesize: 50 }),
    ctx.call('/playlist/track/all', { id: '84', page: 3, pagesize: 50 })
  ])
  assert.equal(requests[0].url.searchParams.get('mid'), requests[1].url.searchParams.get('mid'))
  assert.deepEqual(
    requests.map((r) => r.url.searchParams.get('begin_idx')),
    ['50', '100']
  )
  for (const { url, options } of requests) {
    assert.equal(url.searchParams.get('global_collection_id'), '84')
    assert.equal(url.searchParams.get('token'), 'test-only')
    assert.equal(url.searchParams.get('userid'), '7')
    assert.equal(options.headers.Cookie, undefined)
  }
})
test('cancellation prevents requests and unknown routes do not enter the service', async () => {
  let count = 0
  const { ctx, store } = setup(async () => {
    count++
    throw Error('unexpected request')
  })
  const aborted = new AbortController()
  aborted.abort()
  await assert.rejects(ctx.call('/register/dev', {}, { signal: aborted.signal }), {
    name: 'AbortError'
  })
  await assert.rejects(ctx.call('/not-a-provider-method'), /未知酷狗接口/)
  assert.equal(count, 0)
  assert.equal(store.size, 0)
})
