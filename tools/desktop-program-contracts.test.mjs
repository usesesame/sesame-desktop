import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { buildTestPrograms, nativeTestBuildArguments, nativeTestTarget, stageTestApp } from './build-native-test-app.mjs'
import { buildShippedPrograms, nativeBuildArguments, nativeBundleTarget, nativeLicences, nativePrograms, nativeWindowsConfig, packLinux, stageLinuxPackage } from './bundle-native-desktop.mjs'
import { appOfProgram, assertShippedProgram, assertTestProgram, tauriMarker, testBridgeMarker } from './desktop-program.mjs'

const root = path.resolve(import.meta.dirname, '..')
const read = (...parts) => readFileSync(path.join(root, ...parts), 'utf8').replaceAll('\r\n', '\n')
const program = (...markers) => Buffer.from(`\x7fELF fictional program ${markers.join(' ')} end`, 'latin1')
const services = { SESAME_API_BASE_URL: 'https://api.example.test', VITE_SESAME_SITE_ORIGIN: 'https://site.example.test' }

function withFolder(use) {
  const folder = mkdtempSync(path.join(tmpdir(), 'sesame-desktop-program-'))
  try {
    return use(folder)
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
}

function file(folder, name, bytes) {
  const target = path.join(folder, name)
  mkdirSync(path.dirname(target), { recursive: true })
  writeFileSync(target, bytes)
  return target
}

function fakeCargo(folder, markersByProgram) {
  const release = Object.entries(nativePrograms).map(([role, name]) =>
    `printf '\\177ELF fictional ${name} ${(markersByProgram[role] ?? []).join(' ')}' > "$CARGO_TARGET_DIR/release/${name}"`)
  const cargo = file(folder, 'bin/cargo', `#!/bin/sh\nset -e\nprintf '%s\\n' "$@" > "$CARGO_TARGET_DIR/arguments"\nmkdir -p "$CARGO_TARGET_DIR/release"\n${release.join('\n')}\n`)
  chmodSync(cargo, 0o755)
  const target = path.join(folder, 'target')
  mkdirSync(target)
  return { target, environment: { ...process.env, ...services, PATH: `${path.join(folder, 'bin')}${path.delimiter}${process.env.PATH}` } }
}

test('the marker of a test build is the variable both test bridges read, and only test builds compile them', () => {
  assert.match(read('src-tauri', 'src', 'desktop_e2e.rs'), new RegExp(`^const PORT_ENV: &str = "${testBridgeMarker}";$`, 'm'))
  assert.match(read('src-lattice', 'src', 'test_bridge.rs'), new RegExp(`^const PORT: &str = "${testBridgeMarker}";$`, 'm'))
  assert.match(read('src-lattice', 'src', 'main.rs'), /^#\[cfg\(feature = "test-bridge"\)\]\nmod test_bridge;$/m)
  assert.match(read('src-tauri', 'src', 'lib.rs'), /#\[cfg\((?:all\()?feature = "wdio"[^\n]*\)\]\nmod desktop_e2e;/)
  const manifest = read('src-lattice', 'Cargo.toml')
  assert.match(manifest, /^test-bridge = \[\]$/m)
  assert.equal(manifest.match(/test-bridge/g).length, 1, 'another feature turns the test bridge on')
})

test('a program that a test can drive is refused wherever it sits in what is shipped', () => withFolder((folder) => {
  const app = file(folder, 'usr/bin/sesame', program())
  file(folder, 'usr/bin/sesame-browser-host', program())
  assert.deepEqual(assertShippedProgram({ app: 'native', program: app, beside: [folder] }), { app: 'native', files: 2 })
  file(folder, 'usr/lib/helper', program(testBridgeMarker))
  assert.throws(() => assertShippedProgram({ app: 'native', program: app, beside: [folder] }), /helper can be driven by a test/)
  assert.throws(() => assertShippedProgram({ app: 'native', program: file(folder, 'sesame', program(testBridgeMarker)) }), /can be driven by a test/)
  assert.throws(() => assertShippedProgram({ app: 'native', program: file(folder, 'empty', '') }), /is not a program/)
  assert.throws(() => assertShippedProgram({ app: 'native', program: path.join(folder, 'missing') }), /ENOENT/)
}))

test('a folder that links to itself is read once and hides no test program', { skip: process.platform === 'win32' }, () => withFolder((folder) => {
  const app = file(folder, 'usr/bin/sesame', program(tauriMarker))
  file(folder, 'usr/lib/deep/loader.so', program())
  symlinkSync('.', path.join(folder, 'usr', '_s'))
  assert.deepEqual(assertShippedProgram({ app: 'tauri', program: app, beside: [folder] }), { app: 'tauri', files: 2 })
  file(folder, 'usr/lib/deep/helper', program(testBridgeMarker))
  assert.throws(() => assertShippedProgram({ app: 'tauri', program: app, beside: [folder] }), /helper can be driven by a test/)
}))

test('the program of one app is refused where the other is expected', () => withFolder((folder) => {
  const native = file(folder, 'native', program())
  const tauri = file(folder, 'tauri', program(tauriMarker))
  assert.equal(appOfProgram(program(tauriMarker)), 'tauri')
  assert.throws(() => assertShippedProgram({ app: 'tauri', program: native }), /is the native app/)
  assert.throws(() => assertShippedProgram({ app: 'native', program: tauri }), /is the tauri app/)
  assert.throws(() => assertShippedProgram({ app: '', program: native }), /Name the app/)
  assert.throws(() => assertTestProgram({ app: 'native', program: file(folder, 'test', program(tauriMarker, testBridgeMarker)) }), /is the tauri app/)
}))

test('a test build has to hold the bridge it is used for', () => withFolder((folder) => {
  assert.throws(() => assertTestProgram({ app: 'native', program: file(folder, 'sesame', program()) }), /has no test bridge/)
  assert.deepEqual(assertTestProgram({ app: 'native', program: file(folder, 'sesame', program(testBridgeMarker)) }), { app: 'native' })
}))

test('the command line gives the same answer as the check', () => withFolder((folder) => {
  const check = (...args) => spawnSync(process.execPath, [path.join(root, 'tools', 'desktop-program.mjs'), ...args], { encoding: 'utf8' })
  const shipped = file(folder, 'sesame', program())
  assert.equal(check('shipped', 'native', shipped, folder).status, 0)
  assert.equal(check('test', 'native', shipped).status, 1)
  assert.equal(check('shipped', 'tauri', shipped).status, 1)
  assert.equal(check('shipped', 'native').status, 1)
  const driven = file(folder, 'driven', program(testBridgeMarker))
  assert.equal(check('shipped', 'native', shipped, folder).status, 1)
  assert.equal(check('test', 'native', driven).status, 0)
}))

test('packaging stops when the build it made can be driven by a test', { skip: process.platform !== 'linux' }, () => {
  for (const role of Object.keys(nativePrograms)) {
    withFolder((folder) => {
      const { target, environment } = fakeCargo(folder, { [role]: [testBridgeMarker] })
      assert.throws(() => buildShippedPrograms(target, environment), /must not be shipped/, role)
    })
  }
  withFolder((folder) => {
    const { target, environment } = fakeCargo(folder, {})
    const programs = buildShippedPrograms(target, environment)
    assert.deepEqual(programs, Object.fromEntries(Object.entries(nativePrograms).map(([role, name]) => [role, path.join(target, 'release', name)])))
    const asked = readFileSync(path.join(target, 'arguments'), 'utf8').trim().split('\n')
    assert.deepEqual(asked.slice(-nativeBuildArguments.length), nativeBuildArguments)
    assert.throws(() => buildTestPrograms(target, environment), /has no test bridge/)
  })
  assert.doesNotMatch(nativeBuildArguments.join(' '), /test-bridge/)
})

test('the test build stays in its own folder and is staged under the installed names', { skip: process.platform !== 'linux' }, () => withFolder((folder) => {
  assert.notEqual(nativeTestTarget, nativeBundleTarget)
  assert.ok(!nativeTestTarget.startsWith(nativeBundleTarget) && !nativeBundleTarget.startsWith(nativeTestTarget))
  assert.deepEqual(nativeTestBuildArguments, ['--no-default-features', '--features', 'gpu,test-bridge', '--bins'])
  const { target, environment } = fakeCargo(folder, { app: [testBridgeMarker] })
  const app = stageTestApp(path.join(folder, 'app'), buildTestPrograms(target, environment))
  assert.equal(app, path.join(folder, 'app', 'sesame'))
  assert.ok(existsSync(path.join(folder, 'app', 'sesame-browser-host')))
}))

test('every native package brings the licences of what it ships', { skip: process.platform !== 'linux' }, () => withFolder((folder) => {
  const fonts = read('src-lattice', 'ui', 'src', 'assets.rs').match(/design\/fonts\/[a-z0-9-]+\.woff2/g)
  assert.equal(new Set(fonts).size, 3)
  assert.deepEqual(nativeLicences.map((name) => path.basename(name)).sort(), ['LICENSE', 'OFL-Fraunces.txt', 'OFL-SchibstedGrotesk.txt', 'OFL-SplineSansMono.txt'])
  const { resources } = nativeWindowsConfig(path.join(root, 'stage')).bundle
  for (const name of nativeLicences) assert.equal(resources[path.join(root, name)], `licenses/${path.basename(name)}`)

  const { target, environment } = fakeCargo(folder, {})
  const stage = path.join(folder, 'stage')
  stageLinuxPackage(stage, buildShippedPrograms(target, environment))
  packLinux(stage, path.join(folder, 'packages'))
  const [deb] = spawnSync('find', [path.join(folder, 'packages', 'deb'), '-name', '*.deb'], { encoding: 'utf8' }).stdout.trim().split('\n')
  const listing = spawnSync('dpkg-deb', ['-c', deb], { encoding: 'utf8' }).stdout
  for (const name of nativeLicences) assert.match(listing, new RegExp(`\\./usr/share/licenses/sesame/${path.basename(name)}\\n`))
  rmSync(path.join(stage, 'licenses'), { recursive: true })
  assert.throws(() => packLinux(stage, path.join(folder, 'packages')), /did not finish/)
}))
