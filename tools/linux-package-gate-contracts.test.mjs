import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { parseCargoLock } from './dependency-admission.mjs'
import { PACKAGE_RUN_SCHEMA, PACKAGE_BUILD_KINDS, disabledWebviewFeatures, judgeWebviewAbsent, judgeWebviewFeatures, readProtectedFile, requiredPackageSteps, validateLinuxPackageEvidence } from './linux-installed-package-gate.mjs'
import { APPIMAGE_RUN_SCHEMA, RPM_RUN_SCHEMA, SHIPPED_RUN_SCHEMA, apprunHooksForceX11, evidenceFilenameByFormat, formatForPackage, judgeScreenLock, judgeTerminalHelp, judgeTerminalNotRunning, requiredAppImageSteps, requiredNativeSteps, requiredRpmSteps, requiredShippedSteps, runTerminalVerb, shippedPackageRuntimeRootBase, shippedPackageWorkRootBase, terminalVerbEnvironment, validateLinuxAppImageShippedEvidence, validateLinuxRpmShippedEvidence, validateLinuxShippedEvidence } from './linux-shipped-package-gate.mjs'
import { digest, fetchTool, installPinnedTool, pinnedBundleTools, verifiedCliVersion } from './prepare-linux-bundle-tools.mjs'
import { assertSbomOfApp, desktopApps } from './release-app.mjs'
import { appProcessAlive, chromeHostManifestMatches, linuxBrowserEnvironment, pinnedChromeOrigin, storeChromeOrigin, trustedChromeOrigins } from './desktop-e2e-bridge.mjs'

const repository = process.cwd()

const bundlerFetchedToolNames = [
  'AppRun-x86_64',
  'linuxdeploy-07333c6-x86_64.AppImage',
  'linuxdeploy-plugin-appimage.AppImage',
]

function shippedRecord(overrides = {}) {
  return {
    schema: SHIPPED_RUN_SCHEMA,
    app: 'tauri',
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
    app: 'tauri',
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
    app: 'tauri',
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
    buildKind: 'tauri-wdio-test-package',
    installKind: 'dpkg',
    package: { filename: 'Sesame_1.2.3_amd64.deb', sha256: 'a'.repeat(64), bytes: 1024, name: 'sesame', version: '1.2.3', architecture: 'amd64' },
    binarySha256: 'b'.repeat(64),
    steps: requiredPackageSteps('tauri').map((name) => ({ name, ok: true })),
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
  assert.equal(validateLinuxPackageEvidence(evidence, { app: 'tauri' }), evidence)
})

test('the installed app must show every disabled webview feature as absent', () => {
  const absent = Object.fromEntries(disabledWebviewFeatures.map((feature) => [feature, false]))
  assert.deepEqual(judgeWebviewFeatures({ ok: true, value: absent }), { ok: true, value: absent })
  assert.match(judgeWebviewFeatures({ ok: true, value: { ...absent, webgl: true, audioContext: true } }).error, /still offers webgl, audioContext\./)
  const incomplete = { ...absent }
  delete incomplete.mediaElements
  assert.match(judgeWebviewFeatures({ ok: true, value: incomplete }).error, /mediaElements/)
  assert.equal(judgeWebviewFeatures({ ok: false, error: 'desktop_e2e_webview_features timed out' }).error, 'desktop_e2e_webview_features timed out')
  assert.equal(judgeWebviewFeatures(undefined).ok, false)
  assert.ok(requiredPackageSteps('tauri').includes('webview.features'))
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
  assert.deepEqual(requiredPackageSteps('native').filter((step) => !requiredPackageSteps('tauri').includes(step)), ['webview.absent'])
  assert.deepEqual(requiredPackageSteps('tauri').filter((step) => !requiredPackageSteps('native').includes(step)), ['webview.features'])
})

test('a record of one app never counts for the other', () => {
  const records = [
    [validateLinuxShippedEvidence, shippedRecord, requiredShippedSteps],
    [validateLinuxRpmShippedEvidence, rpmRecord, requiredRpmSteps],
    [validateLinuxAppImageShippedEvidence, appimageRecord, requiredAppImageSteps],
  ]
  for (const [validate, record, steps] of records) {
    const passed = [...steps, ...requiredNativeSteps].map((name) => ({ name, ok: true }))
    const native = record({ app: 'native', steps: passed })
    assert.equal(validate(native, { app: 'native' }), native)
    assert.throws(() => validate(native, { app: 'tauri' }), /not about the app this release ships/)
    assert.throws(() => validate(record(), { app: 'native' }), /not about the app this release ships/)
    assert.throws(() => validate(record()), /not about the app this release ships/)
    assert.throws(() => validate(record({ app: undefined }), {}), /not about the app this release ships/)
    for (const step of ['package.app', ...requiredNativeSteps]) {
      const missing = record({ app: 'native', steps: passed.filter((entry) => entry.name !== step) })
      assert.throws(() => validate(missing, { app: 'native' }), new RegExp(`did not pass ${step.replace('.', '\\.')}`))
    }
  }
  const native = packageRecord({ buildKind: PACKAGE_BUILD_KINDS.native, steps: requiredPackageSteps('native').map((name) => ({ name, ok: true })) })
  assert.equal(validateLinuxPackageEvidence(native, { app: 'native' }), native)
  assert.throws(() => validateLinuxPackageEvidence(native, { app: 'tauri' }), /test-featured package/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord(), { app: 'native' }), /test-featured package/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ buildKind: undefined }), {}), /test-featured package/)
  assert.throws(() => validateLinuxPackageEvidence({ ...native, steps: packageRecord().steps }, { app: 'native' }), /did not pass webview\.absent/)
})

test('the bill of materials has to describe the app and version that are shipped', () => {
  const bills = {
    native: { metadata: { component: { name: 'sesame-native', version: '1.2.3' } }, components: [{ name: 'sesame-lattice', version: '1.2.3' }] },
    tauri: { metadata: { component: { name: 'sesame', version: '1.2.3' } }, components: [{ name: 'sesame', version: '1.2.3' }] },
  }
  for (const app of desktopApps) {
    assert.equal(assertSbomOfApp(bills[app], app, '1.2.3'), bills[app])
    const other = desktopApps.find((entry) => entry !== app)
    assert.throws(() => assertSbomOfApp(bills[other], app, '1.2.3'), /does not describe version 1\.2\.3/)
    assert.throws(() => assertSbomOfApp(bills[app], app, '1.2.4'), /does not describe version 1\.2\.4/)
    assert.throws(() => assertSbomOfApp({ ...bills[app], components: [] }, app, '1.2.3'), /does not describe/)
  }
  assert.throws(() => assertSbomOfApp({}, 'native', '1.2.3'), /does not describe/)
  for (const [file, platform] of [['prepare-release-evidence.mjs', 'windows'], ['prepare-linux-release-evidence.mjs', 'linux']]) {
    const source = readFileSync(path.join(repository, 'tools', file), 'utf8')
    assert.match(source, /^assertSbomOfApp\(/m, file)
    assert.match(source, new RegExp(`chosenApp\\('${platform}'\\)`), file)
  }
})

test('an extracted tree cannot stand in for an installed package', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ installKind: 'extracted' }), { app: 'tauri' }), /real package installation/)
  assert.equal(validateLinuxPackageEvidence(packageRecord({ installKind: 'extracted' }), { app: 'tauri', requireInstall: false }).installKind, 'extracted')
})

test('a skipped, failed, or incomplete package run is not evidence', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ skipped: true }), { app: 'tauri' }), /did not pass/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ result: 'failed' }), { app: 'tauri' }), /did not pass/)
  const missingStep = packageRecord()
  missingStep.steps = missingStep.steps.filter((step) => step.name !== 'package.uninstall')
  assert.throws(() => validateLinuxPackageEvidence(missingStep, { app: 'tauri' }), /did not pass package.uninstall/)
  const failedStep = packageRecord()
  failedStep.steps = failedStep.steps.map((step) => step.name === 'restart.unlock' ? { ...step, ok: false } : step)
  assert.throws(() => validateLinuxPackageEvidence(failedStep, { app: 'tauri' }), /did not pass restart.unlock/)
})

test('a package run without the historical fixtures is not evidence', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ restore: null }), { app: 'tauri' }), /historical restore corpus/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ restore: { failed: 1, runs: [] } }), { app: 'tauri' }), /historical restore corpus/)
  const failedFixture = packageRecord()
  failedFixture.restore = structuredClone(failedFixture.restore)
  failedFixture.restore.runs[2].result = 'failed'
  assert.throws(() => validateLinuxPackageEvidence(failedFixture, { app: 'tauri' }), /failed fixture v0.2.0/)
})

test('a package run must bind both digests and carry the test-package identity', () => {
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ package: { filename: 'Sesame.deb', sha256: 'nope', bytes: 1 } }), { app: 'tauri' }), /package and binary digests/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ binarySha256: undefined }), { app: 'tauri' }), /package and binary digests/)
  assert.throws(() => validateLinuxPackageEvidence(packageRecord({ buildKind: 'release' }), { app: 'tauri' }), /test-featured package/)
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
  assert.ok(requiredPackageSteps('tauri').includes('package.browser_host'))
  assert.ok(requiredPackageSteps('tauri').includes('browser.registration'))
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
  assert.equal(validateLinuxShippedEvidence(evidence, { app: 'tauri' }), evidence)
  assert.throws(() => validateLinuxShippedEvidence(shippedRecord({ installKind: 'extracted' }), { app: 'tauri' }), /real package installation/)
  assert.equal(validateLinuxShippedEvidence(shippedRecord({ installKind: 'extracted' }), { app: 'tauri', requireInstall: false }).installKind, 'extracted')
})

test('a shipped deb run without native-host cleanup is not evidence', () => {
  const missing = shippedRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'browser.registration_removed')
  assert.throws(() => validateLinuxShippedEvidence(missing, { app: 'tauri' }), /did not pass browser\.registration_removed/)
})

test('the rpm shipped record requires a real install and native-host cleanup', () => {
  const evidence = rpmRecord()
  assert.equal(validateLinuxRpmShippedEvidence(evidence, { app: 'tauri' }), evidence)
  const missing = rpmRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'browser.registration_removed')
  assert.throws(() => validateLinuxRpmShippedEvidence(missing, { app: 'tauri' }), /did not pass browser\.registration_removed/)
  assert.throws(() => validateLinuxRpmShippedEvidence(rpmRecord({ installKind: 'extracted' }), { app: 'tauri' }), /real rpm installation/)
  assert.throws(() => validateLinuxRpmShippedEvidence(rpmRecord({ skipped: true }), { app: 'tauri' }), /did not pass/)
  assert.throws(() => validateLinuxRpmShippedEvidence({ ...rpmRecord(), schema: SHIPPED_RUN_SCHEMA }, { app: 'tauri' }), /wrong schema/)
})

test('the AppImage shipped record requires an extracted payload and a staged registration', () => {
  const evidence = appimageRecord()
  assert.equal(validateLinuxAppImageShippedEvidence(evidence, { app: 'tauri' }), evidence)
  const missing = appimageRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'browser.registration_staged')
  assert.throws(() => validateLinuxAppImageShippedEvidence(missing, { app: 'tauri' }), /did not pass browser\.registration_staged/)
  assert.throws(() => validateLinuxAppImageShippedEvidence(appimageRecord({ schema: RPM_RUN_SCHEMA }), { app: 'tauri' }), /wrong schema/)
  assert.throws(() => validateLinuxAppImageShippedEvidence(appimageRecord({ binarySha256: 'nope' }), { app: 'tauri' }), /package and binary digests/)
  assert.ok(!requiredAppImageSteps.includes('package.uninstall'), 'the AppImage gate must not require an uninstall step that only deletes its own staging directory')
})

test('the AppImage gate keeps the documented display backend trade', async () => {
  assert.equal(apprunHooksForceX11(['export GDK_BACKEND=x11\n']), true)
  assert.equal(apprunHooksForceX11(['export GTK_THEME=dark\n', 'export GDK_BACKEND=x11\n']), true)
  assert.equal(apprunHooksForceX11(['export GDK_BACKEND=wayland\n']), false)
  assert.equal(apprunHooksForceX11([]), false)
  assert.ok(requiredAppImageSteps.includes('package.display_backend'))
  const missing = appimageRecord()
  missing.steps = missing.steps.filter((step) => step.name !== 'package.display_backend')
  assert.throws(() => validateLinuxAppImageShippedEvidence(missing, { app: 'tauri' }), /did not pass package\.display_backend/)
  const source = await readFile(path.join(repository, 'tools', 'linux-shipped-package-gate.mjs'), 'utf8')
  assert.match(source, /apprun-hooks/, 'the AppImage gate does not read the apprun hooks')
  assert.match(source, /apprunHooksForceX11/, 'the AppImage gate does not assert the x11 hook')
})

test('the native package gate fails when the app warns about the screen lock', async () => {
  const [gate, launcher] = await Promise.all([
    'tools/linux-shipped-package-gate.mjs',
    'src-lattice/src/launcher.rs',
  ].map((file) => readFile(path.join(repository, file), 'utf8')))
  const code = launcher.match(/core\.record_unwatched_screen\(\);\s+let _ = writeln!\(std::io::stderr\(\), "([^"]+)"\);/)?.[1]
  assert.ok(code, 'the native app no longer prints its warning code')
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

test('the shipped package runtime stays outside the WebKit symlink target', async () => {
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
  const current = workflow.match(/^ +xvfb-run -a node tools\/linux-shipped-package-gate\.mjs \\$/gm) ?? []
  const native = workflow.match(/^ +bash tools\/run-in-login-session\.sh xvfb-run -a node tools\/linux-shipped-package-gate\.mjs --native \\$/gm) ?? []
  assert.equal(current.length, 4, 'the lane does not gate each shipped format and the upgrade from the previous release under a display server')
  assert.equal(native.length, 4, 'the lane does not gate each native format and the upgrade from the previous release in a login session')
  assert.equal(everyGate.length, current.length + native.length, 'the lane runs a package gate in a form this contract does not know')
  for (const format of ['deb', 'rpm', 'appimage']) {
    assert.match(workflow, new RegExp(`--format ${format}\\b`), `the lane does not gate the shipped ${format}`)
  }
  assert.match(workflow, /SESAME_RPM_PACKAGE_EVIDENCE=linux-rpm-shipped-evidence\/linux-rpm-shipped-package\.json/)
  assert.match(workflow, /SESAME_APPIMAGE_PACKAGE_EVIDENCE=linux-appimage-shipped-evidence\/linux-appimage-shipped-package\.json/)
  assert.ok(workflow.indexOf('linux-shipped-package-gate.mjs') < workflow.indexOf('prepare-linux-release-evidence.mjs'), 'the gates must run before the evidence freeze')
})

test('every tool the Tauri bundler can fetch is pinned by version and hash', async () => {
  const pins = pinnedBundleTools.x86_64
  assert.deepEqual(pins.map((pin) => pin.name).sort(), [...bundlerFetchedToolNames].sort(), 'the pin table does not cover exactly the tools the bundler fetches')
  for (const pin of pins) {
    assert.match(pin.name, /^[A-Za-z0-9._-]+$/)
    assert.match(pin.url, /^https:\/\/(github\.com|raw\.githubusercontent\.com)\//)
    assert.match(pin.sha256, /^[0-9a-f]{64}$/)
  }
  const apprun = pins.find((pin) => pin.name === 'AppRun-x86_64')
  assert.equal(apprun.url, 'https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64')
  const linuxdeploy = pins.find((pin) => pin.name.startsWith('linuxdeploy-') && pin.name.endsWith('.AppImage'))
  assert.equal(linuxdeploy.name, 'linuxdeploy-07333c6-x86_64.AppImage')
  assert.equal(linuxdeploy.url, 'https://github.com/tauri-apps/binary-releases/releases/download/linuxdeploy-07333c6/linuxdeploy-x86_64.AppImage')
  const plugin = pins.find((pin) => pin.name === 'linuxdeploy-plugin-appimage.AppImage')
  assert.equal(plugin.url, 'https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage')
  for (const pin of pins) {
    assert.doesNotMatch(pin.url, /\/releases\/download\/continuous\//, `${pin.name} comes from a rolling release whose bytes change under the pin`)
  }
  assert.match(linuxdeploy.url, /\/releases\/download\/linuxdeploy-[0-9a-f]{7}\//, 'linuxdeploy is not pinned to a commit release')
  const lock = JSON.parse(await readFile(path.join(repository, 'package-lock.json'), 'utf8'))
  assert.equal(lock.packages['node_modules/@tauri-apps/cli'].version, verifiedCliVersion, 'the pinned Linux bundling tools target a different Tauri CLI; re-verify every bundler tool name and hash')
})

test('Tauri declarations and resolved packages stay on the reviewed minor', async () => {
  const reviewedVersion = /^2\.13\.\d+$/
  const manifest = JSON.parse(await readFile(path.join(repository, 'package.json'), 'utf8'))
  const { packages } = JSON.parse(await readFile(path.join(repository, 'package-lock.json'), 'utf8'))
  for (const [section, name] of [['dependencies', '@tauri-apps/api'], ['devDependencies', '@tauri-apps/cli']]) {
    const declared = manifest[section][name]
    assert.match(declared.replace(/^\^/, ''), reviewedVersion, `package.json declares an unreviewed ${name} version`)
    assert.equal(packages[''][section][name], declared, `the lockfile declaration for ${name} differs from package.json`)
    assert.match(packages[`node_modules/${name}`].version, reviewedVersion, `the lockfile resolves an unreviewed ${name} version`)
  }
  const crates = parseCargoLock(await readFile(path.join(repository, 'src-tauri', 'Cargo.lock'), 'utf8'))
  for (const name of ['tauri', 'tauri-runtime']) {
    const versions = crates.filter((crate) => crate.name === name)
    assert.ok(versions.length, `Cargo.lock is missing ${name}`)
    for (const crate of versions) assert.match(crate.version, reviewedVersion, `Cargo.lock resolves an unreviewed ${name} version`)
  }
})

test('the verified tools occupy the cache paths read by the Linux bundler', async () => {
  const paths = {
    'AppRun-x86_64': 'AppRun-x86_64',
    'linuxdeploy-07333c6-x86_64.AppImage': 'linuxdeploy-07333c6-x86_64/linuxdeploy-07333c6-x86_64.AppImage',
    'linuxdeploy-plugin-appimage.AppImage': 'linuxdeploy-plugin-appimage-x86_64/linuxdeploy-plugin-appimage.AppImage',
  }
  const toolsDir = await mkdtemp(path.join(tmpdir(), 'sesame-bundle-tools-'))
  const originalFetch = globalThis.fetch
  try {
    for (const pin of pinnedBundleTools.x86_64) {
      const expected = path.join(toolsDir, paths[pin.name])
      const bytes = Buffer.from('fixture for ' + pin.name)
      const tool = { ...pin, sha256: digest(bytes) }
      if (pin.directory) await writeFile(path.join(toolsDir, pin.name), bytes)
      globalThis.fetch = async () => new Response(bytes)
      assert.equal((await installPinnedTool(tool, toolsDir)).downloaded, true)
      assert.deepEqual(await readFile(expected), bytes)
      globalThis.fetch = async () => assert.fail('cached tool downloaded again')
      assert.equal((await installPinnedTool(tool, toolsDir)).downloaded, false)
    }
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

test('the bundling tools are verified before the bundler can download its own', async () => {
  const source = await readFile(path.join(repository, 'tools', 'prepare-linux-bundle-tools.mjs'), 'utf8')
  assert.match(source, /createHash\('sha256'\)/)
  assert.match(source, /does not match its pinned SHA-256/)
  assert.match(source, /cargo metadata/)
  for (const workflow of ['ci.yml', 'release-linux-early-access.yml']) {
    const body = await readFile(path.join(repository, '.github', 'workflows', workflow), 'utf8')
    const prepare = body.indexOf('prepare-linux-bundle-tools.mjs')
    const build = body.indexOf('--bundles deb,rpm')
    assert.ok(prepare >= 0, `${workflow} does not run the pinned tool preparation`)
    assert.ok(prepare < build, `${workflow} must verify the bundling tools before the bundle build`)
    assert.match(body, /useLocalToolsDir":true/, `${workflow} does not keep bundling tools in the project target directory`)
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
