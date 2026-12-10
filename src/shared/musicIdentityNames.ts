import { Converter } from 'opencc-js/t2cn'
import type {
  IdentificationCandidate,
  IdentificationInput,
  IdentificationProposal
} from './musicIdentification.ts'

// Only transform human-readable identity fields. Catalog numbers, service IDs, original
// file tags, URLs and provider receipts are not names and must never pass through OpenCC.
const han = /\p{Script=Han}/u
const japaneseOrKorean = /[\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}々〆]/u
const sourceLanguage =
  /^(?:(?:ja|jpn|ko|kor)(?:[-_].*)?|japanese|korean|jpan|hira|kana|kore|hang|日[语語文]|日本語|韓[語文]|韩[语文]|朝鲜语|한국어|조선말)$/i
let toSimplified: ((value: string) => string) | undefined

export function sourceKeepsNameScript(raw: unknown): boolean {
  if (!raw || typeof raw !== 'object') return false
  const r = raw as Record<string, unknown>
  return (
    [r.language, r.lang, r.locale, r.script].some(
      (v) => typeof v === 'string' && sourceLanguage.test(v.trim())
    ) ||
    (!!r['text-representation'] &&
      ['language', 'script'].some((k) => {
        const v = (r['text-representation'] as Record<string, unknown>)[k]
        return typeof v === 'string' && sourceLanguage.test(v.trim())
      }))
  )
}
export function keepNameScript(...names: (string | undefined)[]): boolean {
  return names.some((s) => s && japaneseOrKorean.test(s))
}
export function identityName(value: string, preserve = false): string {
  if (preserve || !han.test(value) || keepNameScript(value)) return value
  toSimplified ??= Converter({ from: 't', to: 'cn' })
  return toSimplified(value)
}
export function sameIdentityName(a: string, b: string, preserve = false): boolean {
  return nameKey(a, preserve) === nameKey(b, preserve)
}
export function sameIdentityNames(a: string[], b: string[], preserve = false): boolean {
  return a.length === b.length && a.every((v, i) => sameIdentityName(v, b[i], preserve))
}
export const nameKey = (s: string, preserve = false) =>
  identityName(s, preserve).normalize('NFKC').trim().toLocaleLowerCase('en')

export function projectProposalNames(
  p: IdentificationProposal,
  preserve: boolean,
  credit?: string
): IdentificationProposal {
  if (!han.test(p.name) && !han.test(p.summary) && !(credit && han.test(credit))) return p
  // A MusicBrainz summary can also contain a barcode, date, type and country.
  // It is not a credit field. Album-member summaries contain only an album name.
  const namedSummary = p.provider === 'ncm' || p.matcherVersion === 'album-members-v1'
  return {
    ...p,
    name: identityName(p.name, preserve),
    summary: namedSummary ? identityName(p.summary, preserve) : p.summary,
    evidence: {
      ...p.evidence,
      nameComparison: {
        version: 1,
        originalName: p.name,
        originalSummary: p.summary,
        ...(credit && credit.length <= 4096 ? { originalCredit: credit } : {}),
        preserve
      }
    }
  }
}

/** A bounded detail lookup can carry language information omitted from search.
 * Restore the service spelling and withdraw text matches that relied on folding. */
export function preserveAlbumProposalNames(p: IdentificationProposal, input: IdentificationInput) {
  const receipt = p.evidence.nameComparison
  if (!receipt || receipt.preserve) return
  p.name = receipt.originalName
  p.summary = receipt.originalSummary
  receipt.preserve = true
  const different = (a: string, b: string) => !sameIdentityName(a, b, true)
  const withdraw = new Set<string>()
  if (different(input.name, receipt.originalName)) {
    withdraw.add('name')
    withdraw.add('title')
  }
  if (receipt.originalCredit && different(input.artist, receipt.originalCredit))
    withdraw.add('artist_credit')
  if (input.sources?.some((s) => s.tags.album && different(s.tags.album.value, p.name)))
    withdraw.add('raw_album_title')
  for (const key of p.evidence.matches) {
    if (withdraw.has(key) && !p.evidence.conflicts.includes(key)) p.evidence.conflicts.push(key)
  }
  p.evidence.matches = p.evidence.matches.filter((k) => !withdraw.has(k))
}

export function needsCandidateNameReview(c: IdentificationCandidate): boolean {
  return (
    (c.provider === 'ncm' || c.provider === 'musicbrainz') &&
    !c.evidence?.nameComparison &&
    typeof c.name === 'string' &&
    typeof c.summary === 'string' &&
    (han.test(c.name) || han.test(c.summary)) &&
    Array.isArray(c.evidence?.conflicts) &&
    Array.isArray(c.evidence.matches)
  )
}

/** Re-evaluate only observations present in the retained receipt. A missing credit,
 * unverified identity, ambiguous pressing or superseded input never becomes evidence. */
export function reviewRetainedNames(
  c: IdentificationCandidate,
  input: IdentificationInput
): IdentificationCandidate {
  if (!needsCandidateNameReview(c)) return c
  let stamp: unknown
  try {
    stamp = JSON.parse(c.inputVersion)
  } catch {
    /* no recoverable old spelling witness */
  }
  if (
    !Array.isArray(stamp) ||
    stamp[1] !== c.kind ||
    typeof stamp[2] !== 'string' ||
    typeof stamp[3] !== 'string'
  )
    return { ...c, evidence: projectProposalNames(c, true).evidence }
  const [, , localName, localArtist] = stamp as [number, string, string, string]
  const current = input.version === c.inputVersion
  const sources = current ? input.sources : undefined
  let retained: Record<string, unknown> | undefined
  try {
    retained = JSON.parse(c.evidence.provenance)
  } catch {
    /* opaque older receipt */
  }
  const proof = c.evidence.verification
  const protectedAlbum =
    proof?.method === 'platform_album_tracks'
      ? sourceKeepsNameScript(proof.album)
      : (proof?.method === 'album_tracks' || proof?.method === 'album_subset') &&
        proof.release?.preserveNameScript === true
  const keep =
    protectedAlbum ||
    sourceKeepsNameScript(retained) ||
    sourceKeepsNameScript(retained?.recall) ||
    keepNameScript(c.name, c.summary, localName, localArtist) ||
    (c.provider === 'musicbrainz' && /(?:^| · )(?:JP|KR|KP)(?:$| · )/.test(c.summary))
  const equivalent = (a: string, b: string) => !!a && !!b && nameKey(a, keep) === nameKey(b, keep)
  const scriptDifference = (a: string, b: string) =>
    equivalent(a, b) && nameKey(a, true) !== nameKey(b, true)
  const credit = c.provider === 'ncm' ? c.summary : undefined // MB stored disambiguation, not credits.
  // Older receipts discarded language hints. In the absence of another witness do
  // not rewrite an unrelated unlabelled Han-only proper name (e.g. a Japanese title).
  const witnessed =
    scriptDifference(localName, c.name) || (!!credit && scriptDifference(localArtist, credit))
  const p = projectProposalNames(c, keep || !witnessed, credit)
  const resolved = new Set<string>()
  if (!keep && witnessed) {
    for (const field of c.evidence.conflicts) {
      if ((field === 'name' || field === 'title') && scriptDifference(localName, c.name))
        resolved.add(field)
      if (
        field === 'artist_credit' &&
        credit &&
        scriptDifference(localArtist, credit) &&
        (c.evidence.origin !== 'provider_native' ||
          sources?.every((s) => !s.artist || equivalent(s.artist, credit)))
      )
        resolved.add(field)
      if (field === 'raw_title' || field === 'raw_album_title') {
        const observed = sources?.flatMap((s) => {
          const value = field === 'raw_title' ? s.tags.title?.value : s.tags.album?.value
          return value ? [value] : []
        })
        if (
          observed?.some((s) => scriptDifference(s, c.name)) &&
          observed.every((s) => equivalent(s, c.name))
        )
          resolved.add(field)
      }
    }
  }
  if (resolved.size && p.evidence.nameComparison)
    p.evidence.nameComparison.resolvedConflicts = [...resolved]
  return {
    ...c,
    name: scriptDifference(localName, c.name) ? p.name : c.name,
    summary: credit && scriptDifference(localArtist, credit) ? p.summary : c.summary,
    evidence: {
      ...p.evidence,
      matches: [...new Set([...c.evidence.matches, ...resolved])],
      conflicts: c.evidence.conflicts.filter((k) => !resolved.has(k))
    }
  }
}
