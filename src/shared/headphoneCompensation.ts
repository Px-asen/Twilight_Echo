import type { EqualizerBand, EqualizerFilterType, HeadphoneCompensationSettings } from './audioEngineTypes.ts'
import { EQ_BAND_MIN_FREQUENCY_HZ, EQ_BAND_MAX_FREQUENCY_HZ } from './audioProcessingOptions.ts'

const HEADPHONE_COMPENSATION_DEFAULT_FREQUENCIES = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000]
export const DEFAULT_HEADPHONE_COMPENSATION: HeadphoneCompensationSettings = {
  enabled: false,
  productId: '',
  productName: '',
  vendorName: '',
  eqId: '',
  author: '',
  details: '',
  link: '',
  preampDb: 0,
  bands: []
}

function clampCompensationNumber(value: unknown, min: number, max: number, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.min(max, Math.max(min, value)) : fallback
}

function normalizeCompensationFilterType(value: unknown): EqualizerFilterType {
  if (value === 'lowShelf' || value === 'highShelf' || value === 'bandPass' || value === 'lowPass' ||
    value === 'highPass' || value === 'allPass' || value === 'notch') return value
  return 'peak'
}

export function normalizeHeadphoneCompensationSettings(
  settings?: Partial<HeadphoneCompensationSettings>
): HeadphoneCompensationSettings {
  const rawBands = Array.isArray(settings?.bands) ? settings.bands : []
  const normalizedBands = rawBands.slice(0, 32).map((band, index) => {
    const fallbackFrequency = HEADPHONE_COMPENSATION_DEFAULT_FREQUENCIES[index % HEADPHONE_COMPENSATION_DEFAULT_FREQUENCIES.length]
    const rawBand: Partial<EqualizerBand> = band && typeof band === 'object' ? band : {}
    return {
      frequency: clampCompensationNumber(rawBand.frequency, EQ_BAND_MIN_FREQUENCY_HZ, EQ_BAND_MAX_FREQUENCY_HZ, fallbackFrequency),
      gain: clampCompensationNumber(rawBand.gain, -24, 24, 0),
      q: clampCompensationNumber(rawBand.q, 0.1, 20, 1),
      filterType: normalizeCompensationFilterType(rawBand.filterType),
      enabled: rawBand.enabled !== false,
      channelMask: Math.trunc(clampCompensationNumber(rawBand.channelMask, 0, 0xffffffff, 0xffffffff))
    }
  })
  return {
    enabled: settings?.enabled === true,
    productId: typeof settings?.productId === 'string' ? settings.productId : '',
    productName: typeof settings?.productName === 'string' ? settings.productName : '',
    vendorName: typeof settings?.vendorName === 'string' ? settings.vendorName : '',
    eqId: typeof settings?.eqId === 'string' ? settings.eqId : '',
    author: typeof settings?.author === 'string' ? settings.author : '',
    details: typeof settings?.details === 'string' ? settings.details : '',
    link: typeof settings?.link === 'string' ? settings.link : '',
    preampDb: clampCompensationNumber(settings?.preampDb, -24, 24, 0),
    bands: normalizedBands
  }
}
