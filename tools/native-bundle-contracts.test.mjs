import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { missingServiceSettings, nativeBuildArguments, nativeIcons, nativeWindowsConfig } from './bundle-native-desktop.mjs'
import { judgeVersionOrder } from './linux-shipped-package-gate.mjs'

const root = path.resolve(import.meta.dirname, '..')
const read = (...parts) => readFileSync(path.join(root, ...parts), 'utf8').replaceAll('\r\n', '\n')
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
  assert.deepEqual(Object.values(native.bundle.resources).filter((file) => !file.startsWith('licenses/')), ['cli/sesame.exe'])
  assert.ok(native.bundle.externalBin[0].endsWith('/sesame-browser-host'))
})

test('the native Windows installer brings no web engine and drops what only the current app used', () => {
  const native = nativeWindowsConfig(path.join(root, 'stage'))
  assert.deepEqual(native.bundle.windows.webviewInstallMode, { type: 'skip' })
  assert.equal(native.bundle.windows.minimumWebview2Version, undefined)
  const hooks = read('src-lattice', 'packaging', 'windows', 'hooks.nsh')
  assert.match(hooks, /^!define SESAME_NATIVE_DESKTOP\n!include "\$\{__FILEDIR__\}\\\.\.\\\.\.\\\.\.\\src-tauri\\nsis\\native-host-uninstall\.nsh"\n$/)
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

test('a package is never built without its service addresses', () => {
  const site = { VITE_SESAME_SITE_ORIGIN: 'https://site.example.test' }
  assert.deepEqual(missingServiceSettings({ ...site, SESAME_API_BASE_URL: ' ' }), ['SESAME_API_BASE_URL'])
  assert.deepEqual(missingServiceSettings({ ...site, SESAME_API_BASE_URL: 'https://api.example.test' }), [])
})

test('Linux packages use the names and files the current packages use', () => {
  const kit = read('src-lattice', 'ui', 'packaging', 'linux', 'build-packages.sh')
  for (const name of ['deb/Sesame_${VERSION}_${DEB_ARCH}.deb', 'rpm/Sesame-${VERSION}-1.${RPM_ARCH}.rpm', 'appimage/Sesame_${VERSION}_${APPIMAGE_ARCH}.AppImage']) {
    assert.ok(kit.includes(name), name)
  }
  assert.match(kit, /^Package: sesame$/m)
  assert.match(kit, /^Name: sesame$/m)
  assert.match(kit, /applications\/Sesame\.desktop/)
  assert.match(kit, /^Depends: .*\blibwayland-client0, libxkbcommon0$/m)
  for (const library of ['libwayland-client', 'libxkbcommon']) assert.ok(kit.includes(`Requires: ${library}.so.0()(64bit)`), library)
  assert.doesNotMatch(kit, /webkit|bubblewrap|xdg-dbus-proxy/i)
  for (const file of Object.values(nativeIcons)) assert.ok(existsSync(path.join(root, 'src-tauri', 'icons', file)), file)
})

test('the trial package is built with the default features, so it never becomes the installed app', { skip: process.platform !== 'linux' }, () => {
  const folder = mkdtempSync(path.join(tmpdir(), 'sesame-trial-build-'))
  try {
    const seen = path.join(folder, 'arguments')
    writeFileSync(path.join(folder, 'cargo'), `#!/bin/sh\nprintf '%s\\n' "$@" > '${seen}'\nexit 1\n`)
    chmodSync(path.join(folder, 'cargo'), 0o755)
    const build = spawnSync(process.execPath, [path.join(root, 'tools', 'package-native-desktop.mjs')], {
      encoding: 'utf8', env: { ...process.env, PATH: `${folder}${path.delimiter}${process.env.PATH}` },
    })
    assert.notEqual(build.status, 0)
    const built = readFileSync(seen, 'utf8').trim().split('\n')
    assert.ok(built.includes('build') && built.includes('src-lattice/Cargo.toml'))
    assert.deepEqual(built.filter((argument) => /^(--no-default-features|--all-features|--features|-F)/.test(argument)), [])
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
  const { scripts } = JSON.parse(read('package.json'))
  for (const name of ['desktop:lattice', 'desktop:lattice:trial']) assert.doesNotMatch(scripts[name], /features| -F/, name)
})

test('people can only switch between apps that carry the same version', () => {
  assert.equal(judgeVersionOrder({ previous: '1.2.3', candidate: '1.2.3', older: false, switching: true }).ok, true)
  assert.equal(judgeVersionOrder({ previous: '1.2.4', candidate: '1.2.3', older: false, switching: true }).ok, false)
  assert.equal(judgeVersionOrder({ previous: '1.2.2', candidate: '1.2.3', older: true, switching: true }).ok, false)
  assert.equal(judgeVersionOrder({ previous: '1.2.3', candidate: '1.2.3', older: false }).ok, false)
})

test('both apps open the profile in the same Windows folder', () => {
  const current = read('src-tauri', 'src', 'vault', 'storage.rs')
  assert.match(current, /\.app_local_data_dir\(\)[^;]*;\n\s+path\.push\("vault\.sesame"\);/)
  assert.doesNotMatch(current, /\.app_data_dir\(\)/)
  const native = read('src-lattice', 'src', 'paths.rs')
  assert.match(native, /SHGetKnownFolderPath\(&FOLDERID_LocalAppData, /)
  assert.doesNotMatch(native, /RoamingAppData/)
  const swap = read('tools', 'test-windows-app-switch.ps1')
  assert.match(swap, /\$profileFolder = Join-Path \$env:LOCALAPPDATA 'app\.usesesame\.desktop'/)
})

test('both apps read the same startup switch and cache website icons in the same place', () => {
  const launcher = read('src-lattice', 'src', 'launcher.rs')
  assert.match(launcher, /#\[cfg\(windows\)\]\n\s+let shell = shell\.with_system_startup\(sesame_lattice::startup::WindowsStartup::default\(\)\);/)
  const startup = read('src-lattice', 'src', 'startup.rs')
  assert.match(startup, /Explorer\\StartupApproved\\Run"/)
  const icons = read('src-tauri', 'src', 'adapters', 'network', 'website_icons.rs')
  assert.match(icons, /\.app_cache_dir\(\)\n\s+\.map\(\|path\| path\.join\("website-icons-v1"\)\)/)
})

test('CI swaps the two apps in both directions on Windows and Linux', () => {
  const ci = read('.github', 'workflows', 'ci.yml')
  assert.match(ci, /test-windows-app-switch\.ps1 -CurrentInstaller \$current\[0\]\.FullName -NativeInstaller \$native\[0\]\.FullName/)
  const job = ci.slice(ci.indexOf('\n  linux-app-switch:\n'), ci.indexOf('\n  desktop-linux:\n'))
  const swap = job.split('\n      - ').find((step) => step.includes('--switch'))
  assert.match(swap, /^ {10}for kind in deb rpm; do$/m)
  assert.match(swap, /--native --switch \\\n +--package "\$native" --previous "\$current"/)
  assert.match(swap, /gate\.mjs --switch \\\n +--package "\$current" --previous "\$native"/)
  const gates = job.match(/^.*node tools\/linux-shipped-package-gate\.mjs/gm)
  assert.equal(gates.length, 3)
  for (const gate of gates) assert.match(gate, /^ +bash tools\/run-in-login-session\.sh xvfb-run -a node/)
  assert.match(read('tools', 'run-in-login-session.sh'), /--property=PAMName=login/)
  assert.match(job, /name: linux-current-packages\n +path: current-packages\n/)
  assert.match(ci, /name: linux-current-packages\n +path: \|\n +src-tauri\/target\/release\/bundle\/deb\/\*\.deb\n +src-tauri\/target\/release\/bundle\/rpm\/\*\.rpm\n/)
  assert.match(ci, /^ {4}needs: \[plan, windows-rust-lint, windows-rust-test, windows-native, windows-installer, windows-app-switch\]$/m)
  assert.match(ci, /^ {4}needs: \[plan, linux-rust, linux-bundles, linux-installed, linux-app-switch\]$/m)
})

test('the packaging guide gives the reinstall command for both directions', () => {
  const guide = read('src-lattice', 'ui', 'packaging', 'README.md')
  assert.equal([...guide.matchAll(/^sudo rpm -U --replacepkgs \.\/\S+\.rpm$/gm)].length, 2)
})
