import { once } from 'node:events'
import { createServer } from 'node:http'
import { join, resolve } from 'node:path'

import { exactlyOneTestPassed, parseArguments, runCargo } from './run-real-sync-station.mjs'
import { openInstance, startRealSyncServer } from './start-real-sync-server.mjs'

export const NATIVE_SYNC_TEST = 'two_desktops_sync_and_settle_a_conflict_through_the_real_server'

export function nativeCargoArguments(test) {
  return ['test', '--manifest-path', join('src-lattice', 'Cargo.toml'), '--locked', '-p', 'sesame-lattice', '--lib', test, '--', '--ignored']
}

async function openPairingDesk(client, server) {
  const { instance, session } = await openInstance(client, server)
  const member = await client.createMember(session, 'Station member')
  const desk = createServer((request, response) => {
    session
      .call('POST', '/v1/owner/pairings', { json: { memberId: member.id, deviceName: 'Station desktop' } })
      .then((answer) => client.expectStatus(answer, 201, 'create pairing').json.link)
      .then((link) => {
        if (!link.startsWith(`${instance.origin}/pair#code=`)) throw new Error('The pairing link does not start with the public address.')
        response.end(link)
      })
      .catch(() => response.writeHead(500).end())
  })
  desk.listen(0, '127.0.0.1')
  await once(desk, 'listening')
  return desk
}

if (import.meta.main) {
  const { server } = parseArguments(process.argv.slice(2))
  const station = await startRealSyncServer({ serverRoot: resolve(server), prepare: openPairingDesk })
  let result
  try {
    result = await runCargo(NATIVE_SYNC_TEST, { ...process.env, SESAME_NATIVE_SYNC_DESK: `127.0.0.1:${station.credentials.address().port}` }, nativeCargoArguments)
  } finally {
    station.credentials.close()
    await station.stop()
  }
  if (result.code !== 0 || !exactlyOneTestPassed(result.output)) {
    process.stderr.write('The native desktop did not sync through the real server.\n')
    process.exit(1)
  }
  process.stdout.write('Two native desktops synced through the real server.\n')
}
