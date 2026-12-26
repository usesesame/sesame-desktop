import { execFile, spawn } from 'node:child_process'
import { copyFile, chmod, mkdir, mkdtemp, readFile, realpath, rename, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

import { askTerminal, proveUpdate, updateFixture, updateRecord } from './app-update-journey.mjs'
import { appProcessAlive, judgeAppStop, linuxBrowserEnvironment, readChromeHostManifest, sha256, stopApp } from './desktop-e2e-bridge.mjs'
import { appOfProgram, assertShippedProgram } from './desktop-program.mjs'
import { debPackages, formatForPackage, judgePreviousDigest, rpmPackages, shippedPackageRuntimeRootBase, shippedPackageWorkRootBase } from './linux-shipped-package-gate.mjs'
import { chosenApp } from './release-app.mjs'
import { compareVersions } from './release-set.mjs'
import { x11Screen } from './x11-screen.mjs'

const run = promisify(execFile)
const root = path.resolve(import.meta.dirname, '..')
const usage = 'Usage: node tools/test-linux-app-update.mjs --previous <package> --previous-sums <SHA256SUMS file> --package <package> --out <report-directory> [--extracted]'

export function parseArguments(argv) {
  const options = { extracted: false }
  const named = { '--previous': 'previous', '--previous-sums': 'previousSums', '--package': 'package', '--out': 'out' }
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === '--extracted') options.extracted = true
    else if (named[argv[index]] && argv[index + 1] && !argv[index + 1].startsWith('--')) options[named[argv[index]]] = argv[++index]
    else throw new Error(usage)
  }
  for (const name of Object.values(named)) if (!options[name]) throw new Error(usage)
  options.format = formatForPackage(options.package)
  if (formatForPackage(options.previous) !== options.format) throw new Error('Both packages must have the same format.')
  if (options.extracted && options.format !== 'deb') throw new Error('Only a deb can be tried without installing it.')
  return options
}

export function versionOf(packagePath) {
  const version = path.basename(packagePath).match(/^Sesame[_-](\d+\.\d+\.\d+)[_-]/)?.[1]
  if (!version) throw new Error(`${path.basename(packagePath)} does not name its version.`)
  return version
}

async function unpack(packagePath, format, folder) {
  await mkdir(folder, { recursive: true })
  if (format === 'deb') await run('dpkg-deb', ['-x', packagePath, folder])
  else if (format === 'rpm') await run('bash', ['-c', 'set -euo pipefail; rpm2archive -n - < "$1" | tar -x -C "$2"', 'unpack', packagePath, folder])
  else await run(packagePath, ['--appimage-extract'], { cwd: folder, maxBuffer: 64 * 1024 * 1024 })
  const base = format === 'appimage' ? path.join(folder, 'squashfs-root') : folder
  return { folder: base, program: path.join(base, 'usr/bin/sesame'), helper: path.join(base, 'usr/bin/sesame-browser-host') }
}

function installers({ format, extracted, workRoot, home }) {
  const beside = (program) => ({ program, command: [program], environment: {} })
  if (format === 'appimage') {
    const place = path.join(home, 'Applications', 'Sesame.AppImage')
    const put = async (packagePath) => {
      await mkdir(path.dirname(place), { recursive: true })
      await copyFile(packagePath, `${place}.new`)
      await chmod(`${place}.new`, 0o755)
      await rename(`${place}.new`, place)
      return { program: place, command: [await realpath(place)], environment: { APPIMAGE_EXTRACT_AND_RUN: '1' } }
    }
    return { install: put, update: put, remove: async () => {} }
  }
  if (extracted) {
    const folder = path.join(workRoot, 'installed')
    const put = async (packagePath) => {
      await rm(folder, { recursive: true, force: true })
      return beside((await unpack(packagePath, format, folder)).program)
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

async function main() {
  const options = parseArguments(process.argv.slice(2))
  const { format } = options
  const out = path.resolve(options.out)
  await mkdir(out, { recursive: true })
  const startedAt = new Date().toISOString()
  const steps = []
  const record = (name, value) => steps.push({ name, ok: true, ...(value ? { value } : {}) })
  const packages = {}
  for (const [name, given] of [['previous', options.previous], ['candidate', options.package]]) {
    const file = path.resolve(given)
    const bytes = await readFile(file)
    packages[name] = { file, filename: path.basename(file), sha256: sha256(bytes), bytes: bytes.length, version: versionOf(file) }
  }

  const workRoot = await mkdtemp(path.join(shippedPackageWorkRootBase(), 'sesame-app-update-'))
  const runtimeRoot = await mkdtemp(path.join(shippedPackageRuntimeRootBase(), 'sesame-update-'))
  const environment = linuxBrowserEnvironment(workRoot, runtimeRoot)
  const installer = installers({ format, extracted: options.extracted, workRoot, home: environment.HOME })
  const fixture = await updateFixture(root)
  const vault = path.join(environment.XDG_DATA_HOME, 'app.usesesame.desktop', 'vault.sesame')
  const running = new Set()
  let installed
  let starts = 0

  try {
    const digest = judgePreviousDigest({ filename: packages.previous.filename, bytes: await readFile(packages.previous.file), checksums: await readFile(options.previousSums, 'utf8') })
    if (!digest.ok) throw new Error(digest.error)
    record('previous.published', digest.value)
    const contents = {}
    for (const name of ['previous', 'candidate']) {
      contents[name] = await unpack(packages[name].file, format, path.join(workRoot, name))
      packages[name].app = name === 'candidate' ? chosenApp('linux') : appOfProgram(await readFile(contents[name].program))
      record(`${name}.app`, assertShippedProgram({ app: packages[name].app, program: contents[name].program, beside: [contents[name].folder] }))
    }
    if (compareVersions(packages.previous.version, packages.candidate.version) >= 0) {
      throw new Error(`${packages.previous.version} is not older than ${packages.candidate.version}, so this would not be an update.`)
    }
    record('update.version_order', { previous: packages.previous.version, candidate: packages.candidate.version })

    installed = await installer.install(packages.previous.file)
    await mkdir(path.dirname(vault), { recursive: true, mode: 0o700 })
    await copyFile(fixture.file, vault)
    await chmod(vault, 0o600)

    const open = async (name) => {
      const appEnvironment = { ...process.env, ...environment, ...installed.environment }
      const [program, ...first] = installed.command
      const child = spawn(program, first, { env: appEnvironment, stdio: ['ignore', 'pipe', 'pipe'], detached: true })
      const log = []
      for (const stream of [child.stdout, child.stderr]) stream.on('data', (chunk) => log.push(chunk))
      const desktop = { child, log, logPath: path.join(out, `${format}-${++starts}-${name}.log`), screen: x11Screen(appEnvironment) }
      running.add(desktop)
      await desktop.screen.opened()
      desktop.ask = (args) => askTerminal(installed.command, args, appEnvironment)
      return desktop
    }
    const close = async (desktop) => {
      const wasRunning = appProcessAlive(desktop.child)
      const stop = await stopApp(desktop.child)
      running.delete(desktop)
      await writeFile(desktop.logPath, Buffer.concat(desktop.log))
      return wasRunning ? judgeAppStop(stop) : { ok: false, error: 'The app had stopped by itself.' }
    }
    await proveUpdate({
      steps,
      fixture,
      vault,
      addTitle: 'Fictional login after the update',
      open,
      close,
      update: async () => { installed = await installer.update(packages.candidate.file) },
      installedApp: async () => {
        const expected = format === 'appimage' ? packages.candidate.sha256 : sha256(await readFile(contents.candidate.program))
        if (sha256(await readFile(installed.program)) !== expected) throw new Error('The installed program is not the one in the updated package.')
        const version = installer.version ? await installer.version() : packages.candidate.version
        if (version !== packages.candidate.version) throw new Error(`The package manager reports ${version || 'no version'} after the update.`)
        return { version }
      },
      browserHelper: async () => {
        const { path: helper } = readChromeHostManifest(environment)
        if (!helper || sha256(await readFile(helper)) !== sha256(await readFile(contents.candidate.helper))) {
          throw new Error('Browsers are not pointed at the helper of the updated app.')
        }
      },
    })
  } catch (error) {
    if (steps.every((step) => step.ok)) steps.push({ name: 'update.run', ok: false, error: error.message })
  } finally {
    for (const desktop of running) {
      await stopApp(desktop.child)
      await writeFile(desktop.logPath, Buffer.concat(desktop.log))
    }
    if (installed) await installer.remove().catch((error) => steps.push({ name: 'package.remove', ok: false, error: error.message }))
    await rm(runtimeRoot, { recursive: true, force: true })
    await rm(workRoot, { recursive: true, force: true })
  }
  const about = ({ filename, sha256: digest, bytes, version, app }) => ({ filename, sha256: digest, bytes, version, app })
  const evidence = updateRecord({ platform: 'linux', format, previous: about(packages.previous), candidate: about(packages.candidate), steps, startedAt })
  await writeFile(path.join(out, `linux-update-${format}.json`), `${JSON.stringify(evidence, null, 2)}\n`)
  for (const step of steps) process.stdout.write(`${step.ok ? 'ok' : 'FAILED'} ${step.name}${step.error ? `: ${step.error}` : ''}\n`)
  process.stdout.write(`Update of the ${format} from ${packages.previous.version} to ${packages.candidate.version}: ${evidence.result}\n`)
  return evidence.result === 'passed' ? 0 : 1
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().then((code) => { process.exitCode = code }, (error) => {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 2
  })
}
