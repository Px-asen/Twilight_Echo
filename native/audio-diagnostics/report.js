import { collectDsdPcmBlockers } from '../../src/core/audio/audioDiagnostics.ts'
import { renderAudioDiagnosticMarkdown } from '../../src/main/audio/diagnosticReport.ts'

// The GPUI host passes the same serializable evidence as Electron. There is no
// filesystem, network, audio or plugin API in the report's isolated JS realm.
globalThis.nativeAudioReport = (raw) => {
  const report = JSON.parse(raw)
  const iso = (stamp) => (/^\d{13}$/.test(stamp) ? new Date(Number(stamp)).toISOString() : stamp)
  report.generatedAt = iso(report.generatedAt)
  report.events.forEach((e) => {
    e.timestamp = iso(e.timestamp)
  })
  const s = report.snapshot,
    p = s.playback
  if (p && s.dspSceneState) {
    const output = p.outputInfo ?? {}
    const scene = s.dspSceneState
    if (
      scene.graph.bypassAll ||
      !s.effectiveProcessing.dspEnabled ||
      s.effectiveProcessing.directMode
    ) {
      scene.effectiveGraph = {
        ...scene.graph,
        nodes: [],
        outputStage: {
          targetSampleRate: 'device',
          resamplerQuality: 'native',
          dither: 'off',
          headroomEnabled: false,
          safetyClamp: false
        }
      }
    }
    s.diagnosis = {
      perfectReasonCode: p.perfectReasonCode || output.perfectReasonCode,
      perfectReason: p.perfectReason || output.perfectReason,
      blockers: collectDsdPcmBlockers({
        playback: p,
        processing: s.effectiveProcessing,
        outputConfig: s.effectiveOutputConfig,
        sceneState: s.dspSceneState
      }),
      sourceFormat: {
        sampleRate: p.sourceSampleRate,
        bitDepth: p.sourceBitDepth,
        channels: p.sourceChannels,
        dsd: p.isDsd
      },
      actualOutput: {
        backend: p.actualBackend,
        format: p.actualOutputFormat,
        sampleRate: p.actualSampleRate,
        bitDepth: p.actualBitDepth,
        channels: p.actualChannels,
        driverName: p.driverName,
        driverVersion: String(p.driverVersion || '')
      },
      diagnostics: output.diagnostics ?? p.diagnostics,
      dsdPcmFallback: p.isDsd && p.dsdMode === 'pcm',
      nativeDsdRuntimeState: output.nativeDsdRuntimeState,
      nativeDsdRuntimeReason: output.nativeDsdRuntimeReason,
      nativeDsdNegotiation: output.diagnostics?.nativeDsdNegotiation ?? '',
      dopRuntimeEvidence: output.diagnostics?.dopRuntimeEvidence ?? ''
    }
  } else s.diagnosis = { unavailable: true }
  const env = report.environment
  const markdown = renderAudioDiagnosticMarkdown(report.locale, report, [
    `- ${env.platform} ${env.architecture}`,
    `- GPUI · Twilight Audio Engine ${env.nativeEngine}`
  ])
  return JSON.stringify({ report, markdown })
}
