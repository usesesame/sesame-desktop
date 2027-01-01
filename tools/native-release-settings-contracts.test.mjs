import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { nativeReleaseSettings, requireNativeReleaseSettings, requireSettingsInProgram, settingsNoReleaseMayCarry } from './native-release-settings.mjs'
import { releasedPlatforms } from './release-app.mjs'

const releases = 'https://github.com/usesesame/sesame-desktop/releases'
const complete = {
  SESAME_API_BASE_URL: 'https://api.example.test',
  VITE_SESAME_SITE_ORIGIN: 'https://site.example.test',
  SESAME_CAPABILITY_PUBLIC_KEY: 'a'.repeat(43),
  SESAME_NATIVE_UPDATE_FRESHNESS_URL: `${releases}/download/freshness/freshness.json`,
  SESAME_UPDATE_FRESHNESS_PUBLIC_KEY: 'b'.repeat(43),
  SESAME_UPDATE_FRESHNESS_KEY_ID: 'fictional-freshness',
  SESAME_NATIVE_UPDATE_MANIFEST_URL: `${releases}/latest/download/latest.json`,
  SESAME_UPDATE_MANIFEST_URL: `${releases}/latest/download/latest.json`,
  SESAME_UPDATER_PUBLIC_KEY: `${'C'.repeat(75)}=`,
  SESAME_RELEASE_CANDIDATE_PUBLIC_KEY: 'd'.repeat(43),
  SESAME_RELEASE_CANDIDATE_KEY_ID: 'fictional-candidate',
}

const completeFor = (platform) => platform === 'linux'
  ? { ...complete, SESAME_NATIVE_UPDATE_MANIFEST_URL: `${releases}/latest/download/latest-linux.json` }
  : complete

test('a native release needs every setting whose absence the app would not report', () => {
  assert.deepEqual(Object.keys(nativeReleaseSettings('windows')).sort(), Object.keys(complete).sort())
  for (const platform of releasedPlatforms) {
    assert.doesNotThrow(() => requireNativeReleaseSettings(platform, completeFor(platform)))
    for (const name of Object.keys(nativeReleaseSettings(platform))) {
      for (const value of [undefined, '', ' ', 'http://127.0.0.1:4444/latest.json', `${complete[name]} `]) {
        assert.throws(() => requireNativeReleaseSettings(platform, { ...completeFor(platform), [name]: value }), new RegExp(`${name} is missing or malformed`), `${platform} accepted ${name}=${value}`)
      }
    }
  }
  assert.throws(() => requireNativeReleaseSettings('macos', complete), /Name the system/)
})

test('a Linux release can install its own updates and not those for Windows', () => {
  for (const name of ['SESAME_NATIVE_UPDATE_MANIFEST_URL', 'SESAME_RELEASE_CANDIDATE_PUBLIC_KEY', 'SESAME_RELEASE_CANDIDATE_KEY_ID']) {
    assert.ok(Object.hasOwn(nativeReleaseSettings('linux'), name), name)
  }
  assert.throws(() => requireNativeReleaseSettings('linux', complete), /SESAME_NATIVE_UPDATE_MANIFEST_URL/)
})

test('the update addresses can only be those of this repository', () => {
  const elsewhere = 'https://github.com/example-org/sesame-desktop/releases/latest/download/latest.json'
  for (const name of ['SESAME_NATIVE_UPDATE_MANIFEST_URL', 'SESAME_UPDATE_MANIFEST_URL', 'SESAME_NATIVE_UPDATE_FRESHNESS_URL']) {
    assert.throws(() => requireNativeReleaseSettings('windows', { ...complete, [name]: elsewhere }), new RegExp(name))
  }
})

test('a native release refuses the settings that only tests use', () => {
  assert.deepEqual(settingsNoReleaseMayCarry, ['SESAME_BROWSER_TEST_EXECUTABLE', 'SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK'])
  for (const name of settingsNoReleaseMayCarry) {
    for (const platform of releasedPlatforms) {
      assert.throws(() => requireNativeReleaseSettings(platform, { ...completeFor(platform), [name]: '' }), new RegExp(`${name} is set`))
    }
  }
})

test('the built program has to hold the settings it was built with', () => {
  const program = (left) => Buffer.from(Object.entries(complete).filter(([name]) => name !== left && !name.endsWith('_KEY_ID')).map(([, value]) => value).join('\0'))
  assert.doesNotThrow(() => requireSettingsInProgram('windows', complete, program()))
  for (const name of ['SESAME_CAPABILITY_PUBLIC_KEY', 'SESAME_UPDATER_PUBLIC_KEY', 'SESAME_RELEASE_CANDIDATE_PUBLIC_KEY', 'SESAME_NATIVE_UPDATE_FRESHNESS_URL', 'SESAME_API_BASE_URL']) {
    assert.throws(() => requireSettingsInProgram('windows', complete, program(name)), new RegExp(`does not carry ${name}`))
  }
})

test('the command line refuses an incomplete build before and after it', () => {
  const folder = mkdtempSync(path.join(tmpdir(), 'sesame-native-settings-'))
  const check = (environment, ...args) => {
    const env = { ...process.env, ...completeFor(args[0]), ...environment }
    for (const name of settingsNoReleaseMayCarry) delete env[name]
    return spawnSync(process.execPath, [path.join(import.meta.dirname, 'native-release-settings.mjs'), ...args], { encoding: 'utf8', env }).status
  }
  try {
    const program = path.join(folder, 'sesame')
    writeFileSync(program, Object.values(complete).join('\0'))
    assert.equal(check({}, 'linux'), 0)
    assert.equal(check({}, 'windows', program), 0)
    assert.equal(check({ SESAME_CAPABILITY_PUBLIC_KEY: '' }, 'linux'), 1)
    assert.equal(check({ SESAME_CAPABILITY_PUBLIC_KEY: 'e'.repeat(43) }, 'windows', program), 1)
    assert.equal(check({}), 1)
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})
