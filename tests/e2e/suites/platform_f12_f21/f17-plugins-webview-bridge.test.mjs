import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { REPO_ROOT, killProcessTree } from '../../lib/gpui-driver.mjs'

const OOS_PLUGIN_IDS = [
  'com.bad0rang3.dynamic-island',
  'com.github.iris-sci.playlist-bridge',
  'com.twilightecho.experience.rhine-lab',
  'com.twilightecho.tool.wallpaper-engine'
]

const OOS_DIR_NAMES = ['dynamic-island', 'playlist-bridge', 'rhine-lab', 'wallpaper-engine']

function readPluginsAudit(gpui) {
  const path = gpui.auditPath.replace(/\.json$/i, '.plugins.json')
  if (!existsSync(path)) return null
  try {
    return JSON.parse(readFileSync(path, 'utf8'))
  } catch {
    return null
  }
}

async function openPluginsPage(gpui) {
  const ui = gpui.readUi()
  if (ui?.tool === 'Plugins' || ui?.page === 'plugins') return
  await gpui.clickElement('tb-plugins')
  await gpui.waitUntil(
    () => gpui.readUi()?.tool === 'Plugins' || gpui.readUi()?.page === 'plugins',
    'PluginPage opened'
  )
  await gpui.waitForElement('plug-search-in', 15000)
}

function buildPluginStates(entries) {
  const now = String(Date.now())
  const plugins = {}
  for (const item of entries) {
    plugins[item.id] = {
      enabled: item.enabled ?? true,
      installedAt: now,
      updatedAt: now,
      source: item.source || 'directory',
      activeVersion: item.version || '1.0.0'
    }
  }
  return { version: 1, plugins }
}

export function registerTests(suite) {
  suite.test({
    id: 'F17-T1-01',
    feature: 'F17',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'ncm', 'market', 'disable', 'uninstall', 'persistence'],
    title: 'Inspect bundled NCM + Market catalog, disable/restart/re-enable, and uninstall plugin cleanly',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t1-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const { manifest } = ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', 'com.e2e.sample-tool'),
        {
          id: 'com.e2e.sample-tool',
          name: 'E2E Sample Tool',
          type: ['tool', 'ui'],
          permissions: ['ui:inject'],
          contributes: {
            sidebarPages: [{ id: 'e2e-sidebar-page', title: 'E2E Extension', icon: 'puzzle' }]
          }
        }
      )
      const statesFile = join(profile.dataDir, 'plugin-data', 'plugin-states.json')
      ctx.fixtures.writeJsonNoBom(statesFile, buildPluginStates([{ id: manifest.id, version: manifest.version }]))
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const readPluginEnabled = () => {
        if (!existsSync(statesFile)) return undefined
        try {
          return JSON.parse(readFileSync(statesFile, 'utf8'))?.plugins?.[manifest.id]?.enabled
        } catch {
          return undefined
        }
      }

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPluginsPage(gpui)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('网易云')
      await gpui.waitForElement('plug-sw-com.twilightecho.provider.ncm', 10000)

      await gpui.clickElement('plug-search-in')
      for (let i = 0; i < 8; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText(manifest.name)
      const swId = `plug-sw-${manifest.id}`
      const delId = `plug-del-${manifest.id}`
      await gpui.waitForElement(swId, 10000)
      await gpui.clickElement(swId)
      await gpui.waitUntil(() => readPluginEnabled() === false, 'plugin-states.json persisted enabled: false')
      await gpui.close()

      const gpui2 = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPluginsPage(gpui2)
      await gpui2.clickElement('plug-search-in')
      await gpui2.typeText(manifest.name)
      await gpui2.waitForElement(swId, 10000)
      ctx.assert.equal(readPluginEnabled(), false)

      await gpui2.clickElement(swId)
      await gpui2.waitUntil(() => readPluginEnabled() === true, 'plugin re-enabled cleanly')
      await gpui2.waitForElement(delId, 10000)
      await gpui2.clickElement(delId)
      await gpui2.waitForElement('plug-uninstall-confirm', 10000)
      await gpui2.clickElement('plug-uninstall-confirm')
      await gpui2.waitUntil(
        () =>
          !gpui2.readUi()?.elements?.[delId] &&
          !existsSync(join(profile.dataDir, 'plugins', manifest.id)),
        'plugin uninstalled cleanly'
      )
    }
  })

  suite.test({
    id: 'F17-T1-02',
    feature: 'F17',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'developer-mode', 'settings', 'logs', 'dpapi'],
    title: 'Toggle developerMode ON, install dev directory plugin via UI, edit DPAPI-redacted settings & inspect logs in subprocess isolation',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t1-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.e2e.settings-tool'
      const devSrcDir = join(workDir, 'dev-plugin-src')
      ctx.fixtures.writeGpuiPluginFixture(
        devSrcDir,
        {
          id: pluginId,
          name: 'E2E Settings Tool',
          version: '1.0.0',
          apiVersion: 4,
          type: ['tool', 'ui'],
          permissions: ['ui:inject', 'settings'],
          contributes: {
            settings: {
              endpoint: { title: 'Endpoint', type: 'string', default: 'http://127.0.0.1' },
              apiSecret: { title: 'API Secret', type: 'secret', default: '' }
            },
            commands: [{ id: 'e2e.ping', title: 'Ping' }]
          }
        },
        {
          entryCode: `
export function activate(ctx) {
  ctx?.logger?.info?.("e2e-settings-tool activated");
  ctx?.commands?.register?.("e2e.ping", () => ({ ok: true, worker: "quickjs" }));
}
export function deactivate() {}
`
        }
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, {
        developerMode: false,
        softwareVolume: 0
      })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { TWILIGHT_PLUGIN_ISOLATION: 'strict' }
      })
      await openPluginsPage(gpui)
      ctx.assert.equal(
        gpui.readUi()?.elements?.['plug-install-dir'],
        undefined,
        'plug-install-dir must remain hidden while developerMode is false'
      )

      await gpui.clickElement('plug-dev-sw')
      await gpui.waitForElement('plug-install-dir', 10000)
      await gpui.waitUntil(
        () => JSON.parse(readFileSync(profile.settingsPath, 'utf8')).developerMode === true,
        'developerMode persisted true'
      )

      // Install dev directory via PluginPage UI modal
      await gpui.clickElement('plug-install-dir')
      await gpui.waitForElement('plug-path-input', 10000)
      await gpui.clickElement('plug-path-input')
      await gpui.typeText(devSrcDir)
      await gpui.waitForElement('plug-path-submit', 10000)
      await gpui.clickElement('plug-path-submit')
      await gpui.waitForElement('plug-modal-install-confirm', 15000)
      ctx.assert.equal(readPluginsAudit(gpui)?.activeModalKind, 'install-confirm')
      await gpui.clickElement('plug-modal-install-confirm')

      await gpui.waitUntil(
        () => readPluginsAudit(gpui)?.installed?.some((p) => p.id === pluginId),
        'dev directory plugin installed cleanly',
        15000
      )

      // Open plugin settings modal, enter secret field, save, verify DPAPI redaction in audit
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('E2E Settings Tool')
      await gpui.waitForElement(`plug-set-${pluginId}`, 10000)
      await gpui.clickElement(`plug-set-${pluginId}`)
      await gpui.waitUntil(
        () => readPluginsAudit(gpui)?.activeModalKind === 'settings',
        'Plugin settings modal opened',
        10000
      )
      await gpui.waitForElement('plug-set-field-apiSecret', 10000)
      await gpui.clickElement('plug-set-field-apiSecret')
      await gpui.typeText('super-secret-token-value')
      await gpui.clickElement('plug-settings-save')
      await gpui.waitUntil(() => {
        const audit = readPluginsAudit(gpui)
        return audit?.activeModal?.values?.apiSecret === '[REDACTED]' && audit?.activeModal?.saving === false
      }, 'Secret setting saved and redacted in audit.plugins.json', 10000)
      await gpui.clickElement('plug-modal-close')
      await gpui.waitUntil(() => readPluginsAudit(gpui)?.activeModalKind == null, 'Settings modal closed')

      // Open plugin logs modal and verify subprocess isolation diagnostic
      await gpui.waitForElement(`plug-log-${pluginId}`, 10000)
      await gpui.clickElement(`plug-log-${pluginId}`)
      await gpui.waitUntil(
        () => readPluginsAudit(gpui)?.activeModalKind === 'logs',
        'Plugin logs modal opened',
        10000
      )
      await gpui.waitForElement('plug-logs-refresh', 10000)
      await gpui.clickElement('plug-modal-close')

      const diag = await gpui.waitUntil(() => {
        const list = readPluginsAudit(gpui)?.isolationDiagnostics || []
        return list.find((d) => d.pluginId === pluginId && d.alive === true) || null
      }, 'Worker diagnostics reported alive === true', 15000)
      ctx.assert.equal(diag.isolationMode, 'subprocess')
      ctx.assert.ok(Number.isInteger(diag.pid) && diag.pid > 0 && diag.pid !== gpui.pid)
    }
  })

  suite.test({
    id: 'F17-T1-03',
    feature: 'F17',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'declarative', 'experience-console', 'quickjs'],
    title: 'Open GPUI Declarative Experience overlay and execute worker command via Experience Console (Zero-WebView2)',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t1-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.e2e.declarative-exp'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', pluginId),
        {
          id: pluginId,
          name: 'E2E Declarative Experience',
          version: '1.0.0',
          apiVersion: 4,
          type: ['tool', 'ui'],
          permissions: ['ui:inject', 'player:observe'],
          contributes: {
            experiences: [
              {
                id: 'decl-main',
                name: 'E2E Declarative Panel',
                launch: 'page',
                bridgeVersion: 2,
                uiSchema: {
                  version: 1,
                  title: 'E2E Declarative Panel',
                  state: { count: 0, active: false },
                  root: {
                    kind: 'column',
                    gap: 8,
                    children: [
                      { kind: 'text', value: 'Declarative Status', bindKey: 'count' },
                      { kind: 'toggle', label: 'Enable Probe', bindKey: 'active', actionId: 'toggleProbe' },
                      { kind: 'button', label: 'Increment', actionId: 'inc' }
                    ]
                  }
                }
              }
            ],
            commands: [{ id: 'e2e.declStatus', title: 'Declarative Status' }]
          }
        },
        {
          entryCode: `
export function activate(ctx) {
  ctx?.commands?.register?.("e2e.declStatus", () => ({
    ok: true,
    mode: "declarative-gpui",
    worker: "quickjs"
  }));
}
export function deactivate() {}
`
        }
      )
      ctx.fixtures.writeJsonNoBom(
        join(profile.dataDir, 'plugin-data', 'plugin-states.json'),
        buildPluginStates([{ id: pluginId }])
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { developerMode: true, softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { TWILIGHT_PLUGIN_ISOLATION: 'strict' }
      })
      await openPluginsPage(gpui)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('E2E Declarative Experience')
      await gpui.waitForElement(`plug-exp-${pluginId}`, 10000)
      await gpui.clickElement(`plug-exp-${pluginId}`)

      await gpui.waitForElement('plug-experience-overlay', 10000)
      const expAudit = await gpui.waitUntil(() => {
        const a = readPluginsAudit(gpui)
        return a?.activeExperience?.kind === 'declarative' ? a : null
      }, 'Declarative activeExperience opened in audit.plugins.json', 10000)
      ctx.assert.equal(expAudit.activeExperience.pluginId, pluginId)
      ctx.assert.equal(expAudit.activeExperience.experienceId, 'decl-main')

      // Open Experience Console and run `diag` + plugin command
      await gpui.waitForElement('plug-exp-console-toggle', 10000)
      await gpui.clickElement('plug-exp-console-toggle')
      await gpui.waitForElement('plug-console-cmd-in', 10000)
      await gpui.clickElement('plug-console-cmd-in')
      await gpui.typeText('e2e.declStatus')
      await gpui.clickElement('plug-console-run')

      const consoleOk = await gpui.waitUntil(() => {
        const entries = readPluginsAudit(gpui)?.experienceConsole?.entries || []
        return entries.some((e) => String(e.message || '').includes('declarative-gpui'))
      }, 'Experience Console executed QuickJS command', 15000)
      ctx.assert.ok(consoleOk)
    }
  })

  suite.test({
    id: 'F17-T1-04',
    feature: 'F17',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'extension-page', 'html-bridge', 'zero-webview2', 'quickjs'],
    title: 'Verify GPUI ExtensionPage plug-experience-overlay command relay and Zero-WebView2 HtmlBridge fallback notice',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t1-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const extPluginId = 'com.e2e.extension-page'
      const htmlPluginId = 'com.e2e.legacy-html-bridge'

      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', extPluginId),
        {
          id: extPluginId,
          name: 'E2E Extension Page',
          version: '1.0.0',
          apiVersion: 4,
          type: ['tool', 'ui'],
          permissions: ['ui:inject'],
          contributes: {
            sidebarPages: [
              {
                id: 'e2e-ext-page',
                title: 'E2E Extension Data',
                icon: 'puzzle',
                command: 'e2e.fetchReport'
              }
            ],
            commands: [{ id: 'e2e.fetchReport', title: 'Fetch Report' }]
          }
        },
        {
          entryCode: `
let seq = 0;
export function activate(ctx) {
  ctx?.commands?.register?.("e2e.fetchReport", () => {
    seq += 1;
    return {
      ok: true,
      seq,
      echoedKind: "e2e-extension-page",
      source: "quickjs-worker"
    };
  });
}
export function deactivate() {}
`
        }
      )

      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', htmlPluginId),
        {
          id: htmlPluginId,
          name: 'E2E Legacy HtmlBridge',
          version: '1.0.0',
          apiVersion: 4,
          type: ['ui'],
          permissions: ['ui:inject'],
          contributes: {
            experiences: [
              {
                id: 'legacy-html',
                name: 'Legacy HTML Page',
                entry: 'ui/index.html',
                bridgeVersion: 2,
                launch: 'page'
              }
            ]
          }
        },
        {
          skipWorker: true,
          experienceHtml: '<!doctype html><html><body><main>Legacy HTML</main></body></html>'
        }
      )

      ctx.fixtures.writeJsonNoBom(
        join(profile.dataDir, 'plugin-data', 'plugin-states.json'),
        buildPluginStates([{ id: extPluginId }, { id: htmlPluginId }])
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { developerMode: true, softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { TWILIGHT_PLUGIN_ISOLATION: 'strict' }
      })
      await openPluginsPage(gpui)

      // 1. Open ExtensionPage overlay and verify QuickJS command output + refresh
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('E2E Extension Page')
      await gpui.waitForElement(`plug-exp-${extPluginId}`, 10000)
      await gpui.clickElement(`plug-exp-${extPluginId}`)
      await gpui.waitForElement('plug-experience-overlay', 10000)

      const ext1 = await gpui.waitUntil(() => {
        const a = readPluginsAudit(gpui)
        return a?.activeExperience?.kind === 'extensionPage' &&
          String(a.activeExperience.outputText || '').includes('e2e-extension-page')
          ? a.activeExperience
          : null
      }, 'ExtensionPage activeExperience rendered QuickJS command output', 15000)
      ctx.assert.ok(ext1.outputText.includes('quickjs-worker'))

      await gpui.waitForElement('plug-ext-refresh', 10000)
      await gpui.clickElement('plug-ext-refresh')
      await gpui.waitUntil(() => {
        const txt = String(readPluginsAudit(gpui)?.activeExperience?.outputText || '')
        return txt.includes('"seq": 2') || txt.includes('"seq":2')
      }, 'plug-ext-refresh re-invoked QuickJS command', 15000)

      await gpui.clickElement('plug-exp-close')
      await gpui.waitUntil(() => readPluginsAudit(gpui)?.activeExperience == null, 'Overlay closed')

      // 2. Open HTML-only HtmlBridge plugin and verify Zero-WebView2 fallback notice
      await gpui.clickElement('plug-search-in')
      for (let i = 0; i < 20; i += 1) await gpui.pressKey('backspace')
      await gpui.typeText('E2E Legacy HtmlBridge')
      await gpui.waitForElement(`plug-exp-${htmlPluginId}`, 10000)
      await gpui.clickElement(`plug-exp-${htmlPluginId}`)

      const notice = await gpui.waitUntil(() => {
        const a = readPluginsAudit(gpui)
        return typeof a?.notice === 'string' && a.notice.includes('尚无原生界面') ? a.notice : null
      }, 'Zero-WebView2 HtmlBridge fallback notice surfaced in audit.plugins.json', 10000)
      ctx.assert.includes(notice, '请在 Electron 版中使用')
      ctx.assert.equal(readPluginsAudit(gpui)?.activeExperience ?? null, null)
    }
  })

  suite.test({
    id: 'F17-T1-05',
    feature: 'F17',
    tier: 1,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'crash-isolation', 'twilight-plugin-host', 'respawn'],
    title: 'External OS PID kill of twilight-plugin-host.exe triggers crashCount >= 1 & alive === false while GPUI stays alive, then respawns cleanly',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t1-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.e2e.worker-isolation'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', pluginId),
        {
          id: pluginId,
          name: 'E2E Worker Isolation',
          version: '1.0.0',
          apiVersion: 4,
          type: ['tool', 'ui'],
          permissions: ['ui:inject'],
          contributes: {
            experiences: [
              {
                id: 'iso-panel',
                name: 'Isolation Probe',
                launch: 'page',
                bridgeVersion: 2,
                uiSchema: {
                  version: 1,
                  title: 'Isolation Probe',
                  state: { ok: true },
                  root: {
                    kind: 'column',
                    children: [{ kind: 'text', value: 'Worker Isolation Probe' }]
                  }
                }
              }
            ],
            commands: [{ id: 'e2e.heartbeat', title: 'Heartbeat' }]
          }
        },
        {
          entryCode: `
export function activate(ctx) {
  ctx?.commands?.register?.("e2e.heartbeat", () => ({ alive: true, ok: true }));
}
export function deactivate() {}
`
        }
      )
      ctx.fixtures.writeJsonNoBom(
        join(profile.dataDir, 'plugin-data', 'plugin-states.json'),
        buildPluginStates([{ id: pluginId }])
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { developerMode: true, softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { TWILIGHT_PLUGIN_ISOLATION: 'strict' }
      })
      await openPluginsPage(gpui)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('E2E Worker Isolation')
      await gpui.waitForElement(`plug-exp-${pluginId}`, 10000)
      await gpui.clickElement(`plug-exp-${pluginId}`)
      await gpui.waitForElement('plug-experience-overlay', 10000)

      const initialDiag = await gpui.waitUntil(() => {
        const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
        return d && d.alive === true && Number.isInteger(d.pid) && d.pid > 0 ? d : null
      }, 'Initial twilight-plugin-host.exe worker alive with valid PID', 15000)

      const oldPid = initialDiag.pid
      ctx.assert.notEqual(oldPid, gpui.pid, 'Plugin worker PID must be isolated from GPUI host PID')
      ctx.assert.equal(initialDiag.isolationMode, 'subprocess')

      // Externally terminate twilight-plugin-host.exe OS process
      killProcessTree(oldPid)

      const crashedDiag = await gpui.waitUntil(() => {
        const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
        return d && d.alive === false && d.crashCount >= 1 ? d : null
      }, 'audit.plugins.json recorded crashCount >= 1 and alive === false after external PID kill', 15000)

      ctx.assert.equal(crashedDiag.alive, false)
      ctx.assert.ok(crashedDiag.crashCount >= 1)
      ctx.assert.equal(gpui.child.exitCode, null, 'GPUI host process must stay alive after worker kill')
      ctx.assert.equal(gpui.readSession()?.ready, true)

      // Trigger clean respawn via Experience Console `restart <pluginId>`
      await gpui.waitForElement('plug-exp-console-toggle', 10000)
      await gpui.clickElement('plug-exp-console-toggle')
      await gpui.waitForElement('plug-console-cmd-in', 10000)
      await gpui.clickElement('plug-console-cmd-in')
      await gpui.typeText(`restart ${pluginId}`)
      await gpui.clickElement('plug-console-run')

      const respawnedDiag = await gpui.waitUntil(() => {
        const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
        return d && d.alive === true && Number.isInteger(d.pid) && d.pid > 0 && d.pid !== oldPid && d.restartCount >= 1
          ? d
          : null
      }, 'twilight-plugin-host.exe respawned with new PID and restartCount >= 1', 15000)

      ctx.assert.notEqual(respawnedDiag.pid, oldPid)
      ctx.assert.equal(respawnedDiag.alive, true)
      ctx.assert.ok(respawnedDiag.restartCount >= 1)
    }
  })

  suite.test({
    id: 'F17-T2-01',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'validation', 'security', 'negative'],
    title: 'Malformed plugin.json, string apiVersion, path-traversal entry, or invalid permission is rejected cleanly',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t2-01')
      const badTep = join(workDir, 'bad-manifest.tep')
      ctx.fixtures.writeStoredZip(badTep, [
        ['manifest.json', JSON.stringify({ id: 'bad-plugin', name: 'Bad', version: '1.0.0', apiVersion: '1.0', main: 'index.js' })],
        ['index.js', 'module.exports = {};']
      ])

      const badPermTep = join(workDir, 'bad-perm.tep')
      ctx.fixtures.writeStoredZip(badPermTep, [
        [
          'plugin.json',
          JSON.stringify({
            id: 'com.e2e.badperm',
            name: 'E2E Bad Perm',
            description: 'Invalid permission & traversal entry',
            author: 'E2E',
            license: 'MIT',
            version: '1.0.0',
            engines: { twilightEcho: '>=0.20.0' },
            apiVersion: 4,
            type: ['tool', 'ui'],
            permissions: ['root:shell'],
            main: 'index.mjs',
            contributes: { experiences: [{ id: 'bad', name: 'Bad', entry: '../evil.html', bridgeVersion: 2 }] }
          })
        ],
        ['index.mjs', 'export function activate() {}\n']
      ])

      const server = await ctx.gpui.startServer({ dataDir: join(workDir, 'server-data') })
      const res1 = server.cli('plugin-install', ['--from', badTep, '--apply'])
      ctx.assert.notEqual(res1.status, 0, 'Malformed manifest without plugin.json must fail')

      const res2 = server.cli('plugin-install', ['--from', badPermTep, '--apply'])
      ctx.assert.notEqual(res2.status, 0, 'Unknown permission & path traversal entry must fail')
      ctx.assert.equal(server.health().json?.phase, 'ready')
    }
  })

  suite.test({
    id: 'F17-T2-02',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'quickjs', 'isolation', 'crash-loop', 'reset-circuit'],
    title: 'Repeated worker crashes trip crashLoopTripped circuit breaker and console reset-circuit recovers without crashing GPUI host',
    timeoutMs: 120000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t2-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.e2e.crash-loop-probe'
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', pluginId),
        {
          id: pluginId,
          name: 'E2E Crash Loop Probe',
          version: '1.0.0',
          apiVersion: 4,
          type: ['tool', 'ui'],
          permissions: ['ui:inject'],
          contributes: {
            experiences: [
              {
                id: 'loop-panel',
                name: 'Crash Loop Probe',
                launch: 'page',
                bridgeVersion: 2,
                uiSchema: {
                  version: 1,
                  title: 'Crash Loop Probe',
                  state: {},
                  root: { kind: 'column', children: [{ kind: 'text', value: 'Circuit Probe' }] }
                }
              }
            ],
            commands: [{ id: 'e2e.ping', title: 'Ping' }]
          }
        },
        {
          entryCode: `
export function activate(ctx) {
  ctx?.logger?.info?.("crash-loop-probe ready");
  ctx?.commands?.register?.("e2e.ping", () => ({ ok: true }));
}
export function deactivate() {}
`
        }
      )
      ctx.fixtures.writeJsonNoBom(
        join(profile.dataDir, 'plugin-data', 'plugin-states.json'),
        buildPluginStates([{ id: pluginId }])
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir, { developerMode: true, softwareVolume: 0 })

      const gpui = await ctx.gpui.launchDesktop({
        profileDir: profile.profileDir,
        env: { TWILIGHT_PLUGIN_ISOLATION: 'strict' }
      })
      await openPluginsPage(gpui)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('E2E Crash Loop Probe')
      await gpui.waitForElement(`plug-log-${pluginId}`, 10000)
      await gpui.clickElement(`plug-log-${pluginId}`)
      await gpui.waitUntil(
        () => readPluginsAudit(gpui)?.activeModalKind === 'logs',
        'Plugin logs modal opened',
        10000
      )
      await gpui.clickElement('plug-modal-close')
      await gpui.waitUntil(() => readPluginsAudit(gpui)?.activeModalKind == null, 'Logs modal closed')

      await gpui.clickElement(`plug-exp-${pluginId}`)
      await gpui.waitForElement('plug-experience-overlay', 10000)
      await gpui.waitForElement('plug-exp-console-toggle', 10000)
      await gpui.clickElement('plug-exp-console-toggle')
      await gpui.waitForElement('plug-console-cmd-in', 10000)

      // Kill worker 3 times (CRASH_LOOP_THRESHOLD = 3) to trip crashLoopTripped
      for (let round = 1; round <= 3; round += 1) {
        const live = await gpui.waitUntil(() => {
          const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
          return d && d.alive === true && Number.isInteger(d.pid) && d.pid > 0 ? d : null
        }, `Worker alive before crash #${round}`, 15000)
        killProcessTree(live.pid)
        await gpui.waitUntil(() => {
          const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
          return d && d.alive === false && d.crashCount >= round ? d : null
        }, `Crash #${round} recorded`, 15000)
        if (round < 3) {
          await gpui.clickElement('plug-console-cmd-in')
          await gpui.typeText('e2e.ping')
          await gpui.clickElement('plug-console-run')
        }
      }

      const tripped = await gpui.waitUntil(() => {
        const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
        return d && d.crashLoopTripped === true ? d : null
      }, 'crashLoopTripped === true after 3 rapid crashes', 15000)
      ctx.assert.equal(tripped.healthState, 'CrashLoop')
      ctx.assert.equal(gpui.readSession()?.ready, true, 'Host must survive worker crash loop')

      // Reset circuit via console `reset-circuit <pluginId>`
      await gpui.clickElement('plug-console-cmd-in')
      await gpui.typeText(`reset-circuit ${pluginId}`)
      await gpui.clickElement('plug-console-run')

      const resetDiag = await gpui.waitUntil(() => {
        const d = (readPluginsAudit(gpui)?.isolationDiagnostics || []).find((x) => x.pluginId === pluginId)
        return d && d.crashLoopTripped === false ? d : null
      }, 'reset-circuit cleared crashLoopTripped', 15000)
      ctx.assert.equal(resetDiag.crashLoopTripped, false)
    }
  })

  suite.test({
    id: 'F17-T2-03',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'uninstall', 'remove-data', 'security', 'negative'],
    title: 'Uninstall with plug-uninstall-remove-data cleans private plugin-data and invalid ExperienceUiSchema/manifest is rejected safely',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t2-03')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const pluginId = 'com.e2e.cleanup-target'
      const invalidId = 'com.e2e.invalid-schema'

      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', pluginId),
        {
          id: pluginId,
          name: 'E2E Cleanup Target',
          version: '1.0.0',
          apiVersion: 4,
          type: ['tool'],
          permissions: []
        }
      )
      // Malformed ExperienceUiSchema (unsupported version: 99) should be ignored/rejected without crashing host
      ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', invalidId),
        {
          id: invalidId,
          name: 'E2E Invalid Schema',
          version: '1.0.0',
          apiVersion: 4,
          type: ['ui'],
          permissions: ['ui:inject'],
          contributes: {
            experiences: [
              {
                id: 'bad-ui',
                name: 'Bad Schema',
                launch: 'page',
                bridgeVersion: 2,
                uiSchema: { version: 99, root: { kind: 'column', children: [] } }
              }
            ]
          }
        },
        { skipWorker: true }
      )

      const privateDataDir = join(profile.dataDir, 'plugin-data', pluginId)
      mkdirSync(privateDataDir, { recursive: true })
      writeFileSync(join(privateDataDir, 'storage.json'), JSON.stringify({ secret: 'wipe-me' }), 'utf8')
      ctx.fixtures.writeJsonNoBom(
        join(profile.dataDir, 'plugin-data', 'plugin-states.json'),
        buildPluginStates([{ id: pluginId }, { id: invalidId }])
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(gpui.readSession()?.ready, true, 'Host must survive invalid ExperienceUiSchema plugin')
      ctx.assert.equal(
        readPluginsAudit(gpui)?.installed?.some((p) => p.id === invalidId),
        false,
        'Invalid uiSchema version 99 plugin must not load as active installed plugin'
      )

      await openPluginsPage(gpui)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText('E2E Cleanup Target')
      await gpui.waitForElement(`plug-del-${pluginId}`, 10000)
      await gpui.clickElement(`plug-del-${pluginId}`)

      await gpui.waitForElement('plug-uninstall-remove-data', 10000)
      await gpui.clickElement('plug-uninstall-remove-data')
      await gpui.waitForElement('plug-uninstall-confirm', 10000)
      await gpui.clickElement('plug-uninstall-confirm')

      await gpui.waitUntil(
        () =>
          !existsSync(join(profile.dataDir, 'plugins', pluginId)) &&
          !existsSync(privateDataDir) &&
          !readPluginsAudit(gpui)?.installed?.some((p) => p.id === pluginId),
        'Uninstall with plug-uninstall-remove-data cleaned plugin dir & plugin-data/<id>',
        15000
      )
    }
  })

  suite.test({
    id: 'F17-T2-04',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'uninstall', 'route'],
    title: 'Uninstalling plugin while viewing active sidebar route navigates away safely and removes sidebar entry',
    timeoutMs: 90000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t2-04')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      const { manifest } = ctx.fixtures.writeGpuiPluginFixture(
        join(profile.dataDir, 'plugins', 'com.e2e.uninstallable'),
        {
          id: 'com.e2e.uninstallable',
          name: 'E2E Uninstallable',
          contributes: {
            sidebarPages: [{ id: 'e2e-uninstall-route', title: 'E2E Uninstall Route', icon: 'puzzle' }]
          }
        }
      )
      ctx.fixtures.writeJsonNoBom(
        join(profile.dataDir, 'plugin-data', 'plugin-states.json'),
        buildPluginStates([{ id: manifest.id, version: manifest.version }])
      )
      ctx.fixtures.writeGpuiSettings(profile.profileDir)

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await gpui.clickElement('tb-menu')
      await gpui.waitUntil(() => gpui.readUi()?.menuOpen === true, 'menu open')
      const extNav = await gpui.waitUntil(() => {
        const els = gpui.readUi()?.elements || {}
        return Object.keys(els).find((k) => /e2e-uninstall-route|com\.e2e\.uninstallable/i.test(k)) || null
      }, 'Plugin sidebar route item present in SideMenu', 8000)
      await gpui.clickElement(extNav)

      const pluginRoutePage = await gpui.waitUntil(() => {
        const p = gpui.readUi()?.page
        return p && p !== 'local-home' && /e2e-uninstall-route|com\.e2e\.uninstallable|plugin/i.test(p) ? p : null
      }, 'Navigated to active plugin sidebar route', 8000)

      await openPluginsPage(gpui)
      await gpui.clickElement('plug-search-in')
      await gpui.typeText(manifest.name)
      const delId = `plug-del-${manifest.id}`
      await gpui.waitForElement(delId, 10000)
      await gpui.clickElement(delId)
      await gpui.waitForElement('plug-uninstall-confirm', 10000)
      await gpui.clickElement('plug-uninstall-confirm')
      await gpui.waitUntil(() => !gpui.readUi()?.elements?.[delId], 'plugin uninstalled cleanly')

      if (gpui.readUi()?.tool === 'Plugins') {
        await gpui.clickElement('tb-plugins')
        await gpui.waitUntil(() => gpui.readUi()?.tool === null, 'PluginPage closed')
      }

      ctx.assert.notEqual(gpui.readUi()?.page, pluginRoutePage)
      const remainingNav = Object.keys(gpui.readUi()?.elements || {}).find((k) =>
        /e2e-uninstall-route|com\.e2e\.uninstallable/i.test(k)
      )
      ctx.assert.equal(remainingNav, undefined)
      ctx.assert.equal(gpui.readSession()?.ready, true)
    }
  })

  suite.test({
    id: 'F17-T2-05',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['plugins', 'recovery', 'corrupt-state'],
    title: 'Corrupt plugin-states.json recovers cleanly on startup without blocking bundled NCM or UI readiness',
    timeoutMs: 60000,
    async run(ctx) {
      const workDir = ctx.allocateDir('f17-t2-05')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)
      mkdirSync(join(profile.dataDir, 'plugin-data'), { recursive: true })
      writeFileSync(join(profile.dataDir, 'plugin-data', 'plugin-states.json'), '{corrupt-json-content')

      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      ctx.assert.equal(gpui.readSession()?.ready, true)
      await openPluginsPage(gpui)
      ctx.assert.ok(gpui.readUi()?.elements?.['plug-dev-sw'])
      ctx.assert.ok(gpui.readUi()?.elements?.['plug-install-tep'])
    }
  })

  suite.test({
    id: 'T2-OOS-01',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    r1Scope: 'OUT_OF_SCOPE',
    outOfScopeCheck: true,
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['r1-exclusion', 'oos', 'bundled-plugins', 'ncm'],
    title: 'R1 exclusion guard: bundled resources/plugins/ and clean GPUI runtime contain ONLY com.twilightecho.provider.ncm and exclude OOS plugins',
    timeoutMs: 60000,
    async run(ctx) {
      const bundledDir = join(REPO_ROOT, 'resources', 'plugins')
      const bundledDirs = readdirSync(bundledDir, { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => d.name)
      ctx.assert.deepStrictEqual(
        bundledDirs,
        ['ncm-provider'],
        `Expected resources/plugins/ to contain only ncm-provider, got: ${JSON.stringify(bundledDirs)}`
      )
      for (const oosDir of OOS_DIR_NAMES) {
        ctx.assert.equal(
          bundledDirs.includes(oosDir),
          false,
          `R1 OOS plugin directory "${oosDir}" must not exist in resources/plugins/`
        )
      }

      const workDir = ctx.allocateDir('t2-oos-01')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)
      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPluginsPage(gpui)

      const installed = await gpui.waitUntil(() => {
        const a = readPluginsAudit(gpui)
        return a?.hydrated === true ? a.installed || [] : null
      }, 'audit.plugins.json hydrated installed plugins')

      const ids = installed.map((p) => p.id)
      ctx.assert.deepStrictEqual(
        ids,
        ['com.twilightecho.provider.ncm'],
        `Clean GPUI runtime must install only com.twilightecho.provider.ncm, got: ${JSON.stringify(ids)}`
      )
      for (const oosId of OOS_PLUGIN_IDS) {
        ctx.assert.equal(ids.includes(oosId), false, `R1 OOS plugin "${oosId}" must not be installed in clean runtime`)
      }
    }
  })

  suite.test({
    id: 'T2-OOS-02',
    feature: 'F17',
    tier: 2,
    targets: ['gpui'],
    r1Scope: 'OUT_OF_SCOPE',
    outOfScopeCheck: true,
    gate: 'RUNNABLE_NOW (GPUI Core)',
    tags: ['r1-exclusion', 'oos', 'plugin-index', 'market'],
    title: 'R1 exclusion guard: resources/plugin-index/plugins.json and market catalog include ONLY audio-source providers and exclude 4 OOS plugins',
    timeoutMs: 60000,
    async run(ctx) {
      const indexPath = join(REPO_ROOT, 'resources', 'plugin-index', 'plugins.json')
      const indexJson = JSON.parse(readFileSync(indexPath, 'utf8'))
      const entries = Array.isArray(indexJson?.plugins) ? indexJson.plugins : []
      ctx.assert.ok(entries.length > 0, 'Bundled plugin-index/plugins.json must not be empty')

      const indexIds = entries.map((e) => e.id)
      for (const oosId of OOS_PLUGIN_IDS) {
        ctx.assert.equal(
          indexIds.includes(oosId),
          false,
          `R1 OOS plugin "${oosId}" must be excluded from resources/plugin-index/plugins.json`
        )
      }
      for (const entry of entries) {
        ctx.assert.ok(
          Array.isArray(entry.type) && entry.type.includes('provider'),
          `Bundled plugin index entry "${entry.id}" must be an in-scope audio-source provider`
        )
      }

      const workDir = ctx.allocateDir('t2-oos-02')
      const profile = ctx.fixtures.createIsolatedProfile(workDir)
      ctx.fixtures.writeGpuiSettings(profile.profileDir)
      const gpui = await ctx.gpui.launchDesktop({ profileDir: profile.profileDir })
      await openPluginsPage(gpui)

      const market = await gpui.waitUntil(() => {
        const a = readPluginsAudit(gpui)
        return a?.hydrated === true && Array.isArray(a.market) ? a.market : null
      }, 'audit.plugins.json hydrated market catalog')

      const marketIds = market.map((m) => m.id)
      for (const oosId of OOS_PLUGIN_IDS) {
        ctx.assert.equal(
          marketIds.includes(oosId),
          false,
          `R1 OOS plugin "${oosId}" must be excluded from runtime market catalog`
        )
      }
    }
  })
}
