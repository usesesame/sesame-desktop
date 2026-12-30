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

test('the Windows installer replaces an installed Sesame of any version in place', () => {
  const native = nativeWindowsConfig(path.join(root, 'stage'))
  assert.equal(native.productName, 'Sesame')
  assert.equal(native.identifier, 'app.usesesame.desktop')
  assert.equal(native.version, JSON.parse(read('package.json')).version)
  const { nsis, allowDowngrades } = native.bundle.windows
  assert.equal(allowDowngrades, false)
  assert.equal(nsis.installMode, 'perMachine')
  assert.ok(nsis.template.endsWith('/src-tauri/nsis/installer.nsi'))
  assert.ok(existsSync(nsis.template) && existsSync(nsis.installerHooks))
  for (const icon of native.bundle.icon) assert.ok(existsSync(icon), icon)
  assert.deepEqual(Object.values(native.bundle.resources).filter((file) => !file.startsWith('licenses/')), ['cli/sesame.exe'])
  assert.ok(native.bundle.externalBin[0].endsWith('/sesame-browser-host'))
})

test('the Windows installer brings no web engine and drops what only the old app used', () => {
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

test('Linux packages keep the names and files that installed versions use', () => {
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

test('an upgrade only counts when the previous package is older', () => {
  assert.equal(judgeVersionOrder({ previous: '1.2.2', candidate: '1.2.3', older: true }).ok, true)
  assert.equal(judgeVersionOrder({ previous: '1.2.3', candidate: '1.2.3', older: false }).ok, false)
})

test('the app opens the Windows profile that earlier versions left behind', () => {
  const native = read('src-lattice', 'src', 'paths.rs')
  assert.match(native, /SHGetKnownFolderPath\(&FOLDERID_LocalAppData, /)
  assert.doesNotMatch(native, /RoamingAppData/)
  assert.match(read('tools', 'test-windows-update-from-old-app.ps1'), /\$profileFolder = Join-Path \$env:LOCALAPPDATA 'app\.usesesame\.desktop'/)
})

test('the app reads the startup switch and the website icons that earlier versions left behind', () => {
  assert.match(read('src-lattice', 'src', 'launcher.rs'), /#\[cfg\(windows\)\]\n\s+let shell = shell\.with_system_startup\(sesame_lattice::startup::WindowsStartup::default\(\)\);/)
  assert.match(read('src-lattice', 'src', 'startup.rs'), /Explorer\\StartupApproved\\Run"/)
  assert.match(read('src-lattice', 'src', 'paths.rs'), /^const WEBSITE_ICONS_FOLDER: &str = "website-icons-v1";$/m)
})

test('CI updates from the last release with the old interface on Windows and Linux', () => {
  const ci = read('.github', 'workflows', 'ci.yml')
  const job = (name) => ci.slice(ci.indexOf(`\n  ${name}:\n`)).split(/\n(?= {2}[\w-]+:\n)/)[1]
  for (const name of ['windows-update', 'linux-packages']) {
    assert.match(job(name), /^ {10}for tag in "\$newest" v0\.8\.2; do$/m, name)
    assert.match(job(name), /^ {10}for release in previous-release\/\*; do\n[^\0]*?tools\/test-app-update\.mjs \\\n +--previous /m, name)
  }
  assert.match(job('linux-packages'), /^ {12}for kind in deb rpm AppImage; do\n.*tools\/test-app-update\.mjs/m)
  assert.match(job('linux-packages'), /tools\/linux-shipped-package-gate\.mjs \\\n.*\\\n +--previous /)
  assert.match(job('windows-update'), /test-windows-update-from-old-app\.ps1 -PreviousInstaller \$previous\[0\]\.FullName -NewInstaller \$new\[0\]\.FullName/)
  assert.doesNotMatch(job('windows-update') + job('linux-packages'), /continue-on-error/)
  assert.match(job('desktop'), /^ {4}needs: \[plan, windows-rust-lint, windows-rust-test, windows-native, windows-installer, windows-update\]$/m)
  assert.match(job('desktop-linux'), /^ {4}needs: \[plan, linux-rust, linux-packages, linux-installed\]$/m)
  for (const gate of ci.match(/^.*node tools\/(?:linux-shipped-package-gate|test-app-update)\.mjs.*xvfb|^.*xvfb-run.*$/gm)) {
    assert.match(gate, /^ +bash tools\/run-in-login-session\.sh xvfb-run -a (?:node|npm)/)
  }
  assert.match(read('tools', 'run-in-login-session.sh'), /--property=PAMName=login/)
})

test('the packaging guide gives a command that replaces an rpm at the same version', () => {
  const guide = read('src-lattice', 'ui', 'packaging', 'README.md')
  assert.equal([...guide.matchAll(/^sudo rpm -U --replacepkgs \.\/\S+\.rpm$/gm)].length, 1)
})
