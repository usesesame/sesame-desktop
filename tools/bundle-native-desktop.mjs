import { spawnSync } from 'node:child_process'
import { chmodSync, closeSync, copyFileSync, mkdirSync, openSync, readFileSync, readSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { hostTargetTriple } from './browser-host.mjs'
import { installPinnedTool, toolPins } from './prepare-linux-bundle-tools.mjs'

const root = path.resolve(import.meta.dirname, '..')
const manifest = path.join(root, 'src-lattice', 'Cargo.toml')
export const nativeBundleTarget = path.join(root, 'src-lattice', 'target', 'bundle')
export const nativeBuildArguments = ['--no-default-features', '--features', 'gpu', '--bins']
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
  const tauri = JSON.parse(readFileSync(path.join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'))
  const { nsis, allowDowngrades } = tauri.bundle.windows
  const source = (file) => forward(path.join(root, 'src-tauri', file))
  return {
    productName: tauri.productName,
    version: tauri.version,
    identifier: tauri.identifier,
    build: {},
    app: { windows: [], security: { csp: "default-src 'none'" } },
    bundle: {
      active: true,
      targets: ['nsis'],
      category: tauri.bundle.category,
      shortDescription: tauri.bundle.shortDescription,
      externalBin: [forward(path.join(stage, 'sesame-browser-host'))],
      resources: { [forward(path.join(stage, 'sesame-cli.exe'))]: 'cli/sesame.exe' },
      icon: tauri.bundle.icon.map(source),
      windows: {
        allowDowngrades,
        webviewInstallMode: { type: 'skip' },
        nsis: {
          installMode: nsis.installMode,
          template: source(nsis.template),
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

function build(target) {
  const missing = missingServiceSettings(process.env)
  if (missing.length > 0) throw new Error(`Set ${missing.join(' and ')} before packaging. Without them the app cannot link an account or send a report.`)
  const environment = { ...process.env, CARGO_TARGET_DIR: target }
  if (process.platform === 'win32') {
    environment.RUSTFLAGS = [process.env.RUSTFLAGS?.trim(), '-C target-feature=+crt-static'].filter(Boolean).join(' ')
  }
  run('cargo', ['build', '--locked', '--release', '--manifest-path', manifest, ...nativeBuildArguments], { env: environment })
}

function bundleWindows(target) {
  const release = path.join(target, 'release')
  const stage = path.join(target, 'stage')
  const project = path.join(stage, 'project')
  rmSync(stage, { recursive: true, force: true })
  stageWindowsProject(project, stage)
  copyFileSync(path.join(release, 'sesame-lattice.exe'), path.join(release, 'sesame.exe'))
  copyFileSync(path.join(release, 'sesame-lattice-browser-host.exe'), path.join(stage, `sesame-browser-host-${hostTargetTriple()}.exe`))
  copyFileSync(path.join(release, 'sesame-lattice-cli.exe'), path.join(stage, 'sesame-cli.exe'))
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

async function bundleLinux(target) {
  const architecture = { x64: 'x86_64', arm64: 'aarch64' }[process.arch]
  const release = path.join(target, 'release')
  const stage = path.join(target, 'stage')
  const output = path.join(release, 'bundle')
  for (const directory of [stage, output]) rmSync(directory, { recursive: true, force: true })
  mkdirSync(path.join(stage, 'icons'), { recursive: true })
  for (const [binary, name] of [['sesame-lattice', 'sesame'], ['sesame-lattice-browser-host', 'sesame-browser-host']]) {
    copyFileSync(path.join(release, binary), path.join(stage, name))
    chmodSync(path.join(stage, name), 0o755)
  }
  for (const [size, file] of Object.entries(nativeIcons)) {
    copyFileSync(path.join(root, 'src-tauri', 'icons', file), path.join(stage, 'icons', `${size}.png`))
  }
  const tools = await appImageTools(target, architecture)
  const { version } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'))
  run('bash', [path.join(root, 'src-lattice', 'ui', 'packaging', 'linux', 'build-packages.sh'), version, stage, output], {
    env: {
      ...process.env,
      PATH: `${tools.directory}${path.delimiter}${process.env.PATH}`,
      APPIMAGE_RUNTIME_FILE: tools.runtime,
      SESAME_REQUIRE_ALL_PACKAGES: '1',
    },
  })
  for (const kind of ['deb', 'rpm', 'appimage']) {
    for (const file of readdirSync(path.join(output, kind))) process.stdout.write(`${path.join(output, kind, file)}\n`)
  }
}

async function main() {
  if (process.platform !== 'win32' && process.platform !== 'linux') throw new Error('Native packaging requires Linux or Windows.')
  build(nativeBundleTarget)
  if (process.platform === 'win32') bundleWindows(nativeBundleTarget)
  else await bundleLinux(nativeBundleTarget)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 1
  })
}
