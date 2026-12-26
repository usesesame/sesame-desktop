import { createHash } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { chosenAppsFile, desktopApps, readChosenApps } from './release-app.mjs'
import { RELEASE_WORKFLOW, releaseIdentity, stableJSON } from './release-evidence-lib.mjs'

export const repositoryRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
export const POLICY_PATH = 'tools/vault-compatibility-policy.json'
export const FIXTURE_MANIFEST_PATH = 'src-tauri/sesame-core/tests/fixtures/compatibility/manifest.json'
export const MATRIX_SCHEMA = 'sesame.vault-compatibility-matrix/1'
export const RUN_SCHEMA = 'sesame.vault-compatibility-installed-run/1'
export const EVIDENCE_SCHEMA = 'sesame.vault-compatibility-evidence/1'
export const SUPPORTED_PLATFORMS = ['linux', 'windows']
export const TEST_BUILD_KINDS = { native: 'native-test-bridge-build', tauri: 'tauri-wdio-test-build' }
export const TEST_BUILD_CONFIGURATION_FILES = [
  chosenAppsFile.split(path.sep).join('/'),
  'src-lattice/Cargo.toml',
  'src-lattice/Cargo.lock',
  'src-lattice/ui/Cargo.toml',
  'src-tauri/tauri.conf.json',
  'src-tauri/tauri.wdio.conf.json',
  'src-tauri/Cargo.toml',
  'src-tauri/Cargo.lock',
  'package-lock.json',
]

const sha256Pattern = /^[0-9a-f]{64}$/
const commitPattern = /^[0-9a-f]{40}$/
const runIdPattern = /^[0-9]{1,20}$/
const architectures = ['x86_64', 'aarch64']
const candidateFields = [
  ['version', 'version'],
  ['commit', 'commit'],
  ['configurationSha256', 'build configuration'],
  ['workflowIdentity', 'workflow'],
  ['workflowRunId', 'workflow run'],
]
const platformBuildFields = [
  ['architecture', 'architecture'],
  ['buildKind', 'build kind'],
  ['binarySha256', 'binary digest'],
]
const requiredRestoreSteps = [
  'create_vault',
  'restore_backup.locked',
  'active_vault.unchanged_after_locked_refusal',
  'restore_backup.without_presence',
  'active_vault.unchanged_after_presence_refusal',
  'restore_backup.different_vault',
  'active_vault.unchanged_after_refusal',
  'delete_local_vault',
  'restore_backup.fresh',
  'unlock.password',
  'backup.restored',
  'verify.restored_backup',
  'restore_backup.same_vault',
  'safety_backup.same_vault',
]
const requiredRestartSteps = ['restart.unlock.password', 'restart.unlock.recovery_kit']

const requireCondition = (condition, message) => {
  if (!condition) throw new Error(message)
}

export const sha256 = (value) => createHash('sha256').update(value).digest('hex')

const readRepositoryFile = (root, relativePath) => readFile(path.join(root, relativePath), 'utf8')

export function parseFormatConstants({ migrationSource, coreSource }) {
  const minimum = migrationSource.match(/pub const MIN_SUPPORTED_VAULT_FORMAT: u8 = (\d+);/)
  const current = coreSource.match(/pub const VAULT_FORMAT_VERSION: u8 = (\d+);/)
  requireCondition(minimum, 'MIN_SUPPORTED_VAULT_FORMAT is not declared in migration.rs.')
  requireCondition(current, 'VAULT_FORMAT_VERSION is not declared in lib.rs.')
  return { minimumSupportedFormat: Number(minimum[1]), currentFormat: Number(current[1]) }
}

export async function loadCompatibilityPolicy(root = repositoryRoot) {
  const policy = JSON.parse(await readRepositoryFile(root, POLICY_PATH))
  requireCondition(policy?.schema === 'sesame.vault-compatibility-policy/1', 'The vault compatibility policy has the wrong schema.')
  requireCondition(Array.isArray(policy.platforms) && policy.platforms.length > 0, 'The vault compatibility policy must name at least one platform.')
  for (const platform of policy.platforms) {
    requireCondition(SUPPORTED_PLATFORMS.includes(platform), `The vault compatibility policy names an unknown platform: ${platform}.`)
  }
  const decision = policy.minimumFormatDecision
  requireCondition(decision?.status === 'recorded', 'The minimum supported vault format needs a recorded decision.')
  requireCondition(typeof decision.recordedBy === 'string' && decision.recordedBy.length > 0, 'The compatibility decision must name who recorded it.')
  requireCondition(typeof decision.date === 'string' && !Number.isNaN(Date.parse(decision.date)), 'The compatibility decision must carry a date.')
  requireCondition(typeof decision.note === 'string' && decision.note.length > 0, 'The compatibility decision must carry a note.')
  requireCondition(typeof policy.rollback === 'string' && policy.rollback.length > 0, 'The compatibility policy must carry the rollback rule for a vault this release upgraded.')
  return policy
}

export async function computeTestBuildConfigurationDigest(root = repositoryRoot) {
  const files = {}
  for (const file of TEST_BUILD_CONFIGURATION_FILES) files[file] = sha256(await readFile(path.join(root, file)))
  return sha256(stableJSON(files))
}

export async function describeTestBuildIdentity(root = repositoryRoot, environment = process.env) {
  const workflowReference = environment.GITHUB_WORKFLOW_REF?.trim()
  return {
    version: JSON.parse(await readRepositoryFile(root, 'package.json')).version,
    commit: environment.GITHUB_SHA?.trim() || null,
    configurationSha256: await computeTestBuildConfigurationDigest(root),
    workflowIdentity: workflowReference ? `https://github.com/${workflowReference}` : null,
    workflowRunId: environment.GITHUB_RUN_ID?.trim() || null,
  }
}

export function assertReleaseCandidate(candidate) {
  requireCondition(typeof candidate?.version === 'string' && candidate.version.length > 0, 'The release candidate has no version.')
  requireCondition(commitPattern.test(candidate.commit ?? ''), 'The release candidate has no source commit.')
  requireCondition(sha256Pattern.test(candidate.configurationSha256 ?? ''), 'The release candidate has no build configuration digest.')
  requireCondition(typeof candidate.workflowIdentity === 'string' && candidate.workflowIdentity.length > 0, 'The release candidate has no workflow identity.')
  requireCondition(runIdPattern.test(candidate.workflowRunId ?? ''), 'The release candidate has no workflow run.')
  for (const platform of SUPPORTED_PLATFORMS) {
    requireCondition(desktopApps.includes(candidate.apps?.[platform]), `The release candidate does not name its app for ${platform}.`)
  }
  return candidate
}

export async function loadReleaseCandidate(root = repositoryRoot, environment = process.env) {
  const required = (name) => {
    const value = environment[name]?.trim()
    requireCondition(value, `${name} is required to bind the vault compatibility evidence to the release candidate.`)
    return value
  }
  const identity = await describeTestBuildIdentity(root, {})
  const repository = required('GITHUB_REPOSITORY')
  const ref = required('GITHUB_REF')
  requireCondition(ref === `refs/tags/v${identity.version}`, `The workflow ref ${ref} is not the tag for version ${identity.version}.`)
  return assertReleaseCandidate({
    ...identity,
    commit: required('GITHUB_SHA'),
    workflowIdentity: releaseIdentity(repository, RELEASE_WORKFLOW, ref),
    workflowRunId: required('GITHUB_RUN_ID'),
    apps: readChosenApps(root),
  })
}

export async function loadFixtureManifest(root = repositoryRoot) {
  const bytes = await readFile(path.join(root, FIXTURE_MANIFEST_PATH))
  const manifest = JSON.parse(bytes.toString('utf8'))
  requireCondition(manifest.corpusSchema === 'sesame.compatibility-corpus/1', 'The fixture manifest is not a Sesame compatibility corpus.')
  return { manifest, bytes, sha256: sha256(bytes) }
}

export async function buildCompatibilityMatrix(root = repositoryRoot) {
  const [{ manifest, sha256: fixtureManifestSha256 }, policy, migrationSource, coreSource] = await Promise.all([
    loadFixtureManifest(root),
    loadCompatibilityPolicy(root),
    readRepositoryFile(root, 'src-tauri/sesame-core/src/migration.rs'),
    readRepositoryFile(root, 'src-tauri/sesame-core/src/lib.rs'),
  ])
  const { minimumSupportedFormat, currentFormat } = parseFormatConstants({ migrationSource, coreSource })
  const fixturesById = new Map(manifest.fixtures.map((fixture) => [fixture.id, fixture]))
  const fixtureByWriterTag = new Map(manifest.fixtures.map((fixture) => [fixture.writerTag, fixture]))

  const publishedVersions = []
  for (const version of manifest.publishedVersions) {
    const fixture = fixtureByWriterTag.get(version.tag)
    requireCondition(fixture, `Published release ${version.tag} has no genuine writer fixture.`)
    publishedVersions.push({
      tag: version.tag,
      commit: version.commit,
      fixtureId: fixture.id,
      fixtureFileName: fixture.fileName,
      fixtureDigestSha256: fixture.digestSha256,
      formatVersion: fixture.formatVersion,
    })
  }

  const provenFormats = []
  for (const record of manifest.provenFormats) {
    requireCondition(Array.isArray(record.fixtures) && record.fixtures.length > 0, `Proven format ${record.format} names no fixtures.`)
    for (const fixtureId of record.fixtures) {
      requireCondition(fixturesById.has(fixtureId), `Proven format ${record.format} names missing fixture ${fixtureId}.`)
    }
    provenFormats.push({ formats: [record.format], status: 'proven', fixtureIds: [...record.fixtures] })
  }

  const unprovenFormats = []
  for (const record of manifest.unprovenFormats) {
    requireCondition(Array.isArray(record.formats) && record.formats.length > 0, 'An unproven format record names no formats.')
    requireCondition(record.decision?.readersRetained === true, `Formats ${record.formats.join(', ')} do not retain their readers.`)
    requireCondition(record.recoveryPath?.status === 'approvedUnprovenRecovery', `Formats ${record.formats.join(', ')} need an approved recovery path.`)
    unprovenFormats.push({
      formats: [...record.formats].sort((left, right) => left - right),
      status: 'unprovenRecovery',
      readersRetained: true,
      recoveryPathStatus: record.recoveryPath.status,
    })
  }

  const matrix = {
    schema: MATRIX_SCHEMA,
    product: 'Sesame',
    fixtureManifest: FIXTURE_MANIFEST_PATH,
    fixtureManifestSha256,
    minimumSupportedFormat,
    currentFormat,
    platforms: [...policy.platforms],
    rollback: policy.rollback,
    publishedVersions,
    formats: [...provenFormats, ...unprovenFormats].sort((left, right) => left.formats[0] - right.formats[0]),
  }
  assertCompatibilityPolicy(matrix, policy)
  return { matrix, matrixDigest: matrixDigest(matrix), policy }
}

export function matrixDigest(matrix) {
  return sha256(stableJSON(matrix))
}

export function assertCompatibilityPolicy(matrix, policy) {
  requireCondition(matrix.schema === MATRIX_SCHEMA, 'The compatibility matrix has the wrong schema.')
  requireCondition(Number.isInteger(matrix.minimumSupportedFormat) && matrix.minimumSupportedFormat >= 1, 'The compatibility matrix has no valid minimum supported format.')
  requireCondition(Number.isInteger(matrix.currentFormat) && matrix.currentFormat >= matrix.minimumSupportedFormat, 'The compatibility matrix has no valid current format.')
  requireCondition(
    matrix.minimumSupportedFormat === policy.minimumSupportedFormat,
    `The minimum supported vault format is ${matrix.minimumSupportedFormat}, but the recorded decision covers ${policy.minimumSupportedFormat}. Record the compatibility decision in ${POLICY_PATH} before raising the minimum supported format.`,
  )
  requireCondition(matrix.fixtureManifestSha256 && sha256Pattern.test(matrix.fixtureManifestSha256), 'The compatibility matrix has no fixture manifest digest.')
  requireCondition(typeof matrix.rollback === 'string' && matrix.rollback.length > 0, 'The compatibility matrix must carry the rollback rule for a vault this release upgraded.')
  requireCondition(matrix.publishedVersions.length > 0, 'The compatibility matrix has no published releases.')

  const proven = new Map()
  const unproven = new Map()
  for (const record of matrix.formats) {
    requireCondition(Array.isArray(record.formats) && record.formats.length > 0, 'A compatibility format record names no formats.')
    for (const format of record.formats) {
      requireCondition(Number.isInteger(format) && format >= 1, 'A compatibility format record contains an invalid format number.')
      if (record.status === 'proven') {
        requireCondition(Array.isArray(record.fixtureIds) && record.fixtureIds.length > 0, `Format ${format} is marked proven without a fixture.`)
        proven.set(format, record.fixtureIds)
      } else if (record.status === 'unprovenRecovery') {
        requireCondition(record.readersRetained === true, `Format ${format} has no retained reader and no fixture.`)
        unproven.set(format, record)
      } else {
        throw new Error(`A compatibility format record uses an unknown status: ${record.status}.`)
      }
    }
  }
  const fixtureIds = new Set(matrix.publishedVersions.map((version) => version.fixtureId))
  for (const [format, ids] of proven) {
    for (const id of ids) requireCondition(fixtureIds.has(id), `Format ${format} names fixture ${id}, which is not a published release fixture.`)
  }
  const newestPublishedFormat = Math.max(...matrix.publishedVersions.map((version) => version.formatVersion))
  requireCondition(
    matrix.currentFormat <= newestPublishedFormat + 1,
    `The current format ${matrix.currentFormat} skips past format ${newestPublishedFormat + 1}. A release may introduce only the format after the newest published one.`,
  )
  const newestReadFormat = Math.min(matrix.currentFormat, newestPublishedFormat)
  for (let format = matrix.minimumSupportedFormat; format <= newestReadFormat; format += 1) {
    requireCondition(
      proven.has(format) || unproven.has(format),
      `Format ${format} is inside the supported range but has no genuine writer fixture and no recorded recovery path.`,
    )
  }
  requireCondition(
    proven.has(newestReadFormat),
    matrix.currentFormat > newestPublishedFormat
      ? `The newest published format ${newestPublishedFormat} has no genuine writer fixture, so the upgrade to format ${matrix.currentFormat} is unproven.`
      : `The current format ${matrix.currentFormat} has no genuine writer fixture.`,
  )
  return matrix
}

export function assertRetainedReaderLabels({ coreSource, matrix }) {
  const hasLegacyLabel = /pub const LEGACY_PAYLOAD_AAD: &\[u8\] = b"[^"]+";/.test(coreSource)
  const hasLegacyArm = /\(2\.\.=8, true\)\s*=>\s*Ok\(LEGACY_PAYLOAD_AAD\)/.test(coreSource)
  const hasFormat9Label = /pub const FORMAT_9_PAYLOAD_AAD: &\[u8\] = b"[^"]+";/.test(coreSource)
  const hasFormat9Arm = /\(9, true\)\s*=>\s*Ok\(FORMAT_9_PAYLOAD_AAD\)/.test(coreSource)
  if (matrix.minimumSupportedFormat <= 8) {
    requireCondition(hasLegacyLabel && hasLegacyArm, 'Formats 2 through 8 stay inside the supported range, but their exact authentication label is gone from payload_aad_for_file.')
  }
  if (matrix.minimumSupportedFormat <= 9) {
    requireCondition(hasFormat9Label && hasFormat9Arm, 'Format 9 stays inside the supported range, but its exact authentication label is gone from payload_aad_for_file.')
  }
  if (matrix.minimumSupportedFormat <= 10 && matrix.currentFormat > 10) {
    const hasFormat10Labels = /pub const FORMAT_10_PAYLOAD_AAD: &\[u8\] =\s*b"sesame:vault-payload:format:10:setup:complete";/.test(coreSource)
      && /pub const FORMAT_10_PENDING_SETUP_PAYLOAD_AAD: &\[u8\] =\s*b"sesame:vault-payload:format:10:setup:pending";/.test(coreSource)
    const hasFormat10Arms = /\(10, true\)\s*=>\s*Ok\(FORMAT_10_PAYLOAD_AAD\)/.test(coreSource)
      && /\(10, false\)\s*=>\s*Ok\(FORMAT_10_PENDING_SETUP_PAYLOAD_AAD\)/.test(coreSource)
    requireCondition(hasFormat10Labels && hasFormat10Arms, 'Format 10 stays inside the supported range, but its exact authentication labels are gone from payload_aad_for_file.')
  }
  return coreSource
}

export function assertInstalledRun(run, { matrix, policy, matrixDigest: expectedMatrixDigest, candidate }) {
  assertReleaseCandidate(candidate)
  requireCondition(run?.schema === RUN_SCHEMA, 'An installed-app run record has the wrong schema.')
  requireCondition(policy.platforms.includes(run.platform), `An installed-app run names an unapproved platform: ${run.platform}.`)
  requireCondition(architectures.includes(run.architecture), `An installed-app run names an unknown architecture: ${run.architecture}.`)
  requireCondition(run.matrixDigest === expectedMatrixDigest, 'An installed-app run does not match the current compatibility matrix.')
  requireCondition(run.fixtureManifestSha256 === matrix.fixtureManifestSha256, 'An installed-app run does not match the current fixture manifest.')
  requireCondition(sha256Pattern.test(run.binarySha256 ?? ''), 'An installed-app run does not record the tested binary digest.')
  requireCondition(run.buildKind === TEST_BUILD_KINDS[candidate.apps[run.platform]], `The installed-app gate only counts a full app build with the test bridge of the ${candidate.apps[run.platform]} app on ${run.platform}.`)
  for (const [field, label] of candidateFields) {
    requireCondition(run[field] === candidate[field], `The ${run.platform} ${run.fixtureId} run records a different ${label} than the release candidate.`)
  }
  requireCondition(run.result === 'passed' && run.skipped !== true, `The ${run.platform} ${run.fixtureId} installed-app run did not pass.`)
  const version = matrix.publishedVersions.find((entry) => entry.fixtureId === run.fixtureId)
  requireCondition(version, `An installed-app run names an unknown fixture: ${run.fixtureId}.`)
  requireCondition(run.fixtureSha256 === version.fixtureDigestSha256, `The ${run.fixtureId} run did not test the recorded fixture bytes.`)
  for (const [phase, requiredSteps] of [['restore', requiredRestoreSteps], ['restart', requiredRestartSteps]]) {
    const report = run.phases?.[phase]
    requireCondition(report && report.failed === 0 && report.passed > 0, `The ${run.fixtureId} ${phase} phase has no passing result.`)
    for (const step of requiredSteps) {
      const recorded = (report.steps ?? []).find((entry) => entry.name === step)
      requireCondition(recorded?.ok === true, `The ${run.fixtureId} ${phase} phase did not pass ${step}.`)
    }
  }
  return run
}

const fixtureBuild = (run) => ({
  version: run.version,
  commit: run.commit,
  configurationSha256: run.configurationSha256,
  workflowIdentity: run.workflowIdentity,
  workflowRunId: run.workflowRunId,
  architecture: run.architecture,
  buildKind: run.buildKind,
  binarySha256: run.binarySha256,
})

export function mergeInstalledEvidence({ runs, reportDigests = {}, matrix, policy, matrixDigest: expectedMatrixDigest, candidate }) {
  const verified = runs.map((run) => assertInstalledRun(run, { matrix, policy, matrixDigest: expectedMatrixDigest, candidate }))
  const seen = new Set()
  for (const run of verified) {
    const key = `${run.platform}:${run.fixtureId}`
    requireCondition(!seen.has(key), `The vault compatibility gate received two installed-app runs for ${key}.`)
    seen.add(key)
  }
  const platforms = []
  for (const platform of policy.platforms) {
    const platformRuns = verified.filter((run) => run.platform === platform)
    requireCondition(platformRuns.length > 0, `The vault compatibility gate has no installed-app evidence for ${platform}.`)
    for (const [field, label] of platformBuildFields) {
      requireCondition(
        platformRuns.every((run) => run[field] === platformRuns[0][field]),
        `The ${platform} installed-app runs mix ${label} values. Every fixture must run against one test build.`,
      )
    }
    const fixtures = matrix.publishedVersions.map((version) => {
      const run = platformRuns.find((entry) => entry.fixtureId === version.fixtureId)
      requireCondition(run, `The ${platform} installed-app evidence is missing fixture ${version.fixtureId}.`)
      return {
        id: run.fixtureId,
        digestSha256: run.fixtureSha256,
        restoreSteps: run.phases.restore.passed,
        restartSteps: run.phases.restart.passed,
        build: fixtureBuild(run),
        reportSha256: reportDigests[`${platform}:${run.fixtureId}`] ?? sha256(stableJSON(run)),
        startedAt: run.startedAt,
        finishedAt: run.finishedAt,
      }
    })
    platforms.push({
      platform,
      architecture: platformRuns[0].architecture,
      version: platformRuns[0].version,
      buildKind: platformRuns[0].buildKind,
      binarySha256: platformRuns[0].binarySha256,
      result: 'passed',
      fixtures,
    })
  }
  return {
    schema: EVIDENCE_SCHEMA,
    matrixDigest: expectedMatrixDigest,
    fixtureManifestSha256: matrix.fixtureManifestSha256,
    candidate: { ...candidate },
    minimumSupportedFormat: matrix.minimumSupportedFormat,
    currentFormat: matrix.currentFormat,
    platforms,
    result: 'passed',
    generatedAt: new Date().toISOString(),
  }
}

export function validateCompatibilityEvidence(evidence, { matrix, policy, matrixDigest: expectedMatrixDigest, candidate }) {
  assertReleaseCandidate(candidate)
  requireCondition(evidence?.schema === EVIDENCE_SCHEMA, 'The vault compatibility evidence has the wrong schema.')
  requireCondition(evidence.result === 'passed', 'The vault compatibility evidence did not pass.')
  requireCondition(evidence.matrixDigest === expectedMatrixDigest, 'The vault compatibility evidence does not match the current matrix.')
  requireCondition(evidence.fixtureManifestSha256 === matrix.fixtureManifestSha256, 'The vault compatibility evidence does not match the current fixture manifest.')
  requireCondition(evidence.minimumSupportedFormat === policy.minimumSupportedFormat, 'The vault compatibility evidence does not match the recorded format decision.')
  for (const [field, label] of candidateFields) {
    requireCondition(evidence.candidate?.[field] === candidate[field], `The vault compatibility evidence records a different ${label} than the release candidate.`)
  }
  requireCondition(stableJSON(evidence.candidate.apps ?? {}) === stableJSON(candidate.apps), 'The vault compatibility evidence names other apps than the release candidate.')
  const platforms = new Set((evidence.platforms ?? []).map((entry) => entry.platform))
  requireCondition(platforms.size === (evidence.platforms ?? []).length, 'The vault compatibility evidence lists a platform more than once.')
  for (const platform of policy.platforms) {
    requireCondition(platforms.has(platform), `The vault compatibility evidence is missing ${platform}.`)
  }
  for (const entry of evidence.platforms ?? []) {
    requireCondition(entry.result === 'passed', `The ${entry.platform} vault compatibility evidence did not pass.`)
    requireCondition(sha256Pattern.test(entry.binarySha256 ?? ''), `The ${entry.platform} evidence does not record the tested binary digest.`)
    requireCondition(architectures.includes(entry.architecture), `The ${entry.platform} evidence names an unknown architecture: ${entry.architecture}.`)
    requireCondition(entry.buildKind === TEST_BUILD_KINDS[candidate.apps[entry.platform]], `The ${entry.platform} evidence is not from a full app build with the test bridge of the app this release ships.`)
    requireCondition(entry.version === candidate.version, `The ${entry.platform} evidence records a different version than the release candidate.`)
    for (const version of matrix.publishedVersions) {
      const fixture = (entry.fixtures ?? []).find((item) => item.id === version.fixtureId)
      requireCondition(fixture, `The ${entry.platform} evidence is missing fixture ${version.fixtureId}.`)
      requireCondition(fixture.digestSha256 === version.fixtureDigestSha256, `The ${entry.platform} ${version.fixtureId} evidence does not match the fixture bytes.`)
      requireCondition(fixture.restoreSteps > 0 && fixture.restartSteps > 0, `The ${entry.platform} ${version.fixtureId} evidence records no passing phases.`)
      const expectedBuild = { ...candidate, architecture: entry.architecture, buildKind: entry.buildKind, binarySha256: entry.binarySha256 }
      for (const [field, label] of [...candidateFields, ...platformBuildFields]) {
        requireCondition(fixture.build?.[field] === expectedBuild[field], `The ${entry.platform} ${version.fixtureId} evidence records a different ${label} than the rest of the ${entry.platform} build.`)
      }
    }
  }
  return evidence
}

export async function assertRepositoryCompatibility(root = repositoryRoot) {
  const { matrix, policy, matrixDigest: digest } = await buildCompatibilityMatrix(root)
  const coreSource = await readRepositoryFile(root, 'src-tauri/sesame-core/src/lib.rs')
  assertRetainedReaderLabels({ coreSource, matrix })
  return { matrix, policy, matrixDigest: digest }
}

async function writeJSON(file, value) {
  await mkdir(path.dirname(path.resolve(file)), { recursive: true })
  await writeFile(file, `${JSON.stringify(value, null, 2)}\n`)
}

async function main(argv) {
  const [command, ...rest] = argv
  const repo = path.resolve(process.env.SESAME_VAULT_REPO?.trim() || repositoryRoot)
  if (command === 'verify') {
    const { matrix, matrixDigest: digest } = await assertRepositoryCompatibility(repo)
    process.stdout.write(`Vault compatibility matrix ${digest} verified across ${matrix.publishedVersions.length} published releases and ${matrix.platforms.length} platforms.\n`)
    return 0
  }
  if (command === 'matrix') {
    const file = rest[0]
    if (!file) throw new Error('Usage: node tools/vault-compatibility-gate.mjs matrix <output-file>')
    const { matrix, matrixDigest: digest } = await assertRepositoryCompatibility(repo)
    await writeJSON(file, { ...matrix, matrixDigest: digest })
    process.stdout.write(`${digest} ${file}\n`)
    return 0
  }
  if (command === 'merge') {
    const file = rest[0]
    const runFiles = rest.slice(1)
    if (!file || runFiles.length === 0) throw new Error('Usage: node tools/vault-compatibility-gate.mjs merge <output-file> <run-file...>')
    const { matrix, policy, matrixDigest: digest } = await buildCompatibilityMatrix(repo)
    const candidate = await loadReleaseCandidate(repo)
    const runs = []
    const reportDigests = {}
    for (const runFile of runFiles) {
      const bytes = await readFile(runFile)
      const run = JSON.parse(bytes.toString('utf8'))
      runs.push(run)
      reportDigests[`${run.platform}:${run.fixtureId}`] = sha256(bytes)
    }
    const evidence = mergeInstalledEvidence({ runs, reportDigests, matrix, policy, matrixDigest: digest, candidate })
    validateCompatibilityEvidence(evidence, { matrix, policy, matrixDigest: digest, candidate })
    await writeJSON(file, evidence)
    process.stdout.write(`Vault compatibility evidence passed for ${evidence.platforms.map((entry) => entry.platform).join(', ')}.\n`)
    return 0
  }
  throw new Error(`Unknown command: ${command ?? '(none)'}. Use verify, matrix, or merge.`)
}

const invokedDirectly = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
if (invokedDirectly) {
  main(process.argv.slice(2)).then((code) => {
    process.exitCode = code
  }).catch((error) => {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  })
}
