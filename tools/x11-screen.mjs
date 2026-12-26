import { execFile } from 'node:child_process'
import { promisify } from 'node:util'

import { pause } from './app-update-journey.mjs'

const run = promisify(execFile)
const appWindow = '^Sesame$'
const settled = 2_500

export function x11Screen(environment = process.env) {
  const xdotool = async (...args) => (await run('xdotool', args, { env: environment, timeout: 60_000 })).stdout.trim()
  const focus = () => xdotool('search', '--sync', '--onlyvisible', '--name', appWindow, 'windowfocus', '--sync')
  const press = async (...keys) => {
    for (const key of keys) {
      await xdotool('key', '--clearmodifiers', key)
      await pause(150)
    }
  }
  const type = (text) => xdotool('type', '--clearmodifiers', '--delay', '30', text)
  return {
    opened: focus,
    async unlock(password) {
      await focus()
      await press('ctrl+a')
      await type(password)
      await press('Return')
    },
    async approve() {
      await focus()
      for (let question = 0; question < 2; question += 1) {
        await pause(settled)
        await press('Tab', 'Return')
      }
    },
    async addLogin(title) {
      await focus()
      await press('shift+Tab', 'ctrl+n')
      await pause(1_500)
      await type(title)
      await press('shift+Tab', 'shift+Tab', 'Return')
    },
    async lock() {
      await focus()
      await pause(settled)
      await press('ctrl+l')
      await pause(settled)
    },
  }
}
