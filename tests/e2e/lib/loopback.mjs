import { createHash, createSign, generateKeyPairSync, randomBytes, sign as cryptoSign, X509Certificate } from 'node:crypto'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import http from 'node:http'
import net from 'node:net'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import tls from 'node:tls'
import { buildMinimalFlacBuffer, buildStoredZip, writeJsonNoBom } from './fixtures.mjs'

export { buildMinimalFlacBuffer }

export function loopbackEnv(extra = {}) {
  return {
    NO_PROXY: 'localhost,127.0.0.1',
    no_proxy: 'localhost,127.0.0.1',
    ...extra
  }
}

export function buildMinimalWavBuffer(opts = {}) {
  const sampleRate = opts.sampleRate ?? 44100
  const channels = opts.channels ?? 1
  const bitsPerSample = opts.bitsPerSample ?? 16
  const seconds = Math.max(0.05, Number(opts.seconds ?? 1))
  const allowNonZeroOfflineOnly = opts.allowNonZeroOfflineOnly === true
  const rawAmp = Number(opts.amplitude ?? 0)
  const amplitude =
    allowNonZeroOfflineOnly && Number.isFinite(rawAmp) ? Math.max(0, Math.min(1, rawAmp)) : 0
  const rawFreq = Number(opts.freqHz ?? 440)
  const freqHz = amplitude > 0 && Number.isFinite(rawFreq) && rawFreq > 0 ? rawFreq : 0

  const bytesPerSample = Math.max(1, Math.floor(bitsPerSample / 8))
  const totalFrames = Math.max(1, Math.round(sampleRate * seconds))
  const dataSize = totalFrames * channels * bytesPerSample
  const buf = Buffer.alloc(44 + dataSize)
  buf.write('RIFF', 0, 'ascii')
  buf.writeUInt32LE(36 + dataSize, 4)
  buf.write('WAVE', 8, 'ascii')
  buf.write('fmt ', 12, 'ascii')
  buf.writeUInt32LE(16, 16)
  buf.writeUInt16LE(1, 20)
  buf.writeUInt16LE(channels, 22)
  buf.writeUInt32LE(sampleRate, 24)
  buf.writeUInt32LE(sampleRate * channels * bytesPerSample, 28)
  buf.writeUInt16LE(channels * bytesPerSample, 32)
  buf.writeUInt16LE(bitsPerSample, 34)
  buf.write('data', 36, 'ascii')
  buf.writeUInt32LE(dataSize, 40)

  if (freqHz > 0 && amplitude > 0 && bitsPerSample === 16) {
    const maxAmp = 32767 * amplitude
    let offset = 44
    for (let i = 0; i < totalFrames; i += 1) {
      const sample = Math.round(Math.sin((2 * Math.PI * freqHz * i) / sampleRate) * maxAmp)
      for (let ch = 0; ch < channels; ch += 1) {
        buf.writeInt16LE(sample, offset)
        offset += 2
      }
    }
  }
  return buf
}

function derToPem(derBuf, label) {
  const b64 = Buffer.from(derBuf).toString('base64')
  const lines = []
  for (let i = 0; i < b64.length; i += 64) {
    lines.push(b64.slice(i, i + 64))
  }
  return `-----BEGIN ${label}-----\n${lines.join('\n')}\n-----END ${label}-----\n`
}

function derLen(len) {
  if (len < 0x80) return Buffer.from([len])
  if (len < 0x100) return Buffer.from([0x81, len])
  return Buffer.from([0x82, (len >> 8) & 0xff, len & 0xff])
}

function derTag(tag, content) {
  const buf = Buffer.isBuffer(content) ? content : Buffer.from(content)
  return Buffer.concat([Buffer.from([tag]), derLen(buf.length), buf])
}

function derSeq(...items) {
  return derTag(0x30, Buffer.concat(items))
}

function derSet(...items) {
  return derTag(0x31, Buffer.concat(items))
}

function derInt(val) {
  let buf
  if (typeof val === 'number') {
    if (val === 0) return derTag(0x02, Buffer.from([0]))
    const bytes = []
    let n = val
    while (n > 0) {
      bytes.unshift(n & 0xff)
      n = Math.floor(n / 256)
    }
    buf = Buffer.from(bytes)
  } else {
    buf = Buffer.from(val)
    let start = 0
    while (start < buf.length - 1 && buf[start] === 0) start += 1
    buf = buf.subarray(start)
  }
  if (buf[0] & 0x80) {
    buf = Buffer.concat([Buffer.from([0x00]), buf])
  }
  return derTag(0x02, buf)
}

function derOid(oidStr) {
  const parts = String(oidStr).split('.').map(Number)
  const out = [parts[0] * 40 + parts[1]]
  for (let i = 2; i < parts.length; i += 1) {
    let v = parts[i]
    const stack = [v & 0x7f]
    v >>>= 7
    while (v > 0) {
      stack.unshift((v & 0x7f) | 0x80)
      v >>>= 7
    }
    out.push(...stack)
  }
  return derTag(0x06, Buffer.from(out))
}

function derBitString(buf, unusedBits = 0) {
  return derTag(0x03, Buffer.concat([Buffer.from([unusedBits]), buf]))
}

function derOctetString(buf) {
  return derTag(0x04, buf)
}

function derBool(flag) {
  return Buffer.from([0x01, 0x01, flag ? 0xff : 0x00])
}

function derUtcTime(date) {
  const pad = (n) => String(n).padStart(2, '0')
  const yy = pad(date.getUTCFullYear() % 100)
  const mm = pad(date.getUTCMonth() + 1)
  const dd = pad(date.getUTCDate())
  const hh = pad(date.getUTCHours())
  const mi = pad(date.getUTCMinutes())
  const ss = pad(date.getUTCSeconds())
  return derTag(0x17, Buffer.from(`${yy}${mm}${dd}${hh}${mi}${ss}Z`, 'ascii'))
}

function derCnName(cn) {
  return derSeq(derSet(derSeq(derOid('2.5.4.3'), derTag(0x0c, Buffer.from(String(cn), 'utf8')))))
}

function derExt(oid, critical, valueDer) {
  return critical
    ? derSeq(derOid(oid), derBool(true), derOctetString(valueDer))
    : derSeq(derOid(oid), derOctetString(valueDer))
}

function ipv4ToBytes(ip) {
  const octets = String(ip).split('.').map(Number)
  if (octets.length === 4 && octets.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)) {
    return Buffer.from(octets)
  }
  return Buffer.from([127, 0, 0, 1])
}

function buildX509Cert({
  serial,
  issuerCn,
  subjectCn,
  notBefore,
  notAfter,
  subjectSpkiDer,
  signingKey,
  isCa = false,
  altIps = [],
  altDns = []
}) {
  const sha256RsaAlg = derSeq(derOid('1.2.840.113549.1.1.11'), Buffer.from([0x05, 0x00]))
  const exts = []
  if (isCa) {
    exts.push(derExt('2.5.29.19', true, derSeq(derBool(true))))
    // keyUsage: keyCertSign (bit 5) | cRLSign (bit 6) -> 0x06 with 1 unused bit (or 0x86? bit 0 is MSB!)
    // X.509 KeyUsage bits: 0=digitalSignature,1=nonRepudiation,2=keyEncipherment,5=keyCertSign,6=cRLSign => 0x06, unusedBits=1
    exts.push(derExt('2.5.29.15', true, derBitString(Buffer.from([0x06]), 1)))
  } else {
    exts.push(derExt('2.5.29.19', true, derSeq()))
    // digitalSignature (bit 0 = 0x80) | keyEncipherment (bit 2 = 0x20) => 0xA0, unusedBits=5
    exts.push(derExt('2.5.29.15', true, derBitString(Buffer.from([0xa0]), 5)))
    exts.push(derExt('2.5.29.37', false, derSeq(derOid('1.3.6.1.5.5.7.3.1'))))
    const sanItems = [
      ...altIps.map((ip) => derTag(0x87, ipv4ToBytes(ip))),
      ...altDns.map((dns) => derTag(0x82, Buffer.from(String(dns), 'ascii')))
    ]
    if (sanItems.length > 0) {
      exts.push(derExt('2.5.29.17', false, derSeq(...sanItems)))
    }
  }

  const tbs = derSeq(
    derTag(0xa0, derInt(2)), // v3
    derInt(serial),
    sha256RsaAlg,
    derCnName(issuerCn),
    derSeq(derUtcTime(notBefore), derUtcTime(notAfter)),
    derCnName(subjectCn),
    subjectSpkiDer,
    derTag(0xa3, derSeq(...exts))
  )
  const sig = createSign('SHA256').update(tbs).sign(signingKey)
  return derSeq(tbs, sha256RsaAlg, derBitString(sig, 0))
}

const pemCertCache = new Map()

export function generateSelfSignedLoopbackPem(workDir = null, opts = {}) {
  const commonName = String(opts.commonName || '127.0.0.1')
  const altIps = Array.isArray(opts.altIps) && opts.altIps.length > 0 ? opts.altIps : ['127.0.0.1']
  const altDns = Array.isArray(opts.altDns) ? opts.altDns : ['localhost']
  const cacheKey = `${workDir ? resolve(workDir) : '<mem>'}::${commonName}::${altIps.join(',')}::${altDns.join(',')}`
  if (!opts.forceRegenerate && pemCertCache.has(cacheKey)) {
    return pemCertCache.get(cacheKey)
  }

  const caKeys = generateKeyPairSync('rsa', { modulusLength: 2048 })
  const leafKeys = generateKeyPairSync('rsa', { modulusLength: 2048 })
  const now = Date.now()
  const caDer = buildX509Cert({
    serial: randomBytes(8).map((b, idx) => (idx === 0 ? b & 0x7f : b)),
    issuerCn: 'Twilight Loopback CA',
    subjectCn: 'Twilight Loopback CA',
    notBefore: new Date(now - 3600 * 1000),
    notAfter: new Date(now + 48 * 3600 * 1000),
    subjectSpkiDer: caKeys.publicKey.export({ type: 'spki', format: 'der' }),
    signingKey: caKeys.privateKey,
    isCa: true
  })
  const certDer = buildX509Cert({
    serial: randomBytes(8).map((b, idx) => (idx === 0 ? b & 0x7f : b)),
    issuerCn: 'Twilight Loopback CA',
    subjectCn: commonName,
    notBefore: new Date(now - 1800 * 1000),
    notAfter: new Date(now + 24 * 3600 * 1000),
    subjectSpkiDer: leafKeys.publicKey.export({ type: 'spki', format: 'der' }),
    signingKey: caKeys.privateKey,
    isCa: false,
    altIps,
    altDns
  })
  const keyDer = leafKeys.privateKey.export({ type: 'pkcs8', format: 'der' })
  const caPem = derToPem(caDer, 'CERTIFICATE')
  const certPem = derToPem(certDer, 'CERTIFICATE')
  const keyPem = leafKeys.privateKey.export({ type: 'pkcs8', format: 'pem' })

  // Sanity-check generated X.509 cert via Node's OpenSSL parser
  const parsedLeaf = new X509Certificate(certDer)
  if (!parsedLeaf.subject.includes(commonName)) {
    throw new Error(`Generated loopback certificate missing subject ${commonName}`)
  }

  let paths = {}
  if (workDir) {
    const outDir = resolve(workDir)
    mkdirSync(outDir, { recursive: true })
    const caDerPath = join(outDir, 'ca.der')
    const leafDerPath = join(outDir, 'leaf.der')
    const keyDerPath = join(outDir, 'key.der')
    const caPemPath = join(outDir, 'ca.pem')
    const certPemPath = join(outDir, 'cert.pem')
    const keyPemPath = join(outDir, 'key.pem')
    writeFileSync(caDerPath, caDer)
    writeFileSync(leafDerPath, certDer)
    writeFileSync(keyDerPath, keyDer)
    writeFileSync(caPemPath, caPem, 'utf8')
    writeFileSync(certPemPath, certPem, 'utf8')
    writeFileSync(keyPemPath, keyPem, 'utf8')
    paths = { caPath: caPemPath, certPath: certPemPath, keyPath: keyPemPath }
  }

  const result = {
    caDer,
    certDer,
    keyDer,
    caPem,
    certPem,
    keyPem,
    ...paths
  }
  if (workDir) {
    pemCertCache.set(cacheKey, result)
  }
  return result
}

export function canonicalJsonStringify(value) {
  if (value === null || value === undefined) return 'null'
  if (typeof value === 'boolean') return value ? 'true' : 'false'
  if (typeof value === 'number') {
    return Number.isFinite(value) ? JSON.stringify(value) : 'null'
  }
  if (typeof value === 'string') return JSON.stringify(value)
  if (Array.isArray(value)) {
    return `[${value.map((item) => canonicalJsonStringify(item)).join(',')}]`
  }
  if (typeof value === 'object') {
    const keys = Object.keys(value).sort((a, b) =>
      Buffer.compare(Buffer.from(a, 'utf8'), Buffer.from(b, 'utf8'))
    )
    const parts = []
    for (const k of keys) {
      if (value[k] === undefined) continue
      parts.push(`${JSON.stringify(k)}:${canonicalJsonStringify(value[k])}`)
    }
    return `{${parts.join(',')}}`
  }
  return 'null'
}

function normalizeManifestRelativePath(rawVal) {
  if (rawVal === undefined || rawVal === null) return null
  if (typeof rawVal !== 'string') return String(rawVal)
  let trimmed = rawVal.trim().replaceAll('\\', '/')
  while (trimmed.startsWith('./')) trimmed = trimmed.slice(2)
  trimmed = trimmed.replace(/^\/+/, '')
  return trimmed || null
}

function canonicalizeEntryForSigning(rawEntry) {
  const cleaned = { ...rawEntry }
  delete cleaned.verification
  delete cleaned.installState
  delete cleaned.installedVersion
  delete cleaned.publisherSignature

  const normMain = normalizeManifestRelativePath(cleaned.main)
  if (normMain) cleaned.main = normMain
  else delete cleaned.main

  const normIcon = normalizeManifestRelativePath(cleaned.icon)
  if (normIcon) cleaned.icon = normIcon
  else delete cleaned.icon

  if (cleaned.binary && typeof cleaned.binary === 'object' && !Array.isArray(cleaned.binary)) {
    const binMap = {}
    for (const [plat, v] of Object.entries(cleaned.binary)) {
      const norm = normalizeManifestRelativePath(v)
      if (norm) binMap[plat] = norm
    }
    if (Object.keys(binMap).length > 0) cleaned.binary = binMap
    else delete cleaned.binary
  } else {
    delete cleaned.binary
  }

  return cleaned
}

export function generateEd25519PublisherKeys(opts = {}) {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519')
  const publicKeyPem = publicKey.export({ type: 'spki', format: 'pem' })
  const publicKeyDer = publicKey.export({ type: 'spki', format: 'der' })
  const keyFingerprintSha256 = createHash('sha256').update(publicKeyDer).digest('hex')
  const keyId = opts.keyId || `e2e-key-${keyFingerprintSha256.slice(0, 12)}`
  const publisherName = opts.publisherName || 'Twilight E2E Publisher'
  const record = {
    keyId,
    publisherName,
    publicKeyPem,
    ...(opts.notBefore ? { notBefore: opts.notBefore } : {}),
    ...(opts.notAfter ? { notAfter: opts.notAfter } : {})
  }
  return {
    keyId,
    publisherName,
    publicKey,
    privateKey,
    publicKeyPem,
    keyFingerprintSha256,
    record
  }
}

export function buildSignedEntryPayload(rawEntry, indexOrigin) {
  const entry = canonicalizeEntryForSigning(rawEntry)
  return canonicalJsonStringify({
    entry,
    indexOrigin: String(indexOrigin),
    schemaVersion: 1
  })
}

export function signPluginIndexEntry(rawEntry, indexOrigin, { keyId, privateKey }) {
  const payload = buildSignedEntryPayload(rawEntry, indexOrigin)
  const signature = cryptoSign(null, Buffer.from(payload, 'utf8'), privateKey).toString('base64')
  return {
    ...rawEntry,
    publisherSignature: {
      algorithm: 'ed25519',
      keyId,
      value: signature
    }
  }
}

function attachSocketTracker(server) {
  const sockets = new Set()
  const onConn = (socket) => {
    sockets.add(socket)
    socket.once('close', () => sockets.delete(socket))
  }
  server.on('connection', onConn)
  server.on('secureConnection', onConn)
  return async () => {
    for (const sock of sockets) {
      try {
        sock.destroy()
      } catch {}
    }
    sockets.clear()
    if (typeof server.closeAllConnections === 'function') {
      try {
        server.closeAllConnections()
      } catch {}
    }
    await new Promise((resolveClose) => {
      try {
        server.close(() => resolveClose())
      } catch {
        resolveClose()
      }
    })
  }
}

async function listenLoopback(server, ctx, customClose = null) {
  const destroyAll = attachSocketTracker(server)
  await new Promise((resolveListen, rejectListen) => {
    const onErr = (err) => rejectListen(err)
    server.once('error', onErr)
    server.listen(0, '127.0.0.1', () => {
      server.removeListener('error', onErr)
      resolveListen()
    })
  })
  let closed = false
  const close = async () => {
    if (closed) return
    closed = true
    if (customClose) {
      await customClose(destroyAll)
    } else {
      await destroyAll()
    }
  }
  ctx?.trackCleanup?.(close)
  const addr = server.address()
  return {
    port: typeof addr === 'object' && addr ? addr.port : 0,
    close
  }
}

function parseHttpRange(rangeHeader, totalLength) {
  if (!rangeHeader) return null
  const match = /^bytes=(\d*)-(\d*)$/i.exec(String(rangeHeader).trim())
  if (!match) return { invalid: true }
  const [, startStr, endStr] = match
  if (!startStr && !endStr) return { invalid: true }
  let start
  let end
  if (!startStr) {
    const suffix = Number(endStr)
    if (!Number.isFinite(suffix) || suffix <= 0) return { invalid: true }
    start = Math.max(0, totalLength - suffix)
    end = totalLength - 1
  } else {
    start = Number(startStr)
    end = endStr ? Math.min(totalLength - 1, Number(endStr)) : totalLength - 1
  }
  if (
    !Number.isFinite(start) ||
    !Number.isFinite(end) ||
    start < 0 ||
    start >= totalLength ||
    start > end
  ) {
    return { unsatisfiable: true }
  }
  return { start, end }
}

function serveBufferWithRange(req, res, buf, contentType, extraHeaders = {}) {
  const range = parseHttpRange(req.headers.range, buf.length)
  if (range?.invalid || range?.unsatisfiable) {
    res.writeHead(416, {
      'Content-Range': `bytes */${buf.length}`,
      ...extraHeaders
    })
    res.end()
    return
  }
  const start = range ? range.start : 0
  const end = range ? range.end : buf.length - 1
  const chunk = buf.subarray(start, end + 1)
  const headers = {
    'Content-Type': contentType,
    'Content-Length': String(chunk.length),
    'Accept-Ranges': 'bytes',
    ...extraHeaders
  }
  if (range) {
    headers['Content-Range'] = `bytes ${start}-${end}/${buf.length}`
  }
  res.writeHead(range ? 206 : 200, headers)
  res.end(req.method === 'HEAD' ? undefined : chunk)
}

function readRequestBody(req) {
  return new Promise((resolveBody, rejectBody) => {
    const chunks = []
    req.on('data', (c) => chunks.push(c))
    req.on('end', () => resolveBody(Buffer.concat(chunks)))
    req.on('error', rejectBody)
  })
}

export async function createHttpAudioServer(ctx, opts = {}) {
  const wavBuf = opts.wavBuffer || buildMinimalWavBuffer(opts.wavOptions || { seconds: 2 })
  const flacBuf = opts.flacBuffer || buildMinimalFlacBuffer(opts.flacOptions || { seconds: 2 })
  const routes = new Map([
    ['/tone.wav', { body: wavBuf, contentType: 'audio/wav' }],
    ['/tone.flac', { body: flacBuf, contentType: 'audio/flac' }]
  ])
  if (opts.routes && typeof opts.routes === 'object') {
    for (const [k, v] of Object.entries(opts.routes)) {
      const path = k.startsWith('/') ? k : `/${k}`
      if (Buffer.isBuffer(v)) {
        routes.set(path, {
          body: v,
          contentType: path.endsWith('.flac') ? 'audio/flac' : 'audio/wav'
        })
      } else if (v && Buffer.isBuffer(v.body)) {
        routes.set(path, {
          body: v.body,
          contentType: v.contentType || 'application/octet-stream'
        })
      }
    }
  }

  const faults = { ...(opts.faults || {}) }
  const requests = []
  const timers = new Set()

  const server = http.createServer((req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({
      method: req.method,
      url: req.url,
      pathname,
      range: req.headers.range || null,
      headers: { ...req.headers }
    })

    const fault = faults[pathname] || opts.onRequest?.(req, url)
    if (fault) {
      if (fault.stallMs && fault.stallMs > 0) {
        const t = setTimeout(() => {
          timers.delete(t)
          if (!res.destroyed && !res.writableEnded) {
            res.writeHead(fault.status || 504)
            res.end()
          }
        }, fault.stallMs)
        timers.add(t)
        req.once('close', () => {
          clearTimeout(t)
          timers.delete(t)
        })
        return
      }
      if (typeof fault.dropAfterBytes === 'number') {
        const entry = routes.get(pathname) || { body: wavBuf, contentType: 'audio/wav' }
        const slice = entry.body.subarray(0, Math.max(0, fault.dropAfterBytes))
        const sock = res.socket || req.socket
        sock?.on?.('error', () => {})
        res.on('error', () => {})
        res.writeHead(200, {
          'Content-Type': entry.contentType,
          'Content-Length': String(entry.body.length),
          'Accept-Ranges': 'bytes',
          Connection: 'close'
        })
        const destroyAfterFlush = () => {
          setImmediate(() => {
            if (sock && !sock.destroyed) {
              sock.destroy()
            }
          })
        }
        if (slice.length > 0 && req.method !== 'HEAD') {
          res.write(slice, destroyAfterFlush)
        } else {
          if (typeof res.flushHeaders === 'function') {
            res.flushHeaders()
          }
          destroyAfterFlush()
        }
        return
      }
      if (fault.status) {
        res.writeHead(fault.status, {
          'Content-Type': 'application/json',
          ...(fault.headers || {})
        })
        res.end(fault.body !== undefined ? fault.body : JSON.stringify({ error: fault.status }))
        return
      }
    }

    const entry = routes.get(pathname)
    if (!entry) {
      res.writeHead(404)
      res.end()
      return
    }
    serveBufferWithRange(req, res, entry.body, entry.contentType)
  })

  const { port, close } = await listenLoopback(server, ctx, async (destroyAll) => {
    for (const t of timers) clearTimeout(t)
    timers.clear()
    await destroyAll()
  })
  const baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    requests,
    setFault(path, faultSpec) {
      const norm = path.startsWith('/') ? path : `/${path}`
      if (faultSpec) faults[norm] = faultSpec
      else delete faults[norm]
    },
    env: loopbackEnv(),
    close
  }
}

function buildIcyMetaBlock(streamTitle) {
  const text = `StreamTitle='${String(streamTitle).replace(/'/g, '')}';`
  const raw = Buffer.from(text, 'utf8')
  const blocks = Math.max(1, Math.ceil((raw.length + 1) / 16))
  const out = Buffer.alloc(1 + blocks * 16)
  out[0] = blocks
  raw.copy(out, 1)
  return out
}

export async function createRadioIcyServer(ctx, opts = {}) {
  let streamTitle = opts.initialStreamTitle || 'Twilight E2E Live Show'
  const metaint = opts.metaint ?? 4096
  const streamAudio = opts.streamBuffer || buildMinimalWavBuffer({ seconds: opts.seconds ?? 12 })
  const finiteAudio = opts.finiteBuffer || buildMinimalWavBuffer({ seconds: opts.finiteSeconds ?? 4 })
  const requests = []
  const timers = new Set()
  let mirrorStatus = opts.status ?? 200
  let delayMs = opts.delayMs ?? 0
  let empty = opts.empty === true

  let baseUrl = ''
  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({
      method: req.method,
      pathname,
      query: Object.fromEntries(url.searchParams),
      headers: { ...req.headers }
    })

    if (delayMs > 0) {
      await new Promise((r) => {
        const t = setTimeout(r, delayMs)
        timers.add(t)
      })
    }

    if (
      pathname.startsWith('/json/stations/byname/') ||
      pathname === '/json/stations/topvote' ||
      pathname === '/json/stations/search'
    ) {
      if (mirrorStatus !== 200) {
        res.writeHead(mirrorStatus, { 'Content-Type': 'application/json' })
        res.end(JSON.stringify({ error: `Radio mirror status ${mirrorStatus}` }))
        return
      }
      const term = pathname.startsWith('/json/stations/byname/')
        ? decodeURIComponent(pathname.slice('/json/stations/byname/'.length))
        : url.searchParams.get('name') || 'top'
      const stations = empty
        ? []
        : opts.stations || [
            {
              stationuuid: `e2e-station-${term || 'live'}`,
              name: opts.stationName || `Twilight E2E Radio (${term || 'Top'})`,
              url: `${baseUrl}/live.wav`,
              url_resolved: `${baseUrl}/live.wav`,
              homepage: `${baseUrl}/station`,
              favicon: '',
              tags: 'hifi,jazz,e2e',
              country: 'Localhost',
              countrycode: 'CN',
              codec: 'WAV',
              bitrate: 1411,
              votes: 250
            },
            {
              stationuuid: 'e2e-station-finite',
              name: 'Twilight E2E Finite Station',
              url: `${baseUrl}/finite.wav`,
              url_resolved: `${baseUrl}/finite.wav`,
              homepage: `${baseUrl}/finite`,
              tags: 'acoustic',
              country: 'Localhost',
              countrycode: 'CN',
              codec: 'WAV',
              bitrate: 1411,
              votes: 120
            }
          ]
      res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' })
      res.end(JSON.stringify(stations))
      return
    }

    if (pathname === '/playlist.m3u') {
      const m3u = `#EXTM3U\n#EXTINF:-1,${opts.stationName || 'Twilight E2E Radio'}\n${baseUrl}/live.wav\n`
      res.writeHead(200, { 'Content-Type': 'audio/x-mpegurl; charset=utf-8' })
      res.end(m3u)
      return
    }

    if (pathname === '/playlist.pls') {
      const pls = `[playlist]\nFile1=${baseUrl}/live.wav\nTitle1=${opts.stationName || 'Twilight E2E Radio'}\nLength1=-1\nNumberOfEntries=1\nVersion=2\n`
      res.writeHead(200, { 'Content-Type': 'audio/x-scpls; charset=utf-8' })
      res.end(pls)
      return
    }

    if (pathname === '/finite.wav') {
      serveBufferWithRange(req, res, finiteAudio, 'audio/wav')
      return
    }

    if (pathname === '/live.wav' || pathname === '/stream.wav' || pathname === '/icy') {
      const wantsIcy = String(req.headers['icy-metadata'] || '') === '1'
      if (!wantsIcy && req.headers.range) {
        serveBufferWithRange(req, res, streamAudio, 'audio/wav')
        return
      }
      const headers = {
        'Content-Type': 'audio/wav',
        'icy-name': opts.stationName || 'Twilight E2E Radio',
        'icy-genre': 'Jazz',
        'icy-br': '1411'
      }
      if (wantsIcy) {
        headers['icy-metaint'] = String(metaint)
      }
      res.writeHead(200, headers)
      if (req.method === 'HEAD') {
        res.end()
        return
      }

      if (!wantsIcy) {
        res.end(streamAudio)
        return
      }

      // Stream chunks interleaved with ICY StreamTitle blocks so FFmpeg receives icy metadata
      let offset = 0
      const maxChunks = opts.icyChunkCount ?? 6
      let sentChunks = 0
      const pump = () => {
        if (res.destroyed || res.writableEnded) return
        if (offset >= streamAudio.length || sentChunks >= maxChunks) {
          res.end()
          return
        }
        const nextEnd = Math.min(streamAudio.length, offset + metaint)
        let audioPiece = streamAudio.subarray(offset, nextEnd)
        if (audioPiece.length < metaint) {
          const padded = Buffer.alloc(metaint)
          audioPiece.copy(padded, 0)
          audioPiece = padded
        }
        res.write(audioPiece)
        res.write(buildIcyMetaBlock(streamTitle))
        offset = nextEnd
        sentChunks += 1
        const t = setTimeout(pump, opts.chunkIntervalMs ?? 20)
        timers.add(t)
      }
      req.once('close', () => {
        // Closed by client
      })
      pump()
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx, async (destroyAll) => {
    for (const t of timers) clearTimeout(t)
    timers.clear()
    await destroyAll()
  })
  baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    requests,
    getStreamTitle: () => streamTitle,
    setStreamTitle: (nextTitle) => {
      streamTitle = String(nextTitle)
    },
    setMirrorStatus: (code) => {
      mirrorStatus = code
    },
    setDelayMs: (ms) => {
      delayMs = ms
    },
    setEmpty: (flag) => {
      empty = Boolean(flag)
    },
    env: loopbackEnv({
      TWILIGHT_RADIO_BROWSER_MIRRORS: baseUrl,
      TWILIGHT_TEST_RADIO_BASE: baseUrl
    }),
    close
  }
}

export async function createPodcastServer(ctx, opts = {}) {
  const episodeAudio = opts.episodeBuffer || buildMinimalWavBuffer({ seconds: opts.seconds ?? 3 })
  let version = 1
  let etag = opts.etag || `"podcast-v${version}"`
  let lastModified = opts.lastModified || 'Wed, 01 Apr 2026 12:00:00 GMT'
  const episodes = [
    ...(opts.episodes || [
      {
        guid: 'ep-1',
        title: 'Episode 1: HiFi Fundamentals',
        fileName: 'episode1.wav',
        pubDate: 'Wed, 01 Apr 2026 10:00:00 GMT',
        duration: '00:00:03',
        description: 'First test episode'
      }
    ])
  ]
  const requests = []
  let baseUrl = ''

  const renderRss = () => {
    const items = episodes
      .map(
        (ep) => `
    <item>
      <title>${ep.title}</title>
      <guid isPermaLink="false">${ep.guid}</guid>
      <pubDate>${ep.pubDate || 'Wed, 01 Apr 2026 10:00:00 GMT'}</pubDate>
      <description>${ep.description || ep.title}</description>
      <itunes:duration>${ep.duration || '00:00:03'}</itunes:duration>
      <enclosure url="${baseUrl}/episodes/${ep.fileName}" length="${episodeAudio.length}" type="audio/wav"/>
    </item>`
      )
      .join('\n')
    return `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>${opts.title || 'Twilight E2E Podcast'}</title>
    <link>${baseUrl}</link>
    <description>Loopback E2E Podcast Feed</description>
    ${items}
  </channel>
</rss>\n`
  }

  const renderAtom = () => {
    const entries = episodes
      .map(
        (ep) => `
  <entry>
    <id>${ep.guid}</id>
    <title>${ep.title}</title>
    <updated>2026-04-01T10:00:00Z</updated>
    <link rel="enclosure" type="audio/wav" length="${episodeAudio.length}" href="${baseUrl}/episodes/${ep.fileName}"/>
  </entry>`
      )
      .join('\n')
    return `<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>${opts.title || 'Twilight E2E Podcast Atom'}</title>
  <id>${baseUrl}/atom.xml</id>
  <updated>2026-04-01T12:00:00Z</updated>
  ${entries}
</feed>\n`
  }

  const server = http.createServer((req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({ method: req.method, pathname, headers: { ...req.headers } })

    if (pathname === '/bad.xml') {
      res.writeHead(200, { 'Content-Type': 'application/xml; charset=utf-8' })
      res.end('<rss><channel><title>Unclosed')
      return
    }

    if (pathname === '/feed.xml' || pathname === '/atom.xml') {
      const inm = req.headers['if-none-match']
      const ims = req.headers['if-modified-since']
      if ((inm && inm === etag) || (ims && ims === lastModified)) {
        res.writeHead(304, { ETag: etag, 'Last-Modified': lastModified })
        res.end()
        return
      }
      const body = pathname === '/atom.xml' ? renderAtom() : renderRss()
      res.writeHead(200, {
        'Content-Type': 'application/xml; charset=utf-8',
        ETag: etag,
        'Last-Modified': lastModified,
        'Content-Length': String(Buffer.byteLength(body, 'utf8'))
      })
      res.end(req.method === 'HEAD' ? undefined : body)
      return
    }

    if (pathname.startsWith('/episodes/')) {
      serveBufferWithRange(req, res, episodeAudio, 'audio/wav')
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx)
  baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    feedUrl: `${baseUrl}/feed.xml`,
    atomUrl: `${baseUrl}/atom.xml`,
    badFeedUrl: `${baseUrl}/bad.xml`,
    requests,
    addEpisode(ep) {
      episodes.unshift({
        guid: ep.guid || `ep-${episodes.length + 1}`,
        title: ep.title || `Episode ${episodes.length + 1}`,
        fileName: ep.fileName || `episode${episodes.length + 1}.wav`,
        pubDate: ep.pubDate || new Date().toUTCString(),
        duration: ep.duration || '00:00:03',
        description: ep.description || ep.title || 'New episode'
      })
      version += 1
      etag = `"podcast-v${version}"`
      lastModified = new Date(Date.now() + version * 1000).toUTCString()
    },
    env: loopbackEnv(),
    close
  }
}

export async function createWebDavServer(ctx, opts = {}) {
  const sampleBuf = opts.audioBuffer || buildMinimalWavBuffer({ seconds: 2 })
  const username = opts.username ?? null
  const password = opts.password ?? null
  const expectedAuth =
    username != null && password != null
      ? `Basic ${Buffer.from(`${username}:${password}`, 'utf8').toString('base64')}`
      : null

  const dirs = new Set(['/', '/Music', ...(opts.dirs || [])])
  const files = new Map([['/Music/webdav-track.wav', sampleBuf]])
  if (opts.files && typeof opts.files === 'object') {
    for (const [k, v] of Object.entries(opts.files)) {
      const p = k.startsWith('/') ? k : `/${k}`
      const parent = p.slice(0, p.lastIndexOf('/')) || '/'
      dirs.add(parent)
      files.set(p, Buffer.isBuffer(v) ? v : sampleBuf)
    }
  }
  const requests = []

  const propXml = (path) => {
    const isDir = dirs.has(path)
    const href = path + (isDir && path !== '/' ? '/' : '')
    const len = isDir ? 0 : (files.get(path)?.length ?? 0)
    const name = path === '/' ? 'root' : path.split('/').pop()
    return `<D:response><D:href>${href}</D:href><D:propstat><D:prop><D:displayname>${name}</D:displayname><D:resourcetype>${isDir ? '<D:collection/>' : ''}</D:resourcetype><D:getcontenttype>${isDir ? 'httpd/unix-directory' : 'audio/wav'}</D:getcontenttype><D:getcontentlength>${len}</D:getcontentlength><D:getlastmodified>Wed, 01 Apr 2026 12:00:00 GMT</D:getlastmodified></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>`
  }

  const server = http.createServer((req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const normPath = decodeURIComponent(url.pathname).replace(/\/+$/, '') || '/'
    requests.push({ method: req.method, pathname: normPath, headers: { ...req.headers } })

    if (opts.digest401) {
      res.writeHead(401, {
        'WWW-Authenticate': 'Digest realm="Twilight WebDAV", nonce="e2enonce", qop="auth"'
      })
      res.end()
      return
    }

    if (expectedAuth && req.headers.authorization !== expectedAuth) {
      res.writeHead(401, { 'WWW-Authenticate': 'Basic realm="Twilight E2E WebDAV"' })
      res.end()
      return
    }

    if (!dirs.has(normPath) && !files.has(normPath)) {
      res.writeHead(404)
      res.end()
      return
    }

    if (req.method === 'OPTIONS') {
      res.writeHead(200, { DAV: '1, 2', Allow: 'OPTIONS, GET, HEAD, PROPFIND' })
      res.end()
      return
    }

    if (req.method === 'PROPFIND') {
      req.resume()
      const depth = String(req.headers.depth ?? '1')
      const children =
        depth === '0'
          ? []
          : [...dirs, ...files.keys()].filter(
              (x) => x !== '/' && x.slice(0, x.lastIndexOf('/') || 1) === normPath
            )
      const xml = `<?xml version="1.0" encoding="UTF-8"?><D:multistatus xmlns:D="DAV:">${[normPath, ...new Set(children)].map(propXml).join('')}</D:multistatus>`
      res.writeHead(207, {
        'Content-Type': 'application/xml; charset=utf-8',
        DAV: '1, 2'
      })
      res.end(xml)
      return
    }

    if ((req.method === 'GET' || req.method === 'HEAD') && files.has(normPath)) {
      serveBufferWithRange(req, res, files.get(normPath), 'audio/wav')
      return
    }

    res.writeHead(405)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx)
  const baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    requests,
    env: loopbackEnv(),
    close
  }
}

export async function createFtpServer(ctx, opts = {}) {
  const sampleBuf = opts.audioBuffer || buildMinimalWavBuffer({ seconds: 1 })
  const files = new Map([['/ftp-track.wav', sampleBuf]])
  if (opts.files && typeof opts.files === 'object') {
    for (const [k, v] of Object.entries(opts.files)) {
      const p = k.startsWith('/') ? k : `/${k}`
      files.set(p, Buffer.isBuffer(v) ? v : sampleBuf)
    }
  }
  const useTls = opts.tls === true
  const tlsCreds = useTls ? opts.tlsCreds || generateSelfSignedLoopbackPem(opts.certDir || null) : null
  const secureContext = tlsCreds
    ? tls.createSecureContext({ key: tlsCreds.keyPem, cert: tlsCreds.certPem })
    : null
  const expectedUser = opts.username ?? null
  const expectedPass = opts.password ?? null
  const commands = []
  const dataServers = new Set()

  const server = net.createServer((rawSocket) => {
    let ctrl = rawSocket
    let cwd = '/'
    let restOffset = 0
    let pendingUser = null
    let authed = expectedUser == null
    let protPrivate = false
    let pasvServer = null
    let pasvAccepted = null
    let buffer = ''

    const sendLine = (line) => {
      if (!ctrl.destroyed) {
        ctrl.write(`${line}\r\n`)
      }
    }

    const openPasvServer = async () => {
      if (pasvServer) {
        try {
          pasvServer.close()
        } catch {}
        dataServers.delete(pasvServer)
      }
      pasvAccepted = null
      let resolveAccepted
      const acceptedPromise = new Promise((r) => {
        resolveAccepted = r
      })
      const ds = net.createServer((dataSock) => {
        if (protPrivate && secureContext) {
          const tlsData = new tls.TLSSocket(dataSock, {
            isServer: true,
            secureContext
          })
          pasvAccepted = tlsData
          resolveAccepted(tlsData)
        } else {
          pasvAccepted = dataSock
          resolveAccepted(dataSock)
        }
      })
      dataServers.add(ds)
      pasvServer = ds
      await new Promise((r) => ds.listen(0, '127.0.0.1', r))
      const dataPort = ds.address().port
      return {
        port: dataPort,
        waitSocket: async () => {
          if (pasvAccepted) return pasvAccepted
          return Promise.race([
            acceptedPromise,
            new Promise((_, reject) => setTimeout(() => reject(new Error('PASV timeout')), 5000))
          ])
        }
      }
    }

    const handleLine = async (line) => {
      const trimmed = line.trim()
      if (!trimmed) return
      const spaceIdx = trimmed.indexOf(' ')
      const cmd = (spaceIdx === -1 ? trimmed : trimmed.slice(0, spaceIdx)).toUpperCase()
      const arg = spaceIdx === -1 ? '' : trimmed.slice(spaceIdx + 1).trim()
      commands.push({ cmd, arg })

      if (cmd === 'AUTH' && arg.toUpperCase() === 'TLS' && useTls && secureContext) {
        sendLine('234 Proceed with TLS negotiation')
        ctrl.removeAllListeners('data')
        const tlsCtrl = new tls.TLSSocket(rawSocket, {
          isServer: true,
          secureContext
        })
        ctrl = tlsCtrl
        attachDataHandler(tlsCtrl)
        return
      }
      if (cmd === 'USER') {
        pendingUser = arg
        sendLine('331 User name okay, need password')
        return
      }
      if (cmd === 'PASS') {
        if (
          expectedUser != null &&
          (pendingUser !== expectedUser || (expectedPass != null && arg !== expectedPass))
        ) {
          authed = false
          sendLine('530 Login incorrect')
        } else {
          authed = true
          sendLine('230 User logged in, proceed')
        }
        return
      }
      if (!authed && !['QUIT', 'FEAT', 'SYST', 'PBSZ', 'PROT'].includes(cmd)) {
        sendLine('530 Not logged in')
        return
      }
      if (cmd === 'SYST') {
        sendLine('215 UNIX Type: L8')
      } else if (cmd === 'FEAT') {
        ctrl.write('211-Features:\r\n UTF8\r\n SIZE\r\n REST STREAM\r\n PASV\r\n EPSV\r\n AUTH TLS\r\n PBSZ\r\n PROT\r\n211 End\r\n')
      } else if (cmd === 'OPTS') {
        sendLine('200 OK')
      } else if (cmd === 'PBSZ') {
        sendLine('200 PBSZ=0')
      } else if (cmd === 'PROT') {
        protPrivate = arg.toUpperCase() === 'P'
        sendLine(`200 Protection level set to ${arg.toUpperCase() || 'C'}`)
      } else if (cmd === 'TYPE') {
        sendLine(`200 Type set to ${arg || 'I'}`)
      } else if (cmd === 'PWD') {
        sendLine(`257 "${cwd}" is current directory`)
      } else if (cmd === 'CWD') {
        cwd = arg.startsWith('/') ? arg : `${cwd.replace(/\/$/, '')}/${arg}`
        if (!cwd.startsWith('/')) cwd = `/${cwd}`
        sendLine('250 Directory successfully changed')
      } else if (cmd === 'SIZE') {
        const target = arg.startsWith('/') ? arg : `${cwd.replace(/\/$/, '')}/${arg}`
        const f = files.get(target)
        if (!f) sendLine('550 File not found')
        else sendLine(`213 ${f.length}`)
      } else if (cmd === 'REST') {
        restOffset = Math.max(0, Number(arg) || 0)
        sendLine(`350 Restarting at ${restOffset}`)
      } else if (cmd === 'PASV') {
        const pasv = await openPasvServer()
        const p1 = (pasv.port >> 8) & 0xff
        const p2 = pasv.port & 0xff
        pasvServer._waitSocket = pasv.waitSocket
        sendLine(`227 Entering Passive Mode (127,0,0,1,${p1},${p2})`)
      } else if (cmd === 'EPSV') {
        const pasv = await openPasvServer()
        pasvServer._waitSocket = pasv.waitSocket
        sendLine(`229 Entering Extended Passive Mode (|||${pasv.port}|)`)
      } else if (cmd === 'LIST') {
        if (!pasvServer?._waitSocket) {
          sendLine('425 Use PASV or EPSV first')
          return
        }
        sendLine('150 Opening ASCII mode data connection for file list')
        const ds = await pasvServer._waitSocket()
        const lines = [...files.entries()].map(
          ([path, buf]) => `-rw-r--r-- 1 ftp ftp ${buf.length} Apr 01 12:00 ${path.replace(/^\//, '')}`
        )
        ds.end(`${lines.join('\r\n')}\r\n`)
        sendLine('226 Transfer complete')
      } else if (cmd === 'RETR') {
        const target = arg.startsWith('/') ? arg : `${cwd.replace(/\/$/, '')}/${arg}`
        const f = files.get(target)
        if (!f) {
          sendLine('550 File not found')
          return
        }
        if (!pasvServer?._waitSocket) {
          sendLine('425 Use PASV or EPSV first')
          return
        }
        sendLine(`150 Opening BINARY mode data connection for ${target} (${f.length} bytes)`)
        const ds = await pasvServer._waitSocket()
        const slice = f.subarray(restOffset)
        restOffset = 0
        ds.end(slice)
        sendLine('226 Transfer complete')
      } else if (cmd === 'QUIT') {
        sendLine('221 Goodbye')
        ctrl.end()
      } else {
        sendLine(`502 Command ${cmd} not implemented`)
      }
    }

    const attachDataHandler = (sock) => {
      sock.on('data', (chunk) => {
        buffer += chunk.toString('utf8')
        while (true) {
          const idx = buffer.indexOf('\n')
          if (idx === -1) break
          const line = buffer.slice(0, idx)
          buffer = buffer.slice(idx + 1)
          void handleLine(line)
        }
      })
    }

    attachDataHandler(rawSocket)
    rawSocket.once('close', () => {
      if (pasvServer) {
        try {
          pasvServer.close()
        } catch {}
        dataServers.delete(pasvServer)
      }
    })
    sendLine('220 Twilight E2E FTP Server Ready')
  })

  const { port, close } = await listenLoopback(server, ctx, async (destroyAll) => {
    for (const ds of dataServers) {
      try {
        ds.close()
      } catch {}
    }
    dataServers.clear()
    await destroyAll()
  })

  return {
    port,
    host: '127.0.0.1',
    tls: useTls,
    tlsCreds,
    commands,
    close
  }
}

export async function createSshProbeServer(ctx, opts = {}) {
  const banner = opts.banner || 'SSH-2.0-OpenSSH_8.9_TwilightE2E\r\n'
  const connections = []
  const server = net.createServer((socket) => {
    const rec = { remotePort: socket.remotePort, clientBanner: '' }
    connections.push(rec)
    socket.write(banner)
    socket.on('data', (chunk) => {
      rec.clientBanner += chunk.toString('utf8', 0, Math.min(chunk.length, 256))
    })
  })
  const { port, close } = await listenLoopback(server, ctx)
  return {
    port,
    host: '127.0.0.1',
    banner: banner.trim(),
    connections,
    close
  }
}

export async function createDlnaServer(ctx, opts = {}) {
  const sampleBuf = opts.audioBuffer || buildMinimalWavBuffer({ seconds: 2 })
  const friendlyName = opts.friendlyName || 'Twilight E2E DLNA Server'
  const udn = opts.udn || 'uuid:e2e-dlna-1234-5678'
  const soapActions = []
  const requests = []
  let baseUrl = ''

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({ method: req.method, pathname, headers: { ...req.headers } })

    if (
      pathname === '/' ||
      pathname === '/device.xml' ||
      pathname === '/description.xml' ||
      pathname === '/rootDesc.xml' ||
      pathname === '/upnp/description.xml'
    ) {
      const xml = `<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>${friendlyName}</friendlyName>
    <manufacturer>Twilight E2E</manufacturer>
    <modelName>LoopbackDMS</modelName>
    <UDN>${udn}</UDN>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>
        <SCPDURL>/scpd/ContentDir.xml</SCPDURL>
        <controlURL>/ctl/ContentDir</controlURL>
        <eventSubURL>/evt/ContentDir</eventSubURL>
      </service>
      <service>
        <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:AVTransport</serviceId>
        <SCPDURL>/scpd/AVTransport.xml</SCPDURL>
        <controlURL>/ctl/AVTransport</controlURL>
        <eventSubURL>/evt/AVTransport</eventSubURL>
      </service>
    </serviceList>
  </device>
</root>\n`
      res.writeHead(200, { 'Content-Type': 'text/xml; charset=utf-8' })
      res.end(xml)
      return
    }

    if (pathname === '/ctl/ContentDir' && req.method === 'POST') {
      const body = (await readRequestBody(req)).toString('utf8')
      const soapAction = String(req.headers.soapaction || '')
      soapActions.push({ path: pathname, soapAction, body })
      const didl = `&lt;DIDL-Lite xmlns=&quot;urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/&quot; xmlns:dc=&quot;http://purl.org/dc/elements/1.1/&quot; xmlns:upnp=&quot;urn:schemas-upnp-org:metadata-1-0/upnp/&quot;&gt;&lt;item id=&quot;track-1&quot; parentID=&quot;0&quot; restricted=&quot;1&quot;&gt;&lt;dc:title&gt;DLNA Test Track&lt;/dc:title&gt;&lt;dc:creator&gt;DLNA Artist&lt;/dc:creator&gt;&lt;upnp:class&gt;object.item.audioItem.musicTrack&lt;/upnp:class&gt;&lt;res protocolInfo=&quot;http-get:*:audio/wav:*&quot; size=&quot;${sampleBuf.length}&quot; duration=&quot;0:00:02.000&quot;&gt;${baseUrl}/dlna/song.wav&lt;/res&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;`
      const resp = `<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1">
      <Result>${didl}</Result>
      <NumberReturned>1</NumberReturned>
      <TotalMatches>1</TotalMatches>
      <UpdateID>1</UpdateID>
    </u:BrowseResponse>
  </s:Body>
</s:Envelope>\n`
      res.writeHead(200, { 'Content-Type': 'text/xml; charset=utf-8' })
      res.end(resp)
      return
    }

    if (pathname === '/ctl/AVTransport' && req.method === 'POST') {
      const body = (await readRequestBody(req)).toString('utf8')
      const soapAction = String(req.headers.soapaction || '')
      soapActions.push({ path: pathname, soapAction, body })
      res.writeHead(200, { 'Content-Type': 'text/xml; charset=utf-8' })
      res.end(
        '<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:AVTransportResponse xmlns:u="urn:schemas-upnp-org:service:AVTransport:1"/></s:Body></s:Envelope>'
      )
      return
    }

    if (pathname === '/dlna/song.wav') {
      serveBufferWithRange(req, res, sampleBuf, 'audio/wav')
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx)
  baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    deviceUrl: `${baseUrl}/device.xml`,
    requests,
    soapActions,
    env: loopbackEnv(),
    close
  }
}

function encodeVarint(v) {
  const bytes = []
  let num = v >>> 0
  while (num > 0x7f) {
    bytes.push((num & 0x7f) | 0x80)
    num >>>= 7
  }
  bytes.push(num)
  return Buffer.from(bytes)
}

function readVarint(buf, state) {
  let result = 0
  let shift = 0
  while (state.pos < buf.length && shift < 35) {
    const b = buf[state.pos]
    state.pos += 1
    result |= (b & 0x7f) << shift
    if ((b & 0x80) === 0) return result >>> 0
    shift += 7
  }
  throw new Error('Malformed protobuf varint')
}

function encodeProtoStr(fieldNum, str) {
  const strBuf = Buffer.from(String(str), 'utf8')
  return Buffer.concat([encodeVarint((fieldNum << 3) | 2), encodeVarint(strBuf.length), strBuf])
}

export function encodeCastMessage(msg) {
  return Buffer.concat([
    Buffer.from([0x08, 0x00]), // field 1: protocol_version = 0
    encodeProtoStr(2, msg.sourceId || msg.source_id || 'sender-0'),
    encodeProtoStr(3, msg.destinationId || msg.destination_id || 'receiver-0'),
    encodeProtoStr(4, msg.namespace),
    Buffer.from([0x28, 0x00]), // field 5: payload_type = 0 (STRING)
    encodeProtoStr(6, msg.payloadUtf8 || msg.payload_utf8 || '{}')
  ])
}

export function decodeCastMessage(buf) {
  const state = { pos: 0 }
  let sourceId = ''
  let destinationId = ''
  let namespace = ''
  let payloadUtf8 = ''
  while (state.pos < buf.length) {
    const tag = readVarint(buf, state)
    const field = tag >>> 3
    const wire = tag & 0x07
    if (wire === 0) {
      readVarint(buf, state)
    } else if (wire === 2) {
      const len = readVarint(buf, state)
      const end = state.pos + len
      if (end > buf.length) throw new Error('Truncated CastMessage string field')
      const text = buf.subarray(state.pos, end).toString('utf8')
      state.pos = end
      if (field === 2) sourceId = text
      else if (field === 3) destinationId = text
      else if (field === 4) namespace = text
      else if (field === 6) payloadUtf8 = text
    } else {
      break
    }
  }
  return { sourceId, destinationId, namespace, payloadUtf8 }
}

function sendCastFrame(socket, msg) {
  const payload = encodeCastMessage(msg)
  const frame = Buffer.alloc(4 + payload.length)
  frame.writeUInt32BE(payload.length, 0)
  payload.copy(frame, 4)
  socket.write(frame)
}

export async function createChromecastTlsServer(ctx, opts = {}) {
  const tlsCreds = opts.tlsCreds || generateSelfSignedLoopbackPem(opts.certDir || null)
  const receivedMessages = []
  const transportId = opts.transportId || 'e2e-media-transport-1'
  const sessionId = opts.sessionId || 'e2e-session-1'
  let mediaSessionId = 1

  const server = tls.createServer(
    {
      key: tlsCreds.keyPem,
      cert: tlsCreds.certPem
    },
    (socket) => {
      let rxBuf = Buffer.alloc(0)
      socket.on('data', (chunk) => {
        rxBuf = Buffer.concat([rxBuf, chunk])
        while (rxBuf.length >= 4) {
          const msgLen = rxBuf.readUInt32BE(0)
          if (rxBuf.length < 4 + msgLen) break
          const msgBuf = rxBuf.subarray(4, 4 + msgLen)
          rxBuf = rxBuf.subarray(4 + msgLen)
          const msg = decodeCastMessage(msgBuf)
          let parsedPayload = null
          try {
            parsedPayload = JSON.parse(msg.payloadUtf8)
          } catch {}
          receivedMessages.push({ ...msg, payload: parsedPayload })

          const reqType = parsedPayload?.type
          const requestId = parsedPayload?.requestId ?? 0
          if (msg.namespace === 'urn:x-cast:com.google.cast.tp.heartbeat' && reqType === 'PING') {
            sendCastFrame(socket, {
              sourceId: msg.destinationId,
              destinationId: msg.sourceId,
              namespace: msg.namespace,
              payloadUtf8: JSON.stringify({ type: 'PONG' })
            })
          } else if (msg.namespace === 'urn:x-cast:com.google.cast.receiver') {
            if (reqType === 'LAUNCH' || reqType === 'GET_STATUS') {
              sendCastFrame(socket, {
                sourceId: 'receiver-0',
                destinationId: msg.sourceId,
                namespace: msg.namespace,
                payloadUtf8: JSON.stringify({
                  requestId,
                  type: 'RECEIVER_STATUS',
                  status: {
                    applications: [
                      {
                        appId: parsedPayload?.appId || 'CC1AD845',
                        displayName: 'Default Media Receiver',
                        sessionId,
                        transportId
                      }
                    ]
                  }
                })
              })
            }
          } else if (msg.namespace === 'urn:x-cast:com.google.cast.media') {
            if (reqType === 'LOAD') mediaSessionId += 1
            const playerState =
              reqType === 'PAUSE'
                ? 'PAUSED'
                : reqType === 'STOP'
                  ? 'IDLE'
                  : 'PLAYING'
            sendCastFrame(socket, {
              sourceId: transportId,
              destinationId: msg.sourceId,
              namespace: msg.namespace,
              payloadUtf8: JSON.stringify({
                requestId,
                type: 'MEDIA_STATUS',
                status: [
                  {
                    mediaSessionId,
                    playerState,
                    currentTime: parsedPayload?.currentTime ?? 0
                  }
                ]
              })
            })
          }
        }
      })
    }
  )

  const { port, close } = await listenLoopback(server, ctx)
  return {
    port,
    host: '127.0.0.1',
    tlsCreds,
    receivedMessages,
    close
  }
}

export async function createPluginIndexServer(ctx, opts = {}) {
  const keyPair = opts.keyPair || generateEd25519PublisherKeys(opts.keyOptions || {})
  const outDir = opts.outDir ? resolve(opts.outDir) : ctx?.allocateDir?.('plugin-index-trust') || mkdtempSync(join(tmpdir(), 'twilight-plugin-trust-'))
  mkdirSync(outDir, { recursive: true })
  const ownedTmpDir = !opts.outDir && !ctx?.allocateDir ? outDir : null

  const trustedPublishersPath = join(outDir, 'trusted-publishers.json')
  writeJsonNoBom(trustedPublishersPath, {
    schemaVersion: 1,
    keys: opts.keys || [keyPair.record],
    revokedKeyIds: opts.revokedKeyIds || []
  })

  const pluginId = opts.pluginId || 'com.e2e.loopback.source'
  const tepBuffer =
    opts.tepBuffer ||
    buildStoredZip([
      [
        'plugin.json',
        JSON.stringify(
          {
            id: pluginId,
            name: opts.pluginName || 'E2E Loopback Source',
            version: opts.pluginVersion || '1.0.0',
            apiVersion: 4,
            type: ['music-source'],
            main: 'index.mjs'
          },
          null,
          2
        )
      ],
      ['index.mjs', 'export function activate() {}\nexport function deactivate() {}\n']
    ])
  const checksumSha256 =
    opts.corruptChecksum === true
      ? '0'.repeat(64)
      : createHash('sha256').update(tepBuffer).digest('hex')

  let baseUrl = ''
  let etag = opts.etag || '"plugin-index-v1"'
  const requests = []

  const buildEntries = () => {
    const rawEntries = opts.rawEntries || [
      {
        id: pluginId,
        name: opts.pluginName || 'E2E Loopback Source',
        version: opts.pluginVersion || '1.0.0',
        description: 'Signed loopback plugin package for E2E verification',
        author: keyPair.publisherName,
        license: 'MIT',
        apiVersion: 4,
        type: ['music-source'],
        main: 'index.mjs',
        sourceUrl: `${baseUrl}/packages/${pluginId}.tep`,
        checksumSha256,
        verified: true
      }
    ]
    return rawEntries.map((entry) =>
      opts.unsigned === true ? entry : signPluginIndexEntry(entry, baseUrl, keyPair)
    )
  }

  const server = http.createServer((req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({ method: req.method, pathname, headers: { ...req.headers } })

    if (pathname === '/plugins.json') {
      if (req.headers['if-none-match'] === etag) {
        res.writeHead(304, { ETag: etag })
        res.end()
        return
      }
      const payload = JSON.stringify({ plugins: buildEntries() }, null, 2)
      res.writeHead(200, {
        'Content-Type': 'application/json; charset=utf-8',
        ETag: etag,
        'Content-Length': String(Buffer.byteLength(payload, 'utf8'))
      })
      res.end(req.method === 'HEAD' ? undefined : payload)
      return
    }

    if (pathname === `/packages/${pluginId}.tep` || pathname.endsWith('.tep')) {
      const body = opts.packages?.[pathname] || tepBuffer
      res.writeHead(200, {
        'Content-Type': 'application/octet-stream',
        'Content-Length': String(body.length)
      })
      res.end(req.method === 'HEAD' ? undefined : body)
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx, async (destroyAll) => {
    await destroyAll()
    if (ownedTmpDir) {
      rmSync(ownedTmpDir, { recursive: true, force: true })
    }
  })
  baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    indexUrl: `${baseUrl}/plugins.json`,
    trustedPublishersPath,
    keyPair,
    checksumSha256,
    requests,
    setEtag(nextEtag) {
      etag = nextEtag
    },
    env: loopbackEnv({
      TWILIGHT_PLUGIN_INDEX_URL: `${baseUrl}/plugins.json`,
      TWILIGHT_TRUSTED_PUBLISHERS_PATH: trustedPublishersPath
    }),
    close
  }
}

export async function createTelemetryServer(ctx, opts = {}) {
  const receivedBatches = []
  const receivedEvents = []
  const requests = []
  let faultStatus = opts.status ?? null

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    const rawBody = await readRequestBody(req)
    let json = null
    try {
      json = rawBody.length > 0 ? JSON.parse(rawBody.toString('utf8')) : null
    } catch {}
    requests.push({ method: req.method, pathname, headers: { ...req.headers }, json })

    if (faultStatus) {
      res.writeHead(faultStatus, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ error: `Telemetry fault ${faultStatus}` }))
      return
    }

    if (req.method === 'POST' && (pathname === '/v1/events' || pathname === '/events')) {
      if (json) {
        receivedBatches.push(json)
        if (Array.isArray(json.events)) {
          receivedEvents.push(...json.events)
        }
      }
      res.writeHead(202, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ accepted: true, count: json?.events?.length ?? 0 }))
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx)
  const baseUrl = `http://127.0.0.1:${port}`
  const endpointUrl = `${baseUrl}/v1/events`
  return {
    port,
    baseUrl,
    endpointUrl,
    requests,
    receivedBatches,
    receivedEvents,
    setFaultStatus: (status) => {
      faultStatus = status
    },
    env: loopbackEnv({
      TWILIGHT_TELEMETRY_ENDPOINT_URL: endpointUrl
    }),
    close
  }
}

export async function createStreamingProviderServer(ctx, opts = {}) {
  const streamAudio = opts.audioBuffer || buildMinimalWavBuffer({ seconds: 2 })
  let failAuth = opts.failAuth === true
  let expireFirstUrl = opts.expireFirstUrl === true
  let firstResolvedServed = false
  const requests = []
  let baseUrl = ''

  const server = http.createServer((req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({
      method: req.method,
      pathname,
      query: Object.fromEntries(url.searchParams),
      headers: { ...req.headers }
    })

    if (failAuth) {
      res.writeHead(401, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ code: 401, message: 'Unauthorized' }))
      return
    }

    if (pathname === '/api/ncm/login/status') {
      res.writeHead(200, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ data: { code: 200, profile: { userId: 1001, nickname: 'E2E' } } }))
      return
    }

    if (pathname === '/api/ncm/toplist' || pathname === '/api/provider/toplists') {
      res.writeHead(200, { 'Content-Type': 'application/json' })
      res.end(
        JSON.stringify({
          list: [
            {
              id: 'e2e-toplist-1',
              name: 'E2E Hot Songs',
              tracks: [
                {
                  id: 'prov-track-1',
                  title: 'Loopback Provider Song',
                  artist: 'Loopback Artist',
                  durationMs: 2000
                }
              ]
            }
          ]
        })
      )
      return
    }

    if (pathname === '/api/provider/search') {
      const q = url.searchParams.get('q') || 'test'
      res.writeHead(200, { 'Content-Type': 'application/json' })
      res.end(
        JSON.stringify({
          tracks: [
            {
              id: 'prov-track-1',
              title: `Result for ${q}`,
              artist: 'Loopback Artist',
              durationMs: 2000
            }
          ]
        })
      )
      return
    }

    if (pathname === '/api/provider/resolve') {
      const suffix = expireFirstUrl && !firstResolvedServed ? 'expired' : 'valid'
      res.writeHead(200, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ url: `${baseUrl}/stream/${suffix}.wav`, format: 'wav' }))
      return
    }

    if (pathname.startsWith('/stream/')) {
      if (expireFirstUrl && !firstResolvedServed && pathname.includes('expired')) {
        firstResolvedServed = true
        res.writeHead(403, { 'Content-Type': 'application/json' })
        res.end(JSON.stringify({ code: 403, message: 'URL expired' }))
        return
      }
      serveBufferWithRange(req, res, streamAudio, 'audio/wav')
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx)
  baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    requests,
    setFailAuth: (flag) => {
      failAuth = Boolean(flag)
    },
    setExpireFirstUrl: (flag) => {
      expireFirstUrl = Boolean(flag)
      firstResolvedServed = false
    },
    env: loopbackEnv({
      TWILIGHT_NCM_BASE_URL: baseUrl
    }),
    close
  }
}

export async function createUpdateFeedServer(ctx, opts = {}) {
  const payload = opts.installerBuffer || Buffer.from('MZ-E2E-MOCK-INSTALLER-PAYLOAD', 'utf8')
  const sha256 =
    opts.wrongChecksum === true
      ? 'f'.repeat(64)
      : createHash('sha256').update(payload).digest('hex')
  const version = opts.version || '99.0.0-e2e'
  let failStatus = opts.failStatus ?? null
  const requests = []
  let baseUrl = ''

  const server = http.createServer((req, res) => {
    const url = new URL(req.url || '/', 'http://127.0.0.1')
    const pathname = decodeURIComponent(url.pathname)
    requests.push({ method: req.method, pathname, headers: { ...req.headers } })

    if (failStatus) {
      res.writeHead(failStatus, { 'Content-Type': 'application/json' })
      res.end(JSON.stringify({ error: `Update feed error ${failStatus}` }))
      return
    }

    if (pathname === '/releases.json') {
      res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' })
      res.end(
        JSON.stringify([
          {
            tag_name: `v${version}`,
            name: `Twilight Echo ${version}`,
            assets: [
              {
                name: `TwilightEcho-Setup-${version}.exe`,
                browser_download_url: `${baseUrl}/downloads/TwilightEcho-Setup-${version}.exe`,
                size: payload.length,
                sha256
              }
            ]
          }
        ])
      )
      return
    }

    if (pathname.startsWith('/downloads/') && pathname.endsWith('.exe')) {
      serveBufferWithRange(req, res, payload, 'application/octet-stream')
      return
    }

    res.writeHead(404)
    res.end()
  })

  const { port, close } = await listenLoopback(server, ctx)
  baseUrl = `http://127.0.0.1:${port}`
  return {
    port,
    baseUrl,
    feedUrl: `${baseUrl}/releases.json`,
    sha256,
    requests,
    setFailStatus: (status) => {
      failStatus = status
    },
    env: loopbackEnv({
      TWILIGHT_UPDATE_FEED_URL: `${baseUrl}/releases.json`
    }),
    close
  }
}
