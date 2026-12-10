'use strict'
// Reproduce the optional offline catalog from the publisher's release directory.
// These are the indexed archives, not a re-pack of loose JavaScript.
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { execFileSync } = require('node:child_process')
function build(repository, output) {
  const index = require('../resources/plugin-index/plugins.json').plugins.filter((p) =>
    p.type.includes('provider')
  )
  const tar = path.join(process.env.SystemRoot, 'System32/tar.exe')
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'TwilightEcho-sources-'))
  try {
    const list = []
    for (const p of index) {
      const filename = p.id + '-' + p.version + '.tep'
      const bytes = fs.readFileSync(path.join(repository, 'packages', filename))
      // .tep integrity is part of the original catalog installation contract.
      if (createHash('sha256').update(bytes).digest('hex') !== p.checksumSha256)
        throw new Error(filename + ': archive does not match the published catalog entry')
      fs.writeFileSync(path.join(work, filename), bytes)
      list.push({
        file: filename,
        name: p.name,
        version: p.version,
        author: p.author,
        license: p.license,
        sha256: p.checksumSha256,
        source: p.sourceUrl
      })
    }
    fs.copyFileSync(path.join(repository, 'LICENSE'), path.join(work, 'LICENSE'))
    fs.writeFileSync(path.join(work, 'catalog.json'), JSON.stringify(list, null, 2) + '\n')
    fs.writeFileSync(
      path.join(work, 'INSTALL-zh-CN.txt'),
      [
        'Twilight Echo · 音源插件离线包',
        '',
        '内置网易云随播放器提供，不在此包内。其余七个音源按需安装，不必全部启用。',
        '1. 解压本 ZIP，保留 .tep 文件原样。',
        '2. 在 GPUI 版打开「扩展中心」，选择「从本地安装包 (.tep)」，只选要使用的音源。',
        '3. 本地 .tep 的预览标记为未签名。核对来源、版本和权限，再选择「信任并安装」并启用。需要账号的音源在播放器账号页登录；自建服务器使用自己的地址。',
        '4. 到「搜索」选择该音源并搜索曲目。付费或受限内容仍由音源账号的权益决定。',
        '',
        ...list.map((p) => p.name + ' ' + p.version + ' · ' + p.author),
        '',
        '所有 .tep 都是发布者原包；来源、版权声明与校验值见 catalog.json、LICENSE 和原包。'
      ].join('\r\n')
    )
    fs.mkdirSync(path.dirname(output), { recursive: true })
    const stage = path.join(work, 'sources.zip')
    const files = [...list.map((p) => p.file), 'LICENSE', 'catalog.json', 'INSTALL-zh-CN.txt']
    execFileSync(tar, ['-a', '-cf', stage, '-C', work, ...files], { windowsHide: true })
    const found = execFileSync(tar, ['-tf', stage], { encoding: 'utf8', windowsHide: true })
      .trim()
      .split(/\r?\n/)
    if (files.some((f) => !found.includes(f)) || found.length !== files.length)
      throw new Error('Incomplete offline catalog')
    fs.copyFileSync(stage, output, fs.constants.COPYFILE_EXCL)
    return list.length
  } finally {
    if (
      path.dirname(path.resolve(work)) === path.resolve(os.tmpdir()) &&
      path.basename(work).startsWith('TwilightEcho-sources-')
    )
      fs.rmSync(work, { recursive: true, force: true })
  }
}
if (require.main === module) {
  const [dir, output] = process.argv.slice(2)
  if (!dir || !output)
    throw new Error(
      'usage: node scripts/package-gpui-source-catalog.cjs <publisher checkout> <new zip>'
    )
  process.stdout.write(
    'Verified and packed ' +
      build(path.resolve(dir), path.resolve(output)) +
      ' official providers\n'
  )
}
