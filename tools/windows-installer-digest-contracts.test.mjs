import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { discoverWindowsPackages } from './release-platforms/windows.mjs'

const tool = path.join(import.meta.dirname, 'windows-installer-digest.mjs')
const bundles = { native: 'src-lattice/target/bundle/release/bundle/nsis', tauri: 'src-tauri/target/release/bundle/nsis' }
const name = 'Sesame_1.2.3_x64-setup.exe'

async function project(t, windows) {
  const directory = await mkdtemp(path.join(tmpdir(), 'sesame-installer-digest-'))
  t.after(() => rm(directory, { recursive: true, force: true }))
  await mkdir(path.join(directory, 'release'))
  await writeFile(path.join(directory, 'release', 'desktop-app.json'), `${JSON.stringify({ linux: 'native', windows }, null, 2)}\n`)
  await writeFile(path.join(directory, 'package.json'), '{"version":"1.2.3"}')
  const put = async (app, filename, text = `fictional ${app} installer`) => {
    await mkdir(path.join(directory, bundles[app]), { recursive: true })
    await writeFile(path.join(directory, bundles[app], filename), text)
  }
  const output = path.join(directory, 'output')
  const record = async () => {
    const { status, stderr } = spawnSync(process.execPath, [tool, 'record', 'release-packages'], { cwd: directory, encoding: 'utf8', env: { ...process.env, GITHUB_OUTPUT: output } })
    return { status, stderr, output: await readFile(output, 'utf8').catch(() => '') }
  }
  return { directory, put, record }
}

test('the installer of the chosen app is copied and its digest recorded', async (t) => {
  for (const app of Object.keys(bundles)) {
    const { directory, put, record } = await project(t, app)
    await put(app, name)
    const digest = createHash('sha256').update(`fictional ${app} installer`).digest('hex')
    const { status, stderr, output } = await record()
    assert.equal(status, 0, stderr)
    assert.equal(output, `name=${name}\nsha256=${digest}\n`)
    await writeFile(path.join(directory, 'release-packages', 'nsis', `${name}.sig`), 'fictional')
    const [found] = await discoverWindowsPackages(path.join(directory, 'release-packages'), 'x86_64')
    assert.equal(await readFile(found.path, 'utf8'), `fictional ${app} installer`)
  }
})

test('an unclear Windows build is never recorded', async (t) => {
  const cases = {
    'no installer': [() => {}, /ENOENT|no installer/],
    'an empty folder': [({ directory }) => mkdir(path.join(directory, bundles.native), { recursive: true }), /found no installer/],
    'only the other app': [({ put }) => put('tauri', name), /ships the native app for windows, but .* holds packages of the tauri app/],
    'both apps': [async ({ put }) => { await put('native', name); await put('tauri', name) }, /holds packages of the tauri app/],
    'another version': [({ put }) => put('native', 'Sesame_1.2.2_x64-setup.exe'), /Expected exactly Sesame_1\.2\.3_x64-setup\.exe/],
    'two installers': [async ({ put }) => { await put('native', name); await put('native', 'Sesame_1.2.2_x64-setup.exe') }, /Expected exactly/],
    'a program beside the installer': [async ({ put }) => { await put('native', name); await put('native', 'sesame.EXE') }, /Expected exactly/],
  }
  for (const [label, [prepare, reason]] of Object.entries(cases)) {
    const value = await project(t, 'native')
    await prepare(value)
    const { status, stderr, output } = await value.record()
    assert.equal(status, 1, `${label} was recorded`)
    assert.match(stderr, reason, label)
    assert.equal(output, '', label)
  }
})

test('a recorded installer is never replaced', async (t) => {
  const { directory, put, record } = await project(t, 'native')
  await put('native', name)
  assert.equal((await record()).status, 0)
  await put('native', name, 'altered')
  assert.equal((await record()).status, 1)
  assert.equal(await readFile(path.join(directory, 'release-packages', 'nsis', name), 'utf8'), 'fictional native installer')
})
