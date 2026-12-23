import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import path from 'node:path'
import test from 'node:test'

import { nativeBuildArguments, nativeIcons, nativeWindowsConfig } from './bundle-native-desktop.mjs'
import { judgeVersionOrder } from './linux-shipped-package-gate.mjs'

const root = path.resolve(import.meta.dirname, '..')
const read = (...parts) => readFileSync(path.join(root, ...parts), 'utf8')
const tauri = JSON.parse(read('src-tauri', 'tauri.conf.json'))

test('the native Windows installer replaces the current one in place', () => {
  const native = nativeWindowsConfig(path.join(root, 'stage'))
  for (const key of ['productName', 'version', 'identifier']) assert.equal(native[key], tauri[key], key)
  const { nsis, allowDowngrades } = native.bundle.windows
  assert.equal(allowDowngrades, tauri.bundle.windows.allowDowngrades)
  assert.equal(nsis.installMode, tauri.bundle.windows.nsis.installMode)
  assert.ok(nsis.template.endsWith(`/src-tauri/${tauri.bundle.windows.nsis.template}`))
  assert.ok(existsSync(nsis.template) && existsSync(nsis.installerHooks))
  for (const icon of native.bundle.icon) assert.ok(existsSync(icon), icon)
  assert.deepEqual(Object.values(native.bundle.resources), ['cli/sesame.exe'])
  assert.ok(native.bundle.externalBin[0].endsWith('/sesame-browser-host'))
})

test('the native Windows installer brings no web engine and drops what only the current app used', () => {
  const native = nativeWindowsConfig(path.join(root, 'stage'))
  assert.deepEqual(native.bundle.windows.webviewInstallMode, { type: 'skip' })
  assert.equal(native.bundle.windows.minimumWebview2Version, undefined)
  const hooks = read('src-lattice', 'packaging', 'windows', 'hooks.nsh')
  assert.match(hooks, /^!define SESAME_NATIVE_DESKTOP\n!include "\$\{__FILEDIR__\}\/\.\.\/\.\.\/\.\.\/src-tauri\/nsis\/native-host-uninstall\.nsh"\n$/)
  const shared = read('src-tauri', 'nsis', 'native-host-uninstall.nsh')
  assert.match(shared, /!ifdef SESAME_NATIVE_DESKTOP\n\s+Delete "\$INSTDIR\\verify-updater-artifact\.exe"\n\s+!endif/)
})

test('packages carry the installed edition and never the trial', () => {
  assert.deepEqual(nativeBuildArguments, ['--no-default-features', '--features', 'gpu', '--bins'])
  const manifest = read('src-lattice', 'Cargo.toml')
  assert.match(manifest, /^default = \["gpu", "trial"\]$/m)
  assert.match(manifest, /^trial = \["sesame-platform\/trial"\]$/m)
  assert.match(read('tools', 'bundle-native-desktop.mjs'), /target-feature=\+crt-static/)
})

test('Linux packages use the names and files the current packages use', () => {
  const kit = read('src-lattice', 'ui', 'packaging', 'linux', 'build-packages.sh')
  for (const name of ['deb/Sesame_${VERSION}_${DEB_ARCH}.deb', 'rpm/Sesame-${VERSION}-1.${RPM_ARCH}.rpm', 'appimage/Sesame_${VERSION}_${APPIMAGE_ARCH}.AppImage']) {
    assert.ok(kit.includes(name), name)
  }
  assert.match(kit, /^Package: sesame$/m)
  assert.match(kit, /^Name: sesame$/m)
  assert.match(kit, /applications\/Sesame\.desktop/)
  assert.doesNotMatch(kit, /webkit|bubblewrap|xdg-dbus-proxy/i)
  for (const file of Object.values(nativeIcons)) assert.ok(existsSync(path.join(root, 'src-tauri', 'icons', file)), file)
})

test('people can only switch between apps that carry the same version', () => {
  assert.equal(judgeVersionOrder({ previous: '1.2.3', candidate: '1.2.3', older: false, switching: true }).ok, true)
  assert.equal(judgeVersionOrder({ previous: '1.2.4', candidate: '1.2.3', older: false, switching: true }).ok, false)
  assert.equal(judgeVersionOrder({ previous: '1.2.2', candidate: '1.2.3', older: true, switching: true }).ok, false)
  assert.equal(judgeVersionOrder({ previous: '1.2.3', candidate: '1.2.3', older: false }).ok, false)
})

test('CI swaps the two apps in both directions on Windows and Linux', () => {
  const ci = read('.github', 'workflows', 'ci.yml')
  assert.match(ci, /test-windows-app-switch\.ps1 -CurrentInstaller \$current\[0\]\.FullName -NativeInstaller \$native\[0\]\.FullName/)
  assert.equal([...ci.matchAll(/--switch/g)].length, 2)
  assert.match(ci, /^ {4}needs: \[windows-rust-lint, windows-rust-test, windows-native, windows-installer, windows-app-switch\]$/m)
  assert.match(ci, /^ {4}needs: \[linux-rust, linux-bundles, linux-installed, linux-app-switch\]$/m)
})
