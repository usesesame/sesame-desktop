import { execFile } from 'node:child_process'
import { mkdir, mkdtemp, readdir, readFile, realpath, rm, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { promisify } from 'node:util'
import { fileURLToPath } from 'node:url'

import { appProcessAlive, architectureName, browserHostName, chromeHostManifestPath, chromeHostManifestMatches, evidenceStep, judgeAppStop, launchApp, linuxBrowserEnvironment, platformName, readChromeHostManifest, sha256, stopApp } from './desktop-e2e-bridge.mjs'
import { nativeLicences } from './bundle-native-desktop.mjs'
import { assertShippedProgram } from './desktop-program.mjs'
import { openJourney } from './extension-journey.mjs'
import { desktopApps } from './release-app.mjs'
import { repositoryRoot } from './vault-compatibility-gate.mjs'

const run = promisify(execFile)
const sha256Pattern = /^[0-9a-f]{64}$/
const elMachines = { x86_64: 0x3e, aarch64: 0xb7 }

export const SHIPPED_RUN_SCHEMA = 'sesame.linux-shipped-package-run/1'
export const RPM_RUN_SCHEMA = 'sesame.linux-rpm-shipped-package-run/1'
export const APPIMAGE_RUN_SCHEMA = 'sesame.linux-appimage-shipped-package-run/1'

export const requiredNativeSteps = ['package.licences', 'app.screen_lock']
export const requiredShippedSteps = [
  'package.metadata',
  'package.app',
  'package.desktop_entry',
  'package.browser_host',
  'package.install',
  'terminal.help',
  'terminal.not_running',
  'app.launch',
  'app.stop',
  'browser.registration',
  'browser.host_reaches_app',
  'package.uninstall',
  'browser.registration_removed',
]
export const requiredUpgradeSteps = ['upgrade.previous_digest', 'upgrade.version_order', 'upgrade.previous_launch', 'upgrade.previous_stop', 'upgrade.candidate_installed', 'upgrade.candidate_launch', 'upgrade.candidate_stop']
export const requiredRpmSteps = [
  'package.metadata',
  'package.app',
  'package.install',
  'package.desktop_entry',
  'package.browser_host',
  'terminal.help',
  'terminal.not_running',
  'app.launch',
  'app.stop',
  'browser.registration',
  'browser.host_reaches_app',
  'package.uninstall',
  'browser.registration_removed',
]
export const requiredAppImageSteps = [
  'package.metadata',
  'package.app',
  'package.install',
  'package.desktop_entry',
  'package.browser_host',
  'package.display_backend',
  'terminal.help',
  'terminal.not_running',
  'app.launch',
  'app.stop',
  'browser.registration_staged',
  'browser.host_reaches_app',
]

export const unwatchedScreenCode = 'screen_lock_unwatched'

export const evidenceFilenameByFormat = {
  deb: 'linux-shipped-package.json',
  rpm: 'linux-rpm-shipped-package.json',
  appimage: 'linux-appimage-shipped-package.json',
}

export function shippedPackageWorkRootBase(tempDirectory = tmpdir()) {
  const resolved = path.posix.resolve(tempDirectory)
  const privateMount = ['/tmp', '/home'].find((root) => resolved === root || resolved.startsWith(`${root}/`))
  return privateMount ? '/var/tmp' : tempDirectory
}

export function shippedPackageRuntimeRootBase(tempDirectory = tmpdir()) {
  const resolved = path.posix.resolve(tempDirectory)
  return resolved === '/var/tmp' || resolved.startsWith('/var/tmp/') ? '/tmp' : resolved
}

export function formatForPackage(packagePath) {
  const name = path.basename(packagePath)
  if (name.endsWith('.deb')) return 'deb'
  if (name.endsWith('.rpm')) return 'rpm'
  if (name.endsWith('.AppImage')) return 'appimage'
  throw new Error(`Unsupported Linux package: ${name}`)
}

export function terminalVerbEnvironment(environment, extraEnv = {}) {
  const quiet = { ...process.env, ...environment, ...extraEnv }
  delete quiet.DISPLAY
  delete quiet.WAYLAND_DISPLAY
  return quiet
}

export function judgeTerminalHelp(result) {
  const stdout = result?.stdout ?? ''
  return result?.code === 0 && /^\s*sesame list\s*$/m.test(stdout) && /^\s*sesame get <item> \[field\] \[--copy\]\s*$/m.test(stdout) && /^\s*sesame totp <item> \[--copy\]\s*$/m.test(stdout)
}

export function judgeTerminalNotRunning(result) {
  return result?.code === 3 && /Sesame is not running/.test(result.stderr ?? '') && (result.stdout ?? '') === ''
}

export async function runTerminalVerb(executable, args, environment) {
  try {
    const { stdout, stderr } = await run(executable, args, { env: environment, timeout: 30_000, maxBuffer: 1024 * 1024 })
    return { code: 0, stdout, stderr }
  } catch (error) {
    return { code: typeof error.code === 'number' ? error.code : null, stdout: String(error.stdout ?? ''), stderr: String(error.stderr ?? '') }
  }
}

async function checkTerminalVerbs(steps, executable, environment, extraEnv = {}) {
  const quiet = terminalVerbEnvironment(environment, extraEnv)
  const help = await runTerminalVerb(executable, ['--help'], quiet)
  const helpOk = judgeTerminalHelp(help)
  record(steps, 'terminal.help', helpOk, { code: help.code }, helpOk ? undefined : 'sesame --help did not print the usage without a display.')
  const list = await runTerminalVerb(executable, ['list'], quiet)
  const listOk = judgeTerminalNotRunning(list)
  record(steps, 'terminal.not_running', listOk, { code: list.code }, listOk ? undefined : 'sesame list did not exit with code 3 while the app was closed.')
}

export function apprunHooksForceX11(hookContents) {
  return hookContents.some((content) => /^export GDK_BACKEND=x11\b/m.test(content))
}

function parseArguments(argv) {
  const options = { installKind: 'dpkg', launchSeconds: 8 }
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index]
    if (argument === '--package') options.package = argv[++index]
    else if (argument === '--format') options.format = argv[++index]
    else if (argument === '--previous') options.previous = argv[++index]
    else if (argument === '--previous-sums') options.previousSums = argv[++index]
    else if (argument === '--out') options.out = argv[++index]
    else if (argument === '--install') options.installKind = argv[++index]
    else if (argument === '--launch-seconds') options.launchSeconds = Number(argv[++index])
    else if (argument === '--repo') options.repo = argv[++index]
    else if (argument === '--keep') options.keep = true
    else if (argument === '--switch') options.switch = true
    else if (argument === '--native') options.native = true
    else throw new Error(`Unknown argument: ${argument}`)
  }
  if (!options.package || !options.out) {
    throw new Error('Usage: node tools/linux-shipped-package-gate.mjs --package <deb|rpm|AppImage> --out <report-directory> [--format deb|rpm|appimage] [--previous <deb|rpm> --previous-sums <SHA256SUMS file> [--switch]] [--native] [--install dpkg|extracted] [--launch-seconds 8] [--repo <directory>] [--keep]')
  }
  options.format = options.format ?? formatForPackage(options.package)
  if (!Object.hasOwn(evidenceFilenameByFormat, options.format)) throw new Error(`Unknown Linux package format: ${options.format}`)
  if (!['dpkg', 'extracted'].includes(options.installKind)) throw new Error('The install kind must be dpkg or extracted.')
  if (options.format !== 'deb' && options.installKind !== 'dpkg') throw new Error('Only deb packages support the extracted install kind.')
  if (options.previous && options.format !== 'deb' && !(options.format === 'rpm' && options.switch)) throw new Error('The upgrade check only runs against deb packages, and --switch against deb or rpm.')
  if (options.previous && formatForPackage(options.previous) !== options.format) throw new Error('Both packages must have the same format.')
  if (options.previous && options.installKind !== 'dpkg') throw new Error('The upgrade check only runs against a real install.')
  if (options.previous && !options.previousSums) throw new Error('The upgrade check needs --previous-sums, the SHA256SUMS file published with the previous release.')
  if (options.previousSums && !options.previous) throw new Error('--previous-sums only applies together with --previous.')
  if (options.switch && !options.previous) throw new Error('--switch only applies together with --previous.')
  if (!Number.isFinite(options.launchSeconds) || options.launchSeconds < 3) throw new Error('The launch window must be at least 3 seconds.')
  return options
}

async function command(executable, args, options = {}) {
  const { stdout } = await run(executable, args, { maxBuffer: 16 * 1024 * 1024, ...options })
  return stdout.trim()
}

function record(steps, name, ok, value, error) {
  const step = { name, ok: Boolean(ok) }
  if (value !== undefined) step.value = value
  if (error) step.error = String(error)
  steps.push(step)
  return step
}

const appName = (options) => (options.native ? 'native' : 'tauri')

async function recordContents({ options, steps }, { program, beside, shared }) {
  try {
    record(steps, 'package.app', true, assertShippedProgram({ app: appName(options), program, beside }))
  } catch (error) {
    record(steps, 'package.app', false, undefined, error.message)
  }
  if (!options.native) return
  const folder = path.join(shared, 'licenses/sesame')
  const missing = []
  for (const licence of nativeLicences.map((file) => path.basename(file))) {
    if (!((await stat(path.join(folder, licence)).catch(() => null))?.size > 0)) missing.push(licence)
  }
  record(steps, 'package.licences', missing.length === 0, undefined, missing.length === 0 ? undefined : `The package leaves out ${missing.join(', ')}.`)
}

function recordStop(steps, name, stop) {
  const judged = judgeAppStop(stop)
  const step = record(steps, name, judged.ok, judged.value, judged.error)
  step.evidence = true
  return step
}

export function judgeScreenLock(output) {
  return output.includes(unwatchedScreenCode)
    ? { ok: false, error: 'The native app warned that it cannot follow the screen lock. Run this gate in a login session.' }
    : { ok: true }
}

function recordScreenLock({ options, steps }, output) {
  if (!options.native) return
  const judged = judgeScreenLock(output)
  record(steps, 'app.screen_lock', judged.ok, undefined, judged.error)
}

export function parseChecksums(text) {
  const entries = new Map()
  for (const line of String(text).split(/\r?\n/)) {
    const match = /^([0-9a-fA-F]{64}) [ *]([^\s/\\][^/\\]*)$/.exec(line)
    if (match) entries.set(match[2], match[1].toLowerCase())
  }
  return entries
}

export function judgePreviousDigest({ filename, bytes, checksums }) {
  const listed = parseChecksums(checksums).get(filename)
  if (!listed) return { ok: false, error: `The previous release checksums do not list ${filename}.` }
  const actual = sha256(bytes)
  return actual === listed
    ? { ok: true, value: { filename, sha256: actual } }
    : { ok: false, error: `The previous package ${filename} has digest ${actual}, but the previous release checksums list ${listed}.` }
}

export function judgeVersionOrder({ previous, candidate, older, switching = false }) {
  if (switching) {
    return previous === candidate
      ? { ok: true, value: { previous, candidate, switching } }
      : { ok: false, error: `The two apps carry different versions, ${previous} and ${candidate}, so nobody could switch back.` }
  }
  return older === true
    ? { ok: true, value: { previous, candidate } }
    : { ok: false, error: `The previous package ${previous} is not older than the candidate ${candidate}, so installing the candidate would not be an upgrade.` }
}

export function judgeUpgradedVersion({ installedVersion, expectedVersion }) {
  return installedVersion === expectedVersion
    ? { ok: true, value: { version: installedVersion } }
    : { ok: false, error: `The package manager reports ${installedVersion || 'no version'} after the upgrade, not ${expectedVersion}.` }
}

async function executableFile(file) {
  const info = await stat(file).catch(() => null)
  return info?.isFile() === true && (info.mode & 0o111) !== 0
}

async function packageMetadata(packagePath, expectedArchitecture) {
  const [name, version, architecture] = await Promise.all([
    command('dpkg-deb', ['-f', packagePath, 'Package']),
    command('dpkg-deb', ['-f', packagePath, 'Version']),
    command('dpkg-deb', ['-f', packagePath, 'Architecture']),
  ])
  if (name !== 'sesame' || architecture !== expectedArchitecture) {
    throw new Error(`The package identity is wrong: ${name} ${version} ${architecture}.`)
  }
  return { name, version, architecture }
}

async function inspectContents(staging) {
  const desktopPath = path.join(staging, 'usr/share/applications/Sesame.desktop')
  const desktopEntry = await readFile(desktopPath, 'utf8').catch(() => '')
  const iconPath = path.join(staging, 'usr/share/icons/hicolor/512x512/apps/sesame.png')
  const hostPath = path.join(staging, 'usr/bin/sesame-browser-host')
  const hostInfo = await stat(hostPath).catch(() => null)
  return {
    desktopEntry: /^Exec=.*\bsesame\b/m.test(desktopEntry) && desktopEntry.includes('Icon=sesame'),
    icon: (await stat(iconPath).catch(() => null))?.isFile() === true,
    browserHost: hostInfo?.isFile() === true && (hostInfo.mode & 0o111) !== 0,
  }
}

function browserRegistration(binary, environment) {
  const manifest = readChromeHostManifest(environment)
  const expectedHost = path.join(path.dirname(binary), 'sesame-browser-host')
  const ok = chromeHostManifestMatches(manifest, expectedHost)
  return {
    ok,
    value: { host: manifest.path ?? null, allowedOrigins: manifest.allowed_origins ?? [] },
    error: ok ? undefined : 'The installed app did not register a matching Chrome native-host manifest.',
  }
}

async function removeBrowserRegistration(environment) {
  await rm(path.join(environment.XDG_CONFIG_HOME, 'google-chrome', 'NativeMessagingHosts'), { recursive: true, force: true })
}

function registrationPaths(environment) {
  const manifest = `${browserHostName}.json`
  return [
    path.join(environment.XDG_CONFIG_HOME, 'google-chrome', 'NativeMessagingHosts', manifest),
    path.join(environment.XDG_CONFIG_HOME, 'chromium', 'NativeMessagingHosts', manifest),
    path.join(environment.XDG_CONFIG_HOME, 'net.imput.helium', 'NativeMessagingHosts', manifest),
    path.join(environment.XDG_CONFIG_HOME, 'BraveSoftware', 'Brave-Browser', 'NativeMessagingHosts', manifest),
    path.join(environment.XDG_CONFIG_HOME, 'vivaldi', 'NativeMessagingHosts', manifest),
    path.join(environment.XDG_CONFIG_HOME, 'microsoft-edge', 'NativeMessagingHosts', manifest),
    path.join(environment.HOME, '.mozilla', 'native-messaging-hosts', manifest),
  ]
}

async function registrationRemoved(environment) {
  for (const file of registrationPaths(environment)) {
    if ((await stat(file).catch(() => null)) !== null) return false
  }
  return true
}

const registrationEnvironment = (environment) => [`HOME=${environment.HOME}`, `XDG_CONFIG_HOME=${environment.XDG_CONFIG_HOME}`]

function elfMachine(bytes) {
  if (bytes.length < 20 || bytes[0] !== 0x7f || bytes.toString('latin1', 1, 4) !== 'ELF') {
    return null
  }
  return bytes[5] === 1 ? bytes.readUInt16LE(18) : bytes.readUInt16BE(18)
}

async function registrationStaged(environment, appImage) {
  const stage = path.join(environment.XDG_DATA_HOME, 'sesame', 'browser-host')
  const stagedHost = path.join(stage, 'sesame-browser-host')
  const manifest = readChromeHostManifest(environment)
  const manifestMatches = chromeHostManifestMatches(manifest, stagedHost)
  const hostStaged = await executableFile(stagedHost)
  const record = JSON.parse(await readFile(path.join(stage, 'app.json'), 'utf8').catch(() => 'null'))
  const appRecorded = record?.appImage === appImage
  return {
    ok: manifestMatches && hostStaged && appRecorded,
    value: { host: manifest.path ?? null, hostStaged, appRecorded },
    error: manifestMatches
      ? (hostStaged && appRecorded ? undefined : 'The AppImage did not stage its browser helper beside a record of the AppImage.')
      : 'The AppImage did not register a Chrome native-host manifest for its staged browser helper.',
  }
}

async function capabilitiesRequest(repo) {
  const vectors = JSON.parse(await readFile(path.join(repo, 'src-tauri', 'contracts', 'browser', 'v6', 'vectors.json'), 'utf8'))
  return vectors.requestCases.find((entry) => entry.valid && entry.message.type === 'capabilities').message
}

export async function hostReachesApp(environment, request) {
  const manifest = readChromeHostManifest(environment)
  if (!manifest.path || !chromeHostManifestMatches(manifest, manifest.path)) {
    return { ok: false, error: 'The desktop did not register the expected native host.' }
  }
  const scratch = await mkdtemp(path.join(environment.HOME, 'probe-'))
  let journey
  let timer
  try {
    journey = await openJourney({
      extensionDirectory: process.env.SESAME_EXTENSION_DIRECTORY || path.join(repositoryRoot, 'sesame-browser-extension'),
      scratch,
      hostManifest: chromeHostManifestPath(environment),
      environment: { ...process.env, ...environment },
    })
    const worker = journey.context.serviceWorkers()[0]
    const answer = await Promise.race([
      worker.evaluate(({ host, message }) => chrome.runtime.sendNativeMessage(host, message), { host: browserHostName, message: request }),
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error('The browser helper did not answer in time.')), 10_000)
      }),
    ])
    if (answer?.type !== 'capabilities' || answer.desktopAvailable !== true || answer.requestId !== request.requestId) {
      return { ok: false, error: 'The registered browser helper could not reach the running app.' }
    }
    return { ok: true, value: { host: manifest.path, desktopAvailable: true } }
  } catch (error) {
    return { ok: false, error: error.message }
  } finally {
    clearTimeout(timer)
    await journey?.close()
    await rm(scratch, { recursive: true, force: true })
  }
}

const appNotRunning = { ok: false, error: 'The app was not running when the browser helper was asked.' }

async function launchAndStop(binary, { launchSeconds, logPath, environment, extraEnv = {}, whileRunning }) {
  const log = []
  const child = launchApp({ binary, root: path.dirname(logPath), bridge: { port: 0, token: 'shipped-package-gate' }, log, env: { ...environment, ...extraEnv } })
  await new Promise((resolve) => setTimeout(resolve, launchSeconds * 1000))
  const alive = appProcessAlive(child)
  if (alive && whileRunning) await whileRunning()
  const stop = await stopApp(child)
  const output = log.join('')
  await writeFile(logPath, output)
  return { alive, stop, output }
}

async function installPackage(packagePath) {
  await command('sudo', ['-n', 'dpkg', '-i', packagePath])
  const status = await command('dpkg-query', ['-W', '-f=${Status}', 'sesame'])
  const listing = await command('dpkg-query', ['-L', 'sesame'])
  const binary = listing.split('\n').find((line) => line.endsWith('/bin/sesame'))
  const host = listing.split('\n').find((line) => line.endsWith('/bin/sesame-browser-host'))
  if (!status.includes('install ok installed') || !binary || !host) throw new Error('dpkg did not install the package and its browser host into a bin directory.')
  return { binary, host }
}

async function installedVersion() {
  return command('dpkg-query', ['-W', '-f=${Version}', 'sesame']).catch(() => '')
}

export async function verifyPreviousPackage(steps, { previousPath, sumsPath }) {
  const bytes = await readFile(previousPath)
  const checksums = await readFile(sumsPath, 'utf8')
  const digest = judgePreviousDigest({ filename: path.basename(previousPath), bytes, checksums })
  record(steps, 'upgrade.previous_digest', digest.ok, digest.value, digest.error)
  if (!digest.ok) throw new Error(digest.error)
  return bytes
}

export const debPackages = (expectedArchitecture) => ({
  metadata: (packagePath) => packageMetadata(packagePath, expectedArchitecture),
  install: installPackage,
  installedVersion,
  isOlder: (previous, candidate) => command('dpkg', ['--compare-versions', previous, 'lt', candidate]).then(() => true, () => false),
})

export function rpmPackages(rpmDatabase, expectedArchitecture) {
  const rpm = (...args) => command('rpm', ['--dbpath', rpmDatabase, ...args])
  const metadata = async (packagePath) => {
    const [name, version, release, architecture] = (await rpm('-qp', '--qf', '%{NAME}\n%{VERSION}\n%{RELEASE}\n%{ARCH}', packagePath)).split('\n')
    if (name !== 'sesame' || architecture !== expectedArchitecture) {
      throw new Error(`The package identity is wrong: ${name} ${version} ${architecture}.`)
    }
    return { name, version, release, architecture }
  }
  const installed = async (packagePath) => {
    const header = await rpm('-qp', '--qf', '%{SHA256HEADER}', packagePath)
    if (!sha256Pattern.test(header) || await rpm('-q', '--qf', '%{SHA256HEADER}\n', 'sesame') !== header) throw new Error('rpm did not leave exactly the requested package installed.')
    await rpm('-V', '--nodeps', 'sesame')
    const listing = (await rpm('-ql', 'sesame')).split('\n')
    const binary = listing.find((line) => line.endsWith('/bin/sesame'))
    const host = listing.find((line) => line.endsWith('/bin/sesame-browser-host'))
    if (!binary || !host) throw new Error('rpm did not install the package and its browser host into a bin directory.')
    return { binary, host, listing }
  }
  return {
    rpm,
    metadata,
    install: async (packagePath) => {
      await command('sudo', ['-n', 'rpm', '--dbpath', rpmDatabase, '-i', '--nodeps', '--force', packagePath])
      return installed(packagePath)
    },
    switchTo: async (packagePath) => {
      await command('sudo', ['-n', 'rpm', '--dbpath', rpmDatabase, '-U', '--nodeps', '--replacepkgs', packagePath])
      return installed(packagePath)
    },
    upgradeTo: async (packagePath) => {
      await command('sudo', ['-n', 'rpm', '--dbpath', rpmDatabase, '-U', '--nodeps', packagePath])
      return installed(packagePath)
    },
    installedVersion: () => rpm('-q', '--qf', '%{VERSION}', 'sesame').catch(() => ''),
  }
}

async function installPreviousRelease(context, metadata, packages) {
  const { options, out, environment, steps } = context
  const previousPath = path.resolve(options.previous)
  const previousBytes = await verifyPreviousPackage(steps, { previousPath, sumsPath: path.resolve(options.previousSums) })
  const previousMetadata = await packages.metadata(previousPath)
  const previousPackage = { filename: path.basename(previousPath), sha256: sha256(previousBytes), bytes: previousBytes.length, ...previousMetadata }
  const order = judgeVersionOrder({
    previous: previousMetadata.version,
    candidate: metadata.version,
    switching: options.switch === true,
    older: options.switch ? false : await packages.isOlder(previousMetadata.version, metadata.version),
  })
  record(steps, 'upgrade.version_order', order.ok, order.value, order.error)
  if (!order.ok) throw new Error(order.error)
  const { binary: previousBinary } = await packages.install(previousPath)
  const { alive, stop } = await launchAndStop(previousBinary, { launchSeconds: options.launchSeconds, logPath: path.join(out, 'linux-previous-launch.log'), environment })
  record(steps, 'upgrade.previous_launch', alive, undefined, alive ? undefined : 'The previous package exited before the launch window closed.')
  recordStop(steps, 'upgrade.previous_stop', stop)
  await removeBrowserRegistration(environment)
  return previousPackage
}

async function launchUpgradedCandidate(context, binary, metadata, packages) {
  const { options, out, environment, steps } = context
  const version = await packages.installedVersion()
  const judged = judgeUpgradedVersion({ installedVersion: version, expectedVersion: metadata.version })
  record(steps, 'upgrade.candidate_installed', judged.ok, judged.value, judged.error)
  const { alive, stop } = await launchAndStop(binary, { launchSeconds: options.launchSeconds, logPath: path.join(out, 'linux-upgrade-launch.log'), environment })
  record(steps, 'upgrade.candidate_launch', alive, undefined, alive ? undefined : 'The candidate exited before the launch window closed.')
  recordStop(steps, 'upgrade.candidate_stop', stop)
}

function buildRecord({ schema, app, format, installKind, platform, architecture, version, package: packageRecord, previousPackage, binarySha256, steps, startedAt }) {
  const failed = steps.filter((step) => !step.ok).length
  return {
    schema,
    app,
    format,
    platform,
    architecture,
    version,
    installKind,
    package: packageRecord,
    previousPackage,
    binarySha256,
    steps: steps.map(evidenceStep),
    result: failed === 0 ? 'passed' : 'failed',
    skipped: false,
    startedAt,
    finishedAt: new Date().toISOString(),
  }
}

async function runDebGate(context) {
  const { options, out, staging, environment, platform, architecture, version, expectedArchitecture, packagePath, packageBytes, packageSha256, steps, startedAt } = context
  await command('dpkg-deb', ['-x', packagePath, staging])
  const packages = debPackages(expectedArchitecture)
  const metadata = await packages.metadata(packagePath)
  if (metadata.version !== version) throw new Error(`The package version ${metadata.version} does not match package.json ${version}.`)
  record(steps, 'package.metadata', true, metadata)
  const contents = await inspectContents(staging)
  record(steps, 'package.desktop_entry', contents.desktopEntry && contents.icon, contents)
  record(steps, 'package.browser_host', contents.browserHost)
  await recordContents(context, { program: path.join(staging, 'usr/bin/sesame'), beside: [staging], shared: path.join(staging, 'usr/share') })

  let binary
  let previousPackage = null
  if (options.installKind === 'dpkg') {
    if (options.previous) previousPackage = await installPreviousRelease(context, metadata, packages)
    binary = (await packages.install(packagePath)).binary
    record(steps, 'package.install', true, { installKind: 'dpkg', binary })
    if (options.previous) await launchUpgradedCandidate(context, binary, metadata, packages)
  } else {
    binary = path.join(staging, 'usr/bin/sesame')
    record(steps, 'package.install', true, { installKind: 'extracted', binary })
  }
  const binarySha256 = sha256(await readFile(binary))
  await checkTerminalVerbs(steps, binary, environment)

  let reach = appNotRunning
  const { alive, stop, output } = await launchAndStop(binary, { launchSeconds: options.launchSeconds, logPath: path.join(out, 'linux-launch.log'), environment, whileRunning: async () => { reach = await hostReachesApp(environment, context.capabilitiesRequest) } })
  record(steps, 'app.launch', alive, undefined, alive ? undefined : 'The installed app exited before the launch window closed.')
  recordStop(steps, 'app.stop', stop)
  recordScreenLock(context, output)
  const registration = browserRegistration(binary, environment)
  record(steps, 'browser.registration', registration.ok, registration.value, registration.error)
  record(steps, 'browser.host_reaches_app', reach.ok, reach.value, reach.error)

  if (options.installKind === 'dpkg') {
    await command('sudo', ['-n', 'env', ...registrationEnvironment(environment), 'dpkg', '-r', metadata.name])
    let stillInstalled = true
    try {
      await command('dpkg-query', ['-W', metadata.name])
    } catch {
      stillInstalled = false
    }
    const desktopGone = (await stat('/usr/share/applications/Sesame.desktop').catch(() => null)) === null
    record(steps, 'package.uninstall', !stillInstalled && desktopGone && (await stat(binary).catch(() => null)) === null)
  } else {
    await command(path.join(staging, 'usr/bin/sesame-browser-host'), ['unregister'], { env: { ...process.env, ...environment } }).catch(() => null)
    await rm(staging, { recursive: true, force: true })
    record(steps, 'package.uninstall', (await stat(staging).catch(() => null)) === null)
  }
  const removed = await registrationRemoved(environment)
  record(steps, 'browser.registration_removed', removed, undefined, removed ? undefined : 'The uninstall left a native-host manifest behind.')

  return buildRecord({
    schema: SHIPPED_RUN_SCHEMA,
    app: appName(options),
    format: 'deb',
    installKind: options.installKind,
    platform,
    architecture,
    version,
    package: { filename: path.basename(packagePath), sha256: packageSha256, bytes: packageBytes.length, ...metadata },
    previousPackage,
    binarySha256,
    steps,
    startedAt,
  })
}

async function runRpmGate(context) {
  const { options, out, environment, platform, architecture, version, expectedRpmArchitecture, rpmDatabase, packagePath, packageBytes, packageSha256, steps, startedAt } = context
  const packages = rpmPackages(rpmDatabase, expectedRpmArchitecture)
  const { rpm } = packages
  const metadata = await packages.metadata(packagePath)
  const { name } = metadata
  if (metadata.version !== version) throw new Error(`The package version ${metadata.version} does not match package.json ${version}.`)
  record(steps, 'package.metadata', true, metadata)

  const previousPackage = options.previous ? await installPreviousRelease(context, metadata, packages) : null
  const { binary, host, listing } = await (previousPackage ? packages.switchTo : packages.install)(packagePath)
  record(steps, 'package.install', true, { installKind: 'rpm', binary })
  if (previousPackage) await launchUpgradedCandidate(context, binary, metadata, packages)

  const desktopPath = '/usr/share/applications/Sesame.desktop'
  const desktopEntry = await readFile(desktopPath, 'utf8').catch(() => '')
  const icon = await stat('/usr/share/icons/hicolor/512x512/apps/sesame.png').catch(() => null)
  record(steps, 'package.desktop_entry', /^Exec=.*\bsesame\b/m.test(desktopEntry) && desktopEntry.includes('Icon=sesame') && icon?.isFile() === true)
  record(steps, 'package.browser_host', await executableFile(host))
  const files = []
  for (const file of listing) if ((await stat(file).catch(() => null))?.isFile()) files.push(file)
  await recordContents(context, { program: binary, beside: files, shared: '/usr/share' })
  const binarySha256 = sha256(await readFile(binary))
  await checkTerminalVerbs(steps, binary, environment)

  let reach = appNotRunning
  const { alive, stop, output } = await launchAndStop(binary, { launchSeconds: context.options.launchSeconds, logPath: path.join(out, 'linux-rpm-launch.log'), environment, whileRunning: async () => { reach = await hostReachesApp(environment, context.capabilitiesRequest) } })
  record(steps, 'app.launch', alive, undefined, alive ? undefined : 'The installed app exited before the launch window closed.')
  recordStop(steps, 'app.stop', stop)
  recordScreenLock(context, output)
  const registration = browserRegistration(binary, environment)
  record(steps, 'browser.registration', registration.ok, registration.value, registration.error)
  record(steps, 'browser.host_reaches_app', reach.ok, reach.value, reach.error)

  await command('sudo', ['-n', 'env', ...registrationEnvironment(environment), 'rpm', '--dbpath', rpmDatabase, '-e', '--nodeps', name])
  let stillInstalled = true
  try {
    await rpm('-q', name)
  } catch {
    stillInstalled = false
  }
  const desktopGone = (await stat(desktopPath).catch(() => null)) === null
  record(steps, 'package.uninstall', !stillInstalled && desktopGone && (await stat(binary).catch(() => null)) === null)
  const removed = await registrationRemoved(environment)
  record(steps, 'browser.registration_removed', removed, undefined, removed ? undefined : 'The rpm removal left a native-host manifest behind.')

  return buildRecord({
    schema: RPM_RUN_SCHEMA,
    app: appName(options),
    format: 'rpm',
    installKind: 'rpm',
    platform,
    architecture,
    version,
    package: { filename: path.basename(packagePath), sha256: packageSha256, bytes: packageBytes.length, ...metadata },
    previousPackage,
    binarySha256,
    steps,
    startedAt,
  })
}

export const nativeBetaPrefix = 'native-beta-'

export function appImageNames({ version, architecture, native = false }) {
  const name = `Sesame_${version}_${architecture}.AppImage`
  return native ? [name, `${nativeBetaPrefix}${name}`] : [name]
}

async function runAppImageGate(context) {
  const { staging, environment, platform, architecture, version, expectedElfMachine, expectedAppImageArchitecture, packagePath, packageBytes, packageSha256, steps, startedAt } = context
  const filename = path.basename(packagePath)
  await command(packagePath, ['--appimage-extract'], { cwd: staging })
  const appDir = path.join(staging, 'squashfs-root')
  const binary = path.join(appDir, 'usr/bin/sesame')
  const host = path.join(appDir, 'usr/bin/sesame-browser-host')
  const binaryBytes = await readFile(binary).catch(() => null)
  if (!binaryBytes) throw new Error('The AppImage extraction did not produce usr/bin/sesame.')
  const expectedNames = appImageNames({ version, architecture: expectedAppImageArchitecture, native: context.options.native })
  const metadataOk = expectedNames.includes(filename) && elfMachine(binaryBytes) === expectedElfMachine
  record(steps, 'package.metadata', metadataOk, { filename, version, architecture }, metadataOk ? undefined : `The AppImage identity is not ${expectedNames.join(' or ')} on ${architecture}.`)
  const installOk = await executableFile(path.join(appDir, 'AppRun')) && await executableFile(binary)
  record(steps, 'package.install', installOk, { installKind: 'appimage-extract', binary }, installOk ? undefined : 'The AppImage extraction did not produce an executable AppRun and application binary.')

  const desktopPath = path.join(appDir, 'usr/share/applications/Sesame.desktop')
  const desktopEntry = await readFile(desktopPath, 'utf8').catch(() => '')
  const icon = await stat(path.join(appDir, 'usr/share/icons/hicolor/512x512/apps/sesame.png')).catch(() => null)
  record(steps, 'package.desktop_entry', /^Exec=.*\bsesame\b/m.test(desktopEntry) && desktopEntry.includes('Icon=sesame') && icon?.isFile() === true)
  record(steps, 'package.browser_host', await executableFile(host))
  await recordContents(context, { program: binary, beside: [appDir], shared: path.join(appDir, 'usr/share') })
  const hooksDirectory = path.join(appDir, 'apprun-hooks')
  const hookNames = await readdir(hooksDirectory).catch(() => [])
  const hookContents = await Promise.all(hookNames.map((name) => readFile(path.join(hooksDirectory, name), 'utf8').catch(() => '')))
  const displayBackendPinned = context.options.native ? hookNames.length === 0 : apprunHooksForceX11(hookContents)
  record(steps, 'package.display_backend', displayBackendPinned, { hooks: hookNames }, displayBackendPinned ? undefined : context.options.native ? 'The native AppImage carries launch hooks it does not need.' : 'The AppImage apprun-hooks no longer export GDK_BACKEND=x11; update README.md and .github/SECURITY.md or drop the documented trade.')
  const binarySha256 = sha256(binaryBytes)
  await checkTerminalVerbs(steps, packagePath, environment, { APPIMAGE_EXTRACT_AND_RUN: '1' })

  await removeBrowserRegistration(environment)
  let reach = appNotRunning
  const { alive, stop, output } = await launchAndStop(packagePath, { launchSeconds: context.options.launchSeconds, logPath: path.join(context.out, 'linux-appimage-launch.log'), environment, extraEnv: { APPIMAGE_EXTRACT_AND_RUN: '1' }, whileRunning: async () => { reach = await hostReachesApp(environment, context.capabilitiesRequest) } })
  record(steps, 'app.launch', alive, undefined, alive ? undefined : 'The AppImage exited before the launch window closed.')
  recordStop(steps, 'app.stop', stop)
  recordScreenLock(context, output)
  const staged = await registrationStaged(environment, await realpath(packagePath))
  record(steps, 'browser.registration_staged', staged.ok, staged.value, staged.error)
  record(steps, 'browser.host_reaches_app', reach.ok, reach.value, reach.error)

  return buildRecord({
    schema: APPIMAGE_RUN_SCHEMA,
    app: appName(context.options),
    format: 'appimage',
    installKind: 'appimage-extract',
    platform,
    architecture,
    version,
    package: { filename, sha256: packageSha256, bytes: packageBytes.length, version, architecture },
    previousPackage: null,
    binarySha256,
    steps,
    startedAt,
  })
}

function validateGateRecord(evidence, { app, schema, format, installKind, steps: requiredSteps, label, installError }) {
  if (evidence?.schema !== schema) throw new Error(`The ${label} record has the wrong schema.`)
  if (evidence.format !== format) throw new Error(`The ${label} record has the wrong format.`)
  if (!desktopApps.includes(app) || evidence.app !== app) throw new Error(`The ${label} record is not about the app this release ships.`)
  if (evidence.result !== 'passed' || evidence.skipped === true) throw new Error(`The ${label} run did not pass.`)
  if (installKind && evidence.installKind !== installKind) throw new Error(installError)
  if (!sha256Pattern.test(evidence.package?.sha256 ?? '') || !sha256Pattern.test(evidence.binarySha256 ?? '')) {
    throw new Error(`The ${label} record does not bind the package and binary digests.`)
  }
  const required = [...requiredSteps, ...(app === 'native' ? requiredNativeSteps : []), ...(evidence.previousPackage ? requiredUpgradeSteps : [])]
  for (const name of required) {
    const step = (evidence.steps ?? []).find((entry) => entry.name === name)
    if (!step || step.ok !== true) throw new Error(`The ${label} run did not pass ${name}.`)
  }
  return evidence
}

export function validateLinuxShippedEvidence(evidence, { app, requireInstall = true } = {}) {
  return validateGateRecord(evidence, {
    app,
    schema: SHIPPED_RUN_SCHEMA,
    format: 'deb',
    installKind: requireInstall ? 'dpkg' : null,
    steps: requiredShippedSteps,
    label: 'shipped-package',
    installError: 'The release lane only counts a real package installation, not an extracted tree.',
  })
}

export function validateLinuxRpmShippedEvidence(evidence, { app, requireInstall = true } = {}) {
  return validateGateRecord(evidence, {
    app,
    schema: RPM_RUN_SCHEMA,
    format: 'rpm',
    installKind: requireInstall ? 'rpm' : null,
    steps: requiredRpmSteps,
    label: 'rpm shipped-package',
    installError: 'The release lane only counts a real rpm installation.',
  })
}

export function validateLinuxAppImageShippedEvidence(evidence, { app, requireInstall = true } = {}) {
  return validateGateRecord(evidence, {
    app,
    schema: APPIMAGE_RUN_SCHEMA,
    format: 'appimage',
    installKind: requireInstall ? 'appimage-extract' : null,
    steps: requiredAppImageSteps,
    label: 'AppImage shipped-package',
    installError: 'The release lane only counts an extracted AppImage payload.',
  })
}

async function main() {
  const options = parseArguments(process.argv.slice(2))
  const repo = options.repo ? path.resolve(options.repo) : repositoryRoot
  const out = path.resolve(options.out)
  await mkdir(out, { recursive: true })

  const packagePath = path.resolve(options.package)
  const packageInfo = await stat(packagePath).catch(() => null)
  if (!packageInfo?.isFile()) throw new Error(`The package is missing: ${packagePath}`)
  const packageBytes = await readFile(packagePath)
  const packageSha256 = sha256(packageBytes)

  const platform = platformName()
  if (platform !== 'linux') throw new Error('The shipped-package gate only runs on Linux.')
  const architecture = architectureName()
  const version = JSON.parse(await readFile(path.join(repo, 'package.json'), 'utf8')).version
  const startedAt = new Date().toISOString()

  const workRoot = await mkdtemp(path.join(shippedPackageWorkRootBase(), 'sesame-shipped-package-'))
  const runtimeRoot = await mkdtemp(path.join(shippedPackageRuntimeRootBase(), 'sesame-shipped-runtime-'))
  const staging = path.join(workRoot, 'staging')
  const rpmDatabase = path.join(workRoot, 'rpmdb')
  const environment = linuxBrowserEnvironment(workRoot, runtimeRoot)
  await mkdir(staging, { recursive: true })
  await mkdir(rpmDatabase, { recursive: true })

  const context = {
    options,
    out,
    staging,
    rpmDatabase,
    environment,
    version,
    architecture,
    platform,
    expectedArchitecture: architecture === 'x86_64' ? 'amd64' : 'arm64',
    expectedRpmArchitecture: architecture,
    expectedElfMachine: elMachines[architecture],
    expectedAppImageArchitecture: architecture === 'x86_64' ? 'amd64' : 'aarch64',
    packagePath,
    packageBytes,
    packageSha256,
    capabilitiesRequest: await capabilitiesRequest(repo),
    startedAt,
    steps: [],
  }
  const runners = { deb: runDebGate, rpm: runRpmGate, appimage: runAppImageGate }

  try {
    const evidence = await runners[options.format](context)
    await writeFile(path.join(out, evidenceFilenameByFormat[options.format]), `${JSON.stringify(evidence, null, 2)}\n`)
    process.stdout.write(`Linux shipped ${options.format}: ${evidence.result}, ${context.steps.filter((step) => step.ok).length}/${context.steps.length} steps passed.\n`)
    return evidence.result === 'passed' ? 0 : 1
  } finally {
    await rm(runtimeRoot, { recursive: true, force: true })
    if (!options.keep) await rm(workRoot, { recursive: true, force: true })
  }
}

const invokedDirectly = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
if (invokedDirectly) {
  main().then((code) => {
    process.exitCode = code
  }).catch((error) => {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 2
  })
}
