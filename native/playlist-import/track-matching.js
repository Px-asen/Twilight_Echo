import {
  buildMetadataMatchCandidates,
  buildMetadataSearchQueries,
  enrichLocalTrackMetadata
} from '../../src/shared/musicMetadataMatching.ts'
import { METADATA_PATCH_FIELDS } from '../../src/core/library/metadataPatch.ts'
import { isMetadataRateLimitError } from '../../src/core/library/metadataEnrichment.ts'

// Keep the original scoring, placeholder, duration and cache-policy contracts in one place.
export function trackMatching(op, arg) {
  if (op === 'track-rate-limited') return isMetadataRateLimitError(arg)
  if (op === 'track-metadata-queries') return buildMetadataSearchQueries(arg)
  const match = buildMetadataMatchCandidates(arg.source, arg.candidates)[0]
  if (!match) return null
  if (op === 'track-best-match') return match.track
  const enriched = enrichLocalTrackMetadata(arg.source, match, arg.policy)
  return {
    title: match.track.title,
    patch: Object.fromEntries(METADATA_PATCH_FIELDS.flatMap((field) =>
      enriched[field] === undefined ? [] : [[field, enriched[field]]]))
  }
}
