#!/usr/bin/env node
import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

export const codeJobs = ['windows-rust-lint', 'windows-rust-test', 'windows-native', 'linux-rust', 'extension-station']
export const packageJobs = ['windows-installer', 'windows-app-switch', 'webkit-runtime', 'linux-bundles', 'appimage-advisories', 'linux-installed', 'linux-app-switch']
const plannedJobs = [...codeJobs, ...packageJobs]
const requiredChecks = ['lint', 'typecheck', 'desktop', 'desktop-linux', 'supply-chain']

const prose = /^(?:(?:CHANGELOG|CONTRIBUTING|README|TRADEMARKS)|\.github\/[\w-]+)\.md$/
const appCode = /^(?:src|src-tauri\/(?:src|tests)|src-tauri\/sesame-(?:app|core|sync)\/(?:src|tests)|src-lattice\/(?:src|tests)|src-lattice\/ui\/(?:src|design))\//
const cacheInput = /(?:^|\/)(?:Cargo\.(?:lock|toml)|package(?:-lock)?\.json|rust-toolchain\.toml|\.node-version)$|^\.cargo\/|^\.github\/workflows\/ci\.yml$/

export const isProse = (file) => prose.test(file)

export function skipForPullRequest(files) {
  if (files.length === 0) return []
  if (files.every(isProse)) return plannedJobs
  return files.every((file) => isProse(file) || appCode.test(file)) ? packageJobs : []
}

export function skipForMain({ passedInQueue, cached, files }) {
  return passedInQueue && cached && !files.some((file) => cacheInput.test(file)) ? plannedJobs : []
}

function pullRequestFiles(get, repository, { number, changed_files: expected }) {
  const entries = []
  for (let page = 1; entries.length < expected; page += 1) {
    const batch = get(`repos/${repository}/pulls/${number}/files?per_page=100&page=${page}`)
    if (batch.length === 0) break
    entries.push(...batch)
  }
  if (entries.length !== expected) throw new Error('GitHub did not list every changed file.')
  return entries.flatMap((entry) => [entry.filename, entry.previous_filename ?? entry.filename])
}

function mainFiles(get, repository, { before, after }) {
  const { status, files } = get(`repos/${repository}/compare/${before}...${after}`)
  if (status !== 'ahead' || files.length === 0 || files.length >= 300) throw new Error('GitHub did not list every changed file.')
  return files.flatMap((entry) => [entry.filename, entry.previous_filename ?? entry.filename])
}

function passedInQueue(get, repository, commit) {
  const { workflow_runs: runs } = get(`repos/${repository}/actions/workflows/ci.yml/runs?event=merge_group&head_sha=${commit}`)
  return runs.some((run) => {
    if (run.head_sha !== commit || run.event !== 'merge_group' || run.conclusion !== 'success' || run.path !== '.github/workflows/ci.yml'
      || run.head_repository?.full_name !== repository || !run.head_branch.startsWith('gh-readonly-queue/main/')) return false
    const { jobs } = get(`repos/${repository}/actions/runs/${run.id}/jobs?per_page=100`)
    return requiredChecks.every((name) => {
      const matches = jobs.filter((job) => job.name === name)
      return matches.length === 1 && matches[0].conclusion === 'success'
    })
  })
}

function codeJobsCached(get, repository) {
  const { actions_caches: caches } = get(`repos/${repository}/actions/caches?ref=refs/heads/main&per_page=100`)
  return codeJobs.every((name) => caches.some(({ key }) => key.includes(`-${name}-`)))
}

export function planSkips(get, { event, repository, payload }) {
  if (event === 'pull_request') return skipForPullRequest(pullRequestFiles(get, repository, payload.pull_request))
  if (event !== 'push' || payload.ref !== 'refs/heads/main') return []
  return skipForMain({
    passedInQueue: passedInQueue(get, repository, payload.after),
    cached: codeJobsCached(get, repository),
    files: mainFiles(get, repository, payload),
  })
}

export function unmetJobs(event, needs) {
  const { plan, ...jobs } = needs
  if (plan?.result !== 'success') return ['plan']
  const skip = JSON.parse(plan.outputs.skip)
  if (event === 'merge_group' && skip.length > 0) return ['plan']
  return Object.entries(jobs)
    .filter(([name, { result }]) => result !== 'success' && !(result === 'skipped' && skip.includes(name)))
    .map(([name]) => name)
}

function writePlan() {
  const { GITHUB_EVENT_NAME: event, GITHUB_REPOSITORY: repository, GITHUB_EVENT_PATH: path } = process.env
  const get = (route) => JSON.parse(execFileSync('gh', ['api', route], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, timeout: 30_000 }))
  let skip = []
  try {
    skip = planSkips(get, { event, repository, payload: JSON.parse(readFileSync(path, 'utf8')) })
  } catch (error) {
    console.log(`::warning::Every job runs because the change could not be read: ${error.message.split('\n')[0]}`)
  }
  appendFileSync(process.env.GITHUB_OUTPUT, `skip=${JSON.stringify(skip)}\n`)
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, skip.length ? `Not needed for this change: ${skip.join(', ')}.\n` : 'Every job runs.\n')
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv[2] === 'check') {
    const unmet = unmetJobs(process.env.GITHUB_EVENT_NAME, JSON.parse(process.env.NEEDS))
    if (unmet.length) {
      console.error(`These jobs did not pass: ${unmet.join(', ')}`)
      process.exitCode = 1
    }
  } else {
    writePlan()
  }
}
