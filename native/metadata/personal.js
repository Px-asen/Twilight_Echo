// Original automatic-identity validation calls the same Rust personal owner as manual review.
function impact(domain, id, kind, target, refs) {
  const r = JSON.parse(
    globalThis.__metadataPersonal(domain, 'preview', JSON.stringify([id, kind, target, refs ?? []]))
  )
  if (r.error) throw Error(r.error)
  return r.result ?? undefined
}
function apply(domain, id, kind, target, resolution, now, refs) {
  const r = JSON.parse(
    globalThis.__metadataPersonal(
      domain,
      'apply',
      JSON.stringify([id, kind, target, refs ?? [], resolution ?? null, now])
    )
  )
  if (r.error) throw Error(r.error)
}
export class LibraryDatabaseRatings {
  identityImpact(...a) {
    return impact('rating', ...a)
  }
  applyIdentity(...a) {
    return apply('rating', ...a)
  }
}
export class LibraryDatabasePreferences {
  identityImpact(...a) {
    return impact('preference', ...a)
  }
  applyIdentity(...a) {
    return apply('preference', ...a)
  }
}
