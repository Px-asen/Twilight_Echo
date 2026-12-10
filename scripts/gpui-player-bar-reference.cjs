// Drive only the disposable reference profile. Keep the observed settings, tab order
// and draft/commit boundary for the two main-player-bar editing entry points.
const { writeFileSync, readFileSync } = require('node:fs')
const { join } = require('node:path')
const { evaluate } = require('./theme-visual-regression.cjs')
module.exports = async ({ cdp, referenceWindow, referenceProfile, captureOne, until, output }) => {
  const js = (s) => evaluate(cdp, s)
  const button = async (s) => {
    const el = 'document.querySelector(' + JSON.stringify(s) + ')'
    await until(
      () =>
        js(
          `(()=>{const e=${el};if(!e||e.disabled||e.closest('[inert],[aria-hidden="true"]'))return false;e.scrollIntoView({block:'center'});const r=e.getBoundingClientRect(),hit=document.elementFromPoint(r.x+r.width/2,r.y+r.height/2);return !!hit&&e.contains(hit)})()`
        ),
      s,
      6000
    )
    await js(el + '.click()')
  }
  const save = (tag, v) => writeFileSync(join(output, tag + '.json'), JSON.stringify(v, null, 2))
  const extract = async (tag) => {
    await new Promise((r) => setTimeout(r, 360))
    const d = await js(
      `(()=>{const visible=e=>e.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})&&e.getBoundingClientRect().width>0&&e.getBoundingClientRect().height>0;return [...document.querySelectorAll('button,input,select,[data-part],[data-creator-part],[role=dialog]')].filter(visible).map(e=>({label:e.getAttribute('aria-label')||e.title||e.innerText?.trim()?.slice(0,60)||e.labels?.[0]?.innerText.trim(),id:e.id,part:e.dataset.part||e.dataset.creatorPart,cls:e.className?.toString(),bounds:e.getBoundingClientRect().toJSON(),value:e.value}))})()`
    )
    save(tag, d)
    captureOne(referenceWindow, 'electron-' + tag)
    return d
  }
  await button('.appearance-btn')
  await extract('appearance-adjust')
  const part = '[data-part="player-bar"]'
  await button(part)
  await extract('appearance-player-bar')
  await button('.appearance-parameters-button')
  await extract('appearance-bar-parameters')
  const more =
    "Array.from(document.querySelectorAll('.appearance-popover button')).find(b=>b.textContent.trim()==='更多播放栏设置')"
  await until(() => js('!!' + more), 'more player bar settings')
  await js(more + '.click()')
  await until(
    () => js("!!document.querySelector('#workspace-mini-player')"),
    'workspace mini preferences'
  )
  await extract('appearance-bar-details')
  const root = '#workspace-mini-player'
  if (await js("!!document.querySelector('#workspace-mini-player .settings-accordion-trigger')")) {
    await button(root + ' > .settings-group-trigger')
    if (
      await js(
        "document.querySelector('#workspace-mini-player .settings-accordion-trigger').getAttribute('aria-expanded')!=='true'"
      )
    )
      await button(root + ' .settings-accordion-trigger')
    await extract('appearance-mini-open')
    const saved = () => JSON.parse(readFileSync(join(referenceProfile, 'settings.json'), 'utf8'))
    const soft = () => saved().playerBar?.mode ?? 'standard'
    const skin = () => saved().miniPlayer?.activeStyleId ?? 'aurora-glass'
    const before = { bar: soft(), mini: skin() }
    await button(root + ' .customizer-theme-option:nth-child(2)')
    await until(() => skin() === 'porcelain', 'immediate companion preferences')
    const modeSelector = '#setting-player-bar-mode .segmented-control button:nth-child(2)'
    const region = '.appearance-properties-panel '
    await button(root + ' > .settings-group-trigger')
    const group = region + '#player-bar > .settings-group-trigger'
    if (
      await js(
        'document.querySelector(' +
          JSON.stringify(group) +
          ").getAttribute('aria-expanded')!=='true'"
      )
    )
      await button(group)
    await button(region + modeSelector)
    await until(
      () =>
        js(
          'document.querySelector(' +
            JSON.stringify(region + modeSelector) +
            ").classList.contains('active')"
        ),
      'appearance draft selected mini'
    )
    const during = { bar: soft(), mini: skin() }
    require('node:assert/strict').equal(during.bar, before.bar)
    await button('.appearance-properties-panel header [aria-label="关闭详细设置"]')
    await button('.appearance-save')
    await until(() => soft() === 'mini', 'apply the main bar appearance draft')
    save('appearance-bar-commit', { before, during, after: { bar: soft(), mini: skin() } })
    if (process.env.TWILIGHT_GPUI_VERIFY_BAR_MATERIAL === '1') {
      const params = '[aria-label="播放栏调节"]',
        solid = params + ' .appearance-material-choices button:nth-child(2)'
      const vis = (selector) =>
        js('!!document.querySelector(' + JSON.stringify(selector) + ')?.checkVisibility()')
      if (!(await vis(solid))) {
        await button(part)
        await button('.appearance-parameters-button')
      }
      await button(solid)
      await js(
        "(()=>{const e=document.querySelector('[aria-label=材质底色来源]');e.value='custom';e.dispatchEvent(new Event('change',{bubbles:true}))})()"
      )
      await until(() => vis(params + ' [aria-label="部件底色"]'), 'source material color')
      await js(
        "(()=>{const e=document.querySelector('[aria-label=部件底色]');e.value='#376a9d';e.dispatchEvent(new Event('input',{bubbles:true}))})()"
      )
      const material = () => saved().appearanceLayers?.scopes?.['player-bar']?.dark?.material
      require('node:assert/strict').notEqual(material()?.color, '#376a9d')
      await button('.appearance-save')
      await until(() => material()?.color === '#376a9d', 'source applied custom player-bar pigment')
      save('appearance-bar-material-reference', material())
    }
  }
}
