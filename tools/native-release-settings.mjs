import { readFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { INSECURE_UPDATE_SETTINGS } from './refuse-insecure-update-build.mjs'
import { releasedPlatforms } from './release-app.mjs'
import { RELEASE_REPOSITORY } from './release-evidence-lib.mjs'
import { LATEST_LINUX_MANIFEST_FILENAME, LATEST_MANIFEST_FILENAME } from './release-publish-reconcile.mjs'

const publicKey = (value) => /^[A-Za-z0-9_-]{43}$/.test(value)
const updaterKey = (value) => /^[A-Za-z0-9+/]{40,}={0,2}$/.test(value)
const keyId = (value) => /^[A-Za-z0-9._-]{1,64}$/.test(value)
const origin = (value) => URL.canParse(value) && new URL(value).protocol === 'https:' && new URL(value).origin === value
const asset = (name) => (value) => value === `https://github.com/${RELEASE_REPOSITORY}/releases/${name}`

const installsUpdates = (manifest) => ({
  SESAME_NATIVE_UPDATE_MANIFEST_URL: asset(`latest/download/${manifest}`),
  SESAME_RELEASE_CANDIDATE_PUBLIC_KEY: publicKey,
  SESAME_RELEASE_CANDIDATE_KEY_ID: keyId,
})
const everySystem = {
  SESAME_API_BASE_URL: origin,
  VITE_SESAME_SITE_ORIGIN: origin,
  SESAME_CAPABILITY_PUBLIC_KEY: publicKey,
  SESAME_NATIVE_UPDATE_FRESHNESS_URL: asset('download/freshness/freshness.json'),
  SESAME_UPDATE_FRESHNESS_PUBLIC_KEY: publicKey,
  SESAME_UPDATE_FRESHNESS_KEY_ID: keyId,
}
const settings = {
  linux: { ...everySystem, ...installsUpdates(LATEST_LINUX_MANIFEST_FILENAME) },
  windows: {
    ...everySystem,
    ...installsUpdates(LATEST_MANIFEST_FILENAME),
    SESAME_UPDATE_MANIFEST_URL: asset('latest/download/latest.json'),
    SESAME_UPDATER_PUBLIC_KEY: updaterKey,
  },
}
export const settingsNoReleaseMayCarry = ['SESAME_BROWSER_TEST_EXECUTABLE', ...INSECURE_UPDATE_SETTINGS]

export const nativeReleaseSettings = (platform) => {
  if (!releasedPlatforms.includes(platform)) throw new Error(`Name the system as ${releasedPlatforms.join(' or ')}.`)
  return settings[platform]
}

export function requireNativeReleaseSettings(platform, environment) {
  const required = Object.entries(nativeReleaseSettings(platform))
  const wrong = required.filter(([name, accepts]) => !accepts(environment[name] ?? '')).map(([name]) => name)
  if (wrong.length > 0) throw new Error(`${wrong.join(', ')} is missing or malformed, and the app would not say so.`)
  const present = settingsNoReleaseMayCarry.filter((name) => environment[name] !== undefined)
  if (present.length > 0) throw new Error(`${present.join(', ')} is set, and a release must be built without it.`)
}

export function requireSettingsInProgram(platform, environment, program) {
  requireNativeReleaseSettings(platform, environment)
  const absent = Object.entries(nativeReleaseSettings(platform))
    .filter(([name, accepts]) => accepts !== keyId && !program.includes(environment[name]))
    .map(([name]) => name)
  if (absent.length > 0) throw new Error(`The built app does not carry ${absent.join(', ')}.`)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [platform, program, ...rest] = process.argv.slice(2)
  try {
    if (!platform || rest.length > 0) throw new Error('Usage: node tools/native-release-settings.mjs <linux|windows> [built-program]')
    if (program) requireSettingsInProgram(platform, process.env, readFileSync(program))
    else requireNativeReleaseSettings(platform, process.env)
    process.stdout.write(program ? `The built ${platform} app carries every setting it needs.\n` : `Every setting the native ${platform} app needs is present.\n`)
  } catch (error) {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  }
}
