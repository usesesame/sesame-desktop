import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

const repository = 'usesesame/sesame-desktop'
const measured = ['lint', 'typecheck']
const validId = id => Number.isSafeInteger(id) && id > 0
const validSha = sha => typeof sha === 'string' && /^[a-f0-9]{40}$/.test(sha)

function sameSource(run, main) {
  return validId(run.id) && validId(run.workflow_id) && validId(run.repository.id)
    && run.repository.full_name === repository && run.repository.id === main.repository.id
    && run.head_repository.id === main.repository.id && run.head_repository.full_name === repository
    && run.path === '.github/workflows/ci.yml' && run.workflow_id === main.workflow_id
    && run.run_attempt === 1 && validSha(run.head_sha) && run.head_sha === main.head_sha
    && run.head_commit.id === main.head_sha && validSha(run.head_commit.tree_id)
    && run.head_commit.tree_id === main.head_commit.tree_id
}

function inputDigest({ run, artifacts }, name) {
  const prefix = 'inputs-' + name + '-1-'
  const matches = artifacts.filter(item => item.name.startsWith(prefix))
  if (matches.length !== 1) return null
  const { expired, workflow_run: source } = matches[0]
  const digest = matches[0].name.slice(prefix.length)
  return expired === false && source?.id === run.id && source.head_sha === run.head_sha
    && source.repository_id === run.repository.id && source.head_repository_id === run.repository.id
    && /^[a-f0-9]{64}$/.test(digest) ? digest : null
}

function completedJob({ run, jobs }, name) {
  const matches = jobs.filter(job => job.name === name)
  const job = matches[0]
  if (matches.length !== 1 || job.run_id !== run.id || job.head_sha !== run.head_sha
      || job.run_attempt !== run.run_attempt || job.status !== 'completed') return null
  return job
}

export function compareRuns(current, prior) {
  const main = current.run
  const queue = prior.run
  if (!sameSource(queue, main) || queue.id === main.id || queue.event !== 'merge_group'
      || !queue.head_branch.startsWith('gh-readonly-queue/main/pr-')
      || queue.status !== 'completed' || queue.conclusion !== 'success'
      || !(Date.parse(queue.updated_at) <= Date.parse(main.created_at))) {
    throw new Error('No matching successful queue run')
  }
  const results = {}
  for (const name of measured) {
    results[name] = 'unavailable'
    const digest = inputDigest(prior, name)
    if (!digest || digest !== inputDigest(current, name) || completedJob(prior, name)?.conclusion !== 'success') continue
    const actual = completedJob(current, name)?.conclusion
    if (actual === 'success') results[name] = 'match'
    if (actual === 'failure') results[name] = 'disagreement'
  }
  return results
}

export function observe(get, id, sha) {
  const list = (path, key) => {
    const page = get(path)
    if (!Array.isArray(page[key]) || page[key].length !== page.total_count) throw new Error('Incomplete response')
    return page[key]
  }
  const evidence = run => ({
    run,
    jobs: list('runs/' + run.id + '/attempts/1/jobs?per_page=100', 'jobs'),
    artifacts: list('runs/' + run.id + '/artifacts?per_page=100', 'artifacts'),
  })
  const main = get('runs/' + id)
  if (String(main.id) !== id || main.event !== 'push' || main.head_branch !== 'main'
      || main.head_sha !== sha || !sameSource(main, main)) throw new Error('Invalid main run')
  const runs = list('workflows/' + main.workflow_id + '/runs?event=merge_group&head_sha=' + sha, 'workflow_runs')
  if (runs.length !== 1 || !validId(runs[0].id)) throw new Error('No unique queue run')
  const current = evidence(main)
  return { queueId: runs[0].id, results: compareRuns(current, evidence(runs[0])), current }
}

function seconds(start, end) {
  const elapsed = Date.parse(end) - Date.parse(start)
  return elapsed >= 0 ? Math.round(elapsed / 1000) + ' s' : 'Unknown'
}

export function comparisonTable({ results, current }) {
  const rows = ['| Main job | Comparison | Queue wait | Runner time |', '| --- | --- | ---: | ---: |']
  for (const name of measured) {
    const job = completedJob(current, name)
    const wait = seconds(job?.created_at, job?.started_at)
    const time = seconds(job?.started_at, job?.completed_at)
    rows.push(['', name, results[name], wait, time, ''].join(' | ').trim())
  }
  return rows
}

export function comparisonSummary(get, id, sha, warn) {
  const lines = ['## Merge queue comparison', '', 'This report does not change which checks run. It compares lint and type checking.', '']
  try {
    const report = observe(get, id, sha)
    const { queueId, results } = report
    lines.push('Queue run [' + queueId + '](https://github.com/' + repository + '/actions/runs/' + queueId + ')', '')
    lines.push(...comparisonTable(report), '', 'A match means the recorded inputs agree and both jobs passed.')
    if (Object.values(results).includes('disagreement')) warn('Main and the merge queue disagree.')
  } catch {
    lines.push('No comparison is available. The run identity or evidence could not be confirmed.')
    warn('The merge queue comparison is unavailable.')
  }
  return lines.join('\n') + '\n'
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const get = path => JSON.parse(execFileSync('gh', ['api', 'repos/' + repository + '/actions/' + path], {
    timeout: 10000, stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8',
  }))
  const warn = message => console.log('::warning::' + message)
  const summary = comparisonSummary(get, process.env.GITHUB_RUN_ID, process.env.GITHUB_SHA, warn)
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, summary)
}
