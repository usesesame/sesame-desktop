import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { PACKAGE_RUN_SCHEMA, PACKAGE_BUILD_KIND, judgeWebviewAbsent, readProtectedFile, requiredPackageSteps, validateLinuxPackageEvidence } from './linux-installed-package-gate.mjs'
import { APPIMAGE_RUN_SCHEMA, RPM_RUN_SCHEMA, SHIPPED_RUN_SCHEMA, evidenceFilenameByFormat, formatForPackage, judgeScreenLock, judgeTerminalHelp, judgeTerminalNotRunning, requiredAppImageSteps, requiredRpmSteps, requiredShippedSteps, runTerminalVerb, shippedPackageRuntimeRootBase, shippedPackageWorkRootBase, terminalVerbEnvironment, validateLinuxAppImageShippedEvidence, validateLinuxRpmShippedEvidence, validateLinuxShippedEvidence } from './linux-shipped-package-gate.mjs'
import { digest, fetchTool, installPinnedTool, pinnedBundleTools } from './prepare-linux-bundle-tools.mjs'
import { assertSbomOfApp } from './release-app.mjs'
import { appProcessAlive, chromeHostManifestMatches, linuxBrowserEnvironment, pinnedChromeOrigin, storeChromeOrigin, trustedChromeOrigins } from './desktop-e2e-bridge.mjs'

const repository = process.cwd()

function shippedRecord(overrides = {}) {
  return {
    schema: SHIPPED_RUN_SCHEMA,
    app: 'native',
    format: 'deb',
    platform: 'linux',
    architecture: 'x86_64',
    version: '1.2.3',
    installKind: 'dpkg',
    package: { filename: 'Sesame_1.2.3_amd64.deb', sha256: 'a'.repeat(64), bytes: 1024, name: 'sesame', version: '1.2.3', architecture: 'amd64' },
    previousPackage: null,
    binarySha256: 'b'.repeat(64),
    steps: requiredShippedSteps.map((name) => ({ name, ok: true })),
    result: 'passed',
    skipped: false,
    startedAt: '2026-09-13T00:00:00.000Z',
    finishedAt: '2026-09-13T00:05:00.000Z',
    ...overrides,
  }
}

function rpmRecord(overrides = {}) {
  return {
    schema: RPM_RUN_SCHEMA,
    app: 'native',
    format: 'rpm',
    platform: 'linux',
    architecture: 'x86_64',
    version: '1.2.3',
    installKind: 'rpm',
    package: { filename: 'Sesame-1.2.3-1.x86_64.rpm', sha256: 'd'.repeat(64), bytes: 2048, name: 'sesame', version: '1.2.3', release: '1', architecture: 'x86_64' },
    previousPackage: null,
    binarySha256: 'e'.repeat(64),
    steps: requiredRpmSteps.map((name) => ({ name, ok: true })),
    result: 'passed',
    skipped: false,
    startedAt: '2026-09-13T00:00:00.000Z',
    finishedAt: '2026-09-13T00:05:00.000Z',
    ...overrides,
  }
}

function appimageRecord(overrides = {}) {
  return {
    schema: APPIMAGE_RUN_SCHEMA,
    app: 'native',
    format: 'appimage',
    platform: 'linux',
    architecture: 'x86_64',
    version: '1.2.3',
    installKind: 'appimage-extract',
    package: { filename: 'Sesame_1.2.3_amd64.AppImage', sha256: 'f'.repeat(64), bytes: 4096, version: '1.2.3', architecture: 'x86_64' },
    previousPackage: null,
    binarySha256: 'a'.repeat(64),
    steps: requiredAppImageSteps.map((name) => ({ name, ok: true })),
    result: 'passed',
    skipped: false,
    startedAt: '2026-09-13T00:00:00.000Z',
    finishedAt: '2026-09-13T00:05:00.000Z',
    ...overrides,
  }
}

function packageRecord(overrides = {}) {
  return {
    schema: PACKAGE_RUN_SCHEMA,
    platform: 'linux',
    architecture: 'x86_64',
    version: '1.2.3',
    buildKind: PACKAGE_BUILD_KIND,
    installKind: 'dpkg',
    package: { filename: 'Sesame_1.2.3_amd64.deb', sha256: 'a'.repeat(64), bytes: 1024, name: 'sesame', version: '1.2.3', architecture: 'amd64' },
    binarySha256: 'b'.repeat(64),
    steps: requiredPackageSteps.map((name) => ({ name, ok: true })),
    restore: {
      failed: 0,
      runs: ['v0.1.0', 'v0.1.1', 'v0.2.0', 'v0.2.1', 'v0.2.2'].map((fixtureId) => ({ fixtureId, result: 'passed', reportSha256: 'c'.repeat(64) })),
    },
    result: 'passed',
    skipped: false,
    startedAt: '2026-09-13T00:00:00.000Z',
    finishedAt: '2026-09-13T00:30:00.000Z',
    ...overrides,
  }
}

test('a real install with the full restore corpus satisfies the release lane', () => {
  const evidence = packageRecord()
  assert.equal(validateLinuxPackageEvidence(evidence), evidence)
})

test('the gate asks as the administrator for the memory map that the app keeps from others', async () => {
  const refuse = async () => { throw new Error('EACCES') }
  const asAdministrator = async (file) => `${file} for the administrator`
  assert.equal(await readProtectedFile('/proc/7/maps', { read: async () => 'plain', asAdministrator: refuse }), 'plain')
  assert.equal(await readProtectedFile('/proc/7/maps', { read: refuse, asAdministrator }), '/proc/7/maps for the administrator')
  assert.equal(await readProtectedFile('/proc/7/maps', { read: refuse, asAdministrator: refuse }), '')
})

test('the native app is only accepted without a web engine in its memory', () => {
  const maps = '7f0 r-xp /usr/bin/sesame\n7f1 r-xp /usr/lib/libc.so.6\n'
  assert.deepEqual(judgeWebviewAbsent(maps, '/usr/bin/sesame'), { ok: true })
  assert.match(judgeWebviewAbsent(`${maps}7f2 r-xp /usr/lib/libwebkit2gtk-4.1.so.0\n`, '/usr/bin/sesame').error, /loaded a web engine/)
  assert.match(judgeWebviewAbsent(`${maps}7f2 r-xp /usr/lib/libjavascriptcoregtk-4.1.so.0\n`, '/usr/bin/sesame').error, /loaded a web engine/)
  assert.match(judgeWebviewAbsent('', '/usr/bin/sesame').error, /could not be read/)
  assert.ok(requiredPackageSteps.includes('webview.absent'))
})

test('the bill of materials has to describe the app and version that are shipped', () => {
  const bill = { metadata: { component: { name: 'sesame-native', version: '1.2.3' } }, components: [{ name: 'sesame-lattice', version: '1.2.3' }] }
  assert.equal(assertSbomOfApp(bill, '1.2.3'), bill)
  assert.throws(() => assertSbomOfApp(bill, '1.2.4'), /does not describe version 1\.2\.4/)
  assert.throws(() => assertSbomOfApp({ ...bill, components: [] }, '1.2.3'), /does not describe/)
  assert.throws(() => assertSbomOfApp({ ...bill, metadata: { component: { name: 'another-app', version: '1.2.3' } } }, '1.2.3'), /does not describe/)
  assert.throws(() => assertSbomOfApp({}, '1.2.3'), /does not describe/)
  for (const file of ['prepare-release-evidence.mjs', 'prepare-linux-release-evidence.mjs']) {
    assert.match(readFileSync(path.join(repository, 'tools', file), 'utf8'), /^assertSbomOfApp\(/m, file)
  }
})

test('a record of another app is not evidence', () => {
  for (const [validate, record] of [[validateLinuxShippedEvidence, shippedRecord], [validateLinuxRpmShippedEvidence, rpmRecord], [validateLinuxAppImageShippedEvidence, appimageRecord]]) {
    for (const app of ['tauri', undefined]) assert.throws(() => validate(record({ app })), /not about the app this release ships/)
    for (const step of ['package.app', 'package.licences', 'app.screen_lock']) {
      const missing = record()
      missing.steps = missing.steps.filter((entry) => entry.name !== step)
      assert.throws(() => validate(missing), new RegExp(`did not pass ${step.replace('.', '\\.')}`))
    }
  }
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ buildKind: 'tauri-wdio-test-package' })), /test-featured package/)
})

test('an extracted tree cannot stand in for an installed package', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ installKind: 'extracted' })), /real package installation/)
  assert.equal(validateLinuxPackageEvidence(packageRecord({ installKind: 'extracted' }), { requireInstall: false }).installKind, 'extracted')
})

test('a skipped, failed, or incomplete package run is not evidence', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ skipped: true })), /did not pass/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ result: 'failed' })), /did not pass/)
  const missingStep = packageRecord()
  missingStep.steps = missingStep.steps.filter((step) => step.name !== 'package.uninstall')
  assert.throws(() => validateLinuxPackageEvidence(missingStep), /did not pass package.uninstall/)
  const failedStep = packageRecord()
  failedStep.steps = failedStep.steps.map((step) => step.name === 'restart.unlock' ? { ...step, ok: false } : step)
  assert.throws(() => validateLinuxPackageEvidence(failedStep), /did not pass restart.unlock/)
})

test('a package run without the historical fixtures is not evidence', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ restore: null })), /historical restore corpus/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ restore: { failed: 1, runs: [] } })), /historical restore corpus/)
  const failedFixture = packageRecord()
  failedFixture.restore = structuredClone(failedFixture.restore)
  failedFixture.restore.runs[2].result = 'failed'
  assert.throws(() => validateLinuxPackageEvidence(failedFixture), /failed fixture v0.2.0/)
})

test('a package run must bind both digests and carry the test-package identity', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ package: { filename: 'Sesame.deb', sha256: 'nope', bytes: 1 } })), /package and binary digests/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ binarySha256: undefined })), /package and binary digests/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ buildKind: 'release' })), /test-featured package/)
})

test('the gate refuses non-Linux and non-deb inputs', async () => {
  const source = await readFile(path.join(repository, 'tools', 'linux-installed-package-gate.mjs'), 'utf8')
  assert.match(source, /if \(platform !== 'linux'\) throw new Error/)
  assert.match(source, /dpkg-deb/)
  assert.match(source, /sudo', \['-n', 'dpkg', '-i'/)
})

test('the shipped manifest check pins the host path, type, and the two trusted origins', () => {
  const manifest = {
    name: 'app.usesesame.browser',
    type: 'stdio',
    path: '/usr/bin/sesame-browser-host',
    allowed_origins: trustedChromeOrigins,
  }
  assert.equal(chromeHostManifestMatches(manifest, '/usr/bin/sesame-browser-host'), true)
  assert.equal(chromeHostManifestMatches({ ...manifest, path: '/tmp/sesame-browser-host' }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, type: 'ws' }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, allowed_origins: ['chrome-extension://other/'] }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, allowed_origins: [pinnedChromeOrigin, pinnedChromeOrigin] }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, allowed_origins: [pinnedChromeOrigin] }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, allowed_origins: [storeChromeOrigin] }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, allowed_origins: [...trustedChromeOrigins, 'chrome-extension://other/'] }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, allowed_origins: ['chrome-extension://*/'] }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({ ...manifest, name: 'app.other.browser' }, '/usr/bin/sesame-browser-host'), false)
  assert.equal(chromeHostManifestMatches({}, '/usr/bin/sesame-browser-host'), false)
})

test('both package gates require the shipped host and its startup registration', () => {
  assert.ok(requiredPackageSteps.includes('package.browser_host'))
  assert.ok(requiredPackageSteps.includes('browser.registration'))
  assert.ok(requiredShippedSteps.includes('package.browser_host'))
  assert.ok(requiredShippedSteps.includes('browser.registration'))
})

test('both package gates require an executable browser host', async () => {
  for (const file of ['linux-installed-package-gate.mjs', 'linux-shipped-package-gate.mjs']) {
    const source = await readFile(path.join(repository, 'tools', file), 'utf8')
    assert.match(source, /0o111/, `${file} does not require the host to be executable`)
  }
})

test('the shipped deb record still satisfies the release lane', () => {
  const evidence = shippedRecord()
  assert.equal(validateLinuxShippedEvidence(evidence), evidence)
  assert.throws(() => validateLinuxShippedEvidence(shippedRecord({ installKind: 'extracted' })), /real package installation/)
  assert.equal(validateLinuxShippedEvidence(shippedRecord({ installKind: 'extracted' }), { requireInstall: false }).installKind, 'extracted')
})

test('a shipped deb run without native-host cleanup is not evidence', () => {
  const missing = shippedRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'browser.registration_removed')
  assert.throws(() => validateLinuxShippedEvidence(missing), /did not pass browser\.registration_removed/)
})

test('the rpm shipped record requires a real install and native-host cleanup', () => {
  const evidence = rpmRecord()
  assert.equal(validateLinuxRpmShippedEvidence(evidence), evidence)
  const missing = rpmRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'browser.registration_removed')
  assert.throws(() => validateLinuxRpmShippedEvidence(missing), /did not pass browser\.registration_removed/)
  assert.throws(() => validateLinuxRpmShippedEvidence(rpmRecord({ installKind: 'extracted' })), /real rpm installation/)
  assert.throws(() => validateLinuxRpmShippedEvidence(rpmRecord({ skipped: true })), /did not pass/)
  assert.throws(() => validateLinuxRpmShippedEvidence({ ...rpmRecord(), schema: SHIPPED_RUN_SCHEMA }), /wrong schema/)
})

test('the AppImage shipped record requires an extracted payload and a staged registration', () => {
  const evidence = appimageRecord()
  assert.equal(validateLinuxAppImageShippedEvidence(evidence), evidence)
  const missing = appimageRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'browser.registration_staged')
  assert.throws(() => validateLinuxAppImageShippedEvidence(missing), /did not pass browser\.registration_staged/)
  assert.throws(() => validateLinuxAppImageShippedEvidence(appimageRecord({ schema: RPM_RUN_SCHEMA })), /wrong schema/)
  assert.throws(() => validateLinuxAppImageShippedEvidence(appimageRecord({ binarySha256: 'nope' })), /package and binary digests/)
  assert.ok(!requiredAppImageSteps.includes('package.uninstall'), 'the AppImage gate must not require an uninstall step that only deletes its own staging directory')
})

test('the package gate fails when the app warns about the screen lock', async () => {
  const [gate, launcher] = await Promise.all([
    'tools/linux-shipped-package-gate.mjs',
    'src-lattice/src/launcher.rs',
  ].map((file) => readFile(path.join(repository, file), 'utf8')))
  const code = launcher.match(/core\.record_unwatched_screen\(\);\s+let _ = writeln!\(std::io::stderr\(\), "([^"]+)"\);/)?.[1]
  assert.ok(code, 'the app no longer prints its warning code')
  assert.deepEqual(judgeScreenLock('Fictional driver notice.\n'), { ok: true })
  assert.equal(judgeScreenLock(`Fictional driver notice.\n${code}\n`).ok, false)
  assert.equal(gate.match(/recordStop\(steps, 'app\.stop', stop\)\n {2}recordScreenLock\(context, output\)/g)?.length, 3)
})

test('the shipped evidence filenames and format inference stay stable', () => {
  assert.deepEqual(evidenceFilenameByFormat, {
    deb: 'linux-shipped-package.json',
    rpm: 'linux-rpm-shipped-package.json',
    appimage: 'linux-appimage-shipped-package.json',
  })
  assert.equal(formatForPackage('/tmp/Sesame_1.2.3_amd64.deb'), 'deb')
  assert.equal(formatForPackage('/tmp/Sesame-1.2.3-1.x86_64.rpm'), 'rpm')
  assert.equal(formatForPackage('/tmp/Sesame_1.2.3_amd64.AppImage'), 'appimage')
  assert.throws(() => formatForPackage('/tmp/Sesame-1.2.3.dmg'), /Unsupported Linux package/)
})

test('the gate exercises rpm installs, AppImage extraction, and both cleanup paths', async () => {
  const source = await readFile(path.join(repository, 'tools', 'linux-shipped-package-gate.mjs'), 'utf8')
  assert.match(source, /const rpm = \(\.\.\.args\) => command\('rpm', \['--dbpath', rpmDatabase, \.\.\.args\]\)/)
  assert.match(source, /'rpm', '--dbpath', rpmDatabase, '-i', '--nodeps', '--force'/)
  assert.match(source, /'rpm', '--dbpath', rpmDatabase, '-e', '--nodeps'/)
  assert.match(source, /'dpkg', '-r'/)
  assert.match(source, /--appimage-extract/)
  assert.match(source, /APPIMAGE_EXTRACT_AND_RUN/)
  assert.ok(requiredRpmSteps.includes('browser.registration_removed'))
  assert.ok(requiredAppImageSteps.includes('browser.registration_staged'))
  for (const steps of [requiredShippedSteps, requiredRpmSteps, requiredAppImageSteps]) {
    assert.ok(steps.includes('browser.host_reaches_app'), 'a shipped format does not prove its browser helper reaches the running app')
  }
  assert.match(source, /hostReachesApp\(environment, context\.capabilitiesRequest\)/)
})

test('the shipped package work root stays outside the RPM scriptlet private mounts', async () => {
  assert.equal(shippedPackageWorkRootBase('/tmp'), '/var/tmp')
  assert.equal(shippedPackageWorkRootBase('/tmp/sesame-run'), '/var/tmp')
  assert.equal(shippedPackageWorkRootBase('/home/runner'), '/var/tmp')
  assert.equal(shippedPackageWorkRootBase('/home'), '/var/tmp')
  assert.equal(shippedPackageWorkRootBase('/tmp-other'), '/tmp-other')
  assert.equal(shippedPackageWorkRootBase('/home-other'), '/home-other')
  assert.equal(shippedPackageWorkRootBase('/var/tmp/sesame-run'), '/var/tmp/sesame-run')
  const source = await readFile(path.join(repository, 'tools', 'linux-shipped-package-gate.mjs'), 'utf8')
  assert.match(source, /mkdtemp\(path\.join\(shippedPackageWorkRootBase\(\), 'sesame-shipped-package-'\)\)/)
})

test('the shipped package runtime stays outside the package work root', async () => {
  assert.equal(shippedPackageRuntimeRootBase('/tmp'), '/tmp')
  assert.equal(shippedPackageRuntimeRootBase('/home/runner'), '/home/runner')
  assert.equal(shippedPackageRuntimeRootBase('/var/tmp'), '/tmp')
  assert.equal(shippedPackageRuntimeRootBase('/var/tmp/sesame-run'), '/tmp')
  assert.equal(shippedPackageRuntimeRootBase('/var/tmp-other'), '/var/tmp-other')
  const source = await readFile(path.join(repository, 'tools', 'linux-shipped-package-gate.mjs'), 'utf8')
  assert.match(source, /mkdtemp\(path\.join\(shippedPackageRuntimeRootBase\(\), 'sesame-shipped-runtime-'\)\)/)
  assert.match(source, /linuxBrowserEnvironment\(workRoot, runtimeRoot\)/)
  assert.match(source, /rm\(runtimeRoot, \{ recursive: true, force: true \}\)/)
})

test('the browser environment can keep its runtime outside the fixture root', async () => {
  const root = await mkdtemp(path.join(tmpdir(), 'sesame-environment-root-'))
  const runtimeRoot = await mkdtemp(path.join(tmpdir(), 'sesame-environment-runtime-'))
  try {
    const environment = linuxBrowserEnvironment(root, runtimeRoot)
    assert.equal(environment.HOME, path.join(root, 'browser-home'))
    assert.equal(environment.XDG_CONFIG_HOME, path.join(root, 'browser-config'))
    assert.equal(environment.XDG_DATA_HOME, path.join(root, 'browser-data'))
    assert.equal(environment.XDG_CACHE_HOME, path.join(root, 'browser-cache'))
    assert.equal(environment.XDG_RUNTIME_DIR, path.join(runtimeRoot, 'browser-runtime'))
    assert.equal(linuxBrowserEnvironment(root).XDG_RUNTIME_DIR, path.join(root, 'browser-runtime'))
    if (process.platform !== 'win32') {
      for (const directory of Object.values(environment)) {
        assert.equal((await stat(directory)).mode & 0o777, 0o700, `${directory} is not private`)
      }
    }
  } finally {
    await rm(root, { recursive: true, force: true })
    await rm(runtimeRoot, { recursive: true, force: true })
  }
})

test('a signal-terminated app is not counted as alive', async () => {
  assert.equal(appProcessAlive({ exitCode: null, signalCode: 'SIGABRT' }), false)
  assert.equal(appProcessAlive({ exitCode: null, signalCode: null }), true)
  assert.equal(appProcessAlive({ exitCode: 0, signalCode: null }), false)
  assert.equal(appProcessAlive(null), false)
  if (process.platform === 'win32') return
  const terminated = spawn(process.execPath, ['-e', 'setTimeout(() => process.kill(process.pid, "SIGTERM"), 50)'], { stdio: 'ignore' })
  const terminatedExit = new Promise((resolve) => terminated.once('exit', resolve))
  await terminatedExit
  assert.equal(terminated.exitCode, null)
  assert.equal(terminated.signalCode, 'SIGTERM')
  assert.equal(appProcessAlive(terminated), false)
  const running = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 5000)'], { stdio: 'ignore' })
  const runningExit = new Promise((resolve) => running.once('exit', resolve))
  try {
    assert.equal(appProcessAlive(running), true)
  } finally {
    running.kill('SIGKILL')
    await runningExit
  }
  assert.equal(appProcessAlive(running), false)
})

test('the release lane gates every shipped format before freezing evidence', async () => {
  const workflow = await readFile(path.join(repository, '.github', 'workflows', 'release-linux-early-access.yml'), 'utf8')
  const everyGate = workflow.match(/linux-shipped-package-gate\.mjs/g) ?? []
  const inSession = workflow.match(/^ +bash tools\/run-in-login-session\.sh xvfb-run -a node tools\/linux-shipped-package-gate\.mjs \\$/gm) ?? []
  assert.equal(inSession.length, 4, 'the lane does not gate each format and the upgrade from the previous release in a login session')
  assert.equal(everyGate.length, inSession.length, 'the lane runs a package gate in a form this contract does not know')
  for (const format of ['deb', 'rpm', 'appimage']) {
    assert.match(workflow, new RegExp(`--format ${format}\\b`), `the lane does not gate the shipped ${format}`)
  }
  assert.match(workflow, /SESAME_RPM_PACKAGE_EVIDENCE=linux-rpm-shipped-evidence\/linux-rpm-shipped-package\.json/)
  assert.match(workflow, /SESAME_APPIMAGE_PACKAGE_EVIDENCE=linux-appimage-shipped-evidence\/linux-appimage-shipped-package\.json/)
  assert.ok(workflow.indexOf('linux-shipped-package-gate.mjs') < workflow.indexOf('prepare-linux-release-evidence.mjs'), 'the gates must run before the evidence freeze')
})

test('the tool that packs the AppImage is pinned by version and hash and downloaded once', async () => {
  const [pin, ...others] = pinnedBundleTools.x86_64
  assert.deepEqual(others, [])
  assert.match(pin.sha256, /^[0-9a-f]{64}$/)
  assert.match(pin.url, /^https:\/\/github\.com\//)
  assert.doesNotMatch(pin.url, /\/releases\/download\/continuous\//, 'a rolling release changes its bytes under the pin')
  const toolsDir = await mkdtemp(path.join(tmpdir(), 'sesame-bundle-tools-'))
  const originalFetch = globalThis.fetch
  try {
    const bytes = Buffer.from('fictional packing tool')
    const tool = { ...pin, sha256: digest(bytes) }
    globalThis.fetch = async () => new Response(bytes)
    const installed = await installPinnedTool(tool, toolsDir)
    assert.equal(installed.downloaded, true)
    assert.deepEqual(await readFile(installed.path), bytes)
    globalThis.fetch = async () => assert.fail('the tool was downloaded again')
    assert.equal((await installPinnedTool(tool, toolsDir)).downloaded, false)
  } finally {
    globalThis.fetch = originalFetch
    await rm(toolsDir, { recursive: true, force: true })
  }
})

test('a download that does not match its pinned hash is refused before it is written', async () => {
  const tool = pinnedBundleTools.x86_64.find((pin) => pin.name === 'linuxdeploy-plugin-appimage.AppImage')
  const toolsDir = await mkdtemp(path.join(tmpdir(), 'sesame-bundle-tools-'))
  const originalFetch = globalThis.fetch
  globalThis.fetch = async () => new Response('fictional tampered tool', { status: 200 })
  try {
    await assert.rejects(installPinnedTool(tool, toolsDir), /does not match its pinned SHA-256/)
    assert.equal(await readFile(path.join(toolsDir, tool.directory, tool.name)).catch(() => null), null, 'the rejected tool was written')
    assert.equal(await readFile(path.join(toolsDir, tool.directory, `${tool.name}.download`)).catch(() => null), null, 'the rejected tool was staged for rename')
    const target = path.join(toolsDir, tool.directory, tool.name)
    await mkdir(path.dirname(target), { recursive: true })
    await writeFile(target, 'previous tool')
    await assert.rejects(installPinnedTool(tool, toolsDir), /does not match its pinned SHA-256/)
    assert.equal(await readFile(target, 'utf8'), 'previous tool')
    await assert.rejects(readFile(`${target}.download`), { code: 'ENOENT' })
  } finally {
    globalThis.fetch = originalFetch
    await rm(toolsDir, { recursive: true, force: true })
  }
})

function scriptedFetch(outcomes) {
  const calls = []
  const fetchImpl = async (url) => {
    calls.push(url)
    const outcome = outcomes.shift()
    if (outcome instanceof Error) throw outcome
    if (outcome === 'broken body') return { ok: true, status: 200, arrayBuffer: async () => { throw new Error('connection reset') } }
    return { ok: outcome === 200, status: outcome, arrayBuffer: async () => new TextEncoder().encode('fictional tool').buffer }
  }
  return { fetchImpl, calls }
}

const fictionalTool = { name: 'fictional-tool', url: 'https://downloads.example.test/fictional-tool' }

test('bundle tool downloads retry gateway errors and dropped connections', async () => {
  const waits = []
  const { fetchImpl, calls } = scriptedFetch([504, new Error('socket hang up'), 503, 200])
  const bytes = await fetchTool(fictionalTool, { fetchImpl, wait: async (ms) => waits.push(ms) })
  assert.equal(bytes.toString(), 'fictional tool')
  assert.equal(calls.length, 4)
  assert.deepEqual(waits, [2000, 5000, 15000])
})

test('bundle tool downloads stop after the last retry and report the final status', async () => {
  const { fetchImpl, calls } = scriptedFetch([504, 504, 504, 504, 200])
  await assert.rejects(fetchTool(fictionalTool, { fetchImpl, wait: async () => {} }), /fictional-tool: HTTP 504/)
  assert.equal(calls.length, 4)
})

test('bundle tool downloads do not retry a missing or forbidden file', async () => {
  for (const status of [403, 404]) {
    const { fetchImpl, calls } = scriptedFetch([status, 200])
    await assert.rejects(fetchTool(fictionalTool, { fetchImpl, wait: async () => {} }), new RegExp(`HTTP ${status}`))
    assert.equal(calls.length, 1)
  }
})

test('bundle tool downloads retry a body that breaks while it is read', async () => {
  const { fetchImpl, calls } = scriptedFetch(['broken body', 200])
  const bytes = await fetchTool(fictionalTool, { fetchImpl, wait: async () => {} })
  assert.equal(bytes.toString(), 'fictional tool')
  assert.equal(calls.length, 2)
})


test('every Linux package answers the command line verbs from the installed sesame binary', () => {
  for (const steps of [requiredShippedSteps, requiredRpmSteps, requiredAppImageSteps]) {
    assert.ok(steps.includes('terminal.help'))
    assert.ok(steps.includes('terminal.not_running'))
    assert.ok(steps.indexOf('terminal.not_running') < steps.indexOf('app.launch'), 'the not running check must run before the app starts')
  }
  const gate = readFileSync(path.join(repository, 'tools', 'linux-shipped-package-gate.mjs'), 'utf8')
  assert.match(gate, /checkTerminalVerbs\(steps, packagePath, environment, \{ APPIMAGE_EXTRACT_AND_RUN: '1' \}\)/)
  assert.equal((gate.match(/await checkTerminalVerbs\(steps, binary, environment\)/g) ?? []).length, 2)
})

test('the command line checks run without a display and judge exit codes and streams', () => {
  const quiet = terminalVerbEnvironment({ XDG_RUNTIME_DIR: '/run/fictional-runtime', DISPLAY: ':7', WAYLAND_DISPLAY: 'wayland-fictional' }, { APPIMAGE_EXTRACT_AND_RUN: '1' })
  assert.equal(quiet.DISPLAY, undefined)
  assert.equal(quiet.WAYLAND_DISPLAY, undefined)
  assert.equal(quiet.XDG_RUNTIME_DIR, '/run/fictional-runtime')
  assert.equal(quiet.APPIMAGE_EXTRACT_AND_RUN, '1')
  const usage = 'Usage:\n  sesame list\n  sesame get <item> [field] [--copy]\n  sesame totp <item> [--copy]\n'
  assert.equal(judgeTerminalHelp({ code: 0, stdout: usage, stderr: '' }), true)
  assert.equal(judgeTerminalHelp({ code: 0, stdout: 'Sesame', stderr: '' }), false)
  assert.equal(judgeTerminalHelp({ code: 0, stdout: usage.replace('  sesame list\n', ''), stderr: '' }), false)
  for (const line of ['  sesame get <item> [field] [--copy]\n', '  sesame totp <item> [--copy]\n']) {
    assert.equal(judgeTerminalHelp({ code: 0, stdout: usage.replace(line, '') + 'Try sesame get <item> [field] or sesame totp <item> for one value.\n', stderr: '' }), false)
  }
  assert.equal(judgeTerminalHelp({ code: 0, stdout: usage.replaceAll(' [--copy]', ''), stderr: '' }), false)
  assert.equal(judgeTerminalHelp({ code: 1, stdout: usage, stderr: '' }), false)
  assert.equal(judgeTerminalNotRunning({ code: 3, stdout: '', stderr: 'Sesame is not running. Open Sesame and try again.\n' }), true)
  assert.equal(judgeTerminalNotRunning({ code: 0, stdout: 'Northwind mail\n', stderr: '' }), false)
  assert.equal(judgeTerminalNotRunning({ code: 3, stdout: 'leak', stderr: 'Sesame is not running.' }), false)
  assert.equal(judgeTerminalNotRunning({ code: 4, stdout: '', stderr: 'Nobody answered in Sesame.' }), false)
})

test('a terminal verb that cannot start reports no exit code instead of throwing', async () => {
  const result = await runTerminalVerb(path.join(tmpdir(), 'sesame-no-such-fictional-binary'), ['--help'], terminalVerbEnvironment({}))
  assert.equal(result.code, null)
  assert.equal(judgeTerminalHelp(result), false)
})
