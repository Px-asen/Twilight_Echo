// These first-party operations execute in the metadata owner's SQLite transaction. Pinning
// a library artist changes presentation only, never the person's catalog or external identity.
import { artistDetailPresentation } from '../../src/renderer/src/components/song-list/artistDetailView.ts'
import { validMusicBrainzArtistId } from '../../src/shared/entityMetadata.ts'
const membership =
  " FROM catalog_entities e JOIN catalog_native_entity_sources b ON b.entity_id=e.id JOIN catalog_sources s ON s.id=b.source_id JOIN tracks t ON t.id=s.track_id WHERE e.kind='artist' AND s.provider='local' AND s.availability<>'missing' AND EXISTS (SELECT 1 FROM catalog_memberships m WHERE m.source_id=s.id) AND NOT EXISTS(SELECT 1 FROM catalog_pending p WHERE p.track_id=s.track_id) AND EXISTS(SELECT 1 FROM track_artist_credits c WHERE c.track_id=t.id AND c.artist_key=?)"
const integer = (n) => Number.isSafeInteger(n) && n >= 0
const text = (v, max) => typeof v === 'string' && v.trim() && v.length <= max && !v.includes('\0')
const changed = () =>
  Object.assign(Error('人物引用或资料已经变化，请重新读取后核对草稿'), { code: 'STALE_IDENTITY' })
const sourceOrder = (a, b) => b.sources - a.sources || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)
const prefKey = 'twilight-echo:artist-profile-choices:v1'
function check(q) {
  if (
    !q ||
    !text(q.collection, 2048) ||
    !text(q.name, 2048) ||
    !['en', 'zh-Hans', 'zh-Hant'].includes(q.language) ||
    (q.subject != null && !text(q.subject, 2048))
  )
    throw Error('人物资料范围无效')
}
function collectionKey(sql, q) {
  if (
    q.collection !== q.name ||
    sql.prepare('SELECT 1 ok FROM artists WHERE artist_key=?').get(q.collection)
  )
    return q.collection
  const exact = sql.prepare('SELECT artist_key FROM artists WHERE name=? LIMIT 2').all(q.name)
  return exact.length === 1 ? String(exact[0].artist_key) : q.collection
}
function members(sql, q) {
  check(q)
  const select = 'SELECT e.id id,e.title name,count(*) sources'
  const rows = sql
    .prepare(select + membership + ' AND trim(e.title)=? GROUP BY e.id ORDER BY e.id')
    .all(collectionKey(sql, q), q.name.trim())
  return rows.length
    ? { rows, exact: true }
    : {
        exact: false,
        rows: sql
          .prepare(select + membership + ' GROUP BY e.id ORDER BY e.id')
          .all(collectionKey(sql, q))
      }
}
function anchor(repo, { rows, exact }, explicit, saved) {
  const id = explicit || saved?.entityId
  if (id) {
    const entity = rows.find((e) => e.id === id)
    if (!entity) throw changed()
    const link = repo.identification.detail(id).link,
      targetId = link?.state === 'confirmed' ? link.targetId : null
    if (saved?.entityId === id && targetId !== saved.targetId)
      throw Object.assign(Error('已保存的人物身份已变化，请恢复自动选择'), {
        code: 'STALE_IDENTITY'
      })
    return { entity, shared: false, targetId }
  }
  if (!exact || !rows.length) return { entity: null, shared: false, targetId: null }
  if (rows.length === 1) {
    const entity = rows[0],
      link = repo.identification.detail(entity.id).link
    return { entity, shared: false, targetId: link?.state === 'confirmed' ? link.targetId : null }
  }
  const profiles = new Map()
  for (const entity of rows) {
    const link = repo.identification.detail(entity.id).link
    if (link?.state !== 'confirmed' || !link.targetId) continue
    const strength =
      link.confirmation?.mode === 'manual' ? 3 : link.confirmation?.mode === 'automatic' ? 2 : 1
    const p = profiles.get(link.targetId)
    if (!p) profiles.set(link.targetId, { entity, strength, members: 1, sources: entity.sources })
    else {
      if (strength > p.strength || (strength === p.strength && sourceOrder(entity, p.entity) < 0))
        p.entity = entity
      p.strength = Math.max(p.strength, strength)
      p.members++
      p.sources += entity.sources
    }
  }
  const winner = [...profiles.entries()].sort(
    ([, a], [, b]) =>
      b.strength - a.strength ||
      b.members - a.members ||
      b.sources - a.sources ||
      sourceOrder(a.entity, b.entity)
  )[0]
  return {
    entity: winner?.[1].entity ?? [...rows].sort(sourceOrder)[0],
    targetId: winner?.[0] ?? null,
    shared: true
  }
}
export function artistProfileOperations(sql, repo, explore) {
  function choices() {
    const v = sql.prepare('SELECT value FROM catalog_state WHERE key=?').get(prefKey)?.value
    if (!v) return []
    const arr = JSON.parse(v)
    if (!Array.isArray(arr)) throw Error('无法读取已保存的人物资料选择')
    return arr.filter(
      (v) =>
        Array.isArray(v) &&
        v.length === 2 &&
        typeof v[0] === 'string' &&
        text(v[1]?.entityId, 2048) &&
        (v[1].targetId === null || text(v[1].targetId, 2048))
    )
  }
  function read(q, grants, now) {
    const scope = members(sql, q),
      saved = choices().find(([n]) => n === q.name)?.[1],
      a = anchor(repo, scope, q.subject, saved)
    const index = integer(q.offset) ? Math.min(q.offset, Math.max(0, scope.rows.length - 1)) : 0,
      offset = Math.floor(index / 6) * 6,
      id = a.entity?.id
    const out = {
      collection: q.collection,
      title: q.name,
      language: q.language,
      exact: scope.exact,
      shared: a.shared,
      subject: id ?? null,
      targetId: a.targetId,
      participationId: null,
      savedChoice: saved ?? null,
      offset,
      total: scope.rows.length,
      choices: scope.rows.slice(offset, offset + 6),
      selected: a.entity,
      displayName: q.name,
      introduction: null,
      country: null,
      hiddenIntroduction: false,
      hiddenImage: false,
      photo: null,
      revision: null,
      editor: null
    }
    if (!id) return out
    const options = {
        sourceProvider: 'local',
        platformContexts: grants,
        artworkContexts: grants,
        now
      },
      detail = repo.detail(id, q.language, options)
    if (
      detail.targetId !== a.targetId ||
      (detail.link?.state === 'confirmed') !== Boolean(a.targetId)
    )
      throw changed()
    if (!detail.artworkOverride || a.shared) {
      const images = repo
        .artwork(id, { ...options, artworkTargetId: a.targetId, artworkRevision: detail.revision })
        .filter((i) => i.scope === 'artist')
        .slice(0, 1)
      detail.artwork = images.map((i) => ({ ...i, handle: 'public-artist-photo' }))
      if (images[0])
        out.photo = {
          resource: images[0].resource,
          attribution: images[0].attribution,
          expiresAt: images[0].usage.expiresAt ?? null,
          origin: 'public'
        }
    }
    const display = artistDetailPresentation(detail, a.shared, q.name, q.language, now)
    out.displayName = display.name
    out.participationId =
      detail.link?.state === 'confirmed' && validMusicBrainzArtistId(detail.link.mbid)
        ? detail.link.mbid.toLowerCase()
        : null
    out.country = display.country
    out.hiddenIntroduction = display.hiddenIntroduction
    out.hiddenImage = display.hiddenImage
    out.introduction = display.introduction
    out.revision = detail.revision
    if (!a.shared) {
      out.editor = {
        override: detail.override,
        sourceOptions: detail.sourceOptions ?? [],
        sourcePreference: detail.sourcePreference,
        artworkMode: detail.artworkOverride?.mode ?? null,
        manualPicture: !!detail.manualArtwork
      }
      if (detail.artworkOverride)
        out.photo =
          detail.manualArtwork && detail.artworkOverride.mode === 'value'
            ? {
                resource: detail.manualArtwork.dataUrl,
                origin: 'manual',
                attribution: null,
                expiresAt: null
              }
            : null
    }
    const expiry = Math.min(
      ...[...(detail.facts ?? []).map((v) => v.usage?.expiresAt), out.photo?.expiresAt].filter(
        (v) => Number.isFinite(v) && v > now
      )
    )
    out.expiresAt = Number.isFinite(expiry) ? expiry : null
    return out
  }
  function touch() {
    sql.prepare("UPDATE browse_revisions SET revision=revision+1 WHERE scope='metadata'").run()
  }
  function edit(q, expected, op, grants, now) {
    const doc = read(q, grants, now)
    if (
      !expected ||
      doc.shared ||
      !doc.subject ||
      expected.entityId !== doc.subject ||
      expected.targetId !== doc.targetId ||
      !integer(expected.revision) ||
      doc.revision !== expected.revision
    )
      throw changed()
    const b = { entityId: doc.subject, revision: doc.revision, language: q.language }
    if (op.type === 'text' && ['value', 'clear', 'reset'].includes(op.mode)) {
      if (
        op.mode === 'value' &&
        (!text(op.value, 20000) || !['en', 'zh-Hans', 'zh-Hant'].includes(op.language))
      )
        throw Error('请输入有效介绍，最多 20,000 个字符')
      repo.override(
        {
          ...b,
          language: op.language ?? q.language,
          mode: op.mode,
          ...(op.mode === 'value' ? { value: op.value } : {})
        },
        now
      )
    } else if (op.type === 'image' && ['value', 'clear', 'reset'].includes(op.mode)) {
      repo.artworkOverride(
        { ...b, mode: op.mode, ...(op.mode === 'value' ? { dataUrl: op.dataUrl } : {}) },
        now
      )
    } else if (
      op.type === 'source' &&
      (op.provider === null || doc.editor.sourceOptions.includes(op.provider) || op.provider === doc.editor.sourcePreference?.provider)
    )
      repo.sourcePreference({ ...b, provider: op.provider }, now)
    else throw Error('资料来源已失效或此操作不可用')
    touch()
    return read(q, grants, now)
  }
  function prefer(q, expected, clear, grants, now) {
    check(q)
    const rows = choices().filter(([k]) => k !== q.name)
    if (!clear) {
      const scope = members(sql, q),
        a = anchor(repo, scope, expected?.entityId, null)
      if (
        !scope.exact ||
        !a.entity ||
        a.entity.id !== expected?.entityId ||
        a.targetId !== expected?.targetId
      )
        throw changed()
      rows.push([q.name, { entityId: a.entity.id, targetId: a.targetId }])
    }
    sql
      .prepare(
        'INSERT INTO catalog_state(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value'
      )
      .run(prefKey, JSON.stringify(rows))
    touch()
    return read({ ...q, subject: null }, grants, now)
  }
  function shelf(q, which, offset, grants, now) {
    check(q)
    if (!integer(offset)) throw Error('人物资料分页无效')
    if (which === 'albums') {
      const where =
        ' FROM albums a WHERE EXISTS(SELECT 1 FROM tracks t JOIN track_artist_credits c ON c.track_id=t.id AND c.artist_key=? WHERE t.album_key=a.album_key)'
      const total = Number(sql.prepare('SELECT COUNT(*) n' + where).get(collectionKey(sql, q)).n),
        start = total ? Math.floor(Math.min(offset, total - 1) / 12) * 12 : 0
      const items = sql
        .prepare(
          'SELECT a.album_key id,a.title,a.album_artist artist,a.track_count trackCount,a.cover_ref cover,a.release_date releaseDate' +
            where +
            ' ORDER BY a.sort_title_blob,a.album_key LIMIT 12 OFFSET ?'
        )
        .all(collectionKey(sql, q), start)
      return { offset: start, total, items }
    }
    if (which !== 'participation') throw Error('未知艺术家分区')
    const doc = read(q, grants, now)
    const no = { available: false, offset: 0, total: 0, items: [] }
    if (!doc.targetId || !doc.subject) return no
    const who = repo.detail(doc.subject, q.language, {
        sourceProvider: 'local',
        platformContexts: grants,
        now
      }),
      mbid = who.link?.mbid
    if (who.link?.state !== 'confirmed' || !validMusicBrainzArtistId(mbid)) return no
    const ctx = { platformContexts: grants },
      detail = explore.lookupReference(
        {
          reference: {
            kind: 'artist',
            provider: 'musicbrainz',
            idType: 'mbid',
            value: mbid.toLowerCase()
          }
        },
        ctx
      )
    if (!detail.entity) return { ...no, available: true }
    const page = explore.participation(
      { entityId: detail.entity.id, offset, limit: 20, token: detail.token },
      ctx
    )
    return {
      available: true,
      total: page.total,
      offset: page.offset,
      items: page.items.map((v) => ({
        id: v.entity.id,
        kind: v.entity.kind,
        title: v.entity.title,
        artist: v.entity.artist,
        sourceCount: v.entity.sourceCount,
        role: v.relation?.credit?.role ?? '',
        attribution: v.relation?.attribution ?? null
      })),
      truncated: page.providerTruncated
    }
  }
  return {
    artistProfile: read,
    artistProfileEdit: edit,
    artistProfileChoice: prefer,
    artistProfileShelf: shelf
  }
}
