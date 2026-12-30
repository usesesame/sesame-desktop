import { createPrivateKey, createPublicKey, sign, verify } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { releaseSetSigningPayload, syncFloorPayload, updateReceiptV3, verifyReleaseSet } from './release-set.mjs'

export function releaseSigningKey(seedValue) {
  const seed = Buffer.from(seedValue ?? '', 'base64url')
  if (seed.length !== 32) throw new Error('The release signing key must be a base64url 32-byte Ed25519 seed.')
  const key = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]), format: 'der', type: 'pkcs8' })
  const publicKey = createPublicKey(key).export({ format: 'der', type: 'spki' }).subarray(-32).toString('base64url')
  return { key, publicKey }
}

function releasePayloads(candidate, minimumSyncVersion) {
  verifyReleaseSet(candidate)
  return {
    candidate: releaseSetSigningPayload(candidate),
    ...(candidate.platform === 'windows' ? { updateReceipt: updateReceiptV3(candidate) } : {}),
    ...(candidate.platform === 'windows' && minimumSyncVersion ? { syncFloor: syncFloorPayload(candidate, minimumSyncVersion) } : {}),
  }
}

export function signReleasePayloads(candidate, minimumSyncVersion, key) {
  const payloads = releasePayloads(candidate, minimumSyncVersion)
  return Object.fromEntries(Object.entries(payloads).map(([name, payload]) => [name, sign(null, Buffer.from(payload), key).toString('base64url')]))
}

export function signedReleaseFiles({ candidate, minimumSyncVersion, signatures, signingKeyId, publicKey }) {
  if (!signingKeyId) throw new Error('The release signing key ID is required.')
  if (!/^[A-Za-z0-9_-]{43}$/.test(publicKey ?? '')) throw new Error('The release public key must be a base64url Ed25519 public key.')
  const verifier = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), Buffer.from(publicKey, 'base64url')]), format: 'der', type: 'spki' })
  const payloads = releasePayloads(candidate, minimumSyncVersion)
  for (const [name, payload] of Object.entries(payloads)) {
    if (typeof signatures?.[name] !== 'string' || !verify(null, Buffer.from(payload), verifier, Buffer.from(signatures[name], 'base64url'))) {
      throw new Error(`The ${name} signature is missing or does not fit this release. Sign it with: npm run release:sign -- v${candidate.version}`)
    }
  }
  const name = `sesame-${candidate.version}-${candidate.platform}-${candidate.architecture}`
  const receipt = (key) => ({ payload: payloads[key], signingKeyId, signature: signatures[key] })
  return {
    [`${name}.candidate.json`]: { ...candidate, candidateSigningKeyId: signingKeyId, candidateSignature: signatures.candidate },
    ...(payloads.updateReceipt ? { [`${name}.update-receipt.json`]: receipt('updateReceipt') } : {}),
    ...(payloads.syncFloor ? { [`${name}.sync-floor.json`]: receipt('syncFloor') } : {}),
  }
}

export async function writeReleaseFiles(files, directory) {
  await mkdir(directory, { recursive: true })
  for (const [name, value] of Object.entries(files)) {
    await writeFile(path.join(directory, name), `${JSON.stringify(value, null, 2)}\n`, 'utf8')
    process.stdout.write(`Created ${path.join(directory, name)}\n`)
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [input, output] = process.argv.slice(2)
  if (!input || !output) throw new Error('Usage: node tools/release-signature.mjs <unsigned-candidate.json> <output-directory>')
  const bytes = await readFile(input, 'utf8')
  await writeReleaseFiles(signedReleaseFiles({
    candidate: JSON.parse(bytes),
    minimumSyncVersion: process.env.SESAME_SYNC_MINIMUM_VERSION?.trim(),
    signatures: JSON.parse(process.env.SESAME_RELEASE_SIGNATURE?.trim() || '{}'),
    signingKeyId: process.env.SESAME_RELEASE_CANDIDATE_KEY_ID,
    publicKey: process.env.SESAME_RELEASE_CANDIDATE_PUBLIC_KEY,
  }), path.resolve(output))
}
