import { chmod, copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { askTerminal, proveUpdate, updateFixture, updateRecord } from './app-update-journey.mjs'
import { linuxSystem, windowsSystem } from './app-update-systems.mjs'
import { sha256 } from './desktop-e2e-bridge.mjs'
import { appOfProgram, assertShippedProgram } from './desktop-program.mjs'
import { formatForPackage, judgePreviousDigest, shippedPackageRuntimeRootBase, shippedPackageWorkRootBase } from './linux-shipped-package-gate.mjs'
import { chosenApp } from './release-app.mjs'
import { compareVersions } from './release-set.mjs'

const root = path.resolve(import.meta.dirname, '..')
const usage = 'Usage: node tools/test-app-update.mjs --previous <package> --previous-sums <checksums file> --package <package> --out <report-directory> [--extracted | --throwaway-machine]'

const formatOf = (file) => (file.endsWith('-setup.exe') ? 'nsis' : formatForPackage(file))

export function parseArguments(argv) {
  const options = { extracted: false, throwaway: process.env.GITHUB_ACTIONS === 'true' }
  const named = { '--previous': 'previous', '--previous-sums': 'previousSums', '--package': 'package', '--out': 'out' }
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === '--extracted') options.extracted = true
    else if (argv[index] === '--throwaway-machine') options.throwaway = true
    else if (named[argv[index]] && argv[index + 1] && !argv[index + 1].startsWith('--')) options[named[argv[index]]] = argv[++index]
    else throw new Error(usage)
  }
  for (const name of Object.values(named)) if (!options[name]) throw new Error(usage)
  options.format = formatOf(options.package)
  options.platform = options.format === 'nsis' ? 'windows' : 'linux'
  if (formatOf(options.previous) !== options.format) throw new Error('Both packages must have the same format.')
  if (options.extracted && options.format !== 'deb') throw new Error('Only a deb can be tried without installing it.')
  return options
}

export function versionOf(packagePath) {
  const version = path.basename(packagePath).match(/^Sesame[_-](\d+\.\d+\.\d+)[_-]/)?.[1]
  if (!version) throw new Error(`${path.basename(packagePath)} does not name its version.`)
  return version
}

async function describePackages(options) {
  const packages = {}
  for (const [name, given] of [['previous', options.previous], ['candidate', options.package]]) {
    const file = path.resolve(given)
    const bytes = await readFile(file)
    packages[name] = { file, filename: path.basename(file), sha256: sha256(bytes), bytes: bytes.length, version: versionOf(file) }
  }
  return packages
}

async function main() {
  const options = parseArguments(process.argv.slice(2))
  const { format, platform } = options
  const out = path.resolve(options.out)
  await mkdir(out, { recursive: true })
  const startedAt = new Date().toISOString()
  const packages = await describePackages(options)
  const steps = []
  const record = (name, value) => steps.push({ name, ok: true, ...(value ? { value } : {}) })

  const onLinux = platform === 'linux'
  const workRoot = await mkdtemp(path.join(onLinux ? shippedPackageWorkRootBase() : tmpdir(), 'sesame-app-update-'))
  const runtimeRoot = onLinux ? await mkdtemp(path.join(shippedPackageRuntimeRootBase(), 'sesame-update-')) : null
  const running = new Set()
  const fixture = await updateFixture(root)
  let system
  let installed
  let starts = 0
  const finish = async (desktop) => {
    running.delete(desktop)
    const stopped = await desktop.app.stop()
    desktop.screen.close()
    await writeFile(desktop.logPath, desktop.app.log())
    return stopped
  }

  try {
    system = onLinux ? linuxSystem({ format, extracted: options.extracted, workRoot, runtimeRoot }) : windowsSystem(options)
    const digest = judgePreviousDigest({ filename: packages.previous.filename, bytes: await readFile(packages.previous.file), checksums: await readFile(options.previousSums, 'utf8') })
    if (!digest.ok) throw new Error(digest.error)
    record('previous.published', digest.value)
    const contents = {}
    for (const name of ['previous', 'candidate']) {
      contents[name] = await system.unpack(packages[name].file, path.join(workRoot, name))
      packages[name].app = name === 'candidate' ? chosenApp(platform) : appOfProgram(await readFile(contents[name].program))
      record(`${name}.app`, assertShippedProgram({ app: packages[name].app, program: contents[name].program, beside: [contents[name].folder] }))
    }
    if (compareVersions(packages.previous.version, packages.candidate.version) >= 0) {
      throw new Error(`${packages.previous.version} is not older than ${packages.candidate.version}, so this would not be an update.`)
    }
    record('update.version_order', { previous: packages.previous.version, candidate: packages.candidate.version })

    installed = await system.install(packages.previous.file)
    await mkdir(path.dirname(system.vault), { recursive: true, mode: 0o700 })
    await copyFile(fixture.file, system.vault)
    await chmod(system.vault, 0o600)

    await proveUpdate({
      steps,
      fixture,
      vault: system.vault,
      addTitle: 'Fictional login after the update',
      open: async (name) => {
        const desktop = {
          app: await system.launch(installed),
          screen: system.screen(installed),
          logPath: path.join(out, `${format}-${++starts}-${name}.log`),
          ask: (args) => askTerminal(installed.terminal, args, system.desktop(installed)),
        }
        running.add(desktop)
        await desktop.screen.opened()
        return desktop
      },
      close: finish,
      update: async () => { installed = await system.update(packages.candidate.file) },
      installedApp: async () => {
        const expected = format === 'appimage' ? packages.candidate.sha256 : sha256(await readFile(contents.candidate.program))
        if (sha256(await readFile(installed.program)) !== expected) throw new Error('The installed program is not the one in the updated package.')
        const version = system.version ? await system.version() : packages.candidate.version
        if (version !== packages.candidate.version) throw new Error(`The system reports ${version || 'no version'} after the update.`)
        return { version }
      },
      browserHelper: async () => {
        const helper = await system.registeredHelper()
        if (!helper || sha256(await readFile(helper)) !== sha256(await readFile(contents.candidate.helper))) {
          throw new Error('Browsers are not pointed at the helper of the updated app.')
        }
      },
    })
  } catch (error) {
    if (steps.every((step) => step.ok)) steps.push({ name: 'update.run', ok: false, error: error.message })
  } finally {
    for (const desktop of [...running]) await finish(desktop).catch(() => {})
    if (installed) await system.remove().catch((error) => steps.push({ name: 'package.remove', ok: false, error: error.message }))
    for (const folder of [workRoot, runtimeRoot]) if (folder) await rm(folder, { recursive: true, force: true })
  }
  const about = ({ filename, sha256: digest, bytes, version, app }) => ({ filename, sha256: digest, bytes, version, app })
  const evidence = {
    ...updateRecord({ platform, format, previous: about(packages.previous), candidate: about(packages.candidate), steps, startedAt }),
    ...(system?.reopenedByInstaller ? { reopenedByInstaller: system.reopenedByInstaller() } : {}),
  }
  await writeFile(path.join(out, `${platform}-update-${format}.json`), `${JSON.stringify(evidence, null, 2)}\n`)
  for (const step of steps) process.stdout.write(`${step.ok ? 'ok' : 'FAILED'} ${step.name}${step.error ? `: ${step.error}` : ''}\n`)
  if (evidence.reopenedByInstaller !== undefined) process.stdout.write(`The installer opened the app again by itself: ${evidence.reopenedByInstaller ? 'yes' : 'no'}\n`)
  process.stdout.write(`Update of the ${format} from ${packages.previous.version} to ${packages.candidate.version}: ${evidence.result}\n`)
  return evidence.result === 'passed' ? 0 : 1
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().then((code) => { process.exitCode = code }, (error) => {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 2
  })
}
