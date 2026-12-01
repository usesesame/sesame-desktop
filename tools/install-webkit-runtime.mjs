#!/usr/bin/env node
import { execFile } from 'node:child_process'
import { readFile, readdir, lstat, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { promisify } from 'node:util'
import { fileURLToPath } from 'node:url'

const run = promisify(execFile)

export const listStagedFiles = async (stage) => {
  const files = []
  const walk = async (directory) => {
    for (const entry of await readdir(directory, { withFileTypes: true })) {
      const full = path.join(directory, entry.name)
      const info = await lstat(full)
      if (info.isDirectory()) await walk(full)
      else files.push(`/${path.relative(stage, full)}`)
    }
  }
  await walk(stage)
  return files.sort()
}

export const parseOwners = (output) => {
  const owners = new Map()
  for (const line of output.split('\n')) {
    const separator = line.indexOf(': /')
    if (separator < 0) continue
    const file = line.slice(separator + 2).trim()
    const packages = line.slice(0, separator).split(',').map((name) => name.trim()).filter(Boolean)
    owners.set(file, packages)
  }
  return owners
}

export const ownerLookupFailure = (result) => {
  if (!(result instanceof Error)) return null
  const unowned = /^dpkg-query: no path found matching pattern /
  const unexpected = (result.stderr ?? '').split('\n').filter((line) => line.trim() && !unowned.test(line))
  if (result.code === 1 && !result.signal && unexpected.length === 0) return null
  return `dpkg-query could not say which packages own the pinned WebKitGTK files: ${result.signal ?? result.code ?? result.message}\n${unexpected.join('\n')}`.trim()
}

export const planInstall = (files, owners) => {
  const packages = new Set()
  const added = []
  for (const file of files) {
    const owning = owners.get(file)
    if (owning && owning.length > 0) owning.forEach((name) => packages.add(name))
    else added.push(file)
  }
  return { packages: [...packages].sort(), added }
}

const ownersOf = async (files) => {
  const owners = new Map()
  for (let start = 0; start < files.length; start += 200) {
    const batch = files.slice(start, start + 200)
    const result = await run('dpkg-query', ['-S', ...batch], { maxBuffer: 32 * 1024 * 1024 }).catch((error) => error)
    const failure = ownerLookupFailure(result)
    if (failure) throw new Error(failure)
    for (const [file, packages] of parseOwners(result.stdout ?? '')) owners.set(file, packages)
  }
  return owners
}

const sudo = (args) => run('sudo', args, { maxBuffer: 32 * 1024 * 1024 })

export const isLinkedFile = (file) => /\.so(\.\d+)*$/.test(file) || /\/WebKit[A-Za-z]+Process$/.test(file)

export const missingLibraries = (file, output) => output.split('\n')
  .map((line) => line.match(/^\s*(\S+) => not found/))
  .filter(Boolean)
  .map((match) => `${file} needs ${match[1]}`)

export const linkCheckFailure = (file, result) => {
  if (!(result instanceof Error)) return null
  return `ldd could not check ${file}: ${result.signal ?? result.code ?? result.message}${result.stderr ? `\n${result.stderr.trim()}` : ''}`
}

const checkLinks = async (files) => {
  const missing = []
  for (const file of files.filter(isLinkedFile)) {
    const result = await run('ldd', [file], { maxBuffer: 4 * 1024 * 1024 }).catch((error) => error)
    const failure = linkCheckFailure(file, result)
    if (failure) throw new Error(failure)
    missing.push(...missingLibraries(file, result.stdout))
  }
  if (missing.length > 0) throw new Error(`The pinned WebKitGTK needs libraries this system does not have:\n${missing.join('\n')}`)
}

const install = async (runtime, record) => {
  const stage = path.join(path.resolve(runtime), 'stage')
  const files = await listStagedFiles(stage)
  if (!files.some((file) => /\/libwebkit2gtk-4\.1\.so\.0(\.|$)/.test(file))) throw new Error(`${stage} holds no libwebkit2gtk-4.1.`)
  const plan = planInstall(files, await ownersOf(files))
  await writeFile(record, `${JSON.stringify(plan, null, 2)}\n`)
  await sudo(['cp', '-a', `${stage}/usr/.`, '/usr/'])
  await sudo(['ldconfig'])
  await checkLinks(files)
  process.stdout.write(`Installed ${files.length} files of the pinned WebKitGTK over ${plan.packages.length} Ubuntu packages, with ${plan.added.length} new files.\n`)
}

const restore = async (record) => {
  const plan = JSON.parse(await readFile(record, 'utf8'))
  if (plan.packages.length > 0) {
    await sudo(['apt-get', 'install', '--reinstall', '--no-install-recommends', '-y', ...plan.packages])
  }
  for (let start = 0; start < plan.added.length; start += 200) {
    await sudo(['rm', '-f', '--', ...plan.added.slice(start, start + 200)])
  }
  await sudo(['ldconfig'])
  const verify = await run('dpkg', ['--verify', ...plan.packages]).catch((error) => error)
  if (verify.code || (verify.stdout ?? '').trim()) {
    throw new Error(`Ubuntu's WebKitGTK packages did not come back unchanged:\n${verify.stdout ?? ''}`)
  }
  process.stdout.write(`Restored ${plan.packages.length} Ubuntu packages and removed ${plan.added.length} added files.\n`)
}

const main = async () => {
  const argument = (name) => {
    const at = process.argv.indexOf(name)
    return at >= 0 ? process.argv[at + 1] : undefined
  }
  if (argument('--restore')) return restore(argument('--restore'))
  if (argument('--runtime') && argument('--record')) return install(argument('--runtime'), argument('--record'))
  throw new Error('Usage: node tools/install-webkit-runtime.mjs --runtime <runtime folder> --record <plan file> | --restore <plan file>')
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  })
}
