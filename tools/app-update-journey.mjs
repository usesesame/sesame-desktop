import { spawn } from 'node:child_process'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

import { sha256 } from './desktop-e2e-bridge.mjs'
import { loadFixtureManifest } from './vault-compatibility-gate.mjs'

export const UPDATE_RUN_SCHEMA = 'sesame.desktop-update-run/1'

export const requiredUpdateSteps = [
  'previous.published',
  'previous.app',
  'candidate.app',
  'update.version_order',
  'previous.unlocks_and_saves_the_vault',
  'previous.stop',
  'update.vault_untouched',
  'update.installed',
  'candidate.unlocks_and_reads_every_item',
  'candidate.reads_a_field',
  'candidate.brings_its_browser_helper',
  'candidate.adds_an_item_and_locks',
  'candidate.stop',
  'candidate.keeps_the_item_after_a_restart',
  'candidate.last_stop',
]

export const lockedMessage = 'Unlock Sesame to continue.'
export const approvalMessage = 'Answer this request in the Sesame window.'
const firstScreenTries = 6

export const pause = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds))

export async function until(condition, what, timeoutMs = 60_000) {
  const deadline = Date.now() + timeoutMs
  for (;;) {
    const value = await condition()
    if (value) return value
    if (Date.now() > deadline) throw new Error(`Timed out waiting for ${what}.`)
    await pause(100)
  }
}

export function askTerminal([program, ...first], args, environment) {
  const child = spawn(program, [...first, ...args], { env: environment, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true })
  const heard = { stdout: '', stderr: '' }
  let ended = null
  for (const stream of ['stdout', 'stderr']) child[stream].setEncoding('utf8').on('data', (text) => { heard[stream] += text })
  child.on('error', (error) => { ended = { code: null, error: error.message } })
  child.on('close', (code) => { ended ??= { code } })
  const summary = () => `${args[0]} ended with ${ended?.error ?? ended?.code}: ${heard.stderr.trim()}`
  return {
    firstLine: () => heard.stderr.split('\n')[0].trim(),
    async said(message, timeoutMs) {
      await until(() => heard.stderr.includes(message) || ended, `the terminal to say "${message}"`, timeoutMs).catch((error) => {
        throw new Error(`${error.message} It said: ${heard.stderr.trim() || 'nothing'}`)
      })
      if (!heard.stderr.includes(message)) throw new Error(`The terminal never said "${message}". ${summary()}`)
    },
    async answer(timeoutMs) {
      await until(() => ended, `an answer to ${args[0]}`, timeoutMs)
      if (ended.code !== 0) throw new Error(summary())
      return heard.stdout
    },
    stop: () => { if (!ended) child.kill() },
  }
}

export const parseItems = (output) => output.split(/\r?\n/).filter(Boolean).map((line) => line.split('\t')).sort((left, right) => String(left).localeCompare(String(right)))

export async function unlockAndRead({ ask, screen }, password) {
  const request = ask(['list'])
  try {
    await request.said(lockedMessage)
    if (request.firstLine() !== lockedMessage) throw new Error(`The app was not locked. The terminal first said "${request.firstLine()}".`)
    await screen.unlock(password)
    await request.said(approvalMessage)
    await screen.approve()
    const items = parseItems(await request.answer())
    if (items.length === 0) throw new Error('The app listed no items.')
    return items
  } finally {
    request.stop()
  }
}

export async function readField({ ask, screen }, item, field) {
  const request = ask(['get', item, field])
  try {
    await request.said(approvalMessage)
    await screen.approve()
    return (await request.answer()).replace(/\r?\n$/, '')
  } finally {
    request.stop()
  }
}

export async function unlockAndSave({ screen }, password, vault, savedWithin = 10_000) {
  const digest = await vaultDigest(vault)
  for (let tried = 0; tried < firstScreenTries; tried += 1) {
    await screen.unlock(password)
    const saved = await until(async () => await vaultDigest(vault) !== digest, 'the vault to be saved', savedWithin).catch(() => false)
    if (saved) return { format: await vaultFormat(vault) }
  }
  throw new Error('The published app never wrote the vault, so the update would only meet the fixture.')
}

export function judgeEveryItem(items, ids) {
  const listed = items.map(([id]) => id).sort()
  const known = [...ids].sort()
  return known.length > 0 && listed.length === known.length && listed.every((id, index) => id === known[index])
    ? { ok: true, value: { items: listed.length } }
    : { ok: false, error: `The updated app lists ${listed.length} items that are not the ${known.length} of the vault.` }
}

export function judgeSameItems(before, after) {
  const listed = (items) => new Set(items.map((item) => JSON.stringify(item)))
  const [old, now] = [listed(before), listed(after)]
  const lost = [...old].filter((item) => !now.has(item))
  const extra = [...now].filter((item) => !old.has(item))
  return lost.length === 0 && extra.length === 0 && old.size > 0
    ? { ok: true, value: { items: old.size } }
    : { ok: false, error: `The updated app lists other items: ${lost.length} are gone and ${extra.length} are new.` }
}

export function judgeAddedItem(before, after, title) {
  const kept = judgeSameItems(before, after.filter(([, , name]) => name !== title))
  const added = after.filter(([, , name]) => name === title).length
  if (!kept.ok) return kept
  return added === 1
    ? { ok: true, value: { items: after.length } }
    : { ok: false, error: `The updated app lists the new item ${added} times.` }
}

export async function updateFixture(root) {
  const { manifest } = await loadFixtureManifest(root)
  const { fileName, secrets, stableIds } = manifest.fixtures.at(-1)
  return {
    file: path.join(root, 'src-tauri', 'sesame-core', 'tests', 'fixtures', 'compatibility', fileName),
    password: secrets.masterPassword,
    ids: stableIds.filter((id) => !/^(folder|history)-|-trashed$/.test(id)),
    item: 'Kaffeehaus Müllerstraße',
    field: 'username',
    value: 'frida@example.test',
  }
}

export async function vaultFormat(vault) {
  return JSON.parse(await readFile(vault, 'utf8')).formatVersion
}

export async function vaultDigest(vault) {
  return sha256(await readFile(vault))
}

export function updateRecord({ platform, format, previous, candidate, steps, startedAt }) {
  const passed = requiredUpdateSteps.every((name) => steps.filter((step) => step.name === name && step.ok === true).length === 1)
    && steps.every((step) => step.ok === true)
  return {
    schema: UPDATE_RUN_SCHEMA,
    platform,
    format,
    previous,
    candidate,
    steps,
    result: passed ? 'passed' : 'failed',
    startedAt,
    finishedAt: new Date().toISOString(),
  }
}

export async function proveUpdate({ steps, fixture, vault, addTitle, open, close, update, installedApp, browserHelper, savedWithin }) {
  const step = async (name, work) => {
    try {
      const value = await work()
      steps.push({ name, ok: true, ...(value === undefined ? {} : { value }) })
    } catch (error) {
      steps.push({ name, ok: false, error: error.message })
      throw error
    }
  }
  const check = ({ ok, value, error }) => {
    if (!ok) throw new Error(error)
    return value
  }
  const { password, item, field, value: expected, ids } = fixture
  let before
  let desktop = await open('previous')
  await step('previous.unlocks_and_saves_the_vault', () => unlockAndSave(desktop, password, vault, savedWithin))
  await step('previous.stop', async () => check(await close(desktop)))

  const digest = await vaultDigest(vault)
  await update()
  await step('update.vault_untouched', async () => {
    if (await vaultDigest(vault) !== digest) throw new Error('Installing the update changed the vault file.')
  })
  await step('update.installed', installedApp)

  desktop = await open('candidate')
  await step('candidate.unlocks_and_reads_every_item', async () => {
    before = await unlockAndRead(desktop, password)
    return check(judgeEveryItem(before, ids))
  })
  await step('candidate.reads_a_field', async () => {
    if (await readField(desktop, item, field) !== expected) throw new Error(`The updated app gives another ${field}.`)
  })
  await step('candidate.brings_its_browser_helper', async () => {
    if (await browserHelper() !== true) throw new Error('Browsers are not pointed at the helper of the updated app.')
  })
  await step('candidate.adds_an_item_and_locks', async () => {
    const digestBefore = await vaultDigest(vault)
    await desktop.screen.addLogin(addTitle)
    await until(async () => await vaultDigest(vault) !== digestBefore, 'the new item to be saved')
    await desktop.screen.lock()
    return check(judgeAddedItem(before, await unlockAndRead(desktop, password), addTitle))
  })
  await step('candidate.stop', async () => check(await close(desktop)))

  desktop = await open('candidate')
  await step('candidate.keeps_the_item_after_a_restart', async () => check(judgeAddedItem(before, await unlockAndRead(desktop, password), addTitle)))
  await step('candidate.last_stop', async () => check(await close(desktop)))
}
