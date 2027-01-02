import { createPublicKey, verify } from 'node:crypto'

import { releaseSetDigestPayload, releaseSetSigningPayload, verifyReleaseSet } from './release-set.mjs'

export function linuxUpdateManifest(candidate, publicKey) {
  verifyReleaseSet(candidate)
  if (candidate.platform !== 'linux') throw new Error('The Linux update file needs a Linux release.')
  if (!/^[A-Za-z0-9_-]{43}$/.test(publicKey ?? '')) throw new Error('SESAME_RELEASE_CANDIDATE_PUBLIC_KEY must be a base64url Ed25519 public key.')
  const payload = releaseSetSigningPayload(candidate)
  const key = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), Buffer.from(publicKey, 'base64url')]), format: 'der', type: 'spki' })
  if (!candidate.candidateSigningKeyId || !verify(null, Buffer.from(payload), key, Buffer.from(candidate.candidateSignature ?? '', 'base64url'))) {
    throw new Error('The Linux release signature does not verify, so installed apps would refuse the update.')
  }
  return {
    version: candidate.version,
    packages: releaseSetDigestPayload(candidate),
    candidateReceipt: { payload, signingKeyId: candidate.candidateSigningKeyId, signature: candidate.candidateSignature },
  }
}
