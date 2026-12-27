import { spawn, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import process from 'node:process'

import { UNSTAGED_TAURI_CONFIG, executableSuffix } from './browser-host.mjs'
import { judgeAppStop, launchApp, openBridge, recordStep, stopApp } from './desktop-e2e-bridge.mjs'
import {
  fictionalLogin,
  checkUpgrade,
  judgeApprovedFill,
  judgeCancelledFill,
  judgeLockedFill,
  judgeRefusedFill,
  judgeReconnect,
  judgeSingleApprovalFill,
  openJourney,
  promptCount,
  startFixtureServer,
  stationOriginPolicy,
} from './extension-journey.mjs'
import { brokerSocketFits, createApprover, createCallQueue, isLoopbackOrigin, judgeStation, nativeDialogTitles, requiredStationSteps, stationTargetDirectory, stationTauriConfig } from './extension-station.mjs'
import { nativeStationPrograms, nativeStationSteps, openNativeDriver } from './native-extension-app.mjs'

const root = resolve('.')
const manifest = join(root, 'src-tauri', 'Cargo.toml')
const suffix = executableSuffix()
const targetDirectory = stationTargetDirectory(root, process.env)
const masterPassword = 'fictional extension station vault'

function parseArguments(argv) {
  const options = {
    extensionDirectory: resolve(root, '..', 'sesame-browser-extension'),
    testNamePattern: 'registered native host',
  }
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index]
    if (argument === '--extension-directory') options.extensionDirectory = resolve(argv[++index] ?? '')
    else if (argument === '--test-name-pattern') options.testNamePattern = argv[++index]
    else if (argument === '--evidence-directory') options.evidenceDirectory = resolve(argv[++index] ?? '')
    else if (argument === '--upgrade-from' || argument === '--upgrade-to') {
      const path = argv[++index]
      if (!path || path.startsWith('--')) throw new Error(`Missing unpacked directory for ${argument}`)
      options[argument === '--upgrade-from' ? 'from' : 'to'] = resolve(path)
    } else if (argument === '--native') options.native = true
    else if (argument === '--app-directory') options.appDirectory = resolve(argv[++index] ?? '')
    else if (argument === '--keep') options.keep = true
    else throw new Error(`Unknown argument: ${argument}`)
  }
  if (Boolean(options.from) !== Boolean(options.to)) throw new Error('Supply both unpacked versions for the upgrade check.')
  if (options.appDirectory && !options.native) throw new Error('--app-directory names a native test build, so it needs --native.')
  return options
}

function run(command, args, environment) {
  const result = spawnSync(command, args, {
    cwd: root,
    stdio: 'inherit',
    env: environment,
    shell: process.platform === 'win32',
  })
  if (result.status !== 0) throw new Error(`${command} ${args.join(' ')} failed`)
}

function buildTauriPrograms(testRoot, browser) {
  const app = join(targetDirectory, 'debug', `sesame${suffix}`)
  const host = join(targetDirectory, 'debug', `sesame-browser-host${suffix}`)
  const frontendDist = join(testRoot, 'dist')
  const wdioConfig = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.wdio.conf.json'), 'utf8'))
  const config = stationTauriConfig({ wdioConfig, unstagedConfig: UNSTAGED_TAURI_CONFIG, frontendDist })
  const environment = { ...process.env, SESAME_BROWSER_TEST_EXECUTABLE: browser, TAURI_CONFIG: JSON.stringify(config), VITE_SESAME_WDIO: 'true' }
  console.log('Building the test-featured desktop, its web interface and the browser host as directory siblings...')
  run('npm', ['run', 'desktop:build:wdio', '--', '--outDir', frontendDist, '--emptyOutDir'], environment)
  run('cargo', [
    'build', '--locked', '--manifest-path', manifest,
    '--features', 'wdio,browser-helper-dev,tauri/custom-protocol',
    '--bin', 'sesame', '--bin', 'sesame-browser-host',
  ], environment)
  if (!existsSync(app)) throw new Error(`Desktop binary not found at ${app}`)
  if (!existsSync(host)) throw new Error(`Browser host binary not found at ${host}`)
  return { app, host }
}

function readHostContract(extensionDirectory) {
  const contractPath = join(extensionDirectory, 'contracts', 'native-host.json')
  const contract = JSON.parse(readFileSync(contractPath, 'utf8'))
  if (contract.host_name !== 'app.usesesame.browser' || typeof contract.official_extension_id !== 'string') {
    throw new Error(`The extension native-host contract is incomplete: ${contractPath}`)
  }
  return contract
}

function scratchEnvironment(testRoot) {
  const directories = {
    HOME: join(testRoot, 'home'),
    XDG_CONFIG_HOME: join(testRoot, 'config'),
    XDG_DATA_HOME: join(testRoot, 'data'),
    XDG_CACHE_HOME: join(testRoot, 'cache'),
    XDG_RUNTIME_DIR: join(testRoot, 'runtime'),
  }
  for (const directory of Object.values(directories)) mkdirSync(directory, { recursive: true, mode: 0o700 })
  return { ...process.env, ...directories }
}

function writeHostManifest(testRoot, contract, host) {
  const directory = join(testRoot, 'native-host')
  mkdirSync(directory, { recursive: true })
  const path = join(directory, 'app.usesesame.browser.json')
  writeFileSync(path, `${JSON.stringify({
    name: contract.host_name,
    description: 'Sesame Browser Helper native host',
    path: realpathSync(host),
    type: 'stdio',
    allowed_origins: [`chrome-extension://${contract.official_extension_id}/`],
  }, null, 2)}\n`)
  return path
}

function appRegisteredOrigins(environment, contract, host) {
  const path = join(environment.XDG_CONFIG_HOME, 'google-chrome', 'NativeMessagingHosts', `${contract.host_name}.json`)
  try {
    const registered = JSON.parse(readFileSync(path, 'utf8'))
    const sameHost = realpathSync(registered.path) === realpathSync(host)
    const sameOrigins = JSON.stringify(registered.allowed_origins) === JSON.stringify(contract.allowed_origins)
    return sameHost && sameOrigins
      ? { ok: true, value: registered.allowed_origins }
      : { ok: false, error: 'The desktop registered a native host that differs from the extension contract.' }
  } catch (error) {
    return { ok: false, error: `The desktop wrote no readable native-host registration: ${error.message}` }
  }
}

function failedTests(report) {
  if (!report) return 'no report was written.'
  const failed = report.testResults.flatMap((file) => file.assertionResults).filter((test) => test.status === 'failed')
  return failed.map((test) => `${test.title}: ${(test.failureMessages?.[0] ?? '').split('\n')[0].slice(0, 200)}`).join('; ') || 'no failing test was reported.'
}

function runExtensionSuite(extensionDirectory, environment, testNamePattern, evidenceDirectory) {
  if (!existsSync(join(extensionDirectory, 'node_modules'))) {
    throw new Error(`The extension checkout has no dependencies installed: run npm ci in ${extensionDirectory}.`)
  }
  const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm'
  const reportPath = join(evidenceDirectory, 'extension-suite-report.json')
  return new Promise((settle) => {
    const child = spawn(npm, [
      '--prefix', extensionDirectory, 'run', 'test:browser', '--',
      '--testNamePattern', testNamePattern,
      '--reporter=json',
      `--outputFile=${reportPath}`,
    ], { cwd: root, stdio: 'inherit', env: environment })
    child.once('exit', (status) => {
      let report = null
      try {
        report = JSON.parse(readFileSync(reportPath, 'utf8'))
      } catch {
        report = null
      }
      if (status !== 0) return settle({ ok: false, error: `The extension browser suite failed against the registered native host: ${failedTests(report)}` })
      if (!report || report.numFailedTests > 0) return settle({ ok: false, error: 'The extension browser run reported a failing native-host test.' })
      if (!(report.numPassedTests >= 1)) {
        return settle({ ok: false, error: 'The extension browser run matched no native-host test, so it proved nothing. Update the extension checkout or the test name pattern.' })
      }
      return settle({ ok: true, value: { passed: report.numPassedTests } })
    })
  })
}

async function waitForBrokerSocket(environment, desktop) {
  const socket = join(environment.XDG_RUNTIME_DIR, 'sesame', 'browser.sock')
  const deadline = Date.now() + 60_000
  while (Date.now() < deadline) {
    if (existsSync(socket)) return
    if (desktop.exitCode !== null) {
      throw new Error(`The desktop exited (code ${desktop.exitCode}) before creating its broker socket. Run under dbus-run-session to isolate the session bus.`)
    }
    await new Promise((resolveWait) => setTimeout(resolveWait, 250))
  }
  throw new Error('The desktop broker did not create its socket within 60 seconds.')
}

async function pairBrowser(station, call, driver) {
  const unpaired = await station.connect()
  if (unpaired?.diagnostic?.code !== 'pairing-required' || unpaired?.state === 'ready') {
    throw new Error('An unpaired browser must ask for pairing before it can fill.')
  }
  const start = await call('manage_browser_pairing', { action: 'start' })
  if (!start.ok) throw new Error('The desktop did not open enrollment.')
  await station.pair(driver.confirmPairing)
}

function focusDesktop(pid) {
  const focus = spawnSync('xdotool', [
    'search', '--sync', '--onlyvisible', '--all', '--pid', String(pid), '--name', '^Sesame$',
    'windowfocus', '--sync',
  ], { timeout: 5000, stdio: 'ignore' })
  if (focus.status !== 0) throw new Error('Could not focus the test desktop for approval.')
}

async function checkPackages({ options, steps, call, driver, testRoot }, connectionOptions, origin) {
  const { approver } = driver
  const expected = readHostContract(options.extensionDirectory).official_extension_id
  const manifest = path => JSON.parse(readFileSync(join(path, 'manifest.json'), 'utf8'))
  const shipping = JSON.parse(readFileSync(join(options.extensionDirectory, 'manifests', 'chrome.json'), 'utf8'))
  const source = manifest(options.from)
  const target = manifest(options.to)
  checkUpgrade(source, target, shipping.key)

  for (const upgrade of [false, true]) {
    const scratch = mkdtempSync(join(testRoot, 'package-'))
    const unpacked = upgrade ? options.from : options.to
    let installed = await openJourney({ ...connectionOptions, scratch, unpacked })
    try {
      await pairBrowser(installed, call, driver)
      const version = upgrade ? source.version : target.version
      const initial = judgeReconnect({ id: expected, version }, installed.identity, await installed.connect())
      if (!initial.ok) throw new Error(initial.error)
      if (upgrade) {
        installed = await installed.restart(options.to)
        const result = judgeReconnect({ id: expected, version: target.version }, installed.identity, await installed.connect())
        recordStep(steps, 'extension.upgrade', result, { from: source.version, to: target.version })
        if (!result.ok) throw new Error(result.error)
      }

      const login = await installed.openLogin(`${origin}/login`)
      let beforeApproval
      const previous = approver.approvals.length
      approver.allow(stationOriginPolicy([origin]), async () => {
        if (beforeApproval) return
        beforeApproval = await installed.fieldValues(login.page)
        await driver.focus()
      })
      login.press()
      const values = await installed.waitForFill(login.page)
      const fill = judgeSingleApprovalFill(beforeApproval, values, approver.approvals.slice(previous), origin)
      recordStep(steps, upgrade ? 'extension.upgrade-fill' : 'extension.fresh-fill', fill, { version: target.version })
      if (!fill.ok) throw new Error(fill.error)
    } finally {
      approver.allow(() => false)
      await installed.close()
    }
  }
}

async function journey(settings) {
  const { options, steps, call, driver, hostManifest, environment, testRoot, evidenceDirectory, fixtures } = settings
  const { approver } = driver
  const [home, other] = fixtures
  const connectionOptions = { extensionDirectory: options.extensionDirectory, hostManifest, environment }
  if (options.from) await checkPackages(settings, connectionOptions, home.origin)
  let station = await openJourney({ ...connectionOptions, scratch: testRoot })
  try {
    await pairBrowser(station, call, driver)
    const connection = await station.connect()
    const connected = connection?.diagnostic?.code === 'connected' && connection?.state === 'ready' && connection?.capabilities?.desktopAvailable === true
    recordStep(steps, 'extension.connect', {
      ok: connected,
      value: { state: connection?.state, code: connection?.diagnostic?.code },
      error: connected ? undefined : `The extension did not connect to a ready desktop: ${JSON.stringify({ state: connection?.state, code: connection?.diagnostic?.code })}`,
    })

    if (!connected) throw new Error('The new profile failed to connect.')
    const paired = station.identity
    station = await station.restart()
    const reconnected = recordStep(steps, 'extension.reconnect', judgeReconnect(paired, station.identity, await station.connect()))
    if (!reconnected.ok) throw new Error(reconnected.error)

    approver.allow(stationOriginPolicy([home.origin]))
    const approved = await station.attemptFill(`${home.origin}/login`)
    recordStep(steps, 'fill.approved', judgeApprovedFill(approved))
    if (!judgeApprovedFill(approved).ok) await station.capture(approved, join(evidenceDirectory, 'fill-approved.png'))
    await station.release(approved)

    const foreignBefore = promptCount(approver, other.origin)
    const foreign = await station.attemptFill(`${other.origin}/login`, { waitMs: 8_000 })
    const foreignJudgement = judgeRefusedFill(foreign, foreignBefore, approver, other.origin)
    recordStep(steps, 'fill.other-origin', foreignJudgement)
    if (!foreignJudgement.ok) await station.capture(foreign, join(evidenceDirectory, 'fill-other-origin.png'))
    await station.release(foreign)

    const unlock = async () => {
      const unlocked = await driver.unlock()
      if (!unlocked.ok) throw new Error('The desktop did not unlock for the pending fill.')
    }
    const beginLockedFill = async () => {
      const locked = await driver.lock()
      if (!locked.ok) throw new Error(`The vault did not lock: ${locked.error}`)
      const before = promptCount(approver, home.origin)
      const attempt = await station.attemptFill(`${home.origin}/login`, { locked: true })
      const pending = await call('get_pending_browser_unlock')
      const result = judgeLockedFill(attempt, before, approver, home.origin, pending.ok ? pending.value : undefined)
      if (!result.ok) throw new Error(result.error)
      return attempt
    }

    approver.allow(() => false)
    const promptsBefore = approver.approvals.length + approver.refusals.length
    const interrupted = await beginLockedFill()
    recordStep(steps, 'fill.locked', { ok: true })
    const cancelled = await station.navigateWhileLocked(interrupted, `${home.origin}/login?next`, unlock)
    const prompts = approver.approvals.length + approver.refusals.length - promptsBefore
    const navigation = recordStep(steps, 'fill.navigation', judgeCancelledFill(cancelled, prompts))
    if (!navigation.ok) throw new Error(navigation.error)
    await station.release(interrupted)

    const resumed = await beginLockedFill()
    await resumed.popup.close()
    let beforeApproval
    const previous = approver.approvals.length
    approver.allow(stationOriginPolicy([home.origin]), async () => {
      beforeApproval ??= await station.fieldValues(resumed.page)
    })
    await unlock()
    const values = await station.waitForFill(resumed.page)
    await approver.stop()
    recordStep(steps, 'fill.resumed', judgeSingleApprovalFill(beforeApproval, values, approver.approvals.slice(previous), home.origin))
    await station.release(resumed)
  } finally {
    await station.close().catch(() => undefined)
  }
}

function openTauriDriver({ call, pid }) {
  const answerNativeDialog = (kind) => {
    const titles = kind === 'pair' ? '^Pair this browser$' : `^(${nativeDialogTitles.join('|')})$`
    const answer = spawn('xdotool', ['search', '--sync', '--all', '--pid', String(pid), '--name', titles, 'windowfocus', '--sync', 'sleep', '1.6', 'key', 'Tab', 'Return'], { stdio: 'ignore' })
    const timer = setTimeout(() => answer.kill(), 20000)
    const answered = new Promise((resolveAnswer) => {
      answer.on('exit', () => { clearTimeout(timer); resolveAnswer() })
      answer.on('error', () => { clearTimeout(timer); resolveAnswer() })
    })
    answered.cancel = () => answer.kill()
    return answered
  }
  return {
    focus: () => focusDesktop(pid),
    confirmPairing: () => answerNativeDialog('pair'),
    approver: createApprover({ call, answerNativeDialog }),
    unlock: () => call('unlock_vault', { request: { masterPassword } }),
    lock: () => call('lock_vault'),
  }
}

async function reopenLocked({ steps, call, stop, launch, driver }) {
  const stopped = recordStep(steps, 'app.stop', judgeAppStop(await stop()))
  if (!stopped.ok) throw new Error(stopped.error)
  launch()
  const status = await call('get_vault_status')
  const locked = status.ok && status.value.exists === true && status.value.unlocked === false
  recordStep(steps, 'app.reopen', { ok: locked, error: status.error ?? 'The desktop did not reopen with a locked vault.' })
  if (!locked) throw new Error('The desktop did not reopen with a locked vault.')
  const unlocked = recordStep(steps, 'vault.unlock', await driver.unlock())
  if (!unlocked.ok) throw new Error(unlocked.error)
}

async function main() {
  if (process.platform !== 'linux') {
    console.log('The Linux extension native-host harness runs only on Linux; use npm run desktop:host:test on Windows.')
    return
  }

  if (spawnSync('xdotool', ['version'], { stdio: 'ignore' }).status !== 0) {
    throw new Error('The extension station needs xdotool to answer the native approval dialog. Install xdotool and run it again.')
  }

  const options = parseArguments(process.argv.slice(2))
  const required = [
    ...requiredStationSteps,
    ...(options.native ? nativeStationSteps : []),
    ...(options.from ? ['extension.fresh-fill', 'extension.upgrade', 'extension.upgrade-fill'] : []),
  ]
  if (!existsSync(options.extensionDirectory)) throw new Error(`The extension checkout is missing: ${options.extensionDirectory}`)
  const contract = readHostContract(options.extensionDirectory)
  const testRoot = mkdtempSync(join(tmpdir(), 'sesame-extension-native-host-'))
  if (!brokerSocketFits(join(testRoot, 'runtime'))) {
    throw new Error(`The scratch folder ${testRoot} is too long for the desktop broker's Unix socket. Set TMPDIR to a shorter folder.`)
  }
  const evidenceDirectory = options.evidenceDirectory ?? join(testRoot, 'evidence')
  mkdirSync(evidenceDirectory, { recursive: true })
  const extensionRequire = createRequire(join(options.extensionDirectory, 'package.json'))
  const browser = realpathSync(process.env.SESAME_BROWSER_TEST_EXECUTABLE || extensionRequire('playwright-core').chromium.executablePath())
  const programs = options.native ? nativeStationPrograms(options.appDirectory) : buildTauriPrograms(testRoot, browser)

  const desktopEnvironment = scratchEnvironment(testRoot)
  const hostManifest = writeHostManifest(testRoot, contract, programs.host)
  const browserEnvironment = {
    ...process.env,
    XDG_RUNTIME_DIR: desktopEnvironment.XDG_RUNTIME_DIR,
    SESAME_NATIVE_HOST_TEST: '1',
    SESAME_NATIVE_HOST_EXPECT_DESKTOP: '1',
    SESAME_NATIVE_HOST_MANIFEST: hostManifest,
  }
  if (process.env.SESAME_MANUAL_NATIVE_FILL === '1') browserEnvironment.SESAME_MANUAL_NATIVE_FILL = '1'
  browserEnvironment.SESAME_BROWSER_TEST_EXECUTABLE = browser

  const steps = []
  const log = []
  const bridge = await openBridge(`extension-station-${Math.random().toString(16).slice(2)}${Date.now().toString(16)}`)
  const call = createCallQueue((command, args) => bridge.call(command, args))
  const fixtures = [await startFixtureServer(), await startFixtureServer()]
  const profile = options.native ? join(testRoot, 'profile') : testRoot
  mkdirSync(profile, { recursive: true, mode: 0o700 })
  let desktop = null
  const launch = () => { desktop = launchApp({ binary: programs.app, root: profile, bridge, log, env: desktopEnvironment }) }
  launch()
  const driver = options.native
    ? openNativeDriver({ call, environment: { ...process.env, ...desktopEnvironment }, masterPassword })
    : openTauriDriver({ call, pid: desktop.pid })
  const { approver } = driver
  let failure = null

  try {
    const connected = await bridge.waitForConnection()
    recordStep(steps, 'app.launch', { ok: connected, error: connected ? undefined : 'The desktop never connected to the test bridge.' })
    if (!connected) throw new Error('The desktop never connected to the test bridge.')
    await waitForBrokerSocket(desktopEnvironment, desktop)
    recordStep(steps, 'browser.registration', appRegisteredOrigins(desktopEnvironment, contract, programs.host))

    const created = await call('create_vault', { request: { masterPassword } })
    recordStep(steps, 'vault.create', { ok: created.ok, error: created.error })
    const seeded = await call('save_login', {
      input: {
        title: fictionalLogin.title,
        url: `${fixtures[0].origin}/login`,
        username: fictionalLogin.username,
        password: fictionalLogin.password,
      },
    })
    recordStep(steps, 'vault.seed', { ok: seeded.ok, error: seeded.error })

    if (options.native) await reopenLocked({ steps, call, stop: () => stopApp(desktop), launch, driver })

    approver.allow((origin) => isLoopbackOrigin(origin))
    approver.start()
    recordStep(steps, 'extension.suite', await runExtensionSuite(options.extensionDirectory, browserEnvironment, options.testNamePattern, evidenceDirectory))
    await journey({ options, steps, call, driver, hostManifest, environment: browserEnvironment, testRoot, evidenceDirectory, fixtures })
    await approver.stop()
    const clean = approver.failures.length === 0 && approver.refusals.length === 0
    recordStep(steps, 'approvals.expected', {
      ok: clean && approver.approvals.length > 0,
      value: { approved: approver.approvals.length },
      error: clean
        ? 'The desktop never asked for an approval.'
        : `Unexpected approvals: ${JSON.stringify([...approver.refusals, ...approver.failures])}`,
    })
  } catch (error) {
    failure = error
    steps.push({ name: 'station.error', ok: false, error: String(error.message ?? error) })
  } finally {
    await approver.stop()
    await stopApp(desktop)
    bridge.close()
    await Promise.all(fixtures.map((fixture) => fixture.close()))
    writeFileSync(join(evidenceDirectory, 'desktop.log'), log.join(''))
    const verdict = judgeStation(steps, required)
    writeFileSync(join(evidenceDirectory, 'report.json'), `${JSON.stringify({ verdict, steps, approvals: approver.approvals, refusals: approver.refusals, failures: approver.failures }, null, 2)}\n`)
    if (options.keep) console.log(`Kept the scratch environment at ${testRoot}`)
    else if (options.evidenceDirectory) rmSync(testRoot, { recursive: true, force: true })
    else if (verdict.ok) rmSync(testRoot, { recursive: true, force: true })
    else console.log(`Kept the evidence at ${evidenceDirectory}`)
  }

  const verdict = judgeStation(steps, required)
  for (const step of steps) console.log(`${step.ok ? 'ok  ' : 'FAIL'} ${step.name}${step.error ? `: ${step.error}` : ''}`)
  if (failure || !verdict.ok) {
    throw new Error(`The extension station failed. Missing steps: ${verdict.missing.join(', ') || 'none'}. Failed steps: ${verdict.failed.join(', ') || 'none'}.`)
  }
  console.log('The real extension answered through the real native host and the live desktop broker, and every refusal held.')
}

main().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
