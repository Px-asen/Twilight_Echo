// Real account-page controls, exercised against an installed offline provider in two new profiles.
'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { evaluate } = require('./theme-visual-regression.cjs')
const id = 'com.example.harbor-accounts'

exports.prepare = ({ root, referenceProfile, nativeProfile }) => {
  const manifest = {
    id,
    name: 'Harbor Accounts',
    version: '1.0.0',
    description: 'Isolated account fixture',
    author: 'Twilight QA',
    license: 'MIT',
    type: ['provider'],
    main: 'index.mjs',
    engines: { twilightEcho: '>=0.20.0' },
    apiVersion: 4,
    permissions: ['network']
  }
  const fixture = fs.readFileSync(
    path.join(root, 'crates/twilight-app/src/provider_accounts/fixture.mjs')
  )
  const state = (enabled, source) => ({
    enabled,
    source,
    installedAt: '2026-11-21T00:00:00Z',
    updatedAt: '2026-11-21T00:00:00Z',
    activeVersion: '1.0.0'
  })
  const states = { [id]: state(true, 'directory') }
  for (const d of fs.readdirSync(path.join(root, 'resources/plugins'))) {
    const m = path.join(root, 'resources/plugins', d, 'plugin.json')
    if (fs.existsSync(m))
      states[JSON.parse(fs.readFileSync(m, 'utf8')).id] = state(false, 'bundled')
  }
  for (const [base, native] of [
    [referenceProfile, false],
    [path.join(nativeProfile, 'data'), true]
  ]) {
    const dest = path.join(base, 'plugins', id, ...(native ? [] : ['1.0.0']))
    fs.mkdirSync(dest, { recursive: true })
    fs.writeFileSync(path.join(dest, 'plugin.json'), JSON.stringify(manifest))
    fs.writeFileSync(path.join(dest, 'index.mjs'), fixture)
    const config = native
      ? path.join(base, 'plugin-data', 'plugin-states.json')
      : path.join(base, 'plugin-state.json')
    fs.mkdirSync(path.dirname(config), { recursive: true })
    fs.writeFileSync(config, JSON.stringify(native ? { version: 1, plugins: states } : states))
  }
}

exports.check = async ({
  output,
  cdp,
  until,
  capture,
  captureOne,
  referenceWindow: sw,
  candidateWindow: nw,
  readCandidateState: ui,
  env
}) => {
  const ref = (expr) => evaluate(cdp, expr)
  const sleep = (ms) => new Promise((done) => setTimeout(done, ms))
  const n = () => ui()?.providerAccounts || {}
  const native = (cmd, ...args) =>
    execFileSync(capture, [cmd, String(nw.hwnd), String(nw.pid), ...args.map(String)], {
      env,
      windowsHide: true,
      timeout: 5000
    })
  const hit = async (key) => {
    const b = await until(
      () => {
        const rect = ui()?.elements?.[key]?.[0]
        return rect && rect[2] > 0 && rect[3] > 0 ? rect : null
      },
      'clickable ' + key,
      8500
    )
    const z = nw.dpi / 96
    native('--client-click', Math.round((b[0] + b[2] / 2) * z), Math.round((b[1] + b[3] / 2) * z))
  }
  const click = async (sel) =>
    until(
      () =>
        ref(
          `(()=>{const el=document.querySelector(${JSON.stringify(sel)});if(!el)return false;el.click();return true})()`
        ),
      sel,
      8500
    )
  const refCard = async (name) =>
    until(
      () =>
        ref(
          `(()=>{let b=[...document.querySelectorAll('.provider-row')].find(e=>e.textContent.includes(${JSON.stringify(name)}));if(!b)return false;b.click();return true})()`
        ),
      name,
      9000
    )
  const has = (sel) => ref('!!document.querySelector(' + JSON.stringify(sel) + ')')
  const stage = (s, sel, ms = 10500) =>
    Promise.all([
      until(() => n().page === s, 'native ' + s, ms),
      until(() => has(sel), 'reference ' + sel, ms)
    ])
  const pair = async (name) => {
    await sleep(500)
    // No QR token, authorizing URL, password or plugin exception is serialized by the audit.
    captureOne(sw, 'electron-accounts-' + name)
    captureOne(nw, 'gpui-accounts-' + name)
  }
  const pushText = async (sel, id, value) => {
    await ref(
      `(()=>{const i=document.querySelector(${JSON.stringify(sel)});i.value=${JSON.stringify(value)};i.dispatchEvent(new Event('input',{bubbles:true}))})()`
    )
    await hit('accounts-' + id)
    native('--text', value)
  }
  async function openList() {
    await click('.login-btn')
    await hit('tb-login')
    await until(
      () =>
        ui()?.page === 'login' &&
        ['notice', 'list', 'server', 'profile', 'error'].includes(n().page),
      'open native accounts',
      15000
    )
    await until(
      () =>
        ref(
          "!!document.querySelector('.login-page .provider-list,.login-page .server-login-form,.login-page .id-card,.login-disclaimer[open]')"
        ),
      'open Electron accounts',
      15000
    )
    if (await has('.login-disclaimer[open]'))
      await click('.login-disclaimer footer button:first-child')
    else if (!(await has('.provider-list'))) await click('.login-page .chip-back')
    if (n().page === 'notice') await hit('accounts-notice-cancel')
    else if (n().page !== 'list')
      await hit(n().page === 'error' ? 'accounts-error-back' : 'accounts-back')
    await stage('list', '.provider-row')
  }
  const choose = async (name, id) => {
    await refCard(name)
    await hit('accounts-provider-' + id)
  }
  await ref("document.querySelector('dialog.metadata-setup[open] button')?.click(); true")
  if (ui()?.elements?.['consent-decline']) await hit('consent-decline')
  await openList()
  assert.deepEqual(
    [...n().providers].sort(),
    ['harbor-server', 'harbor-scan', 'harbor-pass', 'harbor-config', 'harbor-device'].sort()
  )
  assert.equal(await ref("document.querySelectorAll('.provider-row').length"), 5)
  await pair('platforms')
  await choose('Harbor Server', 'harbor-server')
  await stage('server', '.server-login-form')
  await pair('server')
  await pushText(
    '.server-login-form input[type=url]',
    'server-url',
    'https://music.example.test/jellyfin'
  )
  await pushText('.server-login-form input[autocomplete=username]', 'server-user', 'listener')
  await pushText('.server-login-form input[type=password]', 'server-password', 'invalid')
  await click('.server-login-form button')
  await hit('accounts-server-submit')
  await until(() => n().hasError && !n().busy, 'rejected credentials')
  await until(() => has('.server-login-form [role=alert]'), 'reference rejected credentials')
  assert.equal(
    await ref("document.querySelector('.server-login-form input[type=password]').value"),
    ''
  )
  await pushText('.server-login-form input[type=password]', 'server-password', 'demo-only')
  await click('.server-login-form button')
  await hit('accounts-server-submit')
  await stage('success', '.success-burst')
  await pair('connected')
  const closed = async () =>
    Promise.all([
      until(() => ui()?.page !== 'login', 'signed in, prior native page'),
      until(async () => !(await has('.login-page')), 'signed in, prior Electron page')
    ])
  await closed()
  await openList()
  await choose('Harbor Server', 'harbor-server')
  await stage('profile', '.id-card')
  assert.equal(n().connected, true)
  assert.equal(await ref("document.querySelector('.id-name').innerText"), 'Harbor Listener')
  await pair('profile')
  await click('.id-stat.uid')
  await hit('accounts-copy-uid')
  await until(() => n().copied, 'copied UID')
  await click('.id-actions .btn-ghost-danger')
  await hit('accounts-logout')
  await until(() => n().confirmLogout, 'needs logout confirmation')
  await click('.id-actions .confirm')
  await hit('accounts-logout')
  await stage('server', '.server-login-form')
  await click('.login-page .chip-back')
  await hit('accounts-back')
  await stage('list', '.provider-row')
  await choose('Tide Radio', 'harbor-scan')
  await stage('notice', '.login-disclaimer[open]')
  await pair('disclaimer')
  await click('.login-disclaimer footer button:first-child')
  await hit('accounts-notice-cancel')
  await stage('list', '.provider-row')
  await choose('Tide Radio', 'harbor-scan')
  await stage('notice', '.login-disclaimer[open]')
  // Keep the reference visible to Chromium so its visibility-gated poll timer can run.
  await click('.disclaimer-accept')
  await hit('accounts-notice-accept')
  await stage('ready', '.qr-image')
  await pair('scan')
  await stage('expired', '.qr-expired-overlay', 16000)
  await pair('expired')
  await click('.qr-expired-overlay')
  await hit('accounts-qr-refresh')
  await stage('ready', '.qr-image')
  await stage('scanned', '.qr-status.scanned', 16000)
  await pair('scanned')
  await closed()
  await openList()
  await choose('Lighthouse', 'harbor-pass')
  await stage('notice', '.login-disclaimer[open]')
  await click('.disclaimer-accept')
  await hit('accounts-notice-accept')
  await stage('official', '.oauth-panel[role=status]')
  await click('.login-page .chip-back')
  await hit('accounts-back')
  await stage('list', '.provider-row')
  await sleep(2000)
  assert.equal(n().page, 'list', 'cancelled official login navigated away')
  await choose('Lighthouse', 'harbor-pass')
  await stage('notice', '.login-disclaimer[open]')
  await click('.disclaimer-accept')
  await hit('accounts-notice-accept')
  await closed()
  await openList()
  await choose('Plugin Settings', 'harbor-config')
  await until(() => ui()?.settingsSection === 'connections', 'configure opens connections', 9000)
  await until(async () => !(await has('.login-page')), 'reference opened configuration')
  fs.writeFileSync(
    path.join(output, 'account-scenarios.json'),
    JSON.stringify(
      {
        providers: 5,
        server: { rejected: true, connected: true, profile: true, logoutConfirmed: true },
        scan: ['notice', 'ready', 'expired', 'refresh', 'scanned', 'success'],
        official: ['cancel', 'retry', 'success'],
        configuration: 'connections'
      },
      null,
      2
    )
  )
}
