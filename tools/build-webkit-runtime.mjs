#!/usr/bin/env node
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const workspace = dirname(dirname(fileURLToPath(import.meta.url)))
const recipe = join(workspace, 'tools', 'webkit-runtime')

export const readSource = (file = join(recipe, 'source.json')) => {
  const source = JSON.parse(readFileSync(file, 'utf8'))
  for (const field of ['version', 'url', 'signatureUrl', 'sha256', 'sha512', 'signingKeyFingerprint', 'builderImage', 'aptSnapshot']) {
    if (typeof source[field] !== 'string' || source[field].length === 0) throw new Error(`source.json needs ${field}.`)
  }
  if (!/^[0-9a-f]{64}$/.test(source.sha256)) throw new Error('source.json needs a SHA-256 in lowercase hex.')
  if (!/^[0-9a-f]{128}$/.test(source.sha512)) throw new Error('source.json needs a SHA-512 in lowercase hex.')
  if (!/^[0-9A-F]{40}$/.test(source.signingKeyFingerprint)) throw new Error('source.json needs a full key fingerprint.')
  if (!/@sha256:[0-9a-f]{64}$/.test(source.builderImage)) throw new Error('The builder image must be pinned by digest.')
  if (!/^\d{8}T\d{6}Z$/.test(source.aptSnapshot)) throw new Error('The apt snapshot must be a UTC timestamp.')
  return source
}

export const tarballName = (source) => `webkitgtk-${source.version}.tar.xz`

export const verifyTarball = (bytes, source) => {
  const sha256 = createHash('sha256').update(bytes).digest('hex')
  const sha512 = createHash('sha512').update(bytes).digest('hex')
  if (sha256 !== source.sha256 || sha512 !== source.sha512) {
    throw new Error(`The WebKitGTK ${source.version} tarball does not match the pinned hashes.`)
  }
}

const parseArguments = (argv) => {
  const options = {}
  for (let index = 0; index < argv.length; index += 2) {
    const name = argv[index]
    const value = argv[index + 1]
    if (!['--input', '--output', '--work'].includes(name) || !value) throw new Error('Use --input <folder> --work <folder> --output <new folder>.')
    options[name.slice(2)] = resolve(value)
  }
  if (!options.input || !options.output || !options.work) throw new Error('Use --input <folder> --work <folder> --output <new folder>.')
  return options
}

const download = async (url, file) => {
  const response = await fetch(url)
  if (!response.ok) throw new Error(`Downloading ${url} returned ${response.status}.`)
  writeFileSync(file, Buffer.from(await response.arrayBuffer()))
}

const run = (command, args) => {
  const result = spawnSync(command, args, { stdio: 'inherit' })
  if (result.status !== 0) throw new Error(`${command} ${args[0]} failed with status ${result.status}.`)
}

const capture = (command, args) => {
  const result = spawnSync(command, args, { encoding: 'utf8' })
  if (result.status !== 0) throw new Error(`${command} ${args[0]} failed with status ${result.status}.`)
  return result.stdout.trim()
}

export const containerName = (source, work) => `sesame-webkitgtk-build-${source.version}-${createHash('sha256').update(resolve(work)).digest('hex').slice(0, 12)}`

export const containerState = (inspect) => {
  if (inspect.status !== 0) return 'absent'
  return inspect.stdout.trim() === 'true' ? 'running' : 'stopped'
}

export const containerArguments = ({ source, input, output, work, image, user }) => [
  'run', '--detach',
  '--name', containerName(source, work),
  '--user', user,
  '--env', 'HOME=/tmp',
  '--network', 'none',
  '--cap-drop', 'ALL',
  '--security-opt', 'no-new-privileges',
  '--volume', `${input}:/input:ro`,
  '--volume', `${output}:/output`,
  '--volume', `${work}:/work`,
  '--env', `WEBKIT_VERSION=${source.version}`,
  '--env', `WEBKIT_SHA256=${source.sha256}`,
  '--env', `WEBKIT_KEY_FINGERPRINT=${source.signingKeyFingerprint}`,
  image,
  '/opt/recipe/build-inside.sh',
]

const main = async () => {
  if (process.platform !== 'linux') throw new Error('The WebKitGTK build runs only on Linux.')
  const { input, output, work } = parseArguments(process.argv.slice(2))
  const source = readSource()
  if (existsSync(output) && readdirSync(output).length > 0) throw new Error('The output folder must be new or empty.')
  mkdirSync(input, { recursive: true })
  mkdirSync(output, { recursive: true })
  mkdirSync(work, { recursive: true })
  const tarball = join(input, tarballName(source))
  if (!existsSync(tarball)) await download(source.url, tarball)
  if (!existsSync(`${tarball}.asc`)) await download(source.signatureUrl, `${tarball}.asc`)
  verifyTarball(readFileSync(tarball), source)
  const image = `sesame-webkitgtk-builder:${source.version}`
  run('docker', ['build', '--build-arg', `APT_SNAPSHOT=${source.aptSnapshot}`, '--tag', image, recipe])
  const name = containerName(source, work)
  const state = containerState(spawnSync('docker', ['inspect', '--format', '{{.State.Running}}', name], { encoding: 'utf8' }))
  if (state === 'running') throw new Error(`A WebKitGTK build is already running in ${work} as container ${name}.`)
  if (state === 'stopped') run('docker', ['rm', name])
  run('docker', containerArguments({ source, input, output, work, image, user: `${process.getuid()}:${process.getgid()}` }))
  spawnSync('docker', ['logs', '--follow', name], { stdio: 'inherit' })
  const status = Number(capture('docker', ['wait', name]))
  run('docker', ['rm', name])
  if (status !== 0) throw new Error(`The WebKitGTK build stopped with status ${status}.`)
  console.log(`Built WebKitGTK ${source.version} into ${join(output, 'stage')}.`)
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message)
    process.exit(1)
  })
}
