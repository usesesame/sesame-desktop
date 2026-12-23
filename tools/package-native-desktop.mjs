import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, constants, copyFileSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const windows = process.platform === 'win32'
if (!windows && process.platform !== 'linux') throw new Error('Native packaging requires Linux or Windows.')
const installer = process.argv.includes('--installer')
const arch = { x64: 'x86_64', arm64: 'aarch64' }[process.arch]
if (installer && (!windows || !arch)) throw new Error('The native installer requires Windows on x64 or ARM64.')
const host = process.platform + '-' + process.arch
const output = join(root, 'src-lattice', 'target', 'packages')
const target = join(root, 'src-lattice', 'target')
const name = 'Sesame-Trial-' + host
const archive = name + (windows ? '.zip' : '.tar.gz')

function run(command, args, cwd) {
  const result = spawnSync(command, args, { cwd, stdio: 'inherit', shell: false })
  if (result.error) throw result.error
  if (result.status !== 0) throw new Error(command + ' did not finish packaging.')
}

function digest(file) {
  return createHash('sha256').update(readFileSync(file)).digest('hex')
}

const build = spawnSync('cargo', ['build', '--locked', '--release', '--bins', '--manifest-path', 'src-lattice/Cargo.toml',
  '--target-dir', target, '--message-format=json-render-diagnostics'], {
  cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 16 * 1024 * 1024,
})
if (build.error) throw build.error
if (build.status !== 0) throw new Error('Cargo did not finish packaging.')
const executables = new Set()
for (const line of build.stdout.trim().split('\n')) {
  const message = JSON.parse(line)
  if (message.reason === 'compiler-artifact' && message.executable) executables.add(message.executable)
}
mkdirSync(output, { recursive: true })
const stage = mkdtempSync(join(output, '.stage-'))
const bundle = join(stage, name)
const hashes = []
function add(source, destination, executable = false) {
  const metadata = lstatSync(source)
  if (!metadata.isFile() || !metadata.size) throw new Error('Missing package input ' + relative(root, source))
  const path = join(bundle, destination)
  mkdirSync(dirname(path), { recursive: true })
  copyFileSync(source, path, constants.COPYFILE_EXCL)
  chmodSync(path, executable ? 0o755 : 0o644)
  const hash = digest(path)
  if (hash !== digest(source)) throw new Error('Package input changed during staging.')
  hashes.push(hash + '  ' + destination)
}

try {
  for (const binary of ['sesame-lattice', 'sesame-lattice-cli', 'sesame-lattice-browser-host']) {
    const file = binary + (windows ? '.exe' : '')
    const source = join(target, 'release', file)
    if (!executables.has(source)) throw new Error('Cargo did not build ' + file + ' for this host.')
    add(source, file, true)
  }
  for (const file of ['src/app.css', 'design/tokens.css', 'design/fonts/fraunces-latin-full-normal.woff2',
    'design/fonts/schibsted-grotesk-latin-wght-normal.woff2', 'design/fonts/spline-sans-mono-latin-wght-normal.woff2',
    'design/fonts/OFL-Fraunces.txt', 'design/fonts/OFL-SchibstedGrotesk.txt', 'design/fonts/OFL-SplineSansMono.txt']) {
    add(join(root, file), 'assets/' + file)
  }
  add(join(root, 'LICENSE'), 'LICENSE')
  add(join(root, 'src-lattice', 'README.md'), 'README.md')
  const launch = windows ? 'Sesame-Trial.cmd' : 'Sesame-Trial'
  const script = windows
    ? '@echo off\r\n"%~dp0sesame-lattice.exe" --trial --integrations\r\n'
    : '#!/bin/sh\nexec "$(dirname "$0")/sesame-lattice" --trial --integrations\n'
  const launcher = join(bundle, launch)
  writeFileSync(launcher, script, { mode: 0o755, flag: 'wx' })
  hashes.push(digest(launcher) + '  ' + launch)
  writeFileSync(join(bundle, 'SHA256SUMS'), hashes.sort().join('\n') + '\n', { flag: 'wx' })
  if (installer) {
    const setup = 'Sesame-Native-' + arch + '-setup.exe'
    const script = 'native-desktop.nsi'
    copyFileSync(join(root, 'tools', script), join(stage, script), constants.COPYFILE_EXCL)
    run('makensis', ['/V2', '/DBUNDLE=' + name, '/DSETUP=' + setup, script], stage)
    const destination = join(output, setup)
    copyFileSync(join(stage, setup), destination, constants.COPYFILE_EXCL)
    process.stdout.write(destination + '\n')
  }
  run('tar', [windows ? '-acf' : '-czf', archive, name], stage)
  const built = join(stage, archive)
  const file = name + '-' + digest(built).slice(0, 16) + (windows ? '.zip' : '.tar.gz')
  const destination = join(output, file)
  copyFileSync(built, destination, constants.COPYFILE_EXCL)
  process.stdout.write(destination + '\n')
} finally {
  rmSync(stage, { recursive: true, force: true })
}
