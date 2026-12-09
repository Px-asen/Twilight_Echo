// The Electron backup reader, settings normalizer and inherited window settings have no filesystem access.
// The native owner supplies the current profile, previously-authorized paths and installed theme receipts.
import {
  importAppSettingsBackup,
  exportAppSettingsForBackup
} from '../../src/core/settings/backupFormat.ts'
import { normalizeAppSettings } from '../../src/core/settings/normalization.ts'
import { createInheritedThemeSettingsPatch } from '../../src/core/settings/windowInheritance.ts'
import { TWILIGHT_DEFAULT_THEME_ID } from '../../src/shared/theme.ts'
globalThis.settingsBundle = async (op, packet) => {
  const o = JSON.parse(packet),
    environment = {
      platform: 'win32',
      defaultCachePath: o.cache,
      resolvePath: (p) => globalThis.__settingsPath(p)
    }
  const normalize = (s) => normalizeAppSettings(s, environment)
  const current = normalize(o.current)
  if (op === 'export') return exportAppSettingsForBackup(current, o.library)
  const { settings, themeLibrary } = importAppSettingsBackup(o.text, current, normalize)
  if (!themeLibrary) return JSON.stringify({ settings, themeLibrary: null, prior: current })
  if (op === 'inspect') return JSON.stringify({ settings, themeLibrary, prior: current })
  if (o.activeAvailable === false)
    themeLibrary.activeTheme = { kind: 'builtin', id: TWILIGHT_DEFAULT_THEME_ID }
  const selection = themeLibrary.activeTheme
  const next = normalize({
    ...settings,
    activeTheme: selection,
    pluginThemeId:
      selection.kind === 'plugin' ? `${selection.pluginId}:${selection.themeId}` : null,
    themeWindowInheritance: themeLibrary.windowInheritance,
    ...(await createInheritedThemeSettingsPatch(
      { revision: 0, data: themeLibrary },
      settings,
      async () => o.pluginDefaults ?? undefined
    ))
  })
  return JSON.stringify({ settings: next, themeLibrary, prior: current })
}
