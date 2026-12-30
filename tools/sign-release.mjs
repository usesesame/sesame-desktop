import { execFile } from 'node:child_process'
import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { createInterface } from 'node:readline/promises'
import { Writable } from 'node:stream'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

import { LINUX_RELEASE_WORKFLOW, RELEASE_REPOSITORY, RELEASE_WORKFLOW, SIGSTORE_ISSUER, assertSafeReleaseFilename, fileSha256, releaseIdentity } from './release-evidence-lib.mjs'
import { verifyReleaseSet } from './release-set.mjs'
import { releaseSigningKey, signReleasePayloads } from './release-signature.mjs'

const environment = 'release-publish'
const platforms = {
  windows: { workflow: RELEASE_WORKFLOW, packages: 'sesame-release', candidate: 'sesame-candidate-input', variable: 'SESAME_WINDOWS_RELEASE_SIGNATURE' },
  linux: { workflow: LINUX_RELEASE_WORKFLOW, packages: 'sesame-linux-release', variable: 'SESAME_LINUX_RELEASE_SIGNATURE' },
}

async function prepareRelease({ run, platform, tag, commit, directory }) {
  const { workflow, packages, candidate: candidateArtifact } = platforms[platform]
  const listed = JSON.parse(await run('gh', ['run', 'list', '--repo', RELEASE_REPOSITORY, '--workflow', path.posix.basename(workflow), '--branch', tag, '--commit', commit, '--event', 'push', '--limit', '1', '--json', 'databaseId']))
  if (listed.length !== 1) throw new Error(`GitHub has no ${platform} release run for ${tag} at ${commit}.`)
  const runId = String(listed[0].databaseId)
  const packageDirectory = path.join(directory, platform, 'packages')
  const candidateDirectory = path.join(packageDirectory, 'candidate-input')
  await run('gh', ['run', 'download', runId, '--repo', RELEASE_REPOSITORY, '--name', `${packages}-${tag}`, '--dir', packageDirectory])
  if (candidateArtifact) await run('gh', ['run', 'download', runId, '--repo', RELEASE_REPOSITORY, '--name', `${candidateArtifact}-${tag}`, '--dir', candidateDirectory])
  const candidate = JSON.parse(await readFile(path.join(candidateDirectory, 'unsigned-candidate.json'), 'utf8'))
  verifyReleaseSet(candidate)
  if (candidate.platform !== platform || `v${candidate.version}` !== tag) throw new Error(`The ${platform} release details describe another release.`)
  for (const artifact of candidate.artifacts) {
    const filename = assertSafeReleaseFilename(path.posix.basename(new URL(artifact.url).pathname))
    if (artifact.url !== `https://github.com/${RELEASE_REPOSITORY}/releases/download/${tag}/${filename}`) throw new Error(`${filename} would be downloaded from an unexpected address.`)
    const file = path.join(packageDirectory, 'release-handoff', filename)
    if (await fileSha256(file) !== artifact.sha256) throw new Error(`${filename} is not the file the release details describe.`)
    await run('cosign', ['verify-blob', file, '--bundle', `${file}.sigstore.json`, '--certificate-identity', releaseIdentity(RELEASE_REPOSITORY, workflow, `refs/tags/${tag}`), '--certificate-oidc-issuer', SIGSTORE_ISSUER, '--certificate-github-workflow-sha', commit])
  }
  return { platform, runId, candidate }
}

async function continueRelease({ run, runId }) {
  const base = `repos/${RELEASE_REPOSITORY}/actions/runs/${runId}`
  const waiting = JSON.parse(await run('gh', ['api', `${base}/pending_deployments`])).filter((entry) => entry.environment.name === environment)
  if (waiting.length > 0) {
    await run('gh', ['api', '--method', 'POST', `${base}/pending_deployments`, '-F', `environment_ids[]=${waiting[0].environment.id}`, '-f', 'state=approved', '-f', 'comment=Signed'])
    return 'approved'
  }
  if (JSON.parse(await run('gh', ['api', base])).conclusion === 'failure') {
    await run('gh', ['run', 'rerun', runId, '--repo', RELEASE_REPOSITORY, '--failed'])
    return 'started again'
  }
  return 'left as it is'
}

export async function signRelease({ tag, only, run, askForKey, log }) {
  if (!/^v\d+\.\d+\.\d+$/.test(tag ?? '')) throw new Error('Usage: npm run release:sign -- v1.2.3 [windows|linux]')
  if (only && !platforms[only]) throw new Error('Name the system as windows or linux.')
  const commit = (await run('git', ['rev-parse', '--verify', `refs/tags/${tag}^{commit}`])).trim()
  const subject = (await run('git', ['show', '--no-patch', '--format=%s', commit])).trim()
  const minimumSyncVersion = (await run('git', ['show', `${commit}:release/sync-minimum-version.txt`])).trim()
  const publicKey = (await run('gh', ['variable', 'get', 'SESAME_RELEASE_CANDIDATE_PUBLIC_KEY', '--repo', RELEASE_REPOSITORY])).trim()
  const directory = await mkdtemp(path.join(tmpdir(), 'sesame-sign-release-'))
  try {
    const releases = []
    for (const platform of only ? [only] : Object.keys(platforms)) {
      log(`Checking the ${platform} packages.`)
      releases.push(await prepareRelease({ run, platform, tag, commit, directory }))
    }
    log(`${tag} is built from ${commit}\n  ${subject}`)
    const signer = releaseSigningKey(await askForKey())
    if (signer.publicKey !== publicKey) throw new Error('This is not the key that installed apps trust. Nothing was signed.')
    for (const { platform, runId, candidate } of releases) {
      const signatures = signReleasePayloads(candidate, minimumSyncVersion, signer.key)
      await run('gh', ['variable', 'set', platforms[platform].variable, '--repo', RELEASE_REPOSITORY, '--env', environment, '--body', JSON.stringify(signatures)])
      log(`Signed the ${platform} release. The publish run was ${await continueRelease({ run, runId })}: https://github.com/${RELEASE_REPOSITORY}/actions/runs/${runId}`)
    }
  } finally {
    await rm(directory, { recursive: true, force: true })
  }
}

async function askForKeyInTerminal() {
  process.stdout.write('Paste the release signing key and press Enter. It stays hidden: ')
  const prompt = createInterface({ input: process.stdin, output: new Writable({ write: (_chunk, _encoding, done) => done() }), terminal: process.stdin.isTTY })
  try {
    return (await prompt.question('')).trim()
  } finally {
    prompt.close()
    process.stdout.write('\n')
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [tag, only] = process.argv.slice(2)
  const execute = promisify(execFile)
  try {
    await signRelease({
      tag,
      only,
      run: async (program, arguments_) => (await execute(program, arguments_, { maxBuffer: 16 * 1024 * 1024, windowsHide: true })).stdout,
      askForKey: askForKeyInTerminal,
      log: (line) => process.stdout.write(`${line}\n`),
    })
  } catch (error) {
    process.stderr.write(`${error.stderr?.trim() || error.message}\n`)
    process.exitCode = 1
  }
}
