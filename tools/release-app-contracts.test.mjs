import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'

import { chosenApp, chosenAppsFile, desktopApps, parseChosenApps, releasedPlatforms } from './release-app.mjs'

const root = join(import.meta.dirname, '..')
const releaseWorkflows = ['release-early-access.yml', 'release-linux-early-access.yml']
const readWorkflow = (name) => readFileSync(join(root, '.github', 'workflows', name), 'utf8').replaceAll('\r\n', '\n').replaceAll(/^ *#.*\n/gm, '')
const written = (chosen) => `${JSON.stringify(chosen, null, 2)}\n`

const refusedSettings = {
  'a missing file': [null, /cannot be read/],
  'an unknown app': [written({ linux: 'native', windows: 'Native' }), /unknown app for windows/],
  'an empty app': [written({ linux: '', windows: 'tauri' }), /unknown app for linux/],
  'a system that is not named': [written({ linux: 'native' }), /exactly linux and windows/],
  'a system that does not exist': [written({ linux: 'native', macos: 'native', windows: 'native' }), /exactly linux and windows/],
  'a list': [written(['native', 'native']), /exactly linux and windows/],
  'no value': ['null\n', /exactly linux and windows/],
  'text that is not JSON': ['native\n', /not JSON/],
  'a system that is named twice': ['{\n  "linux": "tauri",\n  "linux": "native",\n  "windows": "native"\n}\n', /repeats a system/],
}

function jobs(workflow) {
  const body = workflow.slice(workflow.indexOf('\njobs:\n') + '\njobs:\n'.length)
  return new Map(body.split(/\n(?= {2}[a-z][a-z0-9-]*:\n)/).map((job) => [job.match(/^\s*([a-z][a-z0-9-]*):/)[1], job]))
}

const steps = (job) => job.split(/\n(?= {6}- )/).slice(1)

function runGateStep(workflow, setting) {
  const step = steps(jobs(readWorkflow(workflow)).get('gate')).find((entry) => /release-app\.mjs/.test(entry))
  assert.ok(step, `${workflow} never reads which app it ships`)
  assert.doesNotMatch(step, /continue-on-error|\bif:/, `${workflow} can go on without the setting`)
  assert.match(step, /^ {6}- name: [^\n]+\n {8}id: app\n {8}run: node tools\/release-app\.mjs\s*$/)
  const copy = mkdtempSync(join(tmpdir(), 'sesame-release-app-'))
  try {
    for (const folder of ['tools', dirname(chosenAppsFile)]) mkdirSync(join(copy, folder))
    copyFileSync(join(root, 'tools', 'release-app.mjs'), join(copy, 'tools', 'release-app.mjs'))
    if (setting !== null) writeFileSync(join(copy, chosenAppsFile), setting)
    const output = join(copy, 'output')
    writeFileSync(output, '')
    const [command, ...args] = step.match(/run: (.+)\s*$/)[1].split(' ')
    assert.equal(command, 'node')
    const result = spawnSync(process.execPath, args, { cwd: copy, env: { ...process.env, GITHUB_OUTPUT: output }, encoding: 'utf8' })
    return { status: result.status, stderr: result.stderr, output: readFileSync(output, 'utf8') }
  } finally {
    rmSync(copy, { recursive: true, force: true })
  }
}

test('each system chooses its app on its own', () => {
  for (const linux of desktopApps) {
    for (const windows of desktopApps) {
      const setting = written({ linux, windows })
      assert.deepEqual(parseChosenApps(setting), { linux, windows })
      assert.deepEqual(parseChosenApps(setting.replaceAll('\n', '\r\n')), { linux, windows })
      for (const workflow of releaseWorkflows) {
        const { status, stderr, output } = runGateStep(workflow, setting)
        assert.equal(status, 0, stderr)
        assert.equal(output, `linux=${linux}\nwindows=${windows}\n`)
      }
    }
  }
})

test('neither release workflow goes on without a clear choice for both systems', () => {
  for (const [label, [setting, reason]] of Object.entries(refusedSettings)) {
    for (const workflow of releaseWorkflows) {
      const { status, stderr, output } = runGateStep(workflow, setting)
      assert.equal(status, 1, `${workflow} accepted ${label}`)
      assert.match(stderr, reason, label)
      assert.equal(output, '', `${workflow} passed an app on after ${label}`)
    }
  }
  assert.throws(() => chosenApp('macos'), /No app is chosen for macos/)
})

test('both release workflows pass the choice on, and every later job waits for it', () => {
  for (const workflow of releaseWorkflows) {
    const all = jobs(readWorkflow(workflow))
    assert.equal([...all.keys()][0], 'gate')
    for (const platform of releasedPlatforms) {
      assert.match(all.get('gate'), new RegExp(`\n {4}outputs:\n(?: {6}[^\n]+\n)* {6}${platform}: \\$\\{\\{ steps\\.app\\.outputs\\.${platform} \\}\\}\n`), `${workflow} does not pass on the app for ${platform}`)
    }
    const needs = new Map([...all].map(([name, job]) => [name, (job.match(/\n {4}needs: \[?([^\]\n]+)\]?\n/)?.[1] ?? '').split(',').map((entry) => entry.trim()).filter(Boolean)]))
    const waits = (name, seen = new Set()) => name === 'gate' || needs.get(name).some((entry) => !seen.has(entry) && waits(entry, new Set([...seen, name])))
    for (const name of all.keys()) assert.ok(waits(name), `${workflow} ${name} does not wait for the gate`)
  }
})

test('the setting in this repository is one the release accepts', () => {
  for (const platform of releasedPlatforms) assert.ok(desktopApps.includes(chosenApp(platform, root)))
})
