import assert from 'node:assert/strict'
import { mkdtemp, mkdir, readFile, readdir, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { RELEASE_REPOSITORY, RELEASE_WORKFLOW, SIGSTORE_ISSUER, fileSha256, releaseIdentity } from './release-evidence-lib.mjs'
import {
  LATEST_MANIFEST_FILENAME,
  RELEASE_SET_DIGEST_LABEL,
  RELEASE_VISIBILITY_DRAFT,
  RELEASE_VISIBILITY_PUBLISHED,
  assertCandidateMatchesAssets,
  collectPublishAssets,
  interpretCandidateSubmission,
  latestReceiptBindsInstaller,
  linuxLaneAssetPatterns,
  mergeReleaseNotes,
  parseReleaseList,
  parseReleaseVisibility,
  planReleasePublication,
  selectReleaseForTag,
  windowsLaneAssetPatterns,
} from './release-publish-reconcile.mjs'

const version = '1.2.3'
const tag = `v${version}`
const ref = `refs/tags/${tag}`
const identity = releaseIdentity(RELEASE_REPOSITORY, RELEASE_WORKFLOW, ref)
const setDigest = 'c'.repeat(64)

async function evidenceFixture() {
  const root = await mkdtemp(path.join(tmpdir(), 'sesame-publish-reconcile-'))
  const files = {
    artifact: 'Sesame_1.2.3_x64-setup.exe',
    updaterSignature: 'Sesame_1.2.3_x64-setup.exe.sig',
    sbom: 'sesame-1.2.3.cdx.json',
    manifest: 'sesame-1.2.3-windows-x86_64.release.json',
  }
  await writeFile(path.join(root, files.artifact), 'fictional installer bytes')
  await writeFile(path.join(root, files.updaterSignature), 'A'.repeat(64))
  await writeFile(path.join(root, files.sbom), '{"bomFormat":"CycloneDX"}\n')
  await writeFile(path.join(root, 'vault-compatibility.json'), '{"fictional":true,"result":"passed"}\n')
  await writeFile(path.join(root, 'vault-compatibility-matrix.json'), '{"fictional":true,"schema":"sesame.vault-compatibility-matrix/1"}\n')
  const describe = async (filename) => ({ filename, sha256: await fileSha256(path.join(root, filename)), bytes: (await readFile(path.join(root, filename))).length })
  const manifest = {
    schemaVersion: 1, product: 'Sesame', releaseKind: 'unsigned-windows-early-access', version, channel: 'beta', platform: 'windows', architecture: 'x86_64',
    source: { repository: RELEASE_REPOSITORY, workflow: RELEASE_WORKFLOW, ref, commit: 'a'.repeat(40) },
    artifact: await describe(files.artifact),
    updaterSignature: { ...await describe(files.updaterSignature), signingKeyId: 'updater-1' },
    sbom: await describe(files.sbom),
    vaultCompatibility: {
      schemaVersion: 1, fixtureManifestSha256: 'b'.repeat(64), matrixDigest: 'c'.repeat(64), minimumSupportedFormat: 2,
      platforms: ['linux', 'windows'], rollback: 'Fictional rollback rule for the contract test.',
      matrix: await describe('vault-compatibility-matrix.json'), evidence: await describe('vault-compatibility.json'),
    },
    sigstore: { issuer: SIGSTORE_ISSUER, certificateIdentity: identity, transparencyLogRequired: true },
    windowsTrust: { authenticodeVerified: false, smartScreenReputationPromised: false, label: 'Unsigned Windows early-access build' },
    supportedWindows: 'Windows 10,Windows 11', releaseNotesUrl: 'https://usesesame.app/releases/1.2.3',
  }
  await writeFile(path.join(root, files.manifest), `${JSON.stringify(manifest, null, 2)}\n`)
  await writeFile(path.join(root, `${files.artifact}.sigstore.json`), '{"fictional":"artifact bundle"}\n')
  await writeFile(path.join(root, `${files.manifest}.sigstore.json`), '{"fictional":"manifest bundle"}\n')
  const evidence = {
    schemaVersion: 1, verified: true, transparencyLogVerified: true, issuer: manifest.sigstore.issuer, certificateIdentity: identity,
    repository: RELEASE_REPOSITORY, workflow: RELEASE_WORKFLOW, ref, sourceCommit: manifest.source.commit,
    artifactSha256: manifest.artifact.sha256, manifestSha256: await fileSha256(path.join(root, files.manifest)),
    artifactBundleSha256: await fileSha256(path.join(root, `${files.artifact}.sigstore.json`)), manifestBundleSha256: await fileSha256(path.join(root, `${files.manifest}.sigstore.json`)), verifiedAt: '2026-09-06T00:00:00.000Z',
  }
  await writeFile(path.join(root, 'sigstore-evidence.json'), `${JSON.stringify(evidence, null, 2)}\n`)
  await writeFile(path.join(root, 'SHA256SUMS'), `${manifest.artifact.sha256}  ${files.artifact}\n`)
  return { files, manifest, root }
}

function candidateFixture(manifest) {
  const updater = {
    format: 'nsis', architecture: manifest.architecture,
    url: `https://github.com/${RELEASE_REPOSITORY}/releases/download/${tag}/${manifest.artifact.filename}`,
    objectKey: `windows/${version}/${manifest.artifact.filename}`,
    sha256: manifest.artifact.sha256, bytes: manifest.artifact.bytes,
    updaterCapable: true, updaterSignature: 's'.repeat(64), updaterSigningKeyId: 'updater-1',
    distributionClass: 'early_access', sigstoreVerified: true, sigstoreIssuer: SIGSTORE_ISSUER,
    sigstoreIdentity: identity, sigstoreBundleSha256: 'b'.repeat(64),
    authenticodeVerified: false,
  }
  const receiptLines = [
    'sesame-release-candidate-v3', version, 'beta', 'windows', 'x86_64', 'Windows 10,Windows 11',
    manifest.releaseNotesUrl, updater.url, updater.objectKey, updater.sha256, String(updater.bytes),
    updater.updaterSignature, updater.updaterSigningKeyId, updater.distributionClass, 'true',
    updater.sigstoreIssuer, updater.sigstoreIdentity, updater.sigstoreBundleSha256, 'e'.repeat(43),
    'false', '', '', '',
  ]
  const candidate = {
    schemaVersion: 3, version, channel: 'beta', platform: 'windows', architecture: 'x86_64',
    supportedWindows: 'Windows 10,Windows 11', releaseNotesUrl: manifest.releaseNotesUrl,
    setDigest, artifacts: [updater], candidateSigningKeyId: 'candidate-1', candidateSignature: 'g'.repeat(86),
  }
  const latest = {
    version,
    url: updater.url,
    notes: `Verification and release notes: ${manifest.releaseNotesUrl}`,
    platforms: { 'windows-x86_64-nsis': { url: updater.url, signature: updater.updaterSignature } },
    candidateReceipt: { payload: receiptLines.join('\n'), signingKeyId: 'candidate-1', signature: 'g'.repeat(86) },
  }
  return { candidate, latest, updater }
}

async function publishFixture() {
  const evidence = await evidenceFixture()
  const { candidate, latest, updater } = candidateFixture(evidence.manifest)
  await writeFile(path.join(evidence.root, LATEST_MANIFEST_FILENAME), `${JSON.stringify(latest, null, 2)}\n`)
  const publicRoot = `${evidence.root}-public`
  await mkdir(publicRoot)
  for (const name of ['SHA256SUMS', `${evidence.files.artifact}.sigstore.json`, `${evidence.files.manifest}.sigstore.json`, evidence.files.sbom, evidence.files.manifest, 'sigstore-evidence.json']) {
    await writeFile(path.join(publicRoot, name), await readFile(path.join(evidence.root, name)))
  }
  const { assets } = await collectPublishAssets(evidence.root, publicRoot, evidence.files.manifest)
  return { assets, candidate, evidence, latest, publicRoot, updater }
}

const releaseWith = (assets, extra = {}) => ({ isDraft: false, body: `${RELEASE_SET_DIGEST_LABEL}: ${setDigest}`, assets, ...extra })
const remoteAsset = (asset, override = {}) => ({ name: asset.name, size: asset.bytes, sha256: asset.sha256, ...override })

test('the publish set is exactly the installer, updater signature, static manifest, and audited public evidence', async () => {
  const value = await publishFixture()
  try {
    const names = value.assets.map((asset) => asset.name).sort()
    assert.equal(names.length, 9)
    assert.deepEqual(names, [
      'SHA256SUMS',
      LATEST_MANIFEST_FILENAME,
      'sesame-1.2.3.cdx.json',
      value.evidence.files.manifest,
      `${value.evidence.files.manifest}.sigstore.json`,
      'sigstore-evidence.json',
      value.evidence.files.artifact,
      `${value.evidence.files.artifact}.sigstore.json`,
      value.evidence.files.updaterSignature,
    ].sort())
    assert.equal(value.assets.find((asset) => asset.role === 'installer').sha256, value.evidence.manifest.artifact.sha256)
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('a fresh publication creates the release with every verified asset', async () => {
  const value = await publishFixture()
  try {
    const plan = planReleasePublication({ release: null, expectedAssets: value.assets, setDigest })
    assert.equal(plan.action, 'create')
    assert.deepEqual(plan.upload.sort(), value.assets.map((asset) => asset.name).sort())
    assert.deepEqual(plan.conflicts, [])
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('retrying after a GitHub success verifies every asset by digest and uploads nothing', async () => {
  const value = await publishFixture()
  try {
    const plan = planReleasePublication({ release: releaseWith(value.assets.map((asset) => remoteAsset(asset))), expectedAssets: value.assets, setDigest })
    assert.equal(plan.action, 'complete')
    assert.deepEqual(plan.upload, [])
    assert.deepEqual(plan.conflicts, [])
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('retrying after a partial publish uploads exactly the missing assets into the draft', async () => {
  const value = await publishFixture()
  try {
    const present = value.assets.slice(0, 8)
    const plan = planReleasePublication({ release: releaseWith(present.map((asset) => remoteAsset(asset)), { isDraft: true }), expectedAssets: value.assets, setDigest })
    assert.equal(plan.action, 'resume')
    assert.deepEqual(plan.upload.sort(), value.assets.slice(8).map((asset) => asset.name).sort())
    assert.deepEqual(plan.conflicts, [])
    assert.equal(plan.draft, true)
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('a public release is never planned for uploads while draft visibility is requested', async () => {
  const value = await publishFixture()
  try {
    const present = value.assets.slice(0, 8)
    const missing = value.assets.slice(8).map((asset) => asset.name)
    for (const visibility of [undefined, RELEASE_VISIBILITY_DRAFT]) {
      const plan = planReleasePublication({ release: releaseWith(present.map((asset) => remoteAsset(asset))), expectedAssets: value.assets, setDigest, visibility })
      assert.equal(plan.action, 'conflict')
      assert.deepEqual(plan.upload, [])
      assert.equal(plan.draft, false)
      assert.equal(plan.conflicts.length, 1)
      assert.match(plan.conflicts[0], /already public but draft visibility was requested/)
      for (const name of missing) assert.ok(plan.conflicts[0].includes(name), `the refusal does not name ${name}`)
    }

    const empty = planReleasePublication({ release: releaseWith([]), expectedAssets: value.assets, setDigest })
    assert.equal(empty.action, 'conflict')
    assert.deepEqual(empty.upload, [])

    const unknownState = planReleasePublication({ release: { body: releaseWith([]).body, assets: [] }, expectedAssets: value.assets, setDigest })
    assert.equal(unknownState.action, 'conflict')
    assert.deepEqual(unknownState.upload, [])
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('an explicit published request may still complete a public release', async () => {
  const value = await publishFixture()
  try {
    const present = value.assets.slice(0, 8)
    const plan = planReleasePublication({
      release: releaseWith(present.map((asset) => remoteAsset(asset))),
      expectedAssets: value.assets,
      setDigest,
      visibility: RELEASE_VISIBILITY_PUBLISHED,
    })
    assert.equal(plan.action, 'resume')
    assert.deepEqual(plan.upload.sort(), value.assets.slice(8).map((asset) => asset.name).sort())
    assert.deepEqual(plan.conflicts, [])
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('a plan that reports a conflict never carries uploads', async () => {
  const value = await publishFixture()
  try {
    const present = value.assets.slice(0, 8)
    const installer = value.assets.find((asset) => asset.role === 'installer')
    const remote = present.map((asset) => remoteAsset(asset, asset.name === installer.name ? { sha256: 'd'.repeat(64) } : {}))
    const plan = planReleasePublication({ release: releaseWith(remote, { isDraft: true }), expectedAssets: value.assets, setDigest })
    assert.equal(plan.action, 'conflict')
    assert.deepEqual(plan.upload, [])
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('conflicting digests, sizes, extra assets, and drafts stop the run before any mutation', async () => {
  const value = await publishFixture()
  try {
    const installer = value.assets.find((asset) => asset.role === 'installer')
    const digestConflict = planReleasePublication({
      release: releaseWith(value.assets.map((asset) => remoteAsset(asset, asset.role === 'installer' ? { sha256: 'd'.repeat(64) } : {}))),
      expectedAssets: value.assets, setDigest,
    })
    assert.equal(digestConflict.action, 'conflict')
    assert.ok(digestConflict.conflicts.some((line) => line.includes(installer.name) && line.includes('d'.repeat(64))))
    assert.deepEqual(digestConflict.upload, [])

    const sizeConflict = planReleasePublication({
      release: releaseWith(value.assets.map((asset) => remoteAsset(asset, asset.role === 'installer' ? { size: asset.bytes + 1 } : {}))),
      expectedAssets: value.assets, setDigest,
    })
    assert.ok(sizeConflict.conflicts.some((line) => line.includes(installer.name) && line.includes('bytes')))

    const extra = planReleasePublication({
      release: releaseWith([...value.assets.map((asset) => remoteAsset(asset)), remoteAsset({ name: 'release-token.env', bytes: 3, sha256: 'd'.repeat(64) })]),
      expectedAssets: value.assets, setDigest,
    })
    assert.ok(extra.conflicts.some((line) => line.includes('release-token.env')))

    const publicDraft = planReleasePublication({
      release: releaseWith(value.assets.map((asset) => remoteAsset(asset)), { isDraft: true }),
      expectedAssets: value.assets,
      setDigest,
      visibility: RELEASE_VISIBILITY_PUBLISHED,
    })
    assert.ok(publicDraft.conflicts.some((line) => line.includes('draft')))

    const anchorTolerated = planReleasePublication({ release: releaseWith(value.assets.map((asset) => remoteAsset(asset)), { body: `older notes without the anchor\n` }), expectedAssets: value.assets, setDigest })
    assert.equal(anchorTolerated.action, 'conflict')
    assert.ok(anchorTolerated.conflicts.some((line) => line.includes('anchor')))
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('the draft policy converges an unpublished release and reports its state', async () => {
  const value = await publishFixture()
  try {
    const complete = planReleasePublication({
      release: releaseWith(value.assets.map((asset) => remoteAsset(asset)), { isDraft: true }),
      expectedAssets: value.assets,
      setDigest,
    })
    assert.equal(complete.action, 'complete')
    assert.equal(complete.draft, true)
    assert.deepEqual(complete.conflicts, [])

    const resumed = planReleasePublication({
      release: releaseWith([], { isDraft: true }),
      expectedAssets: value.assets,
      setDigest,
    })
    assert.equal(resumed.action, 'resume')
    assert.equal(resumed.draft, true)

    const published = planReleasePublication({
      release: releaseWith(value.assets.map((asset) => remoteAsset(asset))),
      expectedAssets: value.assets,
      setDigest,
    })
    assert.equal(published.action, 'complete')
    assert.equal(published.draft, false)

    const created = planReleasePublication({ release: null, expectedAssets: value.assets, setDigest })
    assert.equal(created.action, 'create')
    assert.equal(created.draft, true)
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('release visibility fails closed to draft and rejects unknown values', () => {
  assert.equal(parseReleaseVisibility(undefined), RELEASE_VISIBILITY_DRAFT)
  assert.equal(parseReleaseVisibility(''), RELEASE_VISIBILITY_DRAFT)
  assert.equal(parseReleaseVisibility('draft'), RELEASE_VISIBILITY_DRAFT)
  assert.equal(parseReleaseVisibility('published'), RELEASE_VISIBILITY_PUBLISHED)
  assert.throws(() => parseReleaseVisibility('public'), /Unknown release visibility/)
})

test('the counterpart lane shares the release without weakening asset checks', () => {
  const linuxNames = [
    'latest-linux.json',
    'Sesame-1.2.3-x86_64.AppImage',
    'Sesame-1.2.3-x86_64.AppImage.sigstore.json',
    'Sesame_1.2.3_amd64.AppImage',
    'Sesame_1.2.3_amd64.AppImage.sigstore.json',
    'Sesame_1.2.3_amd64.deb',
    'Sesame_1.2.3_amd64.deb.sigstore.json',
    'Sesame-1.2.3-1.x86_64.rpm',
    'Sesame-1.2.3-1.x86_64.rpm.sigstore.json',
    'sesame-1.2.3-linux-x86_64.release.json',
    'sesame-1.2.3-linux-x86_64.release.json.sigstore.json',
    'linux-sigstore-evidence.json',
    'linux-shipped-package.json',
    'linux-rpm-shipped-package.json',
    'linux-appimage-shipped-package.json',
    'linux-installed-package.json',
    'sesame-linux.cdx.json',
    'SHA256SUMS-linux',
  ]
  const windowsNames = [
    'Sesame_1.2.3_x64-setup.exe',
    'Sesame_1.2.3_x64-setup.exe.sig',
    'Sesame_1.2.3_x64-setup.exe.sigstore.json',
    'sesame-1.2.3-windows-x86_64.release.json',
    'sesame-1.2.3-windows-x86_64.release.json.sigstore.json',
    'sesame-1.2.3.cdx.json',
    LATEST_MANIFEST_FILENAME,
    'SHA256SUMS',
    'sigstore-evidence.json',
  ]
  const foreign = (name) => remoteAsset({ name, bytes: 1, sha256: 'd'.repeat(64) })
  const digestLine = `${RELEASE_SET_DIGEST_LABEL}: ${setDigest}`

  const sharingWindows = planReleasePublication({
    release: releaseWith(linuxNames.map(foreign), { body: `${digestLine}\n` }),
    expectedAssets: [], setDigest, foreignAssets: linuxLaneAssetPatterns(version),
  })
  assert.deepEqual(sharingWindows.conflicts, [])
  assert.equal(sharingWindows.action, 'complete')

  const sharingLinux = planReleasePublication({
    release: releaseWith(windowsNames.map(foreign), { body: `${digestLine}\n` }),
    expectedAssets: [], setDigest, foreignAssets: windowsLaneAssetPatterns(version),
  })
  assert.deepEqual(sharingLinux.conflicts, [])
  assert.equal(sharingLinux.action, 'complete')

  const wrongVersionLinux = planReleasePublication({
    release: releaseWith([foreign('Sesame_1.2.4_amd64.deb'), foreign('Sesame_1.2.4_amd64.AppImage'), foreign('Sesame-1.2.3.dmg')], { body: `${digestLine}\n` }),
    expectedAssets: [], setDigest, foreignAssets: linuxLaneAssetPatterns(version),
  })
  assert.ok(wrongVersionLinux.conflicts.some((line) => line.includes('Sesame_1.2.4_amd64.deb')))
  assert.ok(wrongVersionLinux.conflicts.some((line) => line.includes('Sesame_1.2.4_amd64.AppImage')))
  assert.ok(wrongVersionLinux.conflicts.some((line) => line.includes('Sesame-1.2.3.dmg')))

  const wrongVersionWindows = planReleasePublication({
    release: releaseWith([foreign('Sesame_1.2.4_x64-setup.exe'), foreign('Sesame_1.2.4_x64-setup.exe.sig')], { body: `${digestLine}\n` }),
    expectedAssets: [], setDigest, foreignAssets: windowsLaneAssetPatterns(version),
  })
  assert.ok(wrongVersionWindows.conflicts.some((line) => line.includes('Sesame_1.2.4_x64-setup.exe')))
  assert.ok(wrongVersionWindows.conflicts.some((line) => line.includes('Sesame_1.2.4_x64-setup.exe.sig')))
})

test('the v0.2.5 Linux asset names shipped by CI are all tolerated by the Windows lane', () => {
  const released = [
    'linux-installed-package.json',
    'linux-shipped-package.json',
    'linux-sigstore-evidence.json',
    'Sesame-0.2.5-1.x86_64.rpm',
    'Sesame-0.2.5-1.x86_64.rpm.sigstore.json',
    'sesame-0.2.5-linux-x86_64.release.json',
    'sesame-0.2.5-linux-x86_64.release.json.sigstore.json',
    'sesame-linux.cdx.json',
    'Sesame_0.2.5_amd64.AppImage',
    'Sesame_0.2.5_amd64.AppImage.sigstore.json',
    'Sesame_0.2.5_amd64.deb',
    'Sesame_0.2.5_amd64.deb.sigstore.json',
    'SHA256SUMS-linux',
  ]
  const plan = planReleasePublication({
    release: releaseWith(released.map((name) => remoteAsset({ name, bytes: 1, sha256: 'd'.repeat(64) })), { body: `${RELEASE_SET_DIGEST_LABEL}: ${'d'.repeat(64)}\n` }),
    expectedAssets: [], setDigest, foreignAssets: linuxLaneAssetPatterns('0.2.5'),
  })
  assert.deepEqual(plan.conflicts, [])
  assert.equal(plan.action, 'complete')
})

test('the digest anchor appends for a shared release and rejects malformed lines', () => {
  const counterpart = `${RELEASE_SET_DIGEST_LABEL}: ${'d'.repeat(64)}`
  const own = `${RELEASE_SET_DIGEST_LABEL}: ${setDigest}`
  const appendPlan = planReleasePublication({ release: releaseWith([], { body: `notes\n${counterpart}\n` }), expectedAssets: [], setDigest })
  assert.equal(appendPlan.action, 'complete')
  assert.equal(appendPlan.anchor, 'append')

  const presentPlan = planReleasePublication({ release: releaseWith([], { body: `notes\n${counterpart}\n${own}\n` }), expectedAssets: [], setDigest })
  assert.equal(presentPlan.anchor, 'present')

  const malformedPlan = planReleasePublication({ release: releaseWith([], { body: `notes\n${RELEASE_SET_DIGEST_LABEL}: not-a-digest\n` }), expectedAssets: [], setDigest })
  assert.equal(malformedPlan.action, 'conflict')
  assert.ok(malformedPlan.conflicts.some((line) => line.includes('malformed')))
})

test('the candidate, static manifest, and installer bytes must describe the same release asset', async () => {
  const value = await publishFixture()
  try {
    assert.equal(assertCandidateMatchesAssets(value.candidate, value.assets, { repository: RELEASE_REPOSITORY, tag, latest: value.latest }), value.latest)

    const wrongVersion = structuredClone(value.candidate)
    wrongVersion.version = '9.9.9'
    assert.throws(() => assertCandidateMatchesAssets(wrongVersion, value.assets, { repository: RELEASE_REPOSITORY, tag, latest: value.latest }), /does not describe release tag/)

    const foreignURL = structuredClone(value.candidate)
    foreignURL.artifacts[0].url = `https://github.com/attacker/desktop/releases/download/${tag}/${value.evidence.files.artifact}`
    assert.throws(() => assertCandidateMatchesAssets(foreignURL, value.assets, { repository: RELEASE_REPOSITORY, tag, latest: value.latest }), /exact release asset URL/)

    const otherInstaller = structuredClone(value.candidate)
    otherInstaller.artifacts[0].sha256 = 'd'.repeat(64)
    assert.throws(() => assertCandidateMatchesAssets(otherInstaller, value.assets, { repository: RELEASE_REPOSITORY, tag, latest: value.latest }), /verified installer bytes/)

    const retargetedReceipt = structuredClone(value.latest)
    retargetedReceipt.candidateReceipt.payload = retargetedReceipt.candidateReceipt.payload.replace(value.updater.sha256, 'd'.repeat(64))
    assert.throws(() => latestReceiptBindsInstaller(retargetedReceipt, { version, url: value.updater.url, sha256: value.updater.sha256, bytes: value.updater.bytes }), /different installer bytes/)

    const retargetedPlatform = structuredClone(value.latest)
    retargetedPlatform.platforms['windows-x86_64-nsis'].url = 'https://attacker.invalid/Sesame.exe'
    assert.throws(() => latestReceiptBindsInstaller(retargetedPlatform, { version, url: value.updater.url, sha256: value.updater.sha256, bytes: value.updater.bytes }), /platform URL/)

    const truncatedReceipt = structuredClone(value.latest)
    truncatedReceipt.candidateReceipt.payload = truncatedReceipt.candidateReceipt.payload.split('\n').slice(0, 11).join('\n')
    assert.throws(() => latestReceiptBindsInstaller(truncatedReceipt, { version, url: value.updater.url, sha256: value.updater.sha256, bytes: value.updater.bytes }), /not the v3 layout/)

    const relabelledReceipt = structuredClone(value.latest)
    relabelledReceipt.candidateReceipt.payload = relabelledReceipt.candidateReceipt.payload.replace(`${version}\nbeta`, '9.9.9\nbeta')
    assert.throws(() => latestReceiptBindsInstaller(relabelledReceipt, { version, url: value.updater.url, sha256: value.updater.sha256, bytes: value.updater.bytes }), /different installer bytes/)

    const resizedReceipt = structuredClone(value.latest)
    resizedReceipt.candidateReceipt.payload = resizedReceipt.candidateReceipt.payload.replace(`\n${value.updater.bytes}\n`, `\n${value.updater.bytes + 1}\n`)
    assert.throws(() => latestReceiptBindsInstaller(resizedReceipt, { version, url: value.updater.url, sha256: value.updater.sha256, bytes: value.updater.bytes }), /different installer bytes/)
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('a server success followed by a client timeout replays as accepted, while conflicts stay named', () => {
  assert.deepEqual(interpretCandidateSubmission(201, '{"release":{"id":"r1"}}'), { outcome: 'accepted' })
  assert.deepEqual(interpretCandidateSubmission(201, ''), { outcome: 'accepted' })
  const conflict = interpretCandidateSubmission(409, '{"error":"release_candidate_conflict"}')
  assert.equal(conflict.outcome, 'conflict')
  assert.match(conflict.message, /different signed evidence/)
  assert.equal(interpretCandidateSubmission(502, 'bad gateway').outcome, 'retryable')
  assert.equal(interpretCandidateSubmission(400, 'invalid').outcome, 'rejected')
})

test('the public evidence directory stays free of the installer and its signature', async () => {
  const value = await publishFixture()
  try {
    const names = await readdir(value.publicRoot)
    assert.ok(!names.includes(value.evidence.files.artifact))
    assert.ok(!names.includes(value.evidence.files.updaterSignature))
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('public evidence must match its handoff copy byte for byte', async () => {
  const value = await publishFixture()
  try {
    await writeFile(path.join(value.publicRoot, 'SHA256SUMS'), 'tampered summary\n')
    await assert.rejects(() => collectPublishAssets(value.evidence.root, value.publicRoot, value.evidence.files.manifest), /does not match its handoff copy/)
    await writeFile(path.join(value.publicRoot, 'SHA256SUMS'), await readFile(path.join(value.evidence.root, 'SHA256SUMS')))
    await writeFile(path.join(value.publicRoot, 'stray-operator-notes.txt'), 'not part of the release set\n')
    await assert.rejects(() => collectPublishAssets(value.evidence.root, value.publicRoot, value.evidence.files.manifest), /no canonical handoff copy/)
  } finally {
    await rm(value.evidence.root, { recursive: true, force: true })
    await rm(value.publicRoot, { recursive: true, force: true })
  }
})

test('a release lookup sees a draft and returns nothing when the tag has no release', () => {
  const draft = { id: 11, tag_name: tag, draft: true, assets: [] }
  const other = { id: 12, tag_name: 'v9.9.9', draft: false, assets: [] }
  assert.equal(selectReleaseForTag([other, draft], tag), draft)
  assert.equal(selectReleaseForTag([other], tag), null)
  assert.equal(selectReleaseForTag([], tag), null)
})

test('a release lookup stops when two releases share the tag and changes nothing', () => {
  const releases = [
    { id: 21, tag_name: tag, draft: true, assets: [] },
    { id: 22, tag_name: tag, draft: false, assets: [] },
  ]
  assert.throws(() => selectReleaseForTag(releases, tag), /More than one release exists for v1\.2\.3: 21 \(draft\), 22\. .*nothing was changed/)
})

test('the release list parser reads one compact object per line and ignores blank lines', () => {
  const lines = [JSON.stringify({ id: 1, tag_name: 'a' }), '', JSON.stringify({ id: 2, tag_name: 'b' }), '']
  assert.deepEqual(parseReleaseList(lines.join('\n')).map((release) => release.id), [1, 2])
  assert.throws(() => parseReleaseList('not json'))
})

test('both publish tools look releases up through the list that includes drafts', async () => {
  for (const file of ['reconcile-github-release.mjs', 'publish-linux-release.mjs']) {
    const source = await readFile(new URL(`./${file}`, import.meta.url), 'utf8')
    assert.match(source, /selectReleaseForTag\(parseReleaseList\(stdout\), tag\)/, `${file} must select from the full list`)
    assert.doesNotMatch(source, /releases\/tags\//, `${file} must not use the lookup that hides drafts`)
  }
})

test('a verification script on the release is a foreign file for both lanes', () => {
  for (const patterns of [windowsLaneAssetPatterns(version), linuxLaneAssetPatterns(version)]) {
    assert.ok(!patterns.some((pattern) => pattern.test('verify-sesame-release.ps1')))
  }
})

test('the Windows checksum file names only files that the release ships', async () => {
  const source = await readFile(new URL('./prepare-release-evidence.mjs', import.meta.url), 'utf8')
  const listed = source.match(/const sums = \[([^\]]+)\]\.map/)?.[1].split(',').map((name) => name.trim())
  assert.deepEqual(listed, ['artifact', 'updaterSignature', 'sbom'])
  const shipped = windowsLaneAssetPatterns(version)
  for (const filename of [`Sesame_${version}_x64-setup.exe`, `Sesame_${version}_x64-setup.exe.sig`, `sesame-${version}.cdx.json`]) {
    assert.ok(shipped.some((pattern) => pattern.test(filename)), `${filename} is not a release asset`)
  }
  for (const filename of ['vault-compatibility.json', 'vault-compatibility-matrix.json']) {
    assert.ok(!shipped.some((pattern) => pattern.test(filename)), `${filename} is not shipped and cannot be listed`)
  }
})

const changelog = '### Everyday use\n\n- A fictional change that the changelog describes.'
const windowsSection = [
  'Early access build for Windows 10 and 11, x64.',
  '',
  'This installer is not Authenticode signed, so SmartScreen will warn you.',
  '',
  '    gh release download v1.2.3 --repo usesesame/sesame-desktop',
].join('\n')
const linuxSection = [
  'Early access build for Linux x86_64: deb, rpm, and AppImage packages.',
  '',
  'SHA-256 digests are in SHA256SUMS-linux.',
].join('\n')
const windowsDigest = 'a'.repeat(64)
const linuxDigest = 'b'.repeat(64)
const digestLine = (value) => `${RELEASE_SET_DIGEST_LABEL}: ${value}`
const createdBody = (section, digest) => `${changelog}\n\n${section}\n\n${digestLine(digest)}\n`
const occurrences = (text, needle) => text.split(needle).length - 1
const windowsMerge = (body) => mergeReleaseNotes(body, { section: windowsSection, setDigest: windowsDigest })
const linuxMerge = (body) => mergeReleaseNotes(body, { section: linuxSection, setDigest: linuxDigest })

function assertWholeBody(body) {
  assert.equal(occurrences(body, changelog), 1)
  assert.equal(occurrences(body, windowsSection), 1)
  assert.equal(occurrences(body, linuxSection), 1)
  assert.equal(occurrences(body, digestLine(windowsDigest)), 1)
  assert.equal(occurrences(body, digestLine(linuxDigest)), 1)
  assert.ok(body.indexOf(changelog) < body.indexOf(windowsSection))
  assert.ok(body.indexOf(changelog) < body.indexOf(linuxSection))
  const firstDigest = Math.min(body.indexOf(digestLine(windowsDigest)), body.indexOf(digestLine(linuxDigest)))
  assert.ok(body.indexOf(windowsSection) < firstDigest, 'the Windows section follows a digest line')
  assert.ok(body.indexOf(linuxSection) < firstDigest, 'the Linux section follows a digest line')
}

test('the Linux lane keeps the Windows steps when it runs after the Windows lane', () => {
  const merged = linuxMerge(createdBody(windowsSection, windowsDigest))
  assertWholeBody(merged)
})

test('the Windows lane keeps the Linux steps when it runs after the Linux lane', () => {
  const merged = windowsMerge(createdBody(linuxSection, linuxDigest))
  assertWholeBody(merged)
})

test('rerunning either lane leaves a finished release body exactly as it is', () => {
  const afterWindowsFirst = linuxMerge(createdBody(windowsSection, windowsDigest))
  assert.equal(linuxMerge(afterWindowsFirst), afterWindowsFirst)
  assert.equal(windowsMerge(afterWindowsFirst), afterWindowsFirst)
  const afterLinuxFirst = windowsMerge(createdBody(linuxSection, linuxDigest))
  assert.equal(windowsMerge(afterLinuxFirst), afterLinuxFirst)
  assert.equal(linuxMerge(afterLinuxFirst), afterLinuxFirst)
  assertWholeBody(afterWindowsFirst)
  assertWholeBody(afterLinuxFirst)
})

test('a lane that reruns before the other lane has run adds nothing twice', () => {
  const body = createdBody(windowsSection, windowsDigest)
  assert.equal(windowsMerge(body), body)
  const once = linuxMerge(body)
  assert.equal(linuxMerge(once), once)
  assertWholeBody(once)
})

test('a body that a person edited between the two lanes keeps the edit and gains the missing section', () => {
  const edited = createdBody(windowsSection, windowsDigest)
    .replace('A fictional change that the changelog describes.', 'A fictional change that the changelog describes, reworded by hand.')
    .replace('SmartScreen will warn you.', 'SmartScreen will warn you, and the owner added this sentence.')
  const merged = linuxMerge(edited)
  assert.ok(merged.includes('reworded by hand.'))
  assert.ok(merged.includes('and the owner added this sentence.'))
  assert.equal(occurrences(merged, 'Early access build for Windows 10 and 11, x64.'), 1)
  assert.equal(occurrences(merged, linuxSection), 1)
  assert.equal(occurrences(merged, digestLine(windowsDigest)), 1)
  assert.equal(occurrences(merged, digestLine(linuxDigest)), 1)
  assert.equal(linuxMerge(merged), merged)
  assert.equal(windowsMerge(merged), merged)
})

test('a published body that lost the Windows steps gets them back before the digest lines and keeps them on a rerun', () => {
  const lost = `${changelog}\n\n${linuxSection}\n\n${digestLine(windowsDigest)}\n\n${digestLine(linuxDigest)}\n`
  const restored = windowsMerge(lost)
  assert.equal(restored, `${changelog}\n\n${linuxSection}\n\n${windowsSection}\n\n${digestLine(windowsDigest)}\n\n${digestLine(linuxDigest)}\n`)
  assert.equal(windowsMerge(restored), restored)
  assert.equal(linuxMerge(restored), restored)
})

test('a body that GitHub returned with Windows line endings is recognised and not duplicated', () => {
  const crlf = createdBody(windowsSection, windowsDigest).replace(/\n/g, '\r\n')
  assert.equal(windowsMerge(crlf), crlf)
  const merged = linuxMerge(crlf)
  assert.equal(occurrences(merged, 'Early access build for Windows 10 and 11, x64.'), 1)
  assert.equal(occurrences(merged, linuxSection), 1)
  assert.equal(occurrences(merged, digestLine(windowsDigest)), 1)
  assert.equal(occurrences(merged, digestLine(linuxDigest)), 1)
})

test('the release notes merge refuses an empty section, a section with a digest line, and a malformed digest', () => {
  assert.throws(() => mergeReleaseNotes('notes', { section: '\n\n', setDigest: linuxDigest }), /section is empty/)
  assert.throws(() => mergeReleaseNotes('notes', { section: `${linuxSection}\n${digestLine(linuxDigest)}`, setDigest: linuxDigest }), /must not carry a release set digest/)
  assert.throws(() => mergeReleaseNotes('notes', { section: linuxSection, setDigest: 'not-a-digest' }), /valid release set digest/)
})

test('the Linux publish tool uploads the update list with the packages', async () => {
  const source = await readFile(new URL('./publish-linux-release.mjs', import.meta.url), 'utf8')
  assert.match(source, /\[LATEST_LINUX_MANIFEST_FILENAME, updateManifestPath\]\]\) \{/)
})

test('both publish tools write the release body through the one merge', async () => {
  for (const file of ['reconcile-github-release.mjs', 'publish-linux-release.mjs']) {
    const source = await readFile(new URL(`./${file}`, import.meta.url), 'utf8')
    assert.match(source, /mergeReleaseNotes\(release\.body \?\? '', \{ section: await readFile\(sectionFilename, 'utf8'\), setDigest: candidate\.setDigest \}\)/, `${file} must merge its section into the existing body`)
    assert.doesNotMatch(source, /appendSetDigest/, `${file} must not append only the digest`)
    assert.match(source, /!sectionFilename/, `${file} must require the section file`)
  }
})
