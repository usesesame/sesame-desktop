import { execFile, spawn } from 'node:child_process'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { chmod, copyFile, mkdir, readFile, realpath, rename, rm } from 'node:fs/promises'
import path from 'node:path'
import { promisify } from 'node:util'

import { x11Screen, windowsScreen } from './app-screen.mjs'
import { until } from './app-update-journey.mjs'
import { appProcessAlive, judgeAppStop, linuxBrowserEnvironment, readChromeHostManifest, sha256, stopApp } from './desktop-e2e-bridge.mjs'
import { debPackages, rpmPackages } from './linux-shipped-package-gate.mjs'

const run = promisify(execFile)
const profileName = 'app.usesesame.desktop'
export const helperStampMarker = 'sesame-peer-v1!!'
const sameFile = async (one, other) => typeof one === 'string' && (await readFile(one)).equals(await readFile(other))
const requireHelper = (brought) => {
  if (!brought) throw new Error('Browsers are not pointed at the helper of the updated app.')
}
const programFile = (folder, suffix = '') => ({ folder, program: path.join(folder, `sesame${suffix}`), helper: path.join(folder, `sesame-browser-host${suffix}`) })

function startedApp(installed, environment) {
  const [program, ...first] = installed.command
  const child = spawn(program, first, { env: environment, stdio: ['ignore', 'pipe', 'pipe'], detached: process.platform !== 'win32' })
  const log = []
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (chunk) => log.push(chunk))
  let failed = null
  child.on('error', (error) => { failed = error })
  return {
    log: () => Buffer.concat(log),
    async stop() {
      if (failed) return { ok: false, error: `The app did not start: ${failed.message}` }
      if (!appProcessAlive(child)) return { ok: false, error: 'The app had stopped by itself.' }
      return judgeAppStop(await stopApp(child))
    },
  }
}

function linuxPackage({ format, extracted, workRoot, home, unpack }) {
  const beside = (program) => ({ program, command: [program], terminal: [program], environment: {} })
  if (format === 'appimage') {
    const place = path.join(home, 'Applications', 'Sesame.AppImage')
    const put = async (packagePath) => {
      await mkdir(path.dirname(place), { recursive: true })
      await copyFile(packagePath, `${place}.new`)
      await chmod(`${place}.new`, 0o755)
      await rename(`${place}.new`, place)
      const program = await realpath(place)
      return { ...beside(program), environment: { APPIMAGE_EXTRACT_AND_RUN: '1' } }
    }
    return { install: put, update: put, remove: async () => {} }
  }
  if (extracted) {
    const folder = path.join(workRoot, 'installed')
    const put = async (packagePath) => {
      await rm(folder, { recursive: true, force: true })
      return beside((await unpack(packagePath, folder)).program)
    }
    return { install: put, update: put, remove: async () => {} }
  }
  if (format === 'deb') {
    const packages = debPackages('amd64')
    const put = async (packagePath) => beside((await packages.install(packagePath)).binary)
    return { install: put, update: put, version: packages.installedVersion, remove: () => run('sudo', ['-n', 'dpkg', '-r', 'sesame']) }
  }
  const database = path.join(workRoot, 'rpmdb')
  const packages = rpmPackages(database, 'x86_64')
  return {
    install: async (packagePath) => {
      await mkdir(database, { recursive: true })
      return beside((await packages.install(packagePath)).binary)
    },
    update: async (packagePath) => beside((await packages.upgradeTo(packagePath)).binary),
    version: packages.installedVersion,
    remove: () => run('sudo', ['-n', 'rpm', '--dbpath', database, '-e', '--nodeps', 'sesame']),
  }
}

export function stampedHelper(helper, program) {
  const length = Buffer.alloc(8)
  length.writeBigUInt64LE(BigInt(program.length))
  return Buffer.concat([helper, Buffer.from(helperStampMarker, 'latin1'), length, Buffer.from(sha256(program), 'hex')])
}

async function appImageHelper(manifest, installed, contents) {
  if (typeof manifest.path !== 'string') return false
  const { appImage } = JSON.parse(await readFile(path.join(path.dirname(manifest.path), 'app.json'), 'utf8'))
  const expected = stampedHelper(await readFile(contents.helper), await readFile(contents.program))
  return appImage === installed.program && expected.equals(await readFile(manifest.path))
}

export function linuxSystem({ format, extracted, workRoot, runtimeRoot }) {
  const environment = linuxBrowserEnvironment(workRoot, runtimeRoot)
  const unpack = async (packagePath, folder) => {
    await mkdir(folder, { recursive: true })
    if (format === 'deb') await run('dpkg-deb', ['-x', packagePath, folder])
    else if (format === 'rpm') await run('bash', ['-c', 'set -euo pipefail; rpm2archive -n - < "$1" | tar -x -C "$2"', 'unpack', packagePath, folder])
    else {
      await chmod(packagePath, 0o755)
      await run(packagePath, ['--appimage-extract'], { cwd: folder, maxBuffer: 64 * 1024 * 1024 })
    }
    const base = format === 'appimage' ? path.join(folder, 'squashfs-root') : folder
    return { ...programFile(path.join(base, 'usr', 'bin')), folder: base }
  }
  const desktop = (installed) => ({ ...process.env, ...environment, ...installed.environment })
  return {
    ...linuxPackage({ format, extracted, workRoot, home: environment.HOME, unpack }),
    unpack,
    vault: path.join(environment.XDG_DATA_HOME, profileName, 'vault.sesame'),
    desktop,
    screen: (installed) => x11Screen(desktop(installed)),
    launch: async (installed) => startedApp(installed, desktop(installed)),
    bringsItsHelper: async (installed, contents) => {
      const manifest = readChromeHostManifest(environment)
      requireHelper(await (format === 'appimage' ? appImageHelper(manifest, installed, contents) : sameFile(manifest.path, contents.helper)))
    },
  }
}

const windowsInstallFolder = () => path.join(process.env.ProgramFiles, 'Sesame')
const windowsProfile = () => path.join(process.env.LOCALAPPDATA, profileName)
export const updaterArguments = ['/P', '/UPDATE', '/R', '/ARGS']

export function assertCleanWindowsMachine({ throwaway }, folders = [windowsInstallFolder(), windowsProfile()]) {
  if (!throwaway) throw new Error('This test installs Sesame for the whole machine. Run it in CI, or on a throwaway machine with --throwaway-machine.')
  for (const folder of folders) if (existsSync(folder)) throw new Error(`${folder} already exists, so this machine is not clean.`)
}

export function leftoverFiles(installed, brought) {
  const known = new Set([...brought, 'uninstall.exe'].map((file) => file.toLowerCase().replaceAll('\\', '/')))
  return installed.filter((file) => !known.has(file.toLowerCase().replaceAll('\\', '/')))
}

const filesUnder = (folder) => readdirSync(folder, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile())
  .map((entry) => path.relative(folder, path.join(entry.parentPath, entry.name)))

async function registryValue(key, name) {
  const { stdout } = await run('reg', ['query', key, ...(name ? ['/v', name] : ['/ve'])], { windowsHide: true })
  return stdout.match(/\sREG_SZ\s+(.+?)\r?\n/)?.[1]
}

const processAlive = (id) => {
  try {
    return process.kill(id, 0)
  } catch {
    return false
  }
}

export function windowsSystem({ throwaway }) {
  assertCleanWindowsMachine({ throwaway })
  const folder = windowsInstallFolder()
  const installed = { ...programFile(folder, '.exe'), terminal: [path.join(folder, 'cli', 'sesame.exe')], environment: {} }
  installed.command = [installed.program]
  const brought = new Map()
  let reopened = null
  const unpack = async (packagePath, target) => {
    await run('7z', ['x', '-y', `-o${target}`, packagePath], { windowsHide: true, maxBuffer: 16 * 1024 * 1024 })
    await rm(path.join(target, '$PLUGINSDIR'), { recursive: true, force: true })
    brought.set(packagePath, filesUnder(target))
    return programFile(target, '.exe')
  }
  const start = async (packagePath, args) => {
    await run(packagePath, args, { timeout: 300_000 })
    return installed
  }
  return {
    unpack,
    install: (packagePath) => start(packagePath, ['/S']),
    async update(packagePath) {
      await start(packagePath, updaterArguments)
      const left = leftoverFiles(filesUnder(folder), brought.get(packagePath))
      if (left.length > 0) throw new Error(`The update left ${left.join(', ')} behind.`)
      reopened = false
      return installed
    },
    async version() {
      for (const root of ['HKLM\\SOFTWARE', 'HKLM\\SOFTWARE\\WOW6432Node']) {
        const version = await registryValue(`${root}\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Sesame`, 'DisplayVersion').catch(() => undefined)
        if (version) return version
      }
      return ''
    },
    vault: path.join(windowsProfile(), 'vault.sesame'),
    desktop: () => process.env,
    screen: () => windowsScreen(installed.program),
    launch: async () => {
      if (reopened === false) {
        const id = await runningProgram(installed.program)
        reopened = id !== null
        if (reopened) return openedByInstaller(id)
      }
      return startedApp(installed, process.env)
    },
    reopenedByInstaller: () => reopened,
    async bringsItsHelper(_, contents) {
      const manifest = await registryValue('HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\app.usesesame.browser')
      requireHelper(await sameFile(JSON.parse(readFileSync(manifest, 'utf8')).path, contents.helper))
    },
    async remove() {
      await run(path.join(folder, 'uninstall.exe'), ['/S', `_?=${folder}`], { timeout: 300_000 })
      for (const made of [folder, windowsProfile()]) await rm(made, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 })
    },
  }
}

async function runningProgram(program, waitMs = 30_000) {
  const query = `(Get-Process -Name sesame -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq '${program.replaceAll("'", "''")}' } | Select-Object -First 1).Id`
  return until(async () => {
    const { stdout } = await run('powershell', ['-NoProfile', '-NonInteractive', '-Command', query], { windowsHide: true })
    return Number(stdout.trim()) || null
  }, 'the installer to open the app again', waitMs).catch(() => null)
}

function openedByInstaller(id) {
  return {
    log: () => Buffer.from('The installer opened this app, so its output was not recorded.\n'),
    async stop() {
      if (!processAlive(id)) return { ok: false, error: 'The app had stopped by itself.' }
      await run('taskkill', ['/pid', String(id), '/T', '/F'], { windowsHide: true })
      const ended = await until(() => !processAlive(id), 'the app to stop', 10_000).catch(() => false)
      return ended ? { ok: true, value: { ended: true } } : { ok: false, error: 'The app did not stop.' }
    },
  }
}
