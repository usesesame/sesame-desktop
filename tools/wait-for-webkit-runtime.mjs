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

const main = async () => {
  const [key] = process.argv.slice(2)
  const repository = process.env.GITHUB_REPOSITORY
  if (!key || !repository) throw new Error('Usage: GITHUB_REPOSITORY=<owner/name> node tools/wait-for-webkit-runtime.mjs <cache key>')
  const deadline = Date.now() + Number(process.env.SESAME_WEBKIT_WAIT_MINUTES ?? 340) * 60_000
  for (;;) {
    if (await runtimeIsPublished(repository, key)) {
      process.stdout.write(`The pinned WebKitGTK runtime ${key} is published.\n`)
      return
    }
    if (process.env.GITHUB_EVENT_NAME === 'merge_group') throw new Error(`The merge queue uses only a published WebKitGTK runtime, and ${key} is not published. Merge a pull request that changes the runtime outside the queue.`)
    if (process.env.GITHUB_EVENT_NAME === 'pull_request' && runtimeCached(await listCaches(repository, key), key, [process.env.GITHUB_REF].filter(Boolean))) {
      process.stdout.write(`This pull request's build of the WebKitGTK runtime ${key} is in its cache.\n`)
      return
    }
    if (Date.now() > deadline) throw new Error(`The pinned WebKitGTK runtime ${key} was never published or cached. Check the WebKitGTK runtime workflow for this ref.`)
    process.stdout.write('Waiting for the WebKitGTK runtime workflow to finish its build.\n')
    await new Promise((resolve) => setTimeout(resolve, 60_000))
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    process.stderr.write(`${error.message}\n`)
    process.exitCode = 1
  })
}
