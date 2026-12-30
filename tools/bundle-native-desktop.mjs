import { spawnSync } from 'node:child_process'
import { chmodSync, closeSync, copyFileSync, mkdirSync, openSync, readFileSync, readSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { hostTargetTriple } from './browser-host.mjs'
import { assertShippedProgram } from './desktop-program.mjs'
import { installPinnedTool, toolPins } from './prepare-linux-bundle-tools.mjs'

const root = path.resolve(import.meta.dirname, '..')
const manifest = path.join(root, 'src-lattice', 'Cargo.toml')
export const nativeBundleTarget = path.join(root, 'src-lattice', 'target', 'bundle')
export const nativeBuildArguments = ['--no-default-features', '--features', 'gpu', '--bins']
export const nativePrograms = { app: 'sesame-lattice', host: 'sesame-lattice-browser-host', cli: 'sesame-lattice-cli' }
export const nativeLicences = [
  path.join('src-lattice', 'ui', 'design', 'fonts', 'OFL-Fraunces.txt'),
  path.join('src-lattice', 'ui', 'design', 'fonts', 'OFL-SchibstedGrotesk.txt'),
  path.join('src-lattice', 'ui', 'design', 'fonts', 'OFL-SplineSansMono.txt'),
  'LICENSE',
]
export const nativeIcons = {
  '32x32': '32x32.png',
  '64x64': '64x64.png',
  '128x128': '128x128.png',
  '256x256@2': '128x128@2x.png',
  '512x512': 'icon.png',
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit', shell: false, ...options })
  if (result.error) throw result.error
  if (result.status !== 0) throw new Error(`${command} did not finish.`)
}

const forward = (file) => file.split(path.sep).join('/')

export function nativeWindowsConfig(stage) {
  const { version } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'))
  const source = (file) => forward(path.join(root, 'src-tauri', file))
  return {
    productName: 'Sesame',
    version,
    identifier: 'app.usesesame.desktop',
    build: {},
    app: { windows: [], security: { csp: "default-src 'none'" } },
    bundle: {
      active: true,
      targets: ['nsis'],
      category: 'Utility',
      shortDescription: 'A calm, local-first password and recovery vault',
      externalBin: [forward(path.join(stage, 'sesame-browser-host'))],
      resources: {
        [forward(path.join(stage, 'sesame-cli.exe'))]: 'cli/sesame.exe',
        ...Object.fromEntries(nativeLicences.map((file) => [forward(path.join(root, file)), `licenses/${path.basename(file)}`])),
      },
      icon: ['icon.ico', '32x32.png', '64x64.png', '128x128.png', '128x128@2x.png', 'icon.png'].map((file) => source(`icons/${file}`)),
      windows: {
        allowDowngrades: false,
        webviewInstallMode: { type: 'skip' },
        nsis: {
          installMode: 'perMachine',
          template: source('nsis/installer.nsi'),
          installerHooks: forward(path.join(root, 'src-lattice', 'packaging', 'windows', 'hooks.nsh')),
        },
      },
    },
  }
}

export function stageWindowsProject(project, stage) {
  const config = nativeWindowsConfig(stage)
  mkdirSync(path.join(project, 'src'), { recursive: true })
  writeFileSync(path.join(project, 'src', 'main.rs'), 'fn main() {}\n')
  writeFileSync(path.join(project, 'Cargo.toml'), `[workspace]\n\n[package]\nname = "sesame"\nversion = "${config.version}"\nedition = "2024"\npublish = false\n`)
  writeFileSync(path.join(project, 'tauri.conf.json'), JSON.stringify(config, null, 2))
}

export function missingServiceSettings(environment) {
  return ['SESAME_API_BASE_URL', 'VITE_SESAME_SITE_ORIGIN'].filter((name) => !environment[name]?.trim())
}

export function buildNativePrograms(target, buildArguments, environment = process.env) {
  const settings = { ...environment, CARGO_TARGET_DIR: target }
  if (process.platform === 'win32') {
    settings.RUSTFLAGS = [environment.RUSTFLAGS?.trim(), '-C target-feature=+crt-static'].filter(Boolean).join(' ')
  }
  run('cargo', ['build', '--locked', '--release', '--manifest-path', manifest, ...buildArguments], { env: settings })
  const suffix = process.platform === 'win32' ? '.exe' : ''
  return Object.fromEntries(Object.entries(nativePrograms).map(([role, name]) => [role, path.join(target, 'release', `${name}${suffix}`)]))
}

export function buildShippedPrograms(target, environment = process.env) {
  const missing = missingServiceSettings(environment)
  if (missing.length > 0) throw new Error(`Set ${missing.join(' and ')} before packaging. Without them the app cannot link an account or send a report.`)
  const programs = buildNativePrograms(target, nativeBuildArguments, environment)
  assertShippedProgram({ program: programs.app, beside: [programs.host, programs.cli] })
  return programs
}

function bundleWindows(target, programs) {
  const release = path.join(target, 'release')
  const stage = path.join(target, 'stage')
  const project = path.join(stage, 'project')
  rmSync(stage, { recursive: true, force: true })
  stageWindowsProject(project, stage)
  copyFileSync(programs.app, path.join(release, 'sesame.exe'))
  copyFileSync(programs.host, path.join(stage, `sesame-browser-host-${hostTargetTriple()}.exe`))
  copyFileSync(programs.cli, path.join(stage, 'sesame-cli.exe'))
  run(process.execPath, [path.join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js'), 'bundle', '--bundles', 'nsis'], {
    cwd: project,
    env: { ...process.env, CARGO_TARGET_DIR: target },
  })
}

function readStart(file, length) {
  const bytes = Buffer.alloc(length)
  const handle = openSync(file, 'r')
  try {
    if (readSync(handle, bytes, 0, length, 0) !== length) throw new Error('The pinned packaging tool is too short.')
  } finally {
    closeSync(handle)
  }
  return bytes
}

async function appImageTools(target, architecture) {
  const tools = path.join(target, 'tools')
  const pin = toolPins(architecture).find((tool) => tool.name === 'linuxdeploy-plugin-appimage.AppImage')
  const plugin = (await installPinnedTool(pin, tools)).path
  const offset = spawnSync(plugin, ['--appimage-offset'], { encoding: 'utf8' })
  const length = Number(offset.stdout?.trim())
  if (offset.status !== 0 || !Number.isSafeInteger(length) || length < 4096 || length > 16 * 1024 * 1024) {
    throw new Error('The pinned packaging tool did not report its runtime.')
  }
  const runtime = path.join(tools, 'runtime')
  writeFileSync(runtime, readStart(plugin, length))
  const extracted = path.join(tools, 'squashfs-root')
  rmSync(extracted, { recursive: true, force: true })
  run(plugin, ['--appimage-extract'], { cwd: tools, stdio: ['ignore', 'ignore', 'inherit'] })
  return { runtime, directory: path.join(extracted, 'appimagetool-prefix', 'usr', 'bin') }
}

export function stageLinuxPackage(stage, programs) {
  rmSync(stage, { recursive: true, force: true })
  for (const folder of ['icons', 'licenses']) mkdirSync(path.join(stage, folder), { recursive: true })
  for (const [program, name] of [[programs.app, 'sesame'], [programs.host, 'sesame-browser-host']]) {
    copyFileSync(program, path.join(stage, name))
    chmodSync(path.join(stage, name), 0o755)
  }
  for (const [size, file] of Object.entries(nativeIcons)) {
    copyFileSync(path.join(root, 'src-tauri', 'icons', file), path.join(stage, 'icons', `${size}.png`))
  }
  for (const file of nativeLicences) copyFileSync(path.join(root, file), path.join(stage, 'licenses', path.basename(file)))
}

export function packLinux(stage, output, environment = process.env) {
  rmSync(output, { recursive: true, force: true })
  const { version } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'))
  run('bash', [path.join(root, 'src-lattice', 'ui', 'packaging', 'linux', 'build-packages.sh'), version, stage, output], { env: environment })
}

async function bundleLinux(target, programs) {
  const architecture = { x64: 'x86_64', arm64: 'aarch64' }[process.arch]
  const stage = path.join(target, 'stage')
  const output = path.join(target, 'release', 'bundle')
  stageLinuxPackage(stage, programs)
  const tools = await appImageTools(target, architecture)
  packLinux(stage, output, {
    ...process.env,
    PATH: `${tools.directory}${path.delimiter}${process.env.PATH}`,
    APPIMAGE_RUNTIME_FILE: tools.runtime,
    SESAME_REQUIRE_ALL_PACKAGES: '1',
  })
  for (const kind of ['deb', 'rpm', 'appimage']) {
    for (const file of readdirSync(path.join(output, kind))) process.stdout.write(`${path.join(output, kind, file)}\n`)
  }
}

async function main() {
  if (process.platform !== 'win32' && process.platform !== 'linux') throw new Error('Native packaging requires Linux or Windows.')
  const programs = buildShippedPrograms(nativeBundleTarget)
  if (process.platform === 'win32') bundleWindows(nativeBundleTarget, programs)
  else await bundleLinux(nativeBundleTarget, programs)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 1
  })
}
