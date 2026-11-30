#!/usr/bin/env node
import { execFile } from 'node:child_process'
import { appendFile, lstat, mkdir, mkdtemp, readdir, readFile, readlink, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { promisify } from 'node:util'
import { fileURLToPath } from 'node:url'

import { readSource } from './build-webkit-runtime.mjs'
import { RELEASE_REPOSITORY, SIGSTORE_ISSUER, releaseIdentity } from './release-evidence-lib.mjs'

const run = promisify(execFile)

export const RUNTIME_WORKFLOW = '.github/workflows/webkit-runtime.yml'
export const RUNTIME_SIGNER = releaseIdentity(RELEASE_REPOSITORY, RUNTIME_WORKFLOW, 'refs/heads/main')
const TOP_LEVEL = new Set(['build-record.txt', 'cmake-options.txt', 'elf-dependencies.txt', 'stage', 'stage-sha256.txt'])

export const runtimeAssets = (key) => {
  if (!/^webkit-runtime-[0-9a-f]{64}$/.test(key ?? '')) throw new Error(`${key} is not a WebKitGTK runtime cache key.`)
  return { tag: key, tarball: `${key}.tar.gz`, bundle: `${key}.tar.gz.sigstore.json` }
}

export const publishedRelease = (release, key) => {
  const { tarball, bundle } = runtimeAssets(key)
  if (!release || release.tag_name !== key || release.draft !== false || release.prerelease !== true) return false
  const uploaded = (release.assets ?? []).filter((asset) => asset?.state === 'uploaded').map((asset) => asset.name)
  return uploaded.includes(tarball) && uploaded.includes(bundle)
}

export const archiveProblems = (names) => {
  const problems = []
  const tops = new Set()
  for (const name of names) {
    const trimmed = name.replace(/^\.\//, '').replace(/\/$/, '')
    if (!trimmed) continue
    const parts = trimmed.split('/')
    if (name.startsWith('/') || parts.includes('..')) problems.push(`${name} leaves the runtime folder`)
    else if (!TOP_LEVEL.has(parts[0])) problems.push(`${name} is not part of a runtime`)
    else tops.add(parts[0])
  }
  for (const needed of ['build-record.txt', 'stage', 'stage-sha256.txt']) {
    if (!tops.has(needed)) problems.push(`the archive has no ${needed}`)
  }
  return problems
}

export const linkEscapes = (root, link, target) => {
  if (path.posix.isAbsolute(target)) return true
  const resolved = path.posix.resolve(path.posix.dirname(link), target)
  return resolved !== root && !resolved.startsWith(`${root}/`)
}

const findRelease = async (repository, key) => {
  const result = await run('gh', ['api', `repos/${repository}/releases/tags/${runtimeAssets(key).tag}`], { maxBuffer: 8 * 1024 * 1024 }).catch((error) => error)
  if (result instanceof Error) {
    if (/HTTP 404/.test(`${result.stderr ?? ''}${result.stdout ?? ''}`)) return null
    throw new Error(`GitHub did not answer for the runtime release ${key}: ${(result.stderr ?? result.message).trim()}`)
  }
  return JSON.parse(result.stdout)
}

export const runtimeIsPublished = async (repository, key) => publishedRelease(await findRelease(repository, key), key)

const checkLinks = async (root, directory = root) => {
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const full = path.join(directory, entry.name)
    const info = await lstat(full)
    if (info.isSymbolicLink()) {
      const target = await readlink(full)
      if (linkEscapes(root, full, target)) throw new Error(`${full} points outside the runtime at ${target}.`)
    } else if (info.isDirectory()) {
      await checkLinks(root, full)
    } else if (!info.isFile()) {
      throw new Error(`${full} is not a regular file, folder or link.`)
    }
  }
}

export const unpackRuntime = async (archive, out) => {
  const existing = await readdir(out).catch(() => [])
  if (existing.length > 0) throw new Error(`${out} must be new or empty.`)
  const { stdout } = await run('tar', ['-tzf', archive], { maxBuffer: 32 * 1024 * 1024 })
  const problems = archiveProblems(stdout.split('\n').filter(Boolean))
  if (problems.length > 0) throw new Error(`The runtime archive is not safe to unpack:\n${problems.join('\n')}`)
  await mkdir(out, { recursive: true })
  const root = path.resolve(out)
  try {
    await run('tar', ['-xzf', archive, '-C', root, '--no-same-owner', '--no-same-permissions', '--no-overwrite-dir'])
    await checkLinks(root)
    await run('sha256sum', ['--strict', '--quiet', '-c', '../stage-sha256.txt'], { cwd: path.join(root, 'stage') })
    const listed = (await readFile(path.join(root, 'stage-sha256.txt'), 'utf8')).split('\n').filter(Boolean).length
    const { stdout: present } = await run('find', ['.', '-type', 'f'], { cwd: path.join(root, 'stage'), maxBuffer: 8 * 1024 * 1024 })
    if (present.split('\n').filter(Boolean).length !== listed) throw new Error('The runtime stage holds files that stage-sha256.txt does not list.')
    const version = (await readFile(path.join(root, 'build-record.txt'), 'utf8')).match(/^version=(\S+)$/m)?.[1]
    if (version !== readSource().version) throw new Error(`The runtime is WebKitGTK ${version}, and the recipe pins ${readSource().version}.`)
  } catch (error) {
    await rm(root, { recursive: true, force: true })
    throw error
  }
}

const fetchRuntime = async ({ repository, key, out }) => {
  const { tag, tarball, bundle } = runtimeAssets(key)
  if (!(await runtimeIsPublished(repository, key))) return false
  if ((await readdir(out).catch(() => [])).length > 0) throw new Error(`${out} must be new or empty.`)
  const download = await mkdtemp(path.join(tmpdir(), 'sesame-webkit-runtime-'))
  try {
    await run('gh', ['release', 'download', tag, '--repo', repository, '--pattern', tarball, '--pattern', bundle, '--dir', download])
    const archive = path.join(download, tarball)
    await run(process.env.SESAME_COSIGN_BIN?.trim() || 'cosign', ['verify-blob', archive, '--bundle', path.join(download, bundle), '--certificate-identity', RUNTIME_SIGNER, '--certificate-oidc-issuer', SIGSTORE_ISSUER])
    await unpackRuntime(archive, out)
    return true
  } finally {
    await rm(download, { recursive: true, force: true })
  }
}

const main = async () => {
  const argument = (name) => {
    const at = process.argv.indexOf(name)
    return at >= 0 ? process.argv[at + 1] : undefined
  }
  const repository = process.env.GITHUB_REPOSITORY ?? RELEASE_REPOSITORY
  const key = argument('--key')
  const output = async (found) => {
    if (process.env.GITHUB_OUTPUT) await appendFile(process.env.GITHUB_OUTPUT, `found=${found}\n`)
  }
  if (process.argv.includes('--check')) {
    const found = await runtimeIsPublished(repository, key)
    process.stdout.write(found ? `The runtime ${key} is published.\n` : `No runtime is published for ${key}.\n`)
    return output(found)
  }
  const out = argument('--out')
  if (!key || !out) throw new Error('Usage: node tools/fetch-webkit-runtime.mjs --key <cache key> (--check | --out <folder> [--allow-missing])')
  const found = await fetchRuntime({ repository, key, out })
  if (!found && !process.argv.includes('--allow-missing')) throw new Error(`No runtime is published for ${key}. The WebKitGTK runtime workflow on main publishes it.`)
  process.stdout.write(found ? `Fetched and verified the runtime ${key} into ${out}.\n` : `No runtime is published for ${key}.\n`)
  return output(found)
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  })
}
