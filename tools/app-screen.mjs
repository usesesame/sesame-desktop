import { execFile, spawn } from 'node:child_process'
import path from 'node:path'
import { createInterface } from 'node:readline'
import { promisify } from 'node:util'

import { pause, until } from './app-update-journey.mjs'

const run = promisify(execFile)
const settled = 2_500
const windowClosedDuringSearch = /BadWindow/

export function screenActions({ focus, press, type }) {
  const pressAll = async (...keys) => {
    for (const key of keys) {
      await press(key)
      await pause(150)
    }
  }
  const confirm = async () => {
    await focus()
    await pause(settled)
    await pressAll('Tab', 'Return')
  }
  return {
    opened: focus,
    async unlock(password) {
      await focus()
      await pressAll('ctrl+a')
      await type(password)
      await pressAll('Return')
    },
    confirm,
    async approve() {
      await confirm()
      await confirm()
    },
    async decline() {
      await focus()
      await pause(settled)
      await pressAll('Return')
    },
    async addLogin(title) {
      await focus()
      await pressAll('shift+Tab', 'ctrl+n')
      await pause(1_500)
      await type(title)
      await pressAll('shift+Tab', 'shift+Tab', 'Return')
    },
    async lock() {
      await focus()
      await pause(settled)
      await pressAll('ctrl+l')
      await pause(settled)
    },
  }
}

export function x11Screen(environment) {
  const xdotool = async (...args) => (await run('xdotool', args, { env: environment, timeout: 60_000 })).stdout.trim()
  return {
    ...screenActions({
      focus: () => until(() => xdotool('search', '--sync', '--onlyvisible', '--name', '^Sesame$', 'windowfocus', '--sync')
        .then(() => true, (error) => {
          if (windowClosedDuringSearch.test(error.stderr)) return false
          throw error
        }), 'the Sesame window'),
      press: (key) => xdotool('key', '--clearmodifiers', key),
      type: (text) => xdotool('type', '--clearmodifiers', '--delay', '30', text),
    }),
    close: () => {},
  }
}

export function windowsScreen(program, command = ['powershell', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', path.join(import.meta.dirname, 'windows-screen.ps1'), '-Program', program]) {
  const helper = spawn(command[0], command.slice(1), { stdio: ['pipe', 'pipe', 'inherit'], windowsHide: true })
  const waiting = []
  const answers = createInterface({ input: helper.stdout })
  answers.on('line', (line) => waiting.shift()?.(line))
  const ended = new Promise((resolve) => {
    helper.on('error', (error) => resolve(error.message))
    helper.on('close', (code) => resolve(`it ended with ${code}`))
  })
  helper.stdin.on('error', () => {})
  const ask = async (action, value = '') => {
    const line = await Promise.race([
      new Promise((resolve) => {
        waiting.push(resolve)
        helper.stdin.write(`${JSON.stringify({ action, value })}\n`)
      }),
      ended.then((reason) => { throw new Error(`The keyboard helper stopped: ${reason}.`) }),
    ])
    const { ok, value: answer, error } = JSON.parse(line)
    if (!ok) throw new Error(error)
    return answer
  }
  return {
    ...screenActions({
      focus: async () => Number(await ask('focus')),
      press: (key) => ask('press', key),
      type: (text) => ask('type', text),
    }),
    close: () => helper.stdin.end(),
  }
}
