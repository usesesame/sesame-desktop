import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { compareRuns, comparisonSummary, comparisonTable, observe } from './compare-queue-results.mjs'

const sha = 'a'.repeat(40)
const repository = { id: 7, full_name: 'usesesame/sesame-desktop' }
const main = {
  id: 20, repository, head_repository: repository, event: 'push', head_branch: 'main',
  path: '.github/workflows/ci.yml', workflow_id: 42, run_attempt: 1, head_sha: sha,
  head_commit: { id: sha, tree_id: 'b'.repeat(40) }, created_at: '2026-01-02T10:01:00Z',
}
const queue = {
  ...main, id: 19, event: 'merge_group', head_branch: 'gh-readonly-queue/main/pr-23-base',
  status: 'completed', conclusion: 'success', updated_at: '2026-01-02T10:00:00Z',
}
const evidence = run => ({
  run,
  jobs: ['lint', 'typecheck'].map(name => ({
    name, run_id: run.id, run_attempt: 1, head_sha: sha, status: 'completed', conclusion: 'success',
  })),
  artifacts: ['lint', 'typecheck'].map(name => ({
    name: 'inputs-' + name + '-1-' + 'd'.repeat(64), expired: false,
    workflow_run: { id: run.id, head_sha: sha, repository_id: 7, head_repository_id: 7 },
  })),
})

test('compares only the two measured jobs and exposes a main regression', () => {
  const current = evidence(main)
  assert.deepEqual(compareRuns(current, evidence(queue)), { lint: 'match', typecheck: 'match' })
  current.jobs[1].conclusion = 'failure'
  assert.deepEqual(compareRuns(current, evidence(queue)), { lint: 'match', typecheck: 'disagreement' })
})

test('rejects a foreign, stale, incomplete or retried queue run', () => {
  for (const change of [
    { event: 'pull_request' }, { head_branch: 'gh-readonly-queue/other/pr-23-base' },
    { repository: { ...repository, id: 8 } }, { head_repository: { ...repository, id: 8 } },
    { path: '.github/workflows/other.yml' }, { workflow_id: 43 }, { head_sha: 'c'.repeat(40) },
    { head_commit: { ...queue.head_commit, tree_id: 'c'.repeat(40) } },
    { updated_at: '2026-01-03T00:00:00Z' }, { updated_at: 'invalid' },
    { status: 'in_progress' }, { conclusion: 'cancelled' }, { run_attempt: 2 },
  ]) assert.throws(() => compareRuns(evidence(main), evidence({ ...queue, ...change })), /queue run/)
})

test('missing, replayed and mismatched inputs cannot count as a match', () => {
  for (const mutate of [
    x => x.jobs.shift(), x => x.jobs.push(x.jobs[0]), x => { x.jobs[0].conclusion = 'skipped' },
    x => { x.jobs[0].run_attempt++ }, x => { x.jobs[0].run_id++ },
    x => x.artifacts.shift(), x => x.artifacts.push(x.artifacts[0]),
    x => { x.artifacts[0].expired = true }, x => { x.artifacts[0].workflow_run.id++ },
    x => { x.artifacts[0].name = 'inputs-lint-1-' + 'e'.repeat(64) },
  ]) {
    const prior = evidence(queue)
    mutate(prior)
    assert.deepEqual(compareRuns(evidence(main), prior), { lint: 'unavailable', typecheck: 'match' })
  }
})

function api(path) {
  if (path === 'runs/20') return main
  if (path.startsWith('workflows/42/runs?')) return { total_count: 1, workflow_runs: [queue] }
  const key = path.includes('artifacts') ? 'artifacts' : 'jobs'
  return { total_count: 2, [key]: evidence(path.startsWith('runs/20/') ? main : queue)[key] }
}

test('the observer requires one complete response for the authorized main push', () => {
  const report = observe(api, '20', sha)
  assert.equal(report.queueId, 19)
  assert.deepEqual(report.results, { lint: 'match', typecheck: 'match' })
  Object.assign(report.current.jobs[0], {
    created_at: '2026-01-02T10:01:00Z', started_at: '2026-01-02T10:01:15Z', completed_at: '2026-01-02T10:02:00Z',
  })
  assert.deepEqual(comparisonTable(report).slice(2), [
    '| lint | match | 15 s | 45 s |', '| typecheck | match | Unknown | Unknown |',
  ])
  for (const bad of [
    { ...main, event: 'pull_request' }, { ...main, head_branch: 'other' }, { ...main, run_attempt: 2 },
    { ...main, id: 21 }, { ...main, head_sha: 'c'.repeat(40) },
  ]) assert.throws(() => observe(path => path === 'runs/20' ? bad : api(path), '20', sha))
  for (const count of [0, 2]) {
    assert.throws(() => observe(path => path.startsWith('workflows/')
      ? { total_count: count, workflow_runs: Array(count).fill(queue) } : api(path), '20', sha))
  }
  assert.throws(() => observe(path => path.includes('jobs') ? { total_count: 101, jobs: [] } : api(path), '20', sha))
  assert.throws(() => observe(() => { throw new Error('offline') }, '20', sha))
})

test('the summary reports disagreements and makes missing evidence visible', () => {
  const warnings = []
  const summary = get => comparisonSummary(get, '20', sha, message => warnings.push(message))
  const failed = summary(path => {
    const page = api(path)
    if (path.startsWith('runs/20/') && page.jobs) page.jobs[1].conclusion = 'failure'
    return page
  })
  assert.match(failed, /typecheck \| disagreement/)
  assert.match(failed, /This report does not change which checks run\./)
  assert.doesNotMatch(failed, /All checks still run|No check is skipped/)
  assert.match(warnings.pop(), /disagree/)
  for (const get of [
    () => { throw new Error('offline') },
    path => path.includes('jobs') ? { total_count: 101, jobs: [] } : api(path),
  ]) {
    const unavailable = summary(get)
    assert.match(unavailable, /No comparison is available/)
    assert.doesNotMatch(unavailable, /offline|\| match/)
    assert.match(warnings.pop(), /unavailable/)
  }
})

const ci = readFileSync(new URL('../.github/workflows/ci.yml', import.meta.url), 'utf8')
const job = name => ci.split('\n  ' + name + ':\n')[1]?.split(/\n {2}[\w-]+:\n/)[0]

test('both measured jobs record the inputs that the observer reads', () => {
  const recorder = [
    '      - uses: ./.github/actions/record-ci-inputs',
    "        if: ${{ !cancelled() && (github.event_name == 'merge_group' || github.event_name == 'push') }}",
    '        continue-on-error: true',
  ].join('\n')
  for (const name of ['lint', 'typecheck']) {
    assert.ok(job(name).includes(recorder))
  }
  assert.equal(ci.split('uses: ./.github/actions/record-ci-inputs').length - 1, 2)
  const action = readFileSync(new URL('../.github/actions/record-ci-inputs/action.yml', import.meta.url), 'utf8')
  assert.ok(action.includes('        name: inputs-${{ github.job }}-${{ github.run_attempt }}-${{ steps.inputs.outputs.digest }}\n'))
  assert.ok(action.includes('test "$GITHUB_WORKFLOW_SHA" = "$GITHUB_SHA"'))
  assert.ok(action.includes('sha256sum .github/workflows/ci.yml package-lock.json src-tauri/Cargo.lock'))
})

test('the observer is read-only on main and no job depends on its report', () => {
  const observer = job('queue-comparison')
  assert.equal(observer.split('\n    needs:')[0], "    if: ${{ !cancelled() && github.event_name == 'push' && github.ref == 'refs/heads/main' }}")
  assert.equal(ci.split('queue-comparison').length - 1, 1, 'Only the observer declaration may name the job')
  assert.match(observer, /permissions:\s+actions: read\s+contents: read/)
  assert.doesNotMatch(observer, /: write|secrets\.(?!GITHUB_TOKEN)/)
  assert.match(observer, /^ {8}run: node tools\/compare-queue-results\.mjs$/m)
})
