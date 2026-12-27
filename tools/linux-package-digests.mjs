#!/usr/bin/env node
import { appendFile, lstat, mkdir, readdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

import { builtPackagesOf } from './release-app.mjs'
import { assertSafeReleaseFilename, sha256 } from './release-evidence-lib.mjs'
import { discoverLinuxPackages, linuxFormats, linuxPackageSuffix } from './release-platforms/linux.mjs'

export const DIGEST_VARIABLES = ['SESAME_DEB_RPM_DIGESTS', 'SESAME_APPIMAGE_DIGESTS']

export async function recordPackages(bundleRoot, destination, formats) {
  if (formats.length === 0 || new Set(formats).size !== formats.length || formats.some((format) => !linuxFormats.includes(format))) {
    throw new Error(`Name each package format once, from ${linuxFormats.join(', ')}.`)
  }
  const packages = await discoverLinuxPackages(bundleRoot, 'x86_64', formats)
  await mkdir(destination, { recursive: true })
  const records = []
  for (const { format, path: source } of packages) {
    const filename = assertSafeReleaseFilename(path.basename(source))
    const contents = await readFile(source)
    await writeFile(path.join(destination, filename), contents, { flag: 'wx' })
    records.push({ format, filename, sha256: sha256(contents), bytes: contents.length })
  }
  return records
}

const readRecords = (environment, name) => {
  let records
  try {
    records = JSON.parse(environment[name] ?? '')
  } catch {
    throw new Error(`${name} does not hold the digests the build job recorded.`)
  }
  if (!Array.isArray(records) || records.length === 0) throw new Error(`${name} does not hold the digests the build job recorded.`)
  return records
}

export function expectedPackages(environment) {
  const records = DIGEST_VARIABLES.flatMap((name) => readRecords(environment, name))
  const formats = records.map((record) => record?.format).sort()
  if (JSON.stringify(formats) !== JSON.stringify([...linuxFormats].sort())) {
    throw new Error(`The recorded digests must name ${linuxFormats.join(', ')} once each.`)
  }
  for (const record of records) {
    assertSafeReleaseFilename(record.filename, `The recorded ${record.format} filename`)
    if (!record.filename.endsWith(linuxPackageSuffix(record.format))) throw new Error(`The recorded ${record.format} filename has the wrong ending.`)
    if (typeof record.sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(record.sha256)) throw new Error(`The recorded ${record.format} digest is not a SHA-256.`)
    if (!Number.isSafeInteger(record.bytes) || record.bytes < 1) throw new Error(`The recorded ${record.format} size is invalid.`)
  }
  return records
}

export async function verifyPackages(directory, records) {
  const present = (await readdir(directory)).filter((name) => linuxFormats.some((format) => name.toLowerCase().endsWith(linuxPackageSuffix(format).toLowerCase()))).sort()
  const expected = records.map((record) => record.filename).sort()
  if (JSON.stringify(present) !== JSON.stringify(expected)) {
    throw new Error(`Expected exactly ${expected.join(', ')} but found ${present.join(', ') || 'no package'}.`)
  }
  for (const record of records) {
    const file = path.join(directory, record.filename)
    if (!(await lstat(file)).isFile()) throw new Error(`${record.filename} is not a regular file.`)
    const contents = await readFile(file)
    if (contents.length !== record.bytes || sha256(contents) !== record.sha256) {
      throw new Error(`${record.filename} is not the package the build job recorded.`)
    }
  }
}

async function main([command, ...args]) {
  if (command === 'record' && args.length >= 2) {
    const [destination, ...formats] = args
    if (!process.env.GITHUB_OUTPUT) throw new Error('GITHUB_OUTPUT is required to record digests.')
    const records = await recordPackages(builtPackagesOf('linux', process.cwd()), destination, formats)
    await appendFile(process.env.GITHUB_OUTPUT, `packages=${JSON.stringify(records)}\n`)
    for (const record of records) process.stdout.write(`Recorded ${record.sha256}  ${record.filename}\n`)
    return
  }
  if (command === 'verify' && args.length === 1) {
    const records = expectedPackages(process.env)
    await verifyPackages(args[0], records)
    for (const record of records) process.stdout.write(`Verified ${record.sha256}  ${record.filename}\n`)
    return
  }
  throw new Error('Usage: node tools/linux-package-digests.mjs record <destination> <format...> | verify <directory>')
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    await main(process.argv.slice(2))
  } catch (error) {
    console.error(`Linux package digest check failed: ${error.message}`)
    process.exit(1)
  }
}
