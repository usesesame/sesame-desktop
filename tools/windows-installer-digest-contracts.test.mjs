import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { discoverWindowsPackages } from './release-platforms/windows.mjs'

const tool = path.join(import.meta.dirname, 'windows-installer-digest.mjs')
const bundle = 'src-lattice/target/bundle/release/bundle/nsis'
const name = 'Sesame_1.2.3_x64-setup.exe'

async function project(t) {
  const directory = await mkdtemp(path.join(tmpdir(), 'sesame-installer-digest-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  await writeFile(path.join(directory, 'package.json'), '{"version":"1.2.3"}')
  const put = async (filename, text = 'fictional installer') => {
    await mkdir(path.join(directory, bundle), { recursive: true })
    await writeFile(path.join(directory, bundle, filename), text)
  }
  const output = path.join(directory, 'output')
  const record = async () => {
    const { status, stderr } = spawnSync(process.execPath, [tool, 'record', 'release-packages'], { cwd: directory, encoding: 'utf8', env: { ...process.env, GITHUB_OUTPUT: output } })
    return { status, stderr, output: await readFile(output, 'utf8').catch(() => '') }
  }
  return { directory, put, record }
}

test('the built installer is copied and its digest recorded', async (t) => {
  const { directory, put, record } = await project(t)
  await put(name)
  const digest = createHash('sha256').update('fictional installer').digest('hex')
  const { status, stderr, output } = await record()
  assert.equal(status, 0, stderr)
  assert.equal(output, `name=${name}\nsha256=${digest}\n`)
  await writeFile(path.join(directory, 'release-packages', 'nsis', `${name}.sig`), 'fictional')
  const [found] = await discoverWindowsPackages(path.join(directory, 'release-packages'), 'x86_64')
  assert.equal(await readFile(found.path, 'utf8'), 'fictional installer')
})

test('an unclear Windows build is never recorded', async (t) => {
  const cases = {
    'no installer': [() => {}, /ENOENT|no installer/],
    'an empty folder': [({ directory }) => mkdir(path.join(directory, bundle), { recursive: true }), /Expected exactly/],
    'another version': [({ put }) => put('Sesame_1.2.2_x64-setup.exe'), /Expected exactly Sesame_1\.2\.3_x64-setup\.exe/],
    'two installers': [async ({ put }) => { await put(name); await put('Sesame_1.2.2_x64-setup.exe') }, /Expected exactly/],
    'a program beside the installer': [async ({ put }) => { await put(name); await put('sesame.EXE') }, /Expected exactly/],
  }
  for (const [label, [prepare, reason]] of Object.entries(cases)) {
    const value = await project(t)
    await prepare(value)
    const { status, stderr, output } = await value.record()
    assert.equal(status, 1, `${label} was recorded`)
    assert.match(stderr, reason, label)
    assert.equal(output, '', label)
  }
})

test('a recorded installer is never replaced', async (t) => {
  const { directory, put, record } = await project(t)
  await put(name)
  assert.equal((await record()).status, 0)
  await put(name, 'altered')
  assert.equal((await record()).status, 1)
  assert.equal(await readFile(path.join(directory, 'release-packages', 'nsis', name), 'utf8'), 'fictional installer')
})
