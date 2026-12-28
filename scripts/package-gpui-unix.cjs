'use strict'

// Stage a native development preview. The OS supplies FFmpeg, libebur128 and the desktop stack.
const fs = require('node:fs')
const path = require('node:path')
const { execFileSync } = require('node:child_process')
const { stage } = require('./stage-automix-native-assets.cjs')
const root = path.resolve(__dirname, '..')
const mac = process.platform === 'darwin'
const names = ['twilight-echo-gpui', 'twilight-audio-host', 'twilight-plugin-host', 'twilight-server']
  .concat(mac ? [] : ['twilight-webview'])
const ext = mac ? 'dylib' : 'so'
const libraries = [`libtwilight-audio-engine.${ext}`, `libtwilight-soxr.${ext}`]

function copy(src, dst, executable = false) {
  const stat = fs.statSync(src)
  if (!stat.isFile() || !stat.size) throw new Error(`Missing or empty file: ${src}`)
  if (executable) fs.accessSync(src, fs.constants.X_OK)
  fs.mkdirSync(path.dirname(dst), { recursive: true })
  fs.copyFileSync(src, dst, fs.constants.COPYFILE_EXCL)
  fs.chmodSync(dst, executable ? 0o755 : 0o644)
}

function relocate(dir) {
  for (const name of [...libraries].reverse().concat(names)) {
    const file = path.join(dir, name)
    if (!mac) {
      // Release builds keep line tables; they would triple the size of the package.
      execFileSync('strip', ['--strip-debug', file])
      execFileSync('patchelf', ['--set-rpath', '$ORIGIN', file])
      continue
    }
    const deps = execFileSync('otool', ['-L', file], { encoding: 'utf8' }).split('\n').slice(1)
    const args = libraries.includes(name) ? ['-id', `@rpath/${name}`] : []
    for (const dep of deps) {
      const source = dep.trim().split(' (compatibility version')[0]
      const leaf = path.basename(source)
      if (leaf !== name && libraries.includes(leaf))
        args.push('-change', source, `@loader_path/${leaf}`)
    }
    if (args.length) {
      execFileSync('install_name_tool', [...args, file])
      execFileSync('codesign', ['--force', '--sign', '-', file])
    }
  }
}

function pack() {
  if (!(mac || process.platform === 'linux') || process.argv.length !== 3)
    throw new Error('Usage on Linux or macOS: node scripts/package-gpui-unix.cjs NEW_DIRECTORY')
  const dest = path.resolve(process.argv[2])
  const native = process.env.TAE_BUILD_DIR || path.join(root, 'audio-engine/build/desktop')
  const profile = path.join(process.env.CARGO_TARGET_DIR || path.join(root, 'target'), process.env.TE_PROFILE || 'debug')
  const models = process.env.TE_AUTOMIX_MODELS || path.join(root, 'resources/audio-engine/automix-native')
  const decoder = process.env.TWILIGHT_7ZA_EXE || process.env.PATH.split(path.delimiter)
    .filter(p => path.isAbsolute(p)).map(p => path.join(p, '7zz')).find(p => fs.existsSync(p))
  if (!decoder) throw new Error('Install the native standalone 7zz decoder first.')
  // Homebrew and Debian put a shell wrapper on PATH that only works on the build machine.
  if (fs.readFileSync(decoder).subarray(0, 2).toString() === '#!')
    throw new Error(`${decoder} is a wrapper script. Point TWILIGHT_7ZA_EXE at the 7-Zip program itself.`)
  const license = process.env.TE_7ZIP_LICENSE || (mac ? path.join(path.dirname(fs.realpathSync(decoder)), '../License.txt') : '/usr/share/doc/7zip/copyright')
  fs.mkdirSync(dest)
  stage(models, path.join(dest, 'automix-native'))
  for (const name of names) copy(path.join(profile, name), path.join(dest, name), true)
  for (const name of libraries) copy(path.join(native, name), path.join(dest, name), true)
  relocate(dest)
  for (const name of [
    'remote/index.html', 'remote/remote.css', 'remote/remote.js',
    'plugin-index/plugins.json', 'plugin-index/trusted-publishers.json',
    'plugins/ncm-provider/plugin.json', 'plugins/ncm-provider/index.mjs',
    'automix-stems/worker.py', 'automix-stems/probe.py', 'automix-stems/arrangement.py'
  ]) copy(path.join(root, 'resources', name), path.join(dest, 'resources', name))
  const stems = path.join(dest, 'resources/automix-stems')
  copy(decoder, path.join(stems, '7zz'), true)
  copy(license, path.join(stems, '7zip-LICENSE.txt'))
  for (const name of ['LICENSE', 'THIRD-PARTY-NOTICES.txt']) copy(path.join(root, name), path.join(dest, name))
  for (const name of ['OFL-Inter.txt', 'OFL-Lora.txt', 'OFL-JetBrainsMono.txt', 'OFL-PlusJakartaSans.txt',
    'OFL-SpaceGrotesk.txt', 'misans/LICENSE', 'PrimeIcons-LICENSE', 'Phosphor-LICENSE'])
    copy(path.join(root, 'resources/font', name), path.join(dest, 'resources/font/licenses', name))
  for (const name of ['README.twilight.md', 'upstream/COPYING.LGPL'])
    copy(path.join(root, 'audio-engine/third_party/soxr', name), path.join(dest, 'resources/licenses/soxr', name))
  copy(path.join(root, 'patches/gpui-0.3.0/gpui/LICENSE-APACHE'), path.join(dest, 'resources/licenses/GPUI-Apache-2.0.txt'))
  copy(path.join(root, 'docs/GPUI_UNIX.md'), path.join(dest, 'gpui-preview.txt'))
  console.log(path.join(dest, names[0]))
}
pack()
