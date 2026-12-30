import { createHash } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { execFile } from 'node:child_process'
import { promisify } from 'node:util'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { prepareReleaseSet } from './release-set.mjs'
import { releaseSigningKey, signReleasePayloads, signedReleaseFiles, writeReleaseFiles } from './release-signature.mjs'

const workspace = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')

async function prepareCandidate(arguments_) {
  const [artifactPath, signaturePath, sigstorePath, authenticodePath] = arguments_
  if (!artifactPath || !signaturePath || !sigstorePath) {
    throw new Error('Usage: node tools/create-updater-artifacts.mjs <artifact> <tauri-signature> <sigstore-evidence.json> [authenticode-evidence.json]')
  }

  const artifactObjectKey = process.env.SESAME_RELEASE_ARTIFACT_OBJECT_KEY
  const signingKeyID = process.env.SESAME_UPDATER_SIGNING_KEY_ID
  const updaterPublicKey = process.env.SESAME_UPDATER_PUBLIC_KEY
  const supportedWindows = process.env.SESAME_SUPPORTED_WINDOWS
  const releaseNotesURL = process.env.SESAME_RELEASE_NOTES_URL
  const publicArtifactURL = process.env.SESAME_PUBLIC_UPDATE_ARTIFACT_URL
  const verifyBin = process.env.SESAME_UPDATER_VERIFY_BIN?.trim()
  const channel = process.env.SESAME_RELEASE_CHANNEL ?? 'beta'
  const architecture = process.env.SESAME_RELEASE_ARCHITECTURE
  const validHTTPSURL = (value) => {
    try {
      const url = new URL(value)
      return url.protocol === 'https:' && url.hostname !== '' && url.username === '' && url.password === '' && url.hash === ''
    } catch {
      return false
    }
  }
  const validObjectKey = (value) => typeof value === 'string' && /^[A-Za-z0-9][A-Za-z0-9._/-]{0,1023}$/.test(value) && !value.includes('//') && !value.split('/').some((part) => part === '.' || part === '..')
  if (!validObjectKey(artifactObjectKey)) {
    throw new Error('SESAME_RELEASE_ARTIFACT_OBJECT_KEY must be an opaque private-storage object key, not a URL.')
  }
  if (!signingKeyID || signingKeyID.length > 120) {
    throw new Error('SESAME_UPDATER_SIGNING_KEY_ID is required.')
  }
  if (!updaterPublicKey || !supportedWindows || !validHTTPSURL(releaseNotesURL)) {
    throw new Error('The updater public key, supported Windows versions, and an HTTPS release-notes URL are required.')
  }
  if (architecture !== 'x86_64' && architecture !== 'aarch64') {
    throw new Error('SESAME_RELEASE_ARCHITECTURE must be x86_64 or aarch64 and must describe the built artifact, not the CI runner.')
  }
  if (!verifyBin) {
    throw new Error('SESAME_UPDATER_VERIFY_BIN must point at the verify-updater-artifact executable built from this commit.')
  }

  const run = promisify(execFile)
  const packageJSON = JSON.parse(await readFile(path.join(workspace, 'package.json'), 'utf8'))
  const [artifact, signature, sigstore, authenticode] = await Promise.all([
    readFile(artifactPath),
    readFile(signaturePath, 'utf8'),
    readFile(sigstorePath, 'utf8').then(JSON.parse),
    authenticodePath ? readFile(authenticodePath, 'utf8').then(JSON.parse) : Promise.resolve(null),
  ])
  const updaterSignature = signature.trim()
  if (updaterSignature.length < 64) throw new Error('The Tauri updater signature is missing or malformed.')
  const verifierEnvironment = {
    SESAME_UPDATER_PUBLIC_KEY: updaterPublicKey,
    ...(process.platform === 'win32' && process.env.SystemRoot ? { SystemRoot: process.env.SystemRoot } : {}),
  }
  await run(path.resolve(verifyBin), [artifactPath, signaturePath], { env: verifierEnvironment })
  if (authenticode !== null && (typeof authenticode !== 'object' || Array.isArray(authenticode))) {
    throw new Error('Authenticode evidence must be a JSON object produced by the signing job.')
  }

  const authenticodeVerified = authenticode?.verified === true
  const authenticodeSubject = typeof authenticode?.subject === 'string' ? authenticode.subject : ''
  const authenticodeThumbprint = typeof authenticode?.thumbprint === 'string' ? authenticode.thumbprint : ''
  if (authenticodeVerified && (!authenticodeSubject || !authenticodeThumbprint)) {
    throw new Error('Verified Authenticode evidence must include both subject and thumbprint.')
  }
  const artifactSHA256 = createHash('sha256').update(artifact).digest('hex')
  if (
    sigstore === null || typeof sigstore !== 'object' || Array.isArray(sigstore) ||
    sigstore.schemaVersion !== 1 || sigstore.verified !== true || sigstore.transparencyLogVerified !== true ||
    sigstore.artifactSha256 !== artifactSHA256 || typeof sigstore.issuer !== 'string' || !sigstore.issuer ||
    typeof sigstore.certificateIdentity !== 'string' || !sigstore.certificateIdentity ||
    typeof sigstore.artifactBundleSha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sigstore.artifactBundleSha256)
  ) {
    throw new Error('Sigstore evidence must be a verified, transparency-logged record for the exact artifact.')
  }
  const distributionClass = authenticodeVerified ? 'production' : 'early_access'

  if (!validHTTPSURL(publicArtifactURL)) {
    throw new Error('SESAME_PUBLIC_UPDATE_ARTIFACT_URL must be the HTTPS URL the installer is downloaded from.')
  }
  const candidate = prepareReleaseSet({
    version: packageJSON.version,
    channel,
    platform: 'windows',
    architecture,
    supportedWindows,
    releaseNotesUrl: releaseNotesURL,
    artifacts: [{
      format: 'nsis',
      architecture,
      url: publicArtifactURL,
      objectKey: artifactObjectKey,
      sha256: artifactSHA256,
      bytes: artifact.length,
      updaterCapable: true,
      updaterSignature,
      updaterSigningKeyId: signingKeyID,
      distributionClass,
      sigstoreEvidence: sigstore,
      sigstoreVerified: true,
      sigstoreIssuer: sigstore.issuer,
      sigstoreIdentity: sigstore.certificateIdentity,
      sigstoreBundleSha256: sigstore.artifactBundleSha256,
      // Explicit false so no release path mistakes Sigstore or an updater signature for Windows publisher signing.
      authenticodeVerified,
      ...(authenticode === null ? {} : {
        authenticodeEvidence: authenticode,
        authenticodeSubject,
        authenticodeThumbprint,
      }),
    }],
  })
  return candidate
}

const arguments_ = process.argv.slice(2)
if (arguments_[0] === '--prepare') {
  if (process.env.SESAME_RELEASE_CANDIDATE_SIGNING_KEY) throw new Error('Candidate preparation must not receive a signing key.')
  const candidate = await prepareCandidate(arguments_.slice(1))
  await writeReleaseFiles({ 'unsigned-candidate.json': candidate }, path.join(workspace, 'candidate-input'))
} else {
  const candidate = await prepareCandidate(arguments_)
  const signer = releaseSigningKey(process.env.SESAME_RELEASE_CANDIDATE_SIGNING_KEY)
  const minimumSyncVersion = process.env.SESAME_SYNC_MINIMUM_VERSION?.trim()
  await writeReleaseFiles(signedReleaseFiles({
    candidate,
    minimumSyncVersion,
    signatures: signReleasePayloads(candidate, minimumSyncVersion, signer.key),
    signingKeyId: process.env.SESAME_RELEASE_CANDIDATE_SIGNING_KEY_ID,
    publicKey: signer.publicKey,
  }), path.join(workspace, 'release-artifacts'))
}
