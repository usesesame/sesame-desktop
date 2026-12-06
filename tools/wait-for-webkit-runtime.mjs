#!/usr/bin/env node
import { execFile } from 'node:child_process'
import path from 'node:path'
import { promisify } from 'node:util'
import { fileURLToPath } from 'node:url'

import { runtimeIsPublished } from './fetch-webkit-runtime.mjs'

const run = promisify(execFile)

export const runtimeCached = (caches, key, refs) => caches.some((cache) => cache.key === key && refs.includes(cache.ref))

const listCaches = async (repository, key) => {
  const { stdout } = await run('gh', ['api', '--paginate', `repos/${repository}/actions/caches?key=${encodeURIComponent(key)}&per_page=100`, '--jq', '.actions_caches[] | {key, ref}'], { maxBuffer: 4 * 1024 * 1024 })
  return stdout.split('\n').filter(Boolean).map((line) => JSON.parse(line))
}

export const waitForRuntime = async ({ key, event, ref, deadline, isPublished, cachedRuntimes, sleep, log }) => {
  for (;;) {
    if (await isPublished()) {
      log(`The pinned WebKitGTK runtime ${key} is published.\n`)
      return
    }
    if (event === 'merge_group') throw new Error(`The merge queue uses only a published WebKitGTK runtime, and ${key} is not published. Merge a pull request that changes the runtime outside the queue.`)
    if (event === 'pull_request' && runtimeCached(await cachedRuntimes(), key, [ref].filter(Boolean))) {
      log(`This pull request's build of the WebKitGTK runtime ${key} is in its cache.\n`)
      return
    }
    if (Date.now() > deadline) throw new Error(`The pinned WebKitGTK runtime ${key} was never published or cached. Check the WebKitGTK runtime workflow for this ref.`)
    log('Waiting for the WebKitGTK runtime workflow to finish its build.\n')
    await sleep(60_000)
  }
}

const main = async () => {
  const [key] = process.argv.slice(2)
  const repository = process.env.GITHUB_REPOSITORY
  if (!key || !repository) throw new Error('Usage: GITHUB_REPOSITORY=<owner/name> node tools/wait-for-webkit-runtime.mjs <cache key>')
  await waitForRuntime({
    key,
    event: process.env.GITHUB_EVENT_NAME,
    ref: process.env.GITHUB_REF,
    deadline: Date.now() + Number(process.env.SESAME_WEBKIT_WAIT_MINUTES ?? 340) * 60_000,
    isPublished: () => runtimeIsPublished(repository, key),
    cachedRuntimes: () => listCaches(repository, key),
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    log: (line) => process.stdout.write(line),
  })
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  })
}
