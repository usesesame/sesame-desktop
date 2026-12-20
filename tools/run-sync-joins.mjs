import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { exactlyOneTestPassed, runCargo } from './run-real-sync-station.mjs'

export const joinTests = [
  'cancel_then_join_keeps_the_local_copy_and_reopens_the_synced_records',
  'a_device_joins_through_the_real_service_and_its_key_package_is_gone_afterwards',
  'a_join_whose_activation_answer_is_lost_finishes_from_the_journal_through_the_real_service',
  'a_join_cut_after_activation_finishes_from_the_journal_through_the_real_service',
  'a_device_with_older_keys_resets_sync_through_the_real_service_and_sets_it_up_again',
]

function cleanEnvironment(inherited) {
  return Object.fromEntries(Object.entries(inherited).filter(([name]) => !name.startsWith('SESAME_')))
}

export function joinEnvironment(inherited, lines) {
  const port = lines[0]?.match(/^URL=http:\/\/127\.0\.0\.1:([1-9]\d{0,4})$/)?.[1]
  const key = lines[1]?.match(/^KEY=([A-Za-z0-9_-]{43})$/)?.[1]
  if (!port || Number(port) > 65535 || !key || Buffer.from(key, 'base64url').toString('base64url') !== key) {
    throw new Error('The local Sync test server did not start correctly.')
  }
  return { ...cleanEnvironment(inherited), SESAME_SYNC_E2E_URL: 'http://127.0.0.1:' + port, SESAME_SYNC_E2E_KEY: key }
}

async function runJoin(binary, test) {
  const server = spawn(binary, [], { env: cleanEnvironment(process.env), stdio: ['ignore', 'pipe', 'ignore'] })
  await once(server, 'spawn')
  const timer = setTimeout(() => server.kill(), 10000)
  try {
    const lines = []
    const input = createInterface({ input: server.stdout })
    for await (const line of input) {
      lines.push(line)
      if (lines.length === 2) break
    }
    clearTimeout(timer)
    const env = joinEnvironment(process.env, lines)
    const { code, output } = await runCargo('application::sync_join_e2e_tests::' + test, env)
    if (code !== 0 || !exactlyOneTestPassed(output)) throw new Error(test + ' did not pass exactly once.')
  } finally {
    clearTimeout(timer)
    if (server.exitCode === null && server.signalCode === null) {
      const stopped = once(server, 'exit')
      server.kill()
      await stopped
    }
  }
}

if (import.meta.main) {
  if (process.argv.length !== 3) throw new Error('Provide the path to the Go synctestserver binary.')
  for (const test of joinTests) await runJoin(resolve(process.argv[2]), test)
  console.log('All ' + joinTests.length + ' Sync join tests passed with fresh servers.')
}
