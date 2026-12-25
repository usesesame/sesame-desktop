import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

import { codeJobs, isProse, packageJobs, planSkips, skipForMain, skipForPullRequest, unmetJobs } from './ci-plan.mjs'

const root = dirname(dirname(fileURLToPath(import.meta.url)))
const repository = 'usesesame/sesame-desktop'
const commit = 'a'.repeat(40)
const everyJob = [...codeJobs, ...packageJobs]
const required = ['lint', 'typecheck', 'desktop', 'desktop-linux', 'supply-chain']

test('a pull request runs the package jobs unless it only touches app code', () => {
  assert.deepEqual(skipForPullRequest(['CHANGELOG.md', '.github/SECURITY.md']), everyJob)
  assert.deepEqual(skipForPullRequest(['src/lib/App.svelte', 'src-tauri/sesame-core/src/crypto.rs', 'src-lattice/ui/design/workflows.css', 'README.md']), packageJobs)
  for (const file of [
    'EXPORT-FORMAT.md', 'package.json', 'package-lock.json', 'rust-toolchain.toml', 'tools/ci-plan.mjs', '.github/workflows/ci.yml',
    '.cargo/config.toml', 'src-tauri/Cargo.lock', 'src-tauri/tauri.conf.json', 'src-tauri/build.rs', 'src-tauri/vendor/glib/src/lib.rs',
    'src-tauri/sesame-platform/src/browser_host/identity.rs', 'src-tauri/contracts/sync/server-pin.json', 'src-lattice/ui/packaging/linux/build-packages.sh',
    'src-lattice/build.rs', 'something-new.txt', 'docs/CHANGELOG.md',
  ]) {
    assert.deepEqual(skipForPullRequest(['src/lib/App.svelte', file]), [], file)
  }
  assert.deepEqual(skipForPullRequest([]), [])
})

test('main repeats every job unless the queue passed the commit and the build caches still match', () => {
  assert.deepEqual(skipForMain({ passedInQueue: true, cached: true, files: ['src/lib/App.svelte', 'tools/ci-plan.mjs'] }), everyJob)
  assert.deepEqual(skipForMain({ passedInQueue: false, cached: true, files: ['CHANGELOG.md'] }), [])
  assert.deepEqual(skipForMain({ passedInQueue: true, cached: false, files: ['CHANGELOG.md'] }), [])
  for (const file of ['src-tauri/Cargo.lock', 'src-lattice/Cargo.toml', 'package-lock.json', 'rust-toolchain.toml', '.github/workflows/ci.yml']) {
    assert.deepEqual(skipForMain({ passedInQueue: true, cached: true, files: [file] }), [], file)
  }
})

const queueRun = {
  id: 7, head_sha: commit, event: 'merge_group', conclusion: 'success', path: '.github/workflows/ci.yml',
  head_branch: 'gh-readonly-queue/main/pr-1-abc', head_repository: { full_name: repository },
}
const passed = required.map((name) => ({ name, conclusion: 'success' }))
const push = { event: 'push', repository, payload: { ref: 'refs/heads/main', before: 'b'.repeat(40), after: commit } }

const saved = codeJobs.map((name) => ({ key: `v0-rust-key-${name}-Linux-x64-1` }))

function github({ runs = [queueRun], jobs = passed, caches = saved, compare = { status: 'ahead', files: [{ filename: 'src/lib/App.svelte' }] } } = {}) {
  return (route) => {
    if (route.includes('/compare/')) return compare
    if (route.includes('/jobs?')) return { jobs }
    if (route.includes('/ci.yml/runs?')) return { workflow_runs: runs }
    if (route.endsWith('/actions/caches?ref=refs/heads/main&per_page=100')) return { actions_caches: caches }
    throw new Error(`Unexpected route ${route}`)
  }
}

test('main fills a build cache that GitHub evicted', () => {
  for (const name of codeJobs) {
    assert.deepEqual(planSkips(github({ caches: saved.filter(({ key }) => !key.includes(name)) }), push), [], name)
  }
})

test('only a queue run that passed as a whole for the same commit counts', () => {
  assert.deepEqual(planSkips(github(), push), everyJob)
  for (const change of [
    { conclusion: 'failure' }, { conclusion: 'cancelled' }, { conclusion: null },
    { head_sha: 'c'.repeat(40) }, { event: 'pull_request' }, { path: '.github/workflows/other.yml' },
    { head_branch: 'gh-readonly-queue-lookalike' }, { head_repository: { full_name: 'someone/sesame-desktop' } }, { head_repository: null },
  ]) {
    assert.deepEqual(planSkips(github({ runs: [{ ...queueRun, ...change }] }), push), [], JSON.stringify(change))
  }
  assert.deepEqual(planSkips(github({ runs: [] }), push), [])
  for (const name of required) {
    assert.deepEqual(planSkips(github({ jobs: passed.filter((job) => job.name !== name) }), push), [], `${name} missing`)
    assert.deepEqual(planSkips(github({ jobs: passed.map((job) => job.name === name ? { ...job, conclusion: null } : job) }), push), [], `${name} unfinished`)
    assert.deepEqual(planSkips(github({ jobs: [...passed, { name, conclusion: 'failure' }] }), push), [], `${name} ambiguous`)
  }
  assert.deepEqual(planSkips(github(), { ...push, payload: { ...push.payload, ref: 'refs/heads/other' } }), [])
})

test('an incomplete list of changed files never skips a job', () => {
  for (const compare of [
    { status: 'diverged', files: [{ filename: 'README.md' }] },
    { status: 'ahead', files: [] },
    { status: 'ahead', files: Array.from({ length: 300 }, () => ({ filename: 'README.md' })) },
  ]) {
    assert.throws(() => planSkips(github({ compare }), push))
  }
  const pull = (count, entries) => planSkips((route) => route.endsWith('page=1') ? entries : [], {
    event: 'pull_request', repository, payload: { pull_request: { number: 1, changed_files: count } },
  })
  assert.deepEqual(pull(1, [{ filename: 'README.md' }]), everyJob)
  assert.deepEqual(pull(1, [{ filename: 'README.md', previous_filename: 'src-tauri/build.rs' }]), [])
  assert.throws(() => pull(2, [{ filename: 'README.md' }]))
})

test('every job runs when GitHub does not answer', (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'sesame-ci-plan-'))
  t.after(() => rmSync(folder, { recursive: true, force: true }))
  const [event, output, summary] = ['event.json', 'output', 'summary'].map((name) => join(folder, name))
  for (const [name, payload] of [['pull_request', { pull_request: { number: 1, changed_files: 1 } }], ['push', push.payload]]) {
    writeFileSync(event, JSON.stringify(payload))
    writeFileSync(output, '')
    writeFileSync(summary, '')
    const log = execFileSync(process.execPath, [join(root, 'tools', 'ci-plan.mjs')], {
      encoding: 'utf8',
      env: { PATH: folder, GITHUB_EVENT_NAME: name, GITHUB_REPOSITORY: repository, GITHUB_EVENT_PATH: event, GITHUB_OUTPUT: output, GITHUB_STEP_SUMMARY: summary },
    })
    assert.match(log, /Every job runs because the change could not be read/)
    assert.equal(readFileSync(output, 'utf8'), 'skip=[]\n')
  }
})

test('the queue runs every job', () => {
  assert.deepEqual(planSkips(() => assert.fail('the queue asked GitHub'), { event: 'merge_group', repository, payload: {} }), [])
})

test('a required check accepts a skipped job only when the plan named it', () => {
  const plan = (skip, result = 'success') => ({ plan: { result, outputs: { skip: JSON.stringify(skip) } } })
  const jobs = { 'linux-rust': { result: 'success' }, 'linux-bundles': { result: 'skipped' } }
  assert.deepEqual(unmetJobs('pull_request', { ...plan(['linux-bundles']), ...jobs }), [])
  assert.deepEqual(unmetJobs('pull_request', { ...plan([]), ...jobs }), ['linux-bundles'])
  assert.deepEqual(unmetJobs('merge_group', { ...plan(['linux-bundles']), ...jobs }), ['plan'])
  assert.deepEqual(unmetJobs('pull_request', { ...plan(['linux-bundles'], 'failure'), ...jobs }), ['plan'])
  assert.deepEqual(unmetJobs('pull_request', jobs), ['plan'])
  for (const result of ['failure', 'cancelled']) {
    assert.deepEqual(unmetJobs('pull_request', { ...plan(['linux-rust']), 'linux-rust': { result } }), ['linux-rust'])
  }
})

test('the workflow plans exactly the jobs it can skip and both required checks read the plan', () => {
  const ci = readFileSync(join(root, '.github', 'workflows', 'ci.yml'), 'utf8')
  const jobs = new Map(ci.slice(ci.indexOf('\njobs:\n')).split(/^(?= {2}[\w-]+:$)/m).slice(1).map((block) => [block.match(/^ {2}([\w-]+):/)[1], block]))
  const needs = (name) => jobs.get(name).match(/^ {4}needs: \[(.+)\]$/m)?.[1].split(', ') ?? []
  assert.deepEqual([...jobs.keys()].sort(), ['plan', ...required, ...everyJob].sort())
  for (const name of everyJob) {
    const planned = jobs.get(name).includes(`\n    if: \${{ !contains(fromJSON(needs.plan.outputs.skip), '${name}') }}\n`)
    const follows = needs(name).some((other) => packageJobs.includes(other))
    assert.ok(planned ? needs(name).includes('plan') : follows && packageJobs.includes(name), name)
  }
  for (const name of ['desktop', 'desktop-linux']) {
    assert.match(jobs.get(name), /^ {4}if: always\(\)$/m)
    assert.match(jobs.get(name), /NEEDS: \$\{\{ toJSON\(needs\) \}\}\n {8}run: node tools\/ci-plan\.mjs check\n/)
  }
  for (const name of ['lint', 'typecheck', 'supply-chain']) assert.doesNotMatch(jobs.get(name), /^ {4}(?:if|needs):/m, name)
  const unwatched = everyJob.filter((name) => !needs('desktop').includes(name) && !needs('desktop-linux').includes(name))
  assert.deepEqual(unwatched.sort(), ['appimage-advisories', 'extension-station', 'webkit-runtime'])
})

test('no Rust source compiles in a file that counts as prose', () => {
  const included = []
  const visit = (directory) => {
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name)
      if (entry.isDirectory()) {
        if (!['target', 'vendor', 'node_modules'].includes(entry.name)) visit(path)
      } else if (entry.name.endsWith('.rs')) {
        for (const [, file] of readFileSync(path, 'utf8').matchAll(/include_(?:str|bytes)!\(\s*"([^"]+)"/g)) {
          included.push(relative(root, join(directory, file)).replaceAll('\\', '/'))
        }
      }
    }
  }
  for (const folder of ['src-tauri', 'src-lattice']) visit(join(root, folder))
  assert.ok(included.includes('EXPORT-FORMAT.md'))
  assert.deepEqual(included.filter(isProse), [])
})
