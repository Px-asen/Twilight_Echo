// Original Core owns retries, cancellation and evidence checks. The GPUI process supplies
// explicit ports to its native SQLite owner, approved HTTP client and registered providers.
import {
  metadataSourceOptions,
  metadataReason
} from '../../src/renderer/src/components/settings-page/musicMetadataSettings.ts'
import { CoreEntityMetadataService } from '../../src/core/library/entityMetadataService.ts'
import { CoreLibraryHealthService } from '../../src/core/library/libraryHealthService.ts'
import { rhineServices } from './rhine_service.js'
import {
  MusicBrainzIdentificationProvider,
  PlatformIdentificationProvider
} from '../../src/core/library/musicIdentificationProvider.ts'
import {
  MusicBrainzWikiProvider,
  MusicBrainzDetailsProvider
} from '../../src/core/library/entityMetadataProvider.ts'
import { PublicMusicSource } from '../../src/core/library/publicMusicSources.ts'
import { PublicArtworkProvider } from '../../src/core/library/publicArtworkProvider.ts'
import { PlatformMetadataProvider } from '../../src/core/library/platformMetadataProvider.ts'
import { IdentificationResponseCache } from '../../src/core/library/identificationResponseCache.ts'
import { MetadataHttp } from '../../src/core/library/metadataHttp.ts'
import { ncmMetadataIdentity } from '../../src/core/library/ncmMetadataIdentity.ts'
import { metadataConfiguration } from '../../src/main/coreProcess/metadataConfiguration.ts'
import {
  metadataTaskStateLabel,
  metadataTaskReasonLabel
} from '../../src/renderer/src/components/music-metadata/metadataTasksView.ts'
import { publicMetadataSources, metadataProviderLabel } from '../../src/shared/metadataProviders.ts'
import {
  createArtistMetadataUpdate,
  artistUpdateProviders
} from '../../src/renderer/src/components/song-list/artistMetadataUpdate.ts'

let next = 0,
  cfg,
  policy,
  service,
  health,
  rhine
async function port(op, data, signal) {
  signal?.throwIfAborted()
  const id = ++next
  const abort = () => globalThis.__metadataAbort(id)
  const pending = globalThis.__metadataCall(id, op, JSON.stringify(data))
  signal?.addEventListener('abort', abort, { once: true })
  try {
    const r = JSON.parse(await pending)
    if (r.error) throw Error(r.error)
    if (r.result?.__nativeFailure === 'STALE_REVISION')
      throw Object.assign(Error('资料已变化，请刷新后重试'), { code: 'STALE_REVISION' })
    return r.result
  } finally {
    signal?.removeEventListener('abort', abort)
  }
}
const clockCache = new IdentificationResponseCache()
let configurationReads = Promise.resolve()
function configure() {
  // Several foreground actions can overlap the worker. Apply grant snapshots
  // in request order; an older account read must not replace a newer opt-out.
  const result = configurationReads.then(readConfiguration)
  configurationReads = result.catch(() => {})
  return result
}
async function readConfiguration() {
  const fresh = await port('config', null)
  if (cfg)
    for (const p of cfg.inventory) {
      const n = fresh.inventory.find((v) => v.id === p.id)
      if (JSON.stringify(n) !== JSON.stringify(p)) clockCache.invalidate('platform.' + p.id)
    }
  cfg = fresh
  policy = metadataConfiguration(fresh.env)
}
const dbMethods = {
  legacyMusicBatchBegin: 'legacyBegin',
  legacyMusicBatchStage: 'legacyStage',
  legacyMusicBatchPublish: 'legacyPublish',
  legacyMusicTaskStatus: 'legacyStatus',
  legacyMusicBatchCancel: 'legacyCancel',
  identificationInput: 'input',
  identificationDetail: 'identity',
  identificationEnqueue: 'enqueueIdentify',
  metadataEnqueue: 'enqueueEnrich',
  identificationSchedule: 'schedule',
  identificationScheduleStatus: 'scheduleStatus',
  metadataRecover: 'libraryRecover',
  metadataClaim: 'libraryClaim',
  metadataFinish: 'libraryFinish',
  metadataNextAttempt: 'libraryDue',
  metadataJobs: 'jobs',
  metadataCancel: 'cancel',
  metadataTaskSources: 'sources',
  metadataRequery: 'requery'
}
const database = Object.fromEntries(
  Object.entries(dbMethods).map(([k, name]) => [k, (...args) => port('db', [name, args])])
)
database.metadataDetail = (...args) => port('db', ['healthRead', ['detail', ...args]])
database.identificationCandidates = (...args) => port('db', ['healthRead', ['candidates', ...args]])
database.metadataArtwork = (...args) => port('db', ['healthRead', ['artwork', ...args]])
database.metadataOverride = (...args) => port('db', ['healthEdit', ['text', ...args]])
database.metadataSourcePreference = (...args) => port('db', ['healthEdit', ['source', ...args]])
database.metadataArtworkOverride = (...args) => port('db', ['healthEdit', ['artwork', ...args]])
const transport = new MetadataHttp(async (url, init) => {
  const r = await port(
    'http',
    {
      url: String(url),
      method: init.method ?? 'GET',
      headers: [...new Headers(init.headers)],
      body: init.body ?? null,
      redirect: init.redirect
    },
    init.signal
  )
  return new Response(Buffer.from(r.body, 'base64'), { status: r.status, headers: r.headers })
})
const publicFetch = transport.fetch
const providerCall = (id, method, args, signal) =>
  port(
    'provider',
    { id, method, args, context: cfg.inventory.find((p) => p.id === id)?.configuration },
    signal
  )
const ep = () => policy.entityPolicy,
  wiki = new MusicBrainzWikiProvider(ep, publicFetch),
  mb = new MusicBrainzIdentificationProvider(ep, publicFetch)
const pub = publicMetadataSources.map(
  (id) => new PublicMusicSource(id, () => policy.publicMusicPolicy, publicFetch)
)
const inventory = () => cfg.inventory
// Re-read account and usage grants on return, before the original service's commit check.
function checked(adapter, method) {
  const native = adapter[method].bind(adapter)
  return new Proxy(adapter, {
    get(target, key) {
      if (key === method)
        return async (...args) => {
          try {
            return await native(...args)
          } finally {
            await configure()
          }
        }
      let v = target[key]
      return typeof v === 'function' ? v.bind(target) : v
    }
  })
}
function identifiers() {
  return [
    mb,
    ...pub.map((p) => p.identification()),
    ...inventory().map(
      (p) =>
        new PlatformIdentificationProvider(p.id, {
          responses: clockCache,
          inventory,
          search: (id, method, q, limit, offset, s) =>
            providerCall(id, method, [q, limit, offset], s),
          albumIdentity: (id, ext, s) => providerCall(id, 'fetchAlbumIdentity', [ext], s),
          recordingSearch: (id, q, s, offset = 0) =>
            providerCall(id, 'searchRecordingIdentities', [q, 10, offset], s),
          artistIdentity: (id, ext, s) => providerCall(id, 'fetchArtistIdentity', [ext], s)
        })
    )
  ].map((p) => checked(p, 'recall'))
}
const ncm = ncmMetadataIdentity(ep, publicFetch)
function enrichers() {
  return [
    new MusicBrainzDetailsProvider(ep, wiki),
    new PublicArtworkProvider(() => policy.publicArtworkPolicy, publicFetch),
    ...pub,
    ...inventory().map(
      (p) =>
        new PlatformMetadataProvider(p.id, {
          inventory,
          configuration: () =>
            p.id === 'ncm'
              ? 'public-ncm-metadata-v3'
              : inventory().find((v) => v.id === p.id)?.metadataContext,
          usage: (id) => policy.platformTextUsage(cfg.localFallback)[id] ?? null,
          ...(p.id === 'ncm' || policy.platformArtworkUsage()[p.id]
            ? { artworkUsage: (id) => policy.platformArtworkUsage(cfg.localFallback)[id] ?? null }
            : {}),
          call: (id, method, ext, s) => providerCall(id, method, [ext], s),
          ...(p.id === 'ncm'
            ? {
                identity: ncm,
                sourcePage: (_, id) => 'https://music.163.com/#/artist?id=' + encodeURIComponent(id)
              }
            : {})
        })
    )
  ].map((p) => checked(p, 'enrich'))
}
function makeService() {
  return new CoreEntityMetadataService({
    database,
    legacy: () => rhine.lookup,
    provider: wiki,
    identificationProviders: identifiers,
    enrichmentProviders: enrichers,
    policy: ep,
    automation: () => cfg.preferences,
    language: () => cfg.language,
    refreshConfiguration: configure,
    now: Date.now,
    changed: () => {},
    failed: () => {
      void port('diagnostic', null).catch(() => {})
    }
  })
}
async function view(q, submit) {
  const identity = await service.identity(q.entityId),
    kind = identity.kind
  const api = {
    policy: () => service.policy(),
    identity: (id) => service.identity(id),
    jobs: (id) => service.jobs({ entityId: id, limit: 16 }),
    enrich: (r) => service.enrich(r),
    sources: (r) => service.taskSources(r),
    requery: (r) => service.requery(r),
    newId: () => 'metadata-page:' + globalThis.__metadataUuid()
  }
  const model = createArtistMetadataUpdate(api, kind)
  try {
    await model.setContext({ entityId: q.entityId, language: q.language })
    if (submit) await model.submit()
    const v = model.state.value
    return {
      entity: q.entityId,
      confirmed: identity.link?.state === 'confirmed',
      providers: v.policy ? artistUpdateProviders(v.policy, kind, v.references) : [],
      references: v.references?.length ?? 0,
      hint: !v.policy
        ? ''
        : !artistUpdateProviders(v.policy, kind, v.references).length
          ? metadataTaskReasonLabel(
              v.policy.reason ||
                v.policy.artwork?.find((item) => item.kind === kind)?.reason ||
                'provider_not_available'
            )
          : !v.policy.introduction
            ? 'Wikipedia 正文权限尚未开启；本次只更新已授权的资料。'
            : '',
      jobs: v.jobs.map((j) => ({
        id: j.id,
        provider: j.provider,
        type: j.type,
        state: j.state,
        reason: j.reason,
        generation: j.generation,
        outcome: j.outcome,
        label: [
          metadataProviderLabel(j.provider),
          metadataTaskStateLabel[j.state],
          j.outcome === 'not_found'
            ? '未找到资料'
            : j.outcome === 'partial'
              ? '仅有部分资料'
              : null,
          j.reason ? metadataTaskReasonLabel(j.reason) : null
        ]
          .filter(Boolean)
          .join(' · ')
      })),
      error: v.error,
      notice: v.notice
    }
  } finally {
    model.dispose()
  }
}
globalThis.__metadataAct = async (name, raw) => {
  let q
  try {
    q = JSON.parse(raw)
    if (name === 'stop') {
      await health?.shutdown()
      await rhine?.stop()
      await service?.shutdown()
      return JSON.stringify({ result: null })
    }
    await configure()
    if (!service) {
      service = makeService()
      rhine = rhineServices(port, publicFetch, () => cfg, service)
      service.activate()
    }
    let result
    if (name.startsWith('health-')) {
      health ??= new CoreLibraryHealthService({
        database: {
          getMetadata: () => port('health-inventory', { operation: 'revision' }),
          queryTracks: (query) => port('health-inventory', { operation: 'tracks', query }),
          catalogStatus: () => port('health-inventory', { operation: 'catalog-status' }),
          catalogQuery: (query) => port('health-inventory', { operation: 'catalog', query })
        },
        metadata: service,
        language: () => cfg.language,
        now: Date.now,
        newId: () => globalThis.__metadataUuid(),
        changed: () => {}
      })
      if (name === 'health-status') result = health.state()
      else if (name === 'health-start') result = health.start()
      else if (name === 'health-repair') result = await health.repair(q)
      else if (name === 'health-page') {
        result = health.page(q)
        result.items = result.items.map((item) => ({
          ...item,
          reason: metadataTaskReasonLabel(item.reason)
        }))
      } else if (name === 'health-detail')
        result = await service.detail(
          q.entityId,
          q.language,
          q.sourceProvider,
          q.includeAutomaticArtwork === true
        )
      else if (name === 'health-edit') {
        if (q.operation === 'text') await service.override(q.request)
        else if (q.operation === 'source') await service.sourcePreference(q.request)
        else if (q.operation === 'artwork') await service.artworkOverride(q.request)
        else throw Error('Unknown library health edit')
        result = await service.detail(q.request.entityId, q.request.language)
      } else throw Error('Unknown library health operation')
      if (['health-status', 'health-start', 'health-repair'].includes(name) && result.report) {
        const [library, catalog] = await Promise.all([
          port('health-inventory', { operation: 'revision' }),
          port('health-inventory', { operation: 'catalog-status' })
        ])
        result.outdated =
          result.report.libraryRevision !== library.revision ||
          result.report.catalogRevision !== catalog.revision ||
          result.report.metadataRevision !== service.getRevision()
      }
    } else if (name === 'rhine') result = await rhine.operate(q)
    else if (name === 'policy') {
      const p = service.policy()
      const options = metadataSourceOptions(p, q.selected)
      if (!p.introduction) {
        const mb = options.find((o) => o.provider === 'musicbrainz')
        mb?.descriptions.push('公共百科介绍未启用；结构化资料与图片按各自能力执行。')
      }
      result = {
        options,
        blocker: (await database.identificationScheduleStatus()).blocker,
        message: !p.reason
          ? ''
          : p.reason === 'metadata_disabled'
            ? metadataReason(p.reason) + '。自动设置保留，当前不执行。'
            : '公共资料服务：' + metadataReason(p.reason) + '。平台按自身能力执行。'
      }
    } else if (name === 'archive-change') {
      const r = q.request
      if (q.action === 'cancel') {
        await service.cancel(r.jobId, r.batchId, r.generation)
        result = ''
      } else if (q.action === 'retry' || q.action === 'requery') {
        const retry = q.action === 'retry',
          batch = (retry ? 'retry:' : 'requery:') + globalThis.__metadataUuid()
        try {
          if (retry) {
            await service.startIdentification({ entityId: r.entityId, batchId: batch })
            result = '已提交重新查询。'
          } else {
            await service.requery({ ...r, demandId: batch })
            result = '已建立 ' + r.items.length + ' 项重新查询需求。'
          }
        } catch (e) {
          const page = await port('db', ['archive', [{ filter: 'all', batch }]])
          if (page.total > 0 && (retry || page.total === r.items.length))
            result = retry
              ? '已核对：重新查询已提交。'
              : '已核对：' + r.items.length + ' 项新需求已保存。'
          else throw e
        }
      } else throw Error('未知任务操作')
    } else if (name === 'refresh-auto') {
      service.refreshIdentification(q?.cancelAutomatic === true, q?.provider)
      result = true
    } else if (name === 'start') result = true
    else if (name === 'identify')
      result = await service.startIdentification({ entityId: q.entityId, batchId: q.batchId })
    else if (name === 'view' || name === 'update') result = await view(q, name === 'update')
    else if (name === 'cancel') result = await service.cancel(q.jobId, q.batchId, q.generation)
    else throw Error('Unknown metadata operation')
    return JSON.stringify({ result: result ?? null })
  } catch (e) {
    if (name === 'health-edit' && q?.remote === true && e.code === 'STALE_REVISION')
      return JSON.stringify({ result: { nativeFailure: 'STALE_REVISION' } })
    return JSON.stringify({ error: e.message })
  }
}
