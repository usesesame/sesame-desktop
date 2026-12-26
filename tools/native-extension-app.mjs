import { existsSync } from 'node:fs'
import path from 'node:path'

import { x11Screen } from './app-screen.mjs'
import { pause } from './app-update-journey.mjs'
import { buildTestPrograms, nativeTestTarget, stageTestApp } from './build-native-test-app.mjs'
import { assertTestProgram } from './desktop-program.mjs'
import { createApprover } from './extension-station.mjs'

export const nativeStationSteps = ['app.stop', 'app.reopen', 'vault.unlock']

export function nativeStationPrograms(folder) {
  const app = folder ? path.join(folder, 'sesame') : stageTestApp(path.join(nativeTestTarget, 'app'), buildTestPrograms(nativeTestTarget))
  const host = path.join(path.dirname(app), 'sesame-browser-host')
  for (const program of [app, host]) if (!existsSync(program)) throw new Error(`${program} is missing.`)
  assertTestProgram({ app: 'native', program: app })
  return { app, host }
}

async function eventually(read, { attempts = 20, wait = pause } = {}) {
  let answer = await read()
  for (let attempt = 1; !answer.ok && attempt < attempts; attempt += 1) {
    await wait(250)
    answer = await read()
  }
  return answer
}

export function answerInWindow({ call, screen, wait }) {
  return async (_, { kind, event, approved }) => {
    if (approved && (event.candidates ?? []).length > 1) {
      return { ok: false, error: 'the window offers more than one login, so the station cannot tell which one it would approve' }
    }
    await (approved ? screen.approve() : screen.decline())
    return eventually(async () => {
      const left = await call(`get_pending_browser_${kind}`)
      return left.ok && left.value?.approvalId !== event.approvalId ? { ok: true } : { ok: false, error: 'the window still shows the request' }
    }, { wait })
  }
}

export function nativeDriver({ call, screen, masterPassword, wait }) {
  const settles = (unlocked) => eventually(async () => {
    const status = await call('get_vault_status')
    return status.ok && status.value.unlocked === unlocked ? { ok: true } : { ok: false, error: status.error ?? `The vault is not ${unlocked ? 'open' : 'locked'}.` }
  }, { wait })
  return {
    focus: screen.opened,
    confirmPairing: screen.confirm,
    approver: createApprover({ call, send: answerInWindow({ call, screen, wait }) }),
    async unlock() {
      await screen.unlock(masterPassword)
      return settles(true)
    },
    async lock() {
      await screen.lock()
      return settles(false)
    },
  }
}

export function openNativeDriver({ call, environment, masterPassword }) {
  return nativeDriver({ call, screen: x11Screen(environment), masterPassword })
}
