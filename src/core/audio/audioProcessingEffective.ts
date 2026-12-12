import { normalizeAudioProcessingSettings } from './audioEngineHelpers.ts'
import type { AudioProcessingSettings, EqualizerBand } from './audioEngineTypes.ts'
import type { HeadphoneCompensationSettings } from '../../shared/audioEngineTypes.ts'
import { normalizeHeadphoneCompensationSettings } from '../../shared/headphoneCompensation.ts'

export type { HeadphoneCompensationSettings }
export { DEFAULT_HEADPHONE_COMPENSATION, normalizeHeadphoneCompensationSettings } from '../../shared/headphoneCompensation.ts'

export function cloneEqualizerBands(bands: EqualizerBand[]): EqualizerBand[] {
  return bands.map((band) => ({ ...band }))
}

export function buildEffectiveAudioProcessingSettings(
  userProcessing: Partial<AudioProcessingSettings>,
  headphoneCompensation?: Partial<HeadphoneCompensationSettings>
): AudioProcessingSettings {
  const user = normalizeAudioProcessingSettings(userProcessing)
  const compensation = normalizeHeadphoneCompensationSettings(headphoneCompensation)

  // OPRA is an EQ contribution, not an independent processing module. Keep the
  // saved profile available while the equalizer is bypassed, but never let it
  // override either the DSP master switch or the equalizer switch.
  if (
    !user.dspEnabled ||
    !user.eqEnabled ||
    !compensation.enabled ||
    compensation.bands.length === 0
  ) {
    return user
  }

  return normalizeAudioProcessingSettings({
    ...user,
    eqMode: 'parametric',
    eqPreamp: user.eqPreamp + compensation.preampDb,
    eqBands: [...cloneEqualizerBands(compensation.bands), ...cloneEqualizerBands(user.eqBands)]
  })
}
