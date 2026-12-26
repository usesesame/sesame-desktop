import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

import { insecureUpdateSettings } from './refuse-insecure-update-build.mjs'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const script = join(root, 'tools', 'refuse-insecure-update-build.mjs')
const workflowDirectory = join(root, '.github', 'workflows')

function run(extra) {
  const environment = { ...process.env, ...extra }
  for (const [name, value] of Object.entries(extra)) if (value === undefined) delete environment[name]
  return spawnSync(process.execPath, [script], { env: environment, encoding: 'utf8' })
}

test('the release build refuses the insecure loopback update setting in any form', () => {
  assert.equal(run({ SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK: undefined }).status, 0)
  for (const value of ['1', '0', '', ' ', 'true']) {
    const result = run({ SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK: value })
    assert.equal(result.status, 1, `the value ${JSON.stringify(value)} was accepted`)
    assert.match(result.stderr, /SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK is set/)
  }
  assert.deepEqual(insecureUpdateSettings({}), [])
  assert.deepEqual(insecureUpdateSettings({ SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK: '' }), ['SESAME_ALLOW_INSECURE_UPDATE_LOOPBACK'])
})

function steps(workflow) {
  return workflow.split(/\n(?= {6}- )/)
}

function shippedBuilds(workflow) {
  return steps(workflow)
    .map((step, index) => ({ step, index }))
    .filter(({ step }) => /desktop:lattice:bundle/.test(step) || (/npx tauri build/.test(step) && !/--features wdio/.test(step)))
}

test('every shipped release build checks its environment in the step right before it', () => {
  for (const name of ['release-early-access.yml', 'release-linux-early-access.yml']) {
    const workflow = readFileSync(join(workflowDirectory, name), 'utf8')
    const all = steps(workflow)
    const builds = shippedBuilds(workflow)
    for (const build of [/desktop:lattice:bundle/, /npx tauri build/]) {
      assert.ok(builds.some(({ step }) => build.test(step)), `${name} has no shipped build that matches ${build}`)
    }
    for (const { step, index } of builds) {
      const previous = all[index - 1] ?? ''
      assert.match(previous, /run: node tools\/refuse-insecure-update-build\.mjs\s*$/, `${name}: the step before\n${step.split('\n')[0]}\ndoes not check the build environment`)
    }
  }
})
