import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { DatabaseSync } from 'node:sqlite'

export const ALL_BUILTIN_NAV_ORDER = [
  'local-home',
  'search',
  'streaming-home',
  'discover',
  'library',
  'cloud',
  'allSongs',
  'albums',
  'artists',
  'playlists',
  'folders',
  'genres',
  'recent',
  'analytics',
  'radio',
  'network'
]

export const DEFAULT_E2E_SETTINGS = {
  onboardingCompleted: true,
  language: 'zh-CN',
  theme: 'dark',
  homePageMode: 'local',
  startupHomePage: 'local',
  libraryFolders: [],
  watchLibrary: false,
  windowTransparency: false,
  launchAtLogin: false,
  smtcEnabled: false,
  globalShortcuts: false,
  remoteControlEnabled: false,
  closeWindowBehavior: 'quit',
  nowPlayingBackground: 'solid',
  playbackResumeMode: 'off',
  softwareVolume: 0,
  audioOutput: 'bridge-pcm',
  audioDevice: '48000/2',
  musicIdentification: {
    setup: 'declined',
    newImports: false,
    history: false
  }
}

export function writeJsonNoBom(filePath, data) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const text = `${JSON.stringify(data, null, 2)}\n`
  writeFileSync(abs, Buffer.from(text, 'utf8'))
  return abs
}

export function createIsolatedProfile(baseDir, opts = {}) {
  const root = resolve(baseDir)
  const profileDir = join(root, opts.profileName || 'profile')
  const dataDir = join(profileDir, 'data')
  const cacheDir = join(profileDir, 'cache')
  const musicDir = join(root, 'music')
  const logDir = join(root, 'logs')
  const legacyDir = join(root, 'legacy-userdata')

  mkdirSync(dataDir, { recursive: true })
  mkdirSync(cacheDir, { recursive: true })
  mkdirSync(musicDir, { recursive: true })
  mkdirSync(logDir, { recursive: true })

  return {
    root,
    profileDir,
    dataDir,
    cacheDir,
    musicDir,
    logDir,
    legacyDir,
    settingsPath: join(dataDir, 'settings.json'),
    dbPath: join(dataDir, 'twilight.sqlite'),
    electronSettingsPath: join(profileDir, 'settings.json')
  }
}

export function buildSettingsPayload(overrides = {}, opts = {}) {
  const settings = {
    ...DEFAULT_E2E_SETTINGS,
    ...overrides,
    musicIdentification: {
      ...DEFAULT_E2E_SETTINGS.musicIdentification,
      ...(overrides.musicIdentification || {})
    }
  }
  if (overrides.audioOutput === undefined) {
    settings.audioOutput = DEFAULT_E2E_SETTINGS.audioOutput
  }
  if (overrides.audioDevice === undefined) {
    settings.audioDevice = DEFAULT_E2E_SETTINGS.audioDevice
  }
  if (opts.allowHardwareAudio === true) {
    if (overrides.audioOutput === undefined) {
      delete settings.audioOutput
    }
    if (overrides.audioDevice === undefined) {
      delete settings.audioDevice
    }
  }
  if (overrides.softwareVolume === undefined) {
    if (overrides.muted === true) {
      settings.softwareVolume = 0
    } else if (typeof overrides.volume === 'number' && Number.isFinite(overrides.volume)) {
      settings.softwareVolume = Math.max(0, Math.min(1, overrides.volume))
    } else {
      settings.softwareVolume = DEFAULT_E2E_SETTINGS.softwareVolume
    }
  }
  if (opts.includeHiddenPages && !overrides.navigationPages) {
    settings.navigationPages = {
      version: 1,
      order: [...ALL_BUILTIN_NAV_ORDER],
      hidden: []
    }
  }
  if (opts.onboarding === true) {
    settings.onboardingCompleted = false
    if (!overrides.libraryFolders) {
      settings.libraryFolders = []
    }
  }
  return settings
}

export function writeGpuiSettings(profileDir, overrides = {}, opts = {}) {
  const settings = buildSettingsPayload(overrides, opts)
  return writeJsonNoBom(join(resolve(profileDir), 'data', 'settings.json'), settings)
}

export function writeElectronSettings(userDataDir, overrides = {}, opts = {}) {
  const settings = buildSettingsPayload(overrides, opts)
  return writeJsonNoBom(join(resolve(userDataDir), 'settings.json'), settings)
}

export function writeWavFixture(filePath, opts = {}) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })

  const sampleRate = opts.sampleRate ?? 44100
  const channels = opts.channels ?? 2
  const bitsPerSample = opts.bitsPerSample ?? 16
  const seconds = opts.seconds ?? 2
  // Silent PCM by default so automated tests never emit audible tones over the user's speakers.
  // Callers that intentionally need a non-zero waveform for offline-only analysis (e.g. EBU R128
  // loudness calculation without speaker playback) must explicitly pass `allowNonZeroOfflineOnly: true`.
  const allowNonZeroOfflineOnly = opts.allowNonZeroOfflineOnly === true
  const requestedAmplitude = Number(opts.amplitude ?? 0)
  const amplitude =
    allowNonZeroOfflineOnly && Number.isFinite(requestedAmplitude)
      ? Math.max(0, Math.min(1, requestedAmplitude))
      : 0
  const requestedFreqHz = Number(opts.freqHz ?? (amplitude > 0 ? 440 : 0))
  const freqHz =
    amplitude > 0 && Number.isFinite(requestedFreqHz) && requestedFreqHz > 0
      ? requestedFreqHz
      : 0

  const bytesPerSample = Math.max(1, Math.floor(bitsPerSample / 8))
  const totalFrames = Math.max(1, Math.round(sampleRate * seconds))
  const dataSize = totalFrames * channels * bytesPerSample
  const byteRate = sampleRate * channels * bytesPerSample
  const blockAlign = channels * bytesPerSample

  const buf = Buffer.alloc(44 + dataSize)
  buf.write('RIFF', 0, 'ascii')
  buf.writeUInt32LE(36 + dataSize, 4)
  buf.write('WAVE', 8, 'ascii')
  buf.write('fmt ', 12, 'ascii')
  buf.writeUInt32LE(16, 16)
  buf.writeUInt16LE(1, 20)
  buf.writeUInt16LE(channels, 22)
  buf.writeUInt32LE(sampleRate, 24)
  buf.writeUInt32LE(byteRate, 28)
  buf.writeUInt16LE(blockAlign, 32)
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

  writeFileSync(abs, buf)
  return {
    filePath: abs,
    bytes: buf.length,
    durationSeconds: seconds,
    sampleRate,
    channels,
    bitsPerSample
  }
}

export function writeM3uFixture(filePath, entries = []) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const lines = ['#EXTM3U']
  for (const entry of entries) {
    if (typeof entry === 'string') {
      lines.push(entry)
    } else {
      const duration = entry.duration ?? -1
      const title = entry.title ?? 'Track'
      lines.push(`#EXTINF:${duration},${title}`)
      lines.push(entry.path)
    }
  }
  writeFileSync(abs, Buffer.from(`${lines.join('\n')}\n`, 'utf8'))
  return abs
}

export function writePlsFixture(filePath, entries = []) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const lines = ['[playlist]']
  entries.forEach((entry, idx) => {
    const n = idx + 1
    const item = typeof entry === 'string' ? { path: entry } : entry
    lines.push(`File${n}=${item.path}`)
    if (item.title) lines.push(`Title${n}=${item.title}`)
    if (item.duration != null) lines.push(`Length${n}=${Math.round(item.duration)}`)
  })
  lines.push(`NumberOfEntries=${entries.length}`)
  lines.push('Version=2')
  writeFileSync(abs, Buffer.from(`${lines.join('\n')}\n`, 'utf8'))
  return abs
}

export function writeLrcFixture(filePath, lines = [], meta = {}) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const out = []
  if (meta.title) out.push(`[ti:${meta.title}]`)
  if (meta.artist) out.push(`[ar:${meta.artist}]`)
  if (meta.album) out.push(`[al:${meta.album}]`)
  const defaultLines =
    lines.length > 0
      ? lines
      : [
          { time: '00:00.00', text: 'First lyric line' },
          { time: '00:02.50', text: 'Second lyric line' },
          { time: '00:05.00', text: 'Third lyric line' }
        ]
  for (const row of defaultLines) {
    if (typeof row === 'string') {
      out.push(row)
    } else {
      out.push(`[${row.time}]${row.text}`)
    }
  }
  writeFileSync(abs, Buffer.from(`${out.join('\n')}\n`, 'utf8'))
  return abs
}

export function writeTtmlFixture(filePath, opts = {}) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const lines = opts.lines || [
    {
      begin: '00:00.000',
      end: '00:03.000',
      agent: 'v1',
      words: [
        { begin: '00:00.000', end: '00:01.000', text: 'Hello ' },
        { begin: '00:01.000', end: '00:03.000', text: 'Twilight' }
      ]
    },
    {
      begin: '00:03.000',
      end: '00:06.000',
      agent: 'v2',
      words: [
        { begin: '00:03.000', end: '00:04.500', text: 'Echo ' },
        { begin: '00:04.500', end: '00:06.000', text: 'World' }
      ]
    }
  ]

  const pXml = lines
    .map((line) => {
      const agentAttr = line.agent ? ` ttm:agent="${line.agent}"` : ''
      if (Array.isArray(line.words) && line.words.length > 0) {
        const spans = line.words
          .map((w) => `<span begin="${w.begin}" end="${w.end}">${w.text}</span>`)
          .join('')
        return `      <p begin="${line.begin}" end="${line.end}"${agentAttr}>${spans}</p>`
      }
      return `      <p begin="${line.begin}" end="${line.end}"${agentAttr}>${line.text || ''}</p>`
    })
    .join('\n')

  const xml = [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:amll="http://www.example.com/amll">',
    '  <head>',
    '    <metadata>',
    '      <ttm:agent type="person" xml:id="v1"/>',
    '      <ttm:agent type="other" xml:id="v2"/>',
    '    </metadata>',
    '  </head>',
    '  <body>',
    '    <div>',
    pXml,
    '    </div>',
    '  </body>',
    '</tt>',
    ''
  ].join('\n')

  writeFileSync(abs, Buffer.from(xml, 'utf8'))
  return abs
}

export function writeThemeFixture(filePath, theme = {}) {
  const payload = {
    schemaVersion: 1,
    id: theme.id || 'e2e-custom-theme',
    name: theme.name || 'E2E Custom Theme',
    mode: theme.mode || 'dark',
    author: theme.author || 'E2E',
    version: theme.version || '1.0.0',
    tokens: {
      '--te-primary-500': '#5b8cff',
      '--te-primary-400': '#7aa2ff',
      '--te-primary-300': '#9dbbff',
      ...(theme.tokens || {})
    },
    css: theme.css ?? ''
  }
  return writeJsonNoBom(filePath, payload)
}

export function writePluginFixture(pluginDir, manifest = {}, entryCode = '') {
  const dir = resolve(pluginDir)
  mkdirSync(dir, { recursive: true })
  const pluginId = manifest.id || 'e2e-sample-plugin'
  const fullManifest = {
    id: pluginId,
    name: manifest.name || 'E2E Sample Plugin',
    version: manifest.version || '1.0.0',
    main: manifest.main || 'index.js',
    apiVersion: manifest.apiVersion || '1.0',
    permissions: manifest.permissions || [],
    ...manifest
  }
  writeJsonNoBom(join(dir, 'manifest.json'), fullManifest)
  const mainFile = join(dir, fullManifest.main)
  const code =
    entryCode ||
    `module.exports = { activate() {}, deactivate() {} };\n`
  mkdirSync(dirname(mainFile), { recursive: true })
  writeFileSync(mainFile, Buffer.from(code, 'utf8'))
  return {
    pluginDir: dir,
    manifestPath: join(dir, 'manifest.json'),
    entryPath: mainFile,
    manifest: fullManifest
  }
}

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256)
  for (let n = 0; n < 256; n += 1) {
    let c = n
    for (let k = 0; k < 8; k += 1) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    }
    table[n] = c >>> 0
  }
  return table
})()

function crc32(buf) {
  let c = 0xffffffff
  for (let i = 0; i < buf.length; i += 1) {
    c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8)
  }
  return (c ^ 0xffffffff) >>> 0
}

export function buildStoredZip(entries = []) {
  const localParts = []
  const centralParts = []
  let offset = 0

  for (const [rawName, content] of entries) {
    const name = String(rawName).replaceAll('\\', '/')
    const nameBuf = Buffer.from(name, 'utf8')
    const dataBuf = Buffer.isBuffer(content) ? content : Buffer.from(String(content), 'utf8')
    const crc = crc32(dataBuf)

    const local = Buffer.alloc(30 + nameBuf.length)
    local.writeUInt32LE(0x04034b50, 0)
    local.writeUInt16LE(20, 4)
    local.writeUInt16LE(0x0800, 6)
    local.writeUInt16LE(0, 8)
    local.writeUInt16LE(0, 10)
    local.writeUInt16LE(0, 12)
    local.writeUInt32LE(crc, 14)
    local.writeUInt32LE(dataBuf.length, 18)
    local.writeUInt32LE(dataBuf.length, 22)
    local.writeUInt16LE(nameBuf.length, 26)
    local.writeUInt16LE(0, 28)
    nameBuf.copy(local, 30)
    localParts.push(local, dataBuf)

    const central = Buffer.alloc(46 + nameBuf.length)
    central.writeUInt32LE(0x02014b50, 0)
    central.writeUInt16LE(20, 4)
    central.writeUInt16LE(20, 6)
    central.writeUInt16LE(0x0800, 8)
    central.writeUInt16LE(0, 10)
    central.writeUInt16LE(0, 12)
    central.writeUInt16LE(0, 14)
    central.writeUInt32LE(crc, 16)
    central.writeUInt32LE(dataBuf.length, 20)
    central.writeUInt32LE(dataBuf.length, 24)
    central.writeUInt16LE(nameBuf.length, 28)
    central.writeUInt16LE(0, 30)
    central.writeUInt16LE(0, 32)
    central.writeUInt16LE(0, 34)
    central.writeUInt16LE(0, 36)
    central.writeUInt32LE(0, 38)
    central.writeUInt32LE(offset, 42)
    nameBuf.copy(central, 46)
    centralParts.push(central)

    offset += local.length + dataBuf.length
  }

  const centralSize = centralParts.reduce((s, b) => s + b.length, 0)
  const eocd = Buffer.alloc(22)
  eocd.writeUInt32LE(0x06054b50, 0)
  eocd.writeUInt16LE(0, 4)
  eocd.writeUInt16LE(0, 6)
  eocd.writeUInt16LE(entries.length, 8)
  eocd.writeUInt16LE(entries.length, 10)
  eocd.writeUInt32LE(centralSize, 12)
  eocd.writeUInt32LE(offset, 16)
  eocd.writeUInt16LE(0, 20)

  return Buffer.concat([...localParts, ...centralParts, eocd])
}

export function writeStoredZip(filePath, entries = []) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const zipBuf = buildStoredZip(entries)
  writeFileSync(abs, zipBuf)
  return { filePath: abs, bytes: zipBuf.length, entryCount: entries.length }
}

function buildInfoSubchunk(id4, text) {
  const strBytes = Buffer.from(`${String(text)}\0`, 'utf8')
  const pad = strBytes.length % 2
  const out = Buffer.alloc(8 + strBytes.length + pad)
  out.write(id4, 0, 'ascii')
  out.writeUInt32LE(strBytes.length, 4)
  strBytes.copy(out, 8)
  return out
}

export function writeTaggedWavFixture(filePath, opts = {}) {
  const base = writeWavFixture(filePath, opts)
  const orig = readFileSync(base.filePath)

  const infoParts = [Buffer.from('INFO', 'ascii')]
  const tags = {}
  const pushTag = (fourcc, key, val) => {
    if (val === undefined || val === null || val === '') return
    const str = String(val)
    tags[key] = str
    infoParts.push(buildInfoSubchunk(fourcc, str))
  }

  pushTag('INAM', 'title', opts.title)
  pushTag('IART', 'artist', opts.artist)
  pushTag('IPRD', 'album', opts.album)
  pushTag('IGNR', 'genre', opts.genre)
  pushTag('ICRD', 'year', opts.year)
  pushTag('ITRK', 'trackNumber', opts.trackNumber ?? opts.track)
  pushTag('ICMT', 'comment', opts.comment)

  if (infoParts.length === 1) {
    return { ...base, tags }
  }

  const listPayload = Buffer.concat(infoParts)
  const listPad = listPayload.length % 2
  const listHeader = Buffer.alloc(8)
  listHeader.write('LIST', 0, 'ascii')
  listHeader.writeUInt32LE(listPayload.length, 4)

  const parts = [orig, listHeader, listPayload]
  if (listPad) parts.push(Buffer.alloc(1))
  const combined = Buffer.concat(parts)
  combined.writeUInt32LE(combined.length - 8, 4)
  writeFileSync(base.filePath, combined)

  return {
    ...base,
    bytes: combined.length,
    tags
  }
}

function flacCrc8(buf) {
  let crc = 0
  for (let i = 0; i < buf.length; i += 1) {
    crc ^= buf[i]
    for (let b = 0; b < 8; b += 1) {
      crc = (crc & 0x80) !== 0 ? ((crc << 1) ^ 0x07) & 0xff : (crc << 1) & 0xff
    }
  }
  return crc
}

function flacCrc16(buf) {
  let crc = 0
  for (let i = 0; i < buf.length; i += 1) {
    crc ^= buf[i] << 8
    for (let b = 0; b < 8; b += 1) {
      crc = (crc & 0x8000) !== 0 ? ((crc << 1) ^ 0x8005) & 0xffff : (crc << 1) & 0xffff
    }
  }
  return crc
}

function encodeFlacUtf8Number(n) {
  if (n < 0x80) return Buffer.from([n])
  const bytes = []
  let tmp = n
  let mask = 0x3f
  while (tmp > mask) {
    bytes.unshift(0x80 | (tmp & 0x3f))
    tmp = Math.floor(tmp / 64)
    mask >>= 1
  }
  const prefix = (0xff << (8 - (bytes.length + 1))) & 0xff
  bytes.unshift(prefix | tmp)
  return Buffer.from(bytes)
}

export function buildMinimalFlacBuffer(opts = {}) {
  const sampleRate = Math.max(8000, Math.min(655350, Math.round(opts.sampleRate ?? 44100)))
  const channels = Math.max(1, Math.min(8, Math.round(opts.channels ?? 2)))
  const bitsPerSample = opts.bitsPerSample === 24 ? 24 : 16
  const seconds = Math.max(0.05, Number(opts.seconds ?? 1))
  const blockSize = 1024
  const totalSamples = Math.max(blockSize, Math.round(sampleRate * seconds))
  const bytesPerSample = bitsPerSample / 8

  const chunks = [Buffer.from('fLaC', 'ascii')]
  const frames = []
  let remaining = totalSamples
  let frameIndex = 0
  let minFrameSize = 0xffffffff
  let maxFrameSize = 0

  while (remaining > 0) {
    const curBlock = Math.min(blockSize, remaining)
    const isCode1024 = curBlock === 1024
    const blockCode = isCode1024 ? 0x0a : 0x07
    const hdrParts = [
      Buffer.from([
        0xff,
        0xf8,
        (blockCode << 4) | 0x00,
        ((channels - 1) << 4) | 0x00
      ]),
      encodeFlacUtf8Number(frameIndex)
    ]
    if (!isCode1024) {
      const b16 = Buffer.alloc(2)
      b16.writeUInt16BE(curBlock - 1, 0)
      hdrParts.push(b16)
    }
    const headerNoCrc = Buffer.concat(hdrParts)
    const crc8 = flacCrc8(headerNoCrc)
    const subframeBytes = channels * (1 + bytesPerSample)
    const frameWithoutCrc16 = Buffer.alloc(headerNoCrc.length + 1 + subframeBytes)
    headerNoCrc.copy(frameWithoutCrc16, 0)
    frameWithoutCrc16[headerNoCrc.length] = crc8
    // All subframes are CONSTANT(0): header byte 0x00 + zero sample bytes (already zero-filled)
    const crc16 = flacCrc16(frameWithoutCrc16)
    const frameBuf = Buffer.alloc(frameWithoutCrc16.length + 2)
    frameWithoutCrc16.copy(frameBuf, 0)
    frameBuf.writeUInt16BE(crc16, frameWithoutCrc16.length)
    frames.push(frameBuf)

    if (frameBuf.length < minFrameSize) minFrameSize = frameBuf.length
    if (frameBuf.length > maxFrameSize) maxFrameSize = frameBuf.length

    remaining -= curBlock
    frameIndex += 1
  }

  const streamInfo = Buffer.alloc(34)
  streamInfo.writeUInt16BE(blockSize, 0)
  streamInfo.writeUInt16BE(blockSize, 2)
  streamInfo.writeUIntBE(minFrameSize, 4, 3)
  streamInfo.writeUIntBE(maxFrameSize, 7, 3)

  const packed =
    (BigInt(sampleRate) << 44n) |
    (BigInt(channels - 1) << 41n) |
    (BigInt(bitsPerSample - 1) << 36n) |
    BigInt(totalSamples)
  streamInfo.writeBigUInt64BE(packed, 10)

  const md5Hash = createHash('md5')
  const zeroChunk = Buffer.alloc(Math.min(65536, totalSamples * channels * bytesPerSample))
  let md5Rem = totalSamples * channels * bytesPerSample
  while (md5Rem > 0) {
    const n = Math.min(zeroChunk.length, md5Rem)
    md5Hash.update(n === zeroChunk.length ? zeroChunk : zeroChunk.subarray(0, n))
    md5Rem -= n
  }
  md5Hash.digest().copy(streamInfo, 18)

  const metaHeader = Buffer.alloc(4)
  metaHeader[0] = 0x80 // last-metadata-block = 1, type = 0 (STREAMINFO)
  metaHeader.writeUIntBE(34, 1, 3)

  chunks.push(metaHeader, streamInfo, ...frames)
  return Buffer.concat(chunks)
}

export function writeFlacFixture(filePath, opts = {}) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const sampleRate = opts.sampleRate ?? 44100
  const channels = opts.channels ?? 2
  const bitsPerSample = opts.bitsPerSample === 24 ? 24 : 16
  const seconds = opts.seconds ?? 1
  const buf = buildMinimalFlacBuffer({ sampleRate, channels, bitsPerSample, seconds })
  writeFileSync(abs, buf)
  return {
    filePath: abs,
    bytes: buf.length,
    durationSeconds: seconds,
    sampleRate,
    channels,
    bitsPerSample
  }
}

export function writeCueFixture(filePath, opts = {}) {
  const abs = resolve(filePath)
  mkdirSync(dirname(abs), { recursive: true })
  const audioFile = opts.audioFile || 'disc.wav'
  const fileFormat = opts.fileFormat || 'WAVE'
  const albumTitle = opts.albumTitle || 'E2E CUE Album'
  const albumPerformer = opts.albumPerformer || 'E2E CUE Artist'
  const tracks = opts.tracks || [
    { number: 1, title: 'Cue Track One', performer: albumPerformer, index01: '00:00:00' },
    { number: 2, title: 'Cue Track Two', performer: albumPerformer, index01: '00:03:00' }
  ]

  const lines = []
  if (opts.genre) lines.push(`REM GENRE "${opts.genre}"`)
  if (opts.date || opts.year) lines.push(`REM DATE ${opts.date || opts.year}`)
  lines.push(`PERFORMER "${albumPerformer}"`)
  lines.push(`TITLE "${albumTitle}"`)
  lines.push(`FILE "${audioFile}" ${fileFormat}`)
  for (const t of tracks) {
    const num = String(t.number).padStart(2, '0')
    lines.push(`  TRACK ${num} AUDIO`)
    lines.push(`    TITLE "${t.title}"`)
    if (t.performer) lines.push(`    PERFORMER "${t.performer}"`)
    if (t.index00) lines.push(`    INDEX 00 ${t.index00}`)
    lines.push(`    INDEX 01 ${t.index01 || '00:00:00'}`)
  }
  writeFileSync(abs, Buffer.from(`${lines.join('\n')}\n`, 'utf8'))
  return abs
}

export function writeTedspFixture(filePath, opts = {}) {
  const abs = resolve(filePath)
  const nowIso = opts.createdAt || '2026-04-01T12:00:00.000Z'
  const profileId = opts.id || 'e2e-dsp-profile'
  const profileName = opts.name || 'E2E DSP Profile'

  const rawAssets = Array.isArray(opts.assets) ? opts.assets : []
  const archiveEntries = []
  const assetManifestEntries = []
  const assetIds = []

  for (let i = 0; i < rawAssets.length; i += 1) {
    const item = rawAssets[i]
    const assetId = item.id || `asset-${i + 1}`
    const fileName = item.fileName || `asset-${i + 1}.wav`
    const archivePath = item.archivePath || `assets/${fileName}`
    let contentBuf
    if (Buffer.isBuffer(item.content)) {
      contentBuf = item.content
    } else if (typeof item.sourcePath === 'string' && existsSync(item.sourcePath)) {
      contentBuf = readFileSync(item.sourcePath)
    } else {
      contentBuf = Buffer.from(item.content || 'RIFF\0\0\0\0WAVE', 'utf8')
    }
    const sha256 = createHash('sha256').update(contentBuf).digest('hex')
    assetIds.push(assetId)
    archiveEntries.push([archivePath, contentBuf])
    assetManifestEntries.push({
      asset: {
        id: assetId,
        kind: item.kind || 'impulseResponse',
        name: item.name || fileName,
        fileName,
        sha256,
        byteSize: contentBuf.length
      },
      archivePath
    })
  }

  const defaultScenes = [
    {
      id: opts.sceneId || 'e2e-scene-1',
      name: opts.sceneName || 'E2E Reference Scene',
      priority: 0,
      graph: {
        version: 3,
        enabled: true,
        bypassAll: false,
        nodes: opts.nodes || [
          {
            id: 'eq-1',
            type: 'eq',
            enabled: true,
            params: {
              preampDb: 0,
              bands: [{ freq: 1000, gainDb: 1.5, q: 1.0, type: 'peaking' }]
            }
          }
        ]
      }
    }
  ]

  const manifest = {
    kind: 'twilight-echo-dsp-profile',
    schemaVersion: opts.schemaVersion ?? 1,
    profile: {
      schemaVersion: 1,
      id: profileId,
      name: profileName,
      createdAt: nowIso,
      updatedAt: opts.updatedAt || nowIso,
      scenes: opts.scenes || defaultScenes,
      pinnedSceneId: opts.pinnedSceneId ?? null,
      assetIds: opts.assetIds || assetIds
    },
    assets: assetManifestEntries
  }

  archiveEntries.unshift([
    'manifest.json',
    Buffer.from(`${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
  ])
  const zipRes = writeStoredZip(abs, archiveEntries)
  return {
    filePath: zipRes.filePath,
    bytes: zipRes.bytes,
    manifest,
    assets: assetManifestEntries
  }
}

export function writeGpuiPluginFixture(pluginDir, manifestOverrides = {}, entryCodeOrOpts = {}) {
  const dir = resolve(pluginDir)
  mkdirSync(dir, { recursive: true })
  const opts =
    typeof entryCodeOrOpts === 'string'
      ? { entryCode: entryCodeOrOpts }
      : entryCodeOrOpts || {}

  const rawApiVersion = manifestOverrides.apiVersion ?? opts.apiVersion ?? 4
  const apiVersion = Number(rawApiVersion)
  if (!Number.isInteger(apiVersion) || apiVersion < 1 || apiVersion > 4) {
    throw new Error(`Invalid GPUI plugin apiVersion "${rawApiVersion}" (expected integer 1..4)`)
  }

  const baseContributes = manifestOverrides.contributes
    ? { ...manifestOverrides.contributes }
    : undefined
  const defaultHtml =
    opts.experienceHtml ||
    `<!doctype html>
<html>
<head><meta charset="utf-8"><title>E2E Experience</title></head>
<body><main id="e2e-experience-root">E2E Plugin Experience</main></body>
</html>
`

  let contributes = baseContributes
  if (opts.experienceHtml && (!contributes || !Array.isArray(contributes.experiences))) {
    contributes = {
      ...(contributes || {}),
      experiences: [
        {
          id: opts.experienceId || 'main',
          name: opts.experienceName || manifestOverrides.name || 'E2E Experience',
          entry: opts.experienceEntry || 'ui/index.html',
          bridgeVersion: opts.bridgeVersion ?? 2,
          launch: opts.launch || 'page',
          ...(opts.launch === 'sidebar'
            ? { sidebar: { height: opts.sidebarHeight ?? 128 } }
            : {})
        }
      ]
    }
  }

  const hasThemeOnly =
    Array.isArray(manifestOverrides.type) &&
    manifestOverrides.type.length === 1 &&
    manifestOverrides.type[0] === 'theme'

  const mainField =
    manifestOverrides.main !== undefined
      ? manifestOverrides.main
      : opts.skipWorker || hasThemeOnly
        ? undefined
        : 'index.mjs'

  const manifest = {
    id: 'com.e2e.sample-plugin',
    name: 'E2E Sample Plugin',
    version: '1.0.0',
    description: 'E2E GPUI plugin fixture',
    author: 'Twilight E2E',
    license: 'MIT',
    engines: { twilightEcho: '>=0.20.0' },
    apiVersion,
    type: contributes?.experiences ? ['ui'] : ['ui', 'tool'],
    permissions: ['ui:inject'],
    ...(mainField ? { main: mainField } : {}),
    ...(contributes ? { contributes } : {}),
    ...manifestOverrides
  }
  if (contributes && !manifestOverrides.contributes) {
    manifest.contributes = contributes
  }

  const manifestPath = writeJsonNoBom(join(dir, 'plugin.json'), manifest)
  const zipEntries = [
    ['plugin.json', Buffer.from(`${JSON.stringify(manifest, null, 2)}\n`, 'utf8')]
  ]

  let entryPath = null
  if (manifest.main) {
    entryPath = join(dir, manifest.main)
    const code =
      opts.entryCode ??
      'export function activate(ctx) { ctx?.logger?.info?.("e2e plugin activated"); }\nexport function deactivate() {}\n'
    mkdirSync(dirname(entryPath), { recursive: true })
    writeFileSync(entryPath, Buffer.from(code, 'utf8'))
    zipEntries.push([manifest.main, Buffer.from(code, 'utf8')])
  }

  const experienceFiles = []
  const experiences = manifest.contributes?.experiences
  if (Array.isArray(experiences)) {
    for (const exp of experiences) {
      if (typeof exp?.entry === 'string' && exp.entry.trim()) {
        const htmlRel = exp.entry.trim().replaceAll('\\', '/')
        const htmlPath = join(dir, htmlRel)
        const htmlContent =
          (opts.experienceHtmlMap && opts.experienceHtmlMap[exp.id]) || defaultHtml
        mkdirSync(dirname(htmlPath), { recursive: true })
        writeFileSync(htmlPath, Buffer.from(htmlContent, 'utf8'))
        experienceFiles.push(htmlPath)
        zipEntries.push([htmlRel, Buffer.from(htmlContent, 'utf8')])
      }
    }
  }

  if (opts.extraFiles && typeof opts.extraFiles === 'object') {
    for (const [relPath, content] of Object.entries(opts.extraFiles)) {
      const target = join(dir, relPath)
      mkdirSync(dirname(target), { recursive: true })
      const buf = Buffer.isBuffer(content) ? content : Buffer.from(String(content), 'utf8')
      writeFileSync(target, buf)
      zipEntries.push([relPath, buf])
    }
  }

  let tepPath = null
  if (opts.tepOutPath) {
    tepPath = writeStoredZip(opts.tepOutPath, zipEntries).filePath
  }

  return {
    pluginDir: dir,
    manifestPath,
    entryPath,
    experienceFiles,
    manifest,
    tepPath
  }
}

export const PERSONAL_BACKUP_DOMAINS = [
  'library',
  'playlists',
  'queue',
  'playback',
  'lyrics',
  'bookmarks',
  'radio',
  'podcasts',
  'statistics',
  'versions',
  'music'
]

export const MUSIC_BACKUP_REQUIRED_RECORD_KEYS = [
  'entities',
  'sourceAliases',
  'sources',
  'identities',
  'identityRefs',
  'explorationRefs',
  'subjects',
  'links',
  'suppressions',
  'identityHistory',
  'linkHistory',
  'overrides',
  'ratings',
  'ratingHistory',
  'preferences',
  'preferenceHistory',
  'favorites',
  'preferenceRestores',
  'tags',
  'tagMembers',
  'focus',
  'genres',
  'genreAliases',
  'genreOverrides',
  'genreImportOverrides',
  'genreImportNodes',
  'genreAliasBridges',
  'performances',
  'performanceRelations',
  'legacyBindings',
  'legacyDocuments',
  'legacyAlbums',
  'legacyInputs',
  'legacyHistory',
  'historyWatermarks',
  'membershipAdded'
]

export const MUSIC_BACKUP_OPTIONAL_RECORD_KEYS = ['sourcePreferences', 'artworkOverrides']

export function writePersonalBackupFixture(filePath, opts = {}) {
  const abs = resolve(filePath)
  const createdAt = opts.createdAt || '2026-04-01T12:00:00.000Z'
  const version = opts.version ?? 2

  const records = {}
  for (const key of MUSIC_BACKUP_REQUIRED_RECORD_KEYS) {
    records[key] = []
  }
  for (const key of MUSIC_BACKUP_OPTIONAL_RECORD_KEYS) {
    records[key] = []
  }
  if (opts.musicRecords && typeof opts.musicRecords === 'object') {
    for (const [k, v] of Object.entries(opts.musicRecords)) {
      records[k] = v
    }
  }

  const defaultData = {
    library: {
      folders: opts.libraryFolders || [],
      exclusions: opts.exclusions || []
    },
    playlists: opts.playlists || [],
    queue: opts.queue || { items: [], currentIndex: 0 },
    playback: opts.playback || { positionSec: 0, mode: 'sequence' },
    lyrics: opts.lyrics || { overrides: {} },
    bookmarks: opts.bookmarks || {},
    radio: opts.radio || { stations: [] },
    podcasts: opts.podcasts || { subscriptions: [] },
    statistics: opts.statistics || { daily: {}, totals: {} },
    versions: opts.versions || { bindings: [] },
    music: {
      version: 1,
      origin: opts.origin || 'e2e-backup-fixture',
      dictionaryVersion: opts.dictionaryVersion ?? 1,
      records
    }
  }

  const selectedDomains = Array.isArray(opts.domains) ? opts.domains : PERSONAL_BACKUP_DOMAINS
  const data = {}
  for (const d of selectedDomains) {
    if (version === 1 && d === 'music') continue
    data[d] = opts.data?.[d] !== undefined ? opts.data[d] : defaultData[d]
  }
  if (opts.data && !Array.isArray(opts.domains)) {
    for (const [k, v] of Object.entries(opts.data)) {
      data[k] = v
    }
  }

  const payload = {
    format: opts.format || 'twilight-personal-data',
    version,
    createdAt,
    data
  }
  writeJsonNoBom(abs, payload)
  return {
    filePath: abs,
    payload
  }
}

export function writeLegacyElectronProfileFixture(legacyDir, opts = {}) {
  const dir = resolve(legacyDir)
  const musicDir = resolve(opts.musicDir || join(dir, 'music'))
  const pluginsDir = join(dir, 'plugins')
  const themesDir = join(dir, 'themes')
  mkdirSync(dir, { recursive: true })
  mkdirSync(musicDir, { recursive: true })
  mkdirSync(pluginsDir, { recursive: true })
  mkdirSync(themesDir, { recursive: true })

  const now = opts.nowMs ?? Date.parse('2026-04-01T12:00:00.000Z')
  const wav1 = join(musicDir, 'Legacy One.wav')
  const wav2 = join(musicDir, 'Legacy Two.wav')
  if (!existsSync(wav1)) {
    writeTaggedWavFixture(wav1, {
      seconds: 1,
      title: 'Legacy Song One',
      artist: 'Legacy Artist',
      album: 'Legacy Album',
      genre: 'Ambient',
      year: '2026'
    })
  }
  if (!existsSync(wav2)) {
    writeTaggedWavFixture(wav2, {
      seconds: 1,
      title: 'Legacy Song Two',
      artist: 'Legacy Artist',
      album: 'Legacy Album',
      genre: 'Electronic',
      year: '2026'
    })
  }

  const dbPath = join(dir, 'music-library.sqlite')
  const db = new DatabaseSync(dbPath)
  try {
    db.exec(`
      CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT);
      CREATE TABLE IF NOT EXISTS files (file_key TEXT PRIMARY KEY, file_path TEXT NOT NULL, audio_metadata TEXT, identity TEXT);
      CREATE TABLE IF NOT EXISTS tracks (seq INTEGER PRIMARY KEY, id TEXT NOT NULL, file_key TEXT NOT NULL, version INTEGER NOT NULL, payload TEXT NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_focus_state (profile_id TEXT PRIMARY KEY, revision INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS personal_focus_queries (id TEXT PRIMARY KEY, profile_id TEXT NOT NULL, name TEXT NOT NULL, query TEXT NOT NULL, updated_at INTEGER NOT NULL);
      CREATE TABLE IF NOT EXISTS music_genre_state (key TEXT PRIMARY KEY, value TEXT);
      CREATE TABLE IF NOT EXISTS music_genres (id TEXT PRIMARY KEY, name TEXT NOT NULL, name_en TEXT NOT NULL, parent_id TEXT, dictionary_version INTEGER NOT NULL DEFAULT 0, user_modified INTEGER NOT NULL DEFAULT 0);
    `)
    db.prepare('INSERT OR REPLACE INTO meta (key, value) VALUES (?, ?)').run('library_revision', '1')

    const files = [
      { key: 'fk-legacy-1', path: wav1 },
      { key: 'fk-legacy-2', path: wav2 }
    ]
    for (const f of files) {
      db.prepare(
        'INSERT OR REPLACE INTO files (file_key, file_path, audio_metadata, identity) VALUES (?, ?, ?, ?)'
      ).run(
        f.key,
        f.path,
        JSON.stringify({
          duration: 1.0,
          sampleRate: 44100,
          bitsPerSample: 16,
          channels: 2,
          codec: 'WAV'
        }),
        JSON.stringify({ size: existsSync(f.path) ? readFileSync(f.path).length : 44, mtimeMs: now })
      )
    }

    const tracks = [
      {
        seq: 1,
        id: 'legacy-track-1',
        fileKey: 'fk-legacy-1',
        payload: {
          id: 'legacy-track-1',
          title: 'Legacy Song One',
          artist: 'Legacy Artist',
          album: 'Legacy Album',
          genre: 'Ambient',
          duration: 1.0,
          sampleRate: 44100,
          bitsPerSample: 16,
          channels: 2,
          codec: 'WAV',
          filePath: wav1,
          addedAt: now
        }
      },
      {
        seq: 2,
        id: 'legacy-track-2',
        fileKey: 'fk-legacy-2',
        payload: {
          id: 'legacy-track-2',
          title: 'Legacy Song Two',
          artist: 'Legacy Artist',
          album: 'Legacy Album',
          genre: 'Electronic',
          duration: 1.0,
          sampleRate: 44100,
          bitsPerSample: 16,
          channels: 2,
          codec: 'WAV',
          filePath: wav2,
          addedAt: now
        }
      }
    ]
    for (const t of tracks) {
      db.prepare(
        'INSERT OR REPLACE INTO tracks (seq, id, file_key, version, payload) VALUES (?, ?, ?, ?, ?)'
      ).run(t.seq, t.id, t.fileKey, 1, JSON.stringify(t.payload))
    }

    db.prepare('INSERT OR REPLACE INTO personal_focus_state (profile_id, revision) VALUES (?, ?)').run(
      'default',
      1
    )
    db.prepare(
      'INSERT OR REPLACE INTO personal_focus_queries (id, profile_id, name, query, updated_at) VALUES (?, ?, ?, ?, ?)'
    ).run(
      'legacy-focus-1',
      'default',
      'Legacy HiFi Focus',
      JSON.stringify({ operator: 'and', conditions: [{ field: 'codec', op: 'eq', value: 'WAV' }] }),
      now
    )
    db.prepare('INSERT OR REPLACE INTO music_genre_state (key, value) VALUES (?, ?)').run(
      'revision',
      '1'
    )
    db.prepare(
      'INSERT OR REPLACE INTO music_genres (id, name, name_en, parent_id) VALUES (?, ?, ?, ?)'
    ).run('genre-ambient', '环境音', 'Ambient', null)
  } finally {
    db.close()
  }

  const coreDbPath = join(dir, 'core-state.sqlite')
  if (opts.includeCoreState !== false) {
    const coreDb = new DatabaseSync(coreDbPath)
    try {
      coreDb.exec(`
        CREATE TABLE IF NOT EXISTS core_state (domain TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (domain, key));
        CREATE TABLE IF NOT EXISTS core_domain_revisions (domain TEXT PRIMARY KEY, revision INTEGER NOT NULL);
      `)
      coreDb.prepare(
        'INSERT OR REPLACE INTO core_domain_revisions (domain, revision) VALUES (?, ?)'
      ).run('statistics-days', 1)
      coreDb.prepare(
        'INSERT OR REPLACE INTO core_state (domain, key, value) VALUES (?, ?, ?)'
      ).run(
        'statistics-days',
        '2026-04-01',
        JSON.stringify({ seconds: 120, plays: 2, skips: 0, completions: 2 })
      )
      coreDb.prepare(
        'INSERT OR REPLACE INTO core_domain_revisions (domain, revision) VALUES (?, ?)'
      ).run('eq-preferences', 1)
      coreDb.prepare(
        'INSERT OR REPLACE INTO core_state (domain, key, value) VALUES (?, ?, ?)'
      ).run('eq-preferences', 'enabled', JSON.stringify(false))
    } finally {
      coreDb.close()
    }
  }

  const settingsObj = buildSettingsPayload(
    {
      libraryFolders: [musicDir],
      trackActivationMode: 'singleClick',
      ...(opts.settingsOverrides || {})
    },
    opts
  )
  const settingsPath = join(dir, 'settings.json')
  const settingsText = `${JSON.stringify(settingsObj, null, 2)}\n`
  const settingsBuf = opts.settingsWithBom
    ? Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), Buffer.from(settingsText, 'utf8')])
    : Buffer.from(settingsText, 'utf8')
  writeFileSync(settingsPath, settingsBuf)

  const playlistsPayload = opts.playlists || [
    {
      id: 'legacy-pl-1',
      name: 'Legacy Favorites Mix',
      trackIds: ['legacy-track-1', 'legacy-track-2'],
      createdAt: now,
      updatedAt: now
    }
  ]
  const playlistsPath = writeJsonNoBom(join(dir, 'playlists.json'), playlistsPayload)

  if (opts.includeKvDomains !== false) {
    writeJsonNoBom(join(dir, 'playback-session.json'), {
      currentTrackId: 'legacy-track-1',
      positionSec: 0,
      updatedAt: now
    })
    writeJsonNoBom(join(dir, 'playback-queue.json'), {
      items: ['legacy-track-1', 'legacy-track-2'],
      currentIndex: 0
    })
    writeJsonNoBom(join(dir, 'radio-stations.json'), { stations: [] })
    writeJsonNoBom(join(dir, 'podcast-subscriptions.json'), { subscriptions: [] })
    writeJsonNoBom(join(dir, 'themes.json'), { activeThemeId: 'dark', customThemes: [] })
    writeJsonNoBom(join(dir, 'lyrics-management.json'), { overrides: {} })
    writeJsonNoBom(join(dir, 'playback-bookmarks.json'), { bookmarks: [] })
  }

  const pluginInfo =
    opts.includePlugin !== false
      ? writePluginFixture(join(pluginsDir, 'legacy-sample-plugin'), {
          id: 'com.legacy.sample',
          name: 'Legacy Sample Plugin'
        })
      : null
  const themePath =
    opts.includeTheme !== false
      ? writeThemeFixture(join(themesDir, 'legacy-theme.tetheme'), {
          id: 'legacy-custom-theme',
          name: 'Legacy Custom Theme'
        })
      : null

  return {
    legacyDir: dir,
    musicDir,
    settingsPath,
    dbPath,
    coreDbPath: opts.includeCoreState !== false ? coreDbPath : null,
    playlistsPath,
    pluginsDir,
    themesDir,
    pluginInfo,
    themePath,
    tracks: [wav1, wav2]
  }
}
