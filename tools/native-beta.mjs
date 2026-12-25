import { execFile } from 'node:child_process'
import { appendFile, copyFile, mkdir, readFile, readdir, rm, stat, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

import { nativeBetaPrefix } from './linux-shipped-package-gate.mjs'
import { RELEASE_REPOSITORY, SIGSTORE_ISSUER, assertSafeReleaseFilename, fileSha256, releaseIdentity } from './release-evidence-lib.mjs'

export const NATIVE_BETA_KIND = 'native-beta'
export const NATIVE_BETA_WORKFLOW = '.github/workflows/native-beta.yml'
export const NATIVE_BETA_REF = 'refs/heads/main'
export const nativeBetaIdentity = releaseIdentity(RELEASE_REPOSITORY, NATIVE_BETA_WORKFLOW, NATIVE_BETA_REF)
export const betaPlatforms = {
  linux: { appimage: '.AppImage', deb: '.deb', rpm: '.rpm' },
  windows: { nsis: '-setup.exe' },
}
export const settingsNoBetaMayCarry = ['SESAME_BROWSER_TEST_EXECUTABLE', 'SESAME_NATIVE_UPDATE_MANIFEST_URL', 'SESAME_NATIVE_UPDATE_FRESHNESS_URL']
export const whatGoingBackNeeds = [
  'src-tauri/sesame-core/src/profile_lock.rs',
  'src-tauri/src/adapters/platform/profile_access.rs',
  'src-tauri/sesame-app/src/carried_preferences.rs',
  'src/lib/carry-preferences.ts',
]
export const vaultFormatFile = 'src-tauri/sesame-core/src/lib.rs'

const digestPattern = /^[0-9a-f]{64}$/
const versionPattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
const formatOrder = Object.entries(betaPlatforms).flatMap(([platform, formats]) => Object.keys(formats).map((format) => `${platform}:${format}`))
const run = promisify(execFile)
const listName = (platform) => `packages-${platform}.json`
const manifestName = (version) => `sesame-${version}-${NATIVE_BETA_KIND}.release.json`
const describe = async (file) => ({ filename: path.basename(file), sha256: await fileSha256(file), bytes: (await stat(file)).size })

export function vaultFormat(source) {
  const format = source.match(/^pub const VAULT_FORMAT_VERSION: u8 = (\d+);$/m)?.[1]
  if (!format) throw new Error('The source does not state its vault format.')
  return Number(format)
}

export function judgeStart({ repository, ref, commit, version, runs, release, sourceAt }) {
  if (repository !== RELEASE_REPOSITORY || ref !== NATIVE_BETA_REF || !/^[0-9a-f]{40}$/.test(commit ?? '')) {
    throw new Error('A native beta is built only from main in usesesame/sesame-desktop.')
  }
  if (!versionPattern.test(version ?? '')) throw new Error('The version is not major.minor.patch.')
  const passed = runs.some((entry) => entry.head_sha === commit && entry.path === '.github/workflows/ci.yml' && ['push', 'merge_group'].includes(entry.event) && entry.conclusion === 'success')
  if (!passed) throw new Error(`CI has not passed for ${commit}.`)
  if (release?.tag_name !== `v${version}` || release.draft !== false || release.prerelease !== false) {
    throw new Error(`Sesame ${version} is not published yet, so a tester could not go back to it.`)
  }
  const missing = whatGoingBackNeeds.filter((file) => sourceAt(release.tag_name, file) === null)
  if (missing.length > 0) throw new Error(`The published Sesame ${version} lacks ${missing.join(', ')}, so switching is not safe yet.`)
  const [published, native] = [release.tag_name, commit].map((revision) => vaultFormat(sourceAt(revision, vaultFormatFile) ?? ''))
  if (published !== native) throw new Error(`The published app reads vault format ${published} and this one writes ${native}, so going back could fail.`)
}

export function requireBuildSettings(environment) {
  if (!/^[A-Za-z0-9_-]{43}$/.test(environment.SESAME_CAPABILITY_PUBLIC_KEY ?? '')) {
    throw new Error('SESAME_CAPABILITY_PUBLIC_KEY is missing or not a 32-byte base64url key.')
  }
  const present = settingsNoBetaMayCarry.filter((name) => environment[name] !== undefined)
  if (present.length > 0) throw new Error(`${present.join(', ')} is set, and a native beta must be built without it.`)
}

async function onlyFile(directory, ending) {
  const found = (await readdir(directory, { withFileTypes: true })).filter((entry) => entry.isFile() && entry.name.endsWith(ending))
  if (found.length !== 1) throw new Error(`Expected one ${ending} file in ${directory}, found ${found.length}.`)
  return path.join(directory, found[0].name)
}

export async function freezePackages(platform, bundleRoot, output) {
  const formats = betaPlatforms[platform]
  if (!formats) throw new Error('A native beta is built for linux or windows.')
  await mkdir(output)
  const packages = []
  for (const [format, ending] of Object.entries(formats)) {
    const source = await onlyFile(path.join(bundleRoot, format), ending)
    const target = path.join(output, `${nativeBetaPrefix}${path.basename(source)}`)
    assertSafeReleaseFilename(path.basename(target))
    await copyFile(source, target)
    packages.push({ platform, format, ...await describe(target) })
  }
  const list = path.join(output, listName(platform))
  await writeFile(list, `${JSON.stringify(packages, null, 2)}\n`)
  return fileSha256(list)
}

function checkFile(record, label) {
  assertSafeReleaseFilename(record?.filename, `${label} filename`)
  if (!digestPattern.test(record.sha256 ?? '') || !Number.isSafeInteger(record.bytes) || record.bytes <= 0) {
    throw new Error(`The ${label} record is invalid.`)
  }
}

export function validateNativeBetaManifest(manifest) {
  if (manifest?.schemaVersion !== 1 || manifest.product !== 'Sesame' || manifest.releaseKind !== NATIVE_BETA_KIND || manifest.architecture !== 'x86_64' || !versionPattern.test(manifest.version ?? '')) {
    throw new Error('The native beta manifest identity is invalid.')
  }
  const { source, sigstore } = manifest
  if (source?.repository !== RELEASE_REPOSITORY || source.workflow !== NATIVE_BETA_WORKFLOW || source.ref !== NATIVE_BETA_REF || !/^[0-9a-f]{40}$/.test(source.commit ?? '')) {
    throw new Error('The native beta manifest does not come from the native beta workflow on main.')
  }
  if (sigstore?.issuer !== SIGSTORE_ISSUER || sigstore.certificateIdentity !== nativeBetaIdentity) {
    throw new Error('The native beta manifest names another signer.')
  }
  const packages = Array.isArray(manifest.packages) ? manifest.packages : []
  if (JSON.stringify(packages.map(({ platform, format }) => `${platform}:${format}`)) !== JSON.stringify(formatOrder)) {
    throw new Error(`The native beta manifest must carry exactly ${formatOrder.join(', ')}.`)
  }
  for (const record of packages) {
    checkFile(record, record.format)
    if (!record.filename.startsWith(nativeBetaPrefix) || !record.filename.endsWith(betaPlatforms[record.platform][record.format])) {
      throw new Error(`${record.filename} is not named as a native beta ${record.format}.`)
    }
    if (!record.filename.includes(manifest.version)) throw new Error(`${record.filename} does not carry version ${manifest.version}.`)
  }
  checkFile(manifest.sbom, 'SBOM')
  const names = [...packages, manifest.sbom].map((record) => record.filename)
  if (new Set(names).size !== names.length) throw new Error('The native beta manifest repeats a file.')
  return manifest
}

async function requireExactFiles(directory, expected) {
  const entries = await readdir(directory, { withFileTypes: true })
  const actual = entries.map((entry) => entry.isFile() ? entry.name : `${entry.name}/`).sort()
  if (JSON.stringify(actual) !== JSON.stringify([...expected].sort())) {
    throw new Error(`The native beta folder holds ${actual.join(', ')} instead of ${[...expected].sort().join(', ')}.`)
  }
}

async function requireBytes(directory, record) {
  const actual = await describe(path.join(directory, record.filename))
  if (actual.sha256 !== record.sha256 || actual.bytes !== record.bytes) throw new Error(`${record.filename} changed after it was built.`)
}

export async function assembleNativeBeta(directory, { version, commit, digests }) {
  const packages = []
  for (const platform of Object.keys(betaPlatforms)) {
    const list = path.join(directory, listName(platform))
    if (!digestPattern.test(digests[platform] ?? '') || await fileSha256(list) !== digests[platform]) {
      throw new Error(`The ${platform} package list is not the one the build job wrote.`)
    }
    packages.push(...JSON.parse(await readFile(list, 'utf8')))
  }
  const sbom = await describe(path.join(directory, `sesame-native-${version}.cdx.json`))
  if (sbom.sha256 !== digests.sbom) throw new Error('The SBOM is not the one the audit read.')
  const manifest = validateNativeBetaManifest({
    schemaVersion: 1,
    product: 'Sesame',
    releaseKind: NATIVE_BETA_KIND,
    version,
    architecture: 'x86_64',
    source: { repository: RELEASE_REPOSITORY, workflow: NATIVE_BETA_WORKFLOW, ref: NATIVE_BETA_REF, commit },
    packages,
    sbom,
    sigstore: { issuer: SIGSTORE_ISSUER, certificateIdentity: nativeBetaIdentity },
  })
  await requireExactFiles(directory, [...Object.keys(betaPlatforms).map(listName), sbom.filename, ...packages.map((record) => record.filename)])
  for (const record of packages) await requireBytes(directory, record)
  for (const platform of Object.keys(betaPlatforms)) await rm(path.join(directory, listName(platform)))
  await writeFile(path.join(directory, manifestName(version)), `${JSON.stringify(manifest, null, 2)}\n`)
  return manifest
}

const signedFiles = (manifest) => [...manifest.packages.map((record) => record.filename), manifestName(manifest.version)]

export async function signNativeBeta(directory, version, cosign) {
  const manifest = validateNativeBetaManifest(JSON.parse(await readFile(path.join(directory, manifestName(version)), 'utf8')))
  for (const file of signedFiles(manifest)) {
    const blob = path.join(directory, file)
    await cosign(['sign-blob', '--yes', blob, '--bundle', `${blob}.sigstore.json`])
  }
}

export async function verifyNativeBeta(directory, { version, commit }, cosign) {
  const manifest = validateNativeBetaManifest(JSON.parse(await readFile(path.join(directory, manifestName(version)), 'utf8')))
  if (manifest.version !== version || manifest.source.commit !== commit) throw new Error('The native beta manifest describes another build.')
  const signed = signedFiles(manifest)
  await requireExactFiles(directory, [manifest.sbom.filename, ...signed, ...signed.map((file) => `${file}.sigstore.json`)])
  for (const record of [...manifest.packages, manifest.sbom]) await requireBytes(directory, record)
  for (const file of signed) {
    const blob = path.join(directory, file)
    await cosign(['verify-blob', blob, '--bundle', `${blob}.sigstore.json`, '--certificate-identity', nativeBetaIdentity, '--certificate-oidc-issuer', SIGSTORE_ISSUER])
  }
  return manifest
}

const runCosign = (args) => run('cosign', args, { windowsHide: true })

async function readSourceAt(revisions) {
  const files = new Map()
  for (const revision of revisions) {
    for (const file of [...whatGoingBackNeeds, vaultFormatFile]) {
      const listed = (await run('git', ['ls-tree', '--name-only', revision, '--', file])).stdout.trim()
      files.set(`${revision}:${file}`, listed === file ? (await run('git', ['show', `${revision}:${file}`], { maxBuffer: 16 * 1024 * 1024 })).stdout : null)
    }
  }
  return (revision, file) => files.get(`${revision}:${file}`)
}

async function main([command, ...args]) {
  const environment = process.env
  const { version } = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'))
  const commit = environment.GITHUB_SHA
  if (command === 'gate') {
    const api = async (route) => JSON.parse((await run('gh', ['api', `repos/${RELEASE_REPOSITORY}/${route}`], { maxBuffer: 16 * 1024 * 1024 })).stdout)
    const { workflow_runs: runs } = await api(`actions/workflows/ci.yml/runs?head_sha=${commit}&status=success`)
    const release = await api(`releases/tags/v${version}`).catch((error) => {
      if (/HTTP 404/.test(error.stderr ?? '')) return null
      throw error
    })
    judgeStart({ repository: environment.GITHUB_REPOSITORY, ref: environment.GITHUB_REF, commit, version, runs, release, sourceAt: await readSourceAt(release ? [`v${version}`, commit] : []) })
  } else if (command === 'settings') {
    requireBuildSettings(environment)
  } else if (command === 'freeze') {
    const digest = await freezePackages(args[0], path.resolve(args[1]), path.resolve(args[2]))
    await appendFile(environment.GITHUB_OUTPUT, `packages=${digest}\n`)
  } else if (command === 'assemble') {
    const digests = { linux: environment.LINUX_PACKAGES, windows: environment.WINDOWS_PACKAGES, sbom: environment.SBOM_SHA256 }
    await assembleNativeBeta(path.resolve(args[0]), { version, commit, digests })
  } else if (command === 'sign') {
    await signNativeBeta(path.resolve(args[0]), version, runCosign)
  } else if (command === 'verify') {
    await verifyNativeBeta(path.resolve(args[0]), { version, commit }, runCosign)
  } else {
    throw new Error('Usage: node tools/native-beta.mjs gate | settings | freeze <linux|windows> <bundle-directory> <output> | assemble <directory> | sign <directory> | verify <directory>')
  }
  process.stdout.write(`Native beta ${version}: ${command} passed.\n`)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).catch((error) => {
    process.stderr.write(`${error.message ?? error}\n`)
    process.exitCode = 1
  })
}
