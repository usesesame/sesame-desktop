import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { promisify } from 'node:util'

import { LINUX_RELEASE_WORKFLOW, RELEASE_REPOSITORY, RELEASE_WORKFLOW, SIGSTORE_ISSUER, releaseIdentity, sha256 } from './release-evidence-lib.mjs'
import { prepareReleaseSet } from './release-set.mjs'
import { releaseSigningKey, signReleasePayloads, signedReleaseFiles } from './release-signature.mjs'
import { signRelease } from './sign-release.mjs'

const execute = promisify(execFile)
const tag = 'v1.2.3'
const commit = 'a'.repeat(40)
const key = Buffer.alloc(32, 7).toString('base64url')
const otherKey = Buffer.alloc(32, 8).toString('base64url')
const signer = releaseSigningKey(key)
const names = {
  windows: [['nsis', 'Sesame_1.2.3_x64-setup.exe']],
  linux: [['appimage', 'Sesame-1.2.3-x86_64.AppImage'], ['deb', 'Sesame_1.2.3_amd64.deb'], ['rpm', 'Sesame-1.2.3-1.x86_64.rpm']],
}
const bytesOf = (filename) => `fictional ${filename}`

function releaseDetails(platform, { version = '1.2.3', base = `https://github.com/${RELEASE_REPOSITORY}/releases/download/v${version}` } = {}) {
  const workflow = platform === 'windows' ? RELEASE_WORKFLOW : LINUX_RELEASE_WORKFLOW
  const ref = `refs/tags/v${version}`
  const identity = releaseIdentity(RELEASE_REPOSITORY, workflow, ref)
  return prepareReleaseSet({
    version, channel: 'beta', platform, architecture: 'x86_64', releaseNotesUrl: `https://github.com/${RELEASE_REPOSITORY}/releases/tag/v${version}`,
    ...(platform === 'windows' ? { supportedWindows: 'Windows 10,Windows 11' } : {}),
    artifacts: names[platform].map(([format, filename]) => ({
      format, architecture: 'x86_64', url: `${base}/${filename}`, objectKey: `${platform}/${version}/${filename}`,
      sha256: sha256(bytesOf(filename)), bytes: bytesOf(filename).length, updaterCapable: platform === 'windows',
      ...(platform === 'windows' ? { updaterSignature: 'A'.repeat(64), updaterSigningKeyId: 'fictional-updater-key' } : {}),
      distributionClass: 'early_access', sigstoreVerified: true, sigstoreIssuer: SIGSTORE_ISSUER, sigstoreIdentity: identity, sigstoreBundleSha256: 'b'.repeat(64),
      sigstoreEvidence: {
        schemaVersion: 1, verified: true, transparencyLogVerified: true, issuer: SIGSTORE_ISSUER, certificateIdentity: identity, repository: RELEASE_REPOSITORY, workflow, ref, sourceCommit: commit,
        artifactSha256: sha256(bytesOf(filename)), artifactBundleSha256: 'b'.repeat(64),
      },
      authenticodeVerified: false,
    })),
  })
}

function fictionalGitHub({ details = {}, changed, cosignFails, waiting = true } = {}) {
  const calls = []
  const variables = {}
  const run = async (program, arguments_) => {
    const line = `${program} ${arguments_.join(' ')}`
    calls.push(line)
    const after = (name) => arguments_[arguments_.indexOf(name) + 1]
    if (line.startsWith('git rev-parse')) return `${commit}\n`
    if (line.includes('--format=%s')) return 'Fictional release\n'
    if (line.includes('sync-minimum-version')) return '1.0.0\n'
    if (line.startsWith('gh variable get')) return `${signer.publicKey}\n`
    if (line.startsWith('gh run list')) return JSON.stringify([{ databaseId: line.includes('linux') ? 22 : 11 }])
    if (line.startsWith('gh run download')) {
      const platform = arguments_[2] === '22' ? 'linux' : 'windows'
      const directory = after('--dir')
      const write = async (folder) => {
        await mkdir(folder, { recursive: true })
        await writeFile(path.join(folder, 'unsigned-candidate.json'), JSON.stringify(details[platform] ?? releaseDetails(platform)))
      }
      if (after('--name').includes('candidate-input')) await write(directory)
      else {
        await mkdir(path.join(directory, 'release-handoff'), { recursive: true })
        for (const [, filename] of names[platform]) await writeFile(path.join(directory, 'release-handoff', filename), filename === changed ? 'swapped' : bytesOf(filename))
        if (platform === 'linux') await write(path.join(directory, 'candidate-input'))
      }
      return ''
    }
    if (program === 'cosign') {
      if (cosignFails) throw new Error('fictional Sigstore mismatch')
      return ''
    }
    if (line.startsWith('gh variable set')) {
      variables[arguments_[2]] = JSON.parse(after('--body'))
      return ''
    }
    if (line.endsWith('/pending_deployments')) return JSON.stringify(waiting ? [{ environment: { id: 5, name: 'release-publish' } }] : [])
    if (/^gh api \S+\/runs\/\d+$/.test(line)) return JSON.stringify({ conclusion: 'failure' })
    return ''
  }
  return { calls, variables, run }
}

const signWith = (github, options = {}) => signRelease({ tag, run: github.run, askForKey: async () => key, log: () => {}, ...options })
const attach = (platform, signatures, publicKey = signer.publicKey, minimumSyncVersion = '1.0.0') =>
  signedReleaseFiles({ candidate: releaseDetails(platform), minimumSyncVersion, signatures, signingKeyId: 'fictional-candidate-key', publicKey })

test('a release signed outside GitHub becomes an update that installed apps accept', async () => {
  const github = fictionalGitHub()
  await signWith(github)
  assert.deepEqual(Object.keys(github.variables), ['SESAME_WINDOWS_RELEASE_SIGNATURE', 'SESAME_LINUX_RELEASE_SIGNATURE'])
  assert.deepEqual(Object.keys(attach('linux', github.variables.SESAME_LINUX_RELEASE_SIGNATURE)), ['sesame-1.2.3-linux-x86_64.candidate.json'])

  const directory = await mkdtemp(path.join(tmpdir(), 'sesame-signed-release-'))
  try {
    const input = path.join(directory, 'unsigned-candidate.json')
    await writeFile(input, JSON.stringify(releaseDetails('windows')))
    const environment = {
      ...process.env, SESAME_RELEASE_CANDIDATE_PUBLIC_KEY: signer.publicKey, SESAME_RELEASE_CANDIDATE_KEY_ID: 'fictional-candidate-key', SESAME_SYNC_MINIMUM_VERSION: '1.0.0',
      SESAME_RELEASE_SIGNATURE: JSON.stringify(github.variables.SESAME_WINDOWS_RELEASE_SIGNATURE),
    }
    await assert.rejects(execute(process.execPath, ['tools/release-signature.mjs', input, directory], { env: { ...environment, SESAME_RELEASE_SIGNATURE: '' } }), /npm run release:sign -- v1\.2\.3/)
    await execute(process.execPath, ['tools/release-signature.mjs', input, directory], { env: environment })
    const name = path.join(directory, 'sesame-1.2.3-windows-x86_64')
    await execute(process.execPath, ['tools/create-static-update-manifest.mjs', `${name}.candidate.json`, path.join(directory, 'latest.json')], {
      env: {
        ...environment, SESAME_PUBLIC_UPDATE_ARTIFACT_URL: releaseDetails('windows').artifacts[0].url,
        SESAME_UPDATE_RECEIPT_V3_FILE: `${name}.update-receipt.json`, SESAME_SYNC_FLOOR_FILE: `${name}.sync-floor.json`,
      },
    })
    const latest = JSON.parse(await readFile(path.join(directory, 'latest.json'), 'utf8'))
    assert.equal(latest.version, '1.2.3')
    assert.equal(latest.syncFloor.payload.split('\n')[2], '1.0.0')
  } finally { await rm(directory, { recursive: true, force: true }) }
})

test('publishing stops on a signature for another release, another Sync floor or another key', () => {
  const good = signReleasePayloads(releaseDetails('windows'), '1.0.0', signer.key)
  assert.ok(attach('windows', good))
  const older = signReleasePayloads(releaseDetails('windows', { version: '1.2.2' }), '1.0.0', signer.key)
  assert.throws(() => attach('windows', older), /candidate signature is missing or does not fit/)
  assert.throws(() => attach('windows', { ...good, updateReceipt: older.updateReceipt }), /updateReceipt signature is missing or does not fit/)
  assert.throws(() => attach('windows', { ...good, updateReceipt: undefined }), /updateReceipt signature is missing/)
  assert.throws(() => attach('windows', good, signer.publicKey, '1.1.0'), /syncFloor signature is missing or does not fit/)
  assert.throws(() => attach('windows', good, releaseSigningKey(otherKey).publicKey), /does not fit/)
})

test('nothing is signed when the files, their origin or the key are wrong', async () => {
  const refused = async (github, expected, options) => {
    await assert.rejects(signWith(github, options), expected)
    assert.deepEqual(github.variables, {}, 'a signature left the computer')
  }
  await refused(fictionalGitHub({ changed: 'Sesame_1.2.3_x64-setup.exe' }), /not the file the release details describe/)
  await refused(fictionalGitHub({ changed: 'Sesame_1.2.3_amd64.deb' }), /not the file the release details describe/)
  await refused(fictionalGitHub({ cosignFails: true }), /fictional Sigstore mismatch/)
  await refused(fictionalGitHub({ details: { windows: releaseDetails('windows', { version: '1.2.4' }) } }), /describe another release/)
  await refused(fictionalGitHub({ details: { windows: releaseDetails('windows', { base: 'https://downloads.example.invalid' }) } }), /unexpected address/)
  await refused(fictionalGitHub(), /not the key that installed apps trust/, { askForKey: async () => otherKey })
  await refused(fictionalGitHub(), /32-byte/, { askForKey: async () => '' })
})

test('every package is checked against the commit of the local tag, and the key reaches no command', async () => {
  const github = fictionalGitHub()
  await signWith(github)
  const checks = github.calls.filter((line) => line.startsWith('cosign'))
  assert.equal(checks.length, 4)
  for (const line of checks) {
    assert.match(line, new RegExp(`--certificate-github-workflow-sha ${commit}$`))
    assert.match(line, /--certificate-identity https:\/\/github\.com\/usesesame\/sesame-desktop\/\.github\/workflows\/release-(?:linux-)?early-access\.yml@refs\/tags\/v1\.2\.3 /)
  }
  assert.ok(github.calls.every((line) => !line.includes(key)), 'the key was put on a command line')
})

test('the publish run continues whether it waits for approval or already stopped', async () => {
  const waiting = fictionalGitHub()
  await signWith(waiting, { only: 'linux' })
  assert.ok(waiting.calls.some((line) => /--method POST \S+\/runs\/22\/pending_deployments .*environment_ids\[\]=5 .*state=approved/.test(line)))
  assert.deepEqual(Object.keys(waiting.variables), ['SESAME_LINUX_RELEASE_SIGNATURE'])
  const stopped = fictionalGitHub({ waiting: false })
  await signWith(stopped, { only: 'windows' })
  assert.ok(stopped.calls.some((line) => /^gh run rerun 11 .*--failed$/.test(line)))
})
