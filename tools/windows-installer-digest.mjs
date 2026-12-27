#!/usr/bin/env node
import { appendFile, mkdir, readdir, readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

import { builtPackagesOf } from './release-app.mjs'
import { sha256 } from './release-evidence-lib.mjs'

export async function recordInstaller(root, destination) {
  const { version } = JSON.parse(await readFile(path.join(root, 'package.json'), 'utf8'))
  const expected = `Sesame_${version}_x64-setup.exe`
  const folder = path.join(builtPackagesOf('windows', root), 'nsis')
  const found = (await readdir(folder)).filter((name) => name.toLowerCase().endsWith('.exe'))
  if (found.length !== 1 || found[0] !== expected) {
    throw new Error(`Expected exactly ${expected} but found ${found.join(', ') || 'no installer'}.`)
  }
  const contents = await readFile(path.join(folder, expected))
  await mkdir(path.join(destination, 'nsis'), { recursive: true })
  await writeFile(path.join(destination, 'nsis', expected), contents, { flag: 'wx' })
  return { name: expected, sha256: sha256(contents) }
}

async function main(args) {
  if (args.length !== 2 || args[0] !== 'record') throw new Error('Usage: node tools/windows-installer-digest.mjs record <destination>')
  if (!process.env.GITHUB_OUTPUT) throw new Error('GITHUB_OUTPUT is required to record the digest.')
  const installer = await recordInstaller(process.cwd(), args[1])
  await appendFile(process.env.GITHUB_OUTPUT, `name=${installer.name}\nsha256=${installer.sha256}\n`)
  process.stdout.write(`Recorded ${installer.sha256}  ${installer.name}\n`)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    await main(process.argv.slice(2))
  } catch (error) {
    console.error(`Windows installer digest failed: ${error.message}`)
    process.exit(1)
  }
}
