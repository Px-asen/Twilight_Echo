import type { TrackData } from '../../shared/track.ts'
import type { MediaProviderMvOptions } from '../../shared/providerMv.ts'
import {
  normalizeProviderMvStream,
  type MediaProviderMvStream,
  type MediaProviderMvSource,
  type MediaProviderMvQuality
} from '../../shared/providerMv.ts'
import { pickBestLyricSearchMatch } from '../lyrics/providerLyrics.ts'
import { providerTrackIdentity, type ProviderTrackIdentity } from './providerArtworkRecovery.ts'
import type { CorePlayerPresentationOptions } from './presentationService.ts'

type Ports = Pick<
  CorePlayerPresentationOptions,
  'listProviderIds' | 'supportedMethods' | 'callProvider' | 'resolveBilibiliMv' | 'now' | 'failed'
>
const MV_POSITIVE_CACHE_TTL_MS = 10 * 60_000
const MV_NEGATIVE_CACHE_TTL_MS = 3 * 60_000
const MV_CACHE_CAPACITY = 64

/** Current-recording lookup shared by the portable player owner and the native MV host. */
export class TrackMovieResolver {
  private readonly mvCache = new Map<
    string,
    { stream: MediaProviderMvStream | null; expiresAt: number }
  >()
  private readonly options: Ports
  constructor(options: Ports) {
    this.options = options
  }
  clear(): void {
    this.mvCache.clear()
  }
  async resolve(
    track: TrackData,
    request: MediaProviderMvOptions,
    signal?: AbortSignal
  ): Promise<MediaProviderMvStream | null> {
    signal?.throwIfAborted()
    if (track.source === 'radio' || track.source === 'podcast') return null
    const quality: MediaProviderMvQuality = request.quality ?? 'auto'
    const source: MediaProviderMvSource = request.source === 'ncm' ? 'ncm' : 'bili'
    const force = request.force === true
    const now = this.options.now ?? Date.now
    const cacheKey = `${track.id}\0${track.metadataMatch?.providerId ?? ''}:${track.metadataMatch?.trackId ?? ''}\0${quality}\0${source}`
    if (!force) {
      const cached = this.mvCache.get(cacheKey)
      if (cached) {
        if (cached.expiresAt > now()) {
          return cached.stream ? structuredClone(cached.stream) : null
        }
        this.mvCache.delete(cacheKey)
      }
    }

    const stream = await this.resolveTrackMvUncached(track, quality, source, force, signal)
    signal?.throwIfAborted()
    this.mvCache.delete(cacheKey)
    this.mvCache.set(cacheKey, {
      stream,
      expiresAt: now() + (stream ? MV_POSITIVE_CACHE_TTL_MS : MV_NEGATIVE_CACHE_TTL_MS)
    })
    if (this.mvCache.size > MV_CACHE_CAPACITY) {
      const oldest = this.mvCache.keys().next().value
      if (oldest !== undefined) this.mvCache.delete(oldest)
    }

    return stream
  }
  private async resolveTrackMvUncached(
    track: TrackData,
    quality: MediaProviderMvQuality,
    source: MediaProviderMvSource,
    force: boolean,
    signal?: AbortSignal
  ): Promise<MediaProviderMvStream | null> {
    const provider = providerTrackIdentity(track)

    if (source === 'ncm') {
      const ncmStream = await this.resolveNonBilibiliMv(track, provider, quality, force, signal, [
        'ncm'
      ])
      if (ncmStream) return ncmStream
      return this.resolveBilibiliFirstMv(track, provider, quality, force, signal)
    }

    // Default ('auto' / 'bili'): prioritize watermark-free Bilibili MV first;
    // if Bilibili fails or returns no match, automatically fall back to NetEase / installed providers.
    const biliStream = await this.resolveBilibiliFirstMv(track, provider, quality, force, signal)
    if (biliStream) return biliStream

    return this.resolveNonBilibiliMv(track, provider, quality, force, signal)
  }
  private async resolveBilibiliFirstMv(
    track: TrackData,
    provider: ProviderTrackIdentity | null,
    quality: MediaProviderMvQuality,
    force: boolean,
    signal?: AbortSignal
  ): Promise<MediaProviderMvStream | null> {
    if (provider?.providerId === 'bili') {
      const methods = this.options.supportedMethods('bili')
      if (methods.includes('getTrackMv')) {
        const directBili = await this.callProviderMv(
          'bili',
          toProviderMvLookupTrack(track, 'bili', provider.trackId),
          quality,
          force,
          signal
        )
        if (directBili) return directBili
      }
    }
    const builtInBili = await this.callBuiltInBilibiliMv(track, quality, force, signal)
    if (builtInBili) return builtInBili
    return this.searchProviderMv(track, ['bili'], quality, force, signal)
  }
  private async resolveNonBilibiliMv(
    track: TrackData,
    provider: ProviderTrackIdentity | null,
    quality: MediaProviderMvQuality,
    force: boolean,
    signal?: AbortSignal,
    allowedProviderIds?: readonly string[]
  ): Promise<MediaProviderMvStream | null> {
    const allowedSet = allowedProviderIds ? new Set(allowedProviderIds) : null
    const checkedProviders = new Set<string>(['bili'])

    if (
      provider &&
      !checkedProviders.has(provider.providerId) &&
      (!allowedSet || allowedSet.has(provider.providerId)) &&
      !['local', 'network', 'radio', 'podcast'].includes(provider.providerId)
    ) {
      const methods = this.options.supportedMethods(provider.providerId)
      if (methods.includes('getTrackMv')) {
        checkedProviders.add(provider.providerId)
        const direct = await this.callProviderMv(
          provider.providerId,
          toProviderMvLookupTrack(track, provider.providerId, provider.trackId),
          quality,
          force,
          signal
        )
        if (direct) return direct
        if (provider.providerId === 'ncm') return null
      }
    }

    const matched = track.metadataMatch
    if (matched?.providerId && matched.trackId) {
      const matchProviderId = matched.providerId.trim().toLowerCase()
      if (
        !checkedProviders.has(matchProviderId) &&
        (!allowedSet || allowedSet.has(matchProviderId))
      ) {
        const methods = this.options.supportedMethods(matchProviderId)
        if (methods.includes('getTrackMv')) {
          checkedProviders.add(matchProviderId)
          const matchedStream = await this.callProviderMv(
            matchProviderId,
            toProviderMvLookupTrack(track, matchProviderId, matched.trackId),
            quality,
            force,
            signal
          )
          if (matchedStream) return matchedStream
          if (matchProviderId === 'ncm') return null
        }
      }
    }

    const candidateIds = [
      ...new Set(
        allowedProviderIds
          ? [...allowedProviderIds]
          : [...(this.options.listProviderIds?.() ?? []), 'ncm']
      )
    ]
      .map((id) => id.trim().toLowerCase())
      .filter((id) => id && !checkedProviders.has(id) && (!allowedSet || allowedSet.has(id)))
      .sort((a, b) => (a === 'ncm' ? -1 : b === 'ncm' ? 1 : a.localeCompare(b)))

    return this.searchProviderMv(track, candidateIds, quality, force, signal)
  }
  private async searchProviderMv(
    track: TrackData,
    candidateIds: readonly string[],
    quality: MediaProviderMvQuality,
    force: boolean,
    signal?: AbortSignal
  ): Promise<MediaProviderMvStream | null> {
    const query = [track.title, track.artist]
      .map((part) => (typeof part === 'string' ? part.trim() : ''))
      .filter(Boolean)
      .join(' ')
    if (!query) return null

    for (const candidateId of candidateIds) {
      signal?.throwIfAborted()
      const methods = this.options.supportedMethods(candidateId)
      if (!methods.includes('getTrackMv') || !methods.includes('searchSongs')) continue
      try {
        const searchRaw = await this.options.callProvider(
          candidateId,
          'searchSongs',
          [query, 8, 0],
          signal
        )
        signal?.throwIfAborted()
        const items = extractSearchCandidates(searchRaw)
        if (items.length === 0) continue
        const itemsWithMv = items.filter(
          (candidate) => typeof candidate.mvId === 'string' && candidate.mvId.trim().length > 0
        )
        const best =
          (itemsWithMv.length > 0 ? pickBestLyricSearchMatch(track, itemsWithMv) : null) ??
          pickBestLyricSearchMatch(track, items)
        if (!best) continue
        const stream = await this.callProviderMv(candidateId, best, quality, force, signal)
        if (stream) return stream
      } catch {
        signal?.throwIfAborted()
      }
    }
    return null
  }
  private async callBuiltInBilibiliMv(
    track: TrackData,
    quality: MediaProviderMvQuality,
    force: boolean,
    signal?: AbortSignal
  ): Promise<MediaProviderMvStream | null> {
    if (!this.options.resolveBilibiliMv) return null
    try {
      const raw = await this.options.resolveBilibiliMv(track, { quality, force }, signal)
      signal?.throwIfAborted()
      return normalizeProviderMvStream(raw, 'bili')
    } catch (error) {
      signal?.throwIfAborted()
      this.options.failed(error)
      return null
    }
  }
  private async callProviderMv(
    providerId: string,
    lookupTrack: Partial<TrackData>,
    quality: MediaProviderMvQuality,
    force: boolean,
    signal?: AbortSignal
  ): Promise<MediaProviderMvStream | null> {
    try {
      const raw = await this.options.callProvider(
        providerId,
        'getTrackMv',
        [lookupTrack, { quality, force }],
        signal
      )
      signal?.throwIfAborted()
      return normalizeProviderMvStream(raw, providerId)
    } catch (error) {
      signal?.throwIfAborted()
      this.options.failed(error)
      return null
    }
  }
}

function toProviderMvLookupTrack(
  track: TrackData,
  providerId: string,
  trackId: string | number | null
): Partial<TrackData> {
  const normalizedId =
    trackId != null && String(trackId).trim() ? `${providerId}:${String(trackId).trim()}` : track.id
  const numericSongId =
    providerId === 'ncm' && trackId != null && /^[1-9]\d*$/.test(String(trackId).trim())
      ? Number(String(trackId).trim())
      : track.ncmSongId
  return {
    id: normalizedId,
    source: providerId,
    title: track.title,
    artist: track.artist,
    album: track.album,
    duration: track.duration,
    ...(numericSongId !== undefined ? { ncmSongId: numericSongId } : {}),
    ...(track.mvId ? { mvId: track.mvId } : {})
  }
}

function extractSearchCandidates(raw: unknown): TrackData[] {
  const list = Array.isArray(raw)
    ? raw
    : raw && typeof raw === 'object' && Array.isArray((raw as { items?: unknown[] }).items)
      ? (raw as { items: unknown[] }).items
      : []
  return list.filter(
    (entry): entry is TrackData =>
      Boolean(entry) &&
      typeof entry === 'object' &&
      typeof (entry as { id?: unknown }).id === 'string' &&
      typeof (entry as { title?: unknown }).title === 'string'
  )
}
