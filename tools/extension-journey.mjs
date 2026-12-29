import { spawnSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createRequire } from 'node:module'
import { join } from 'node:path'

import { fixturePages } from './browser-fixture-pages.mjs'
import { isLoopbackOrigin } from './extension-station.mjs'

export const fictionalLogin = {
  title: 'Fictional station login',
  username: 'station-user@example.test',
  password: 'fictional-station-pass-1',
}

const nothingFilled = { username: '', password: '' }
const browserCandidates = ['/usr/bin/chromium', '/usr/bin/chromium-browser', '/usr/bin/google-chrome-stable', '/usr/bin/google-chrome']

export async function startFixtureServer() {
  const server = createServer((request, response) => {
    const path = new URL(request.url ?? '/', 'http://127.0.0.1').pathname
    const body = fixturePages[path] ?? 'Not found'
    response.writeHead(fixturePages[path] ? 200 : 404, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' })
    response.end(body)
  })
  await new Promise((resolveListen, rejectListen) => {
    server.once('error', rejectListen)
    server.listen(0, '127.0.0.1', resolveListen)
  })
  const { port } = server.address()
  return { origin: `http://127.0.0.1:${port}`, port, close: () => new Promise((resolveClose) => server.close(resolveClose)) }
}

function findBrowser(chromium, environment) {
  const configured = environment.SESAME_BROWSER_TEST_EXECUTABLE
  if (configured) {
    if (existsSync(configured)) return configured
    throw new Error(`SESAME_BROWSER_TEST_EXECUTABLE points at a missing file: ${configured}`)
  }
  const pinned = chromium.executablePath()
  if (pinned && existsSync(pinned)) return pinned
  const found = browserCandidates.find((candidate) => existsSync(candidate))
  if (found) return found
  const discovered = spawnSync('sh', ['-c', 'command -v chromium chromium-browser google-chrome-stable'], { encoding: 'utf8' })
  const first = discovered.stdout.split('\n').map((line) => line.trim()).find(Boolean)
  if (first) return first
  throw new Error('No Chromium executable found. Install one or set SESAME_BROWSER_TEST_EXECUTABLE.')
}

function prepareExtension(extensionDirectory, copy) {
  const built = join(extensionDirectory, 'dist', 'integration')
  if (!existsSync(built)) throw new Error(`dist/integration is missing: run npm run build:integration in ${extensionDirectory}.`)
  cpSync(built, copy, { recursive: true })
  const shipping = JSON.parse(readFileSync(join(extensionDirectory, 'manifests', 'chrome.json'), 'utf8'))
  const manifestPath = join(copy, 'manifest.json')
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'))
  manifest.key = shipping.key
  writeFileSync(manifestPath, JSON.stringify(manifest, null, 2))
}

async function injectContentScript(worker, url) {
  return worker.evaluate(async (expected) => {
    const tabs = await chrome.tabs.query({})
    const tab = tabs.find((candidate) => candidate.url === expected)
    if (!tab?.id) return -1
    await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ['content.js'] })
    return tab.id
  }, url)
}

async function pinActiveTab(target, tabId, url) {
  await target.evaluate(({ id, address }) => {
    const scope = globalThis
    scope.sesameOriginalTabQuery ??= chrome.tabs.query
    chrome.tabs.query = async () => [{ id, url: address }]
  }, { id: tabId, address: url })
}

async function unpinActiveTab(target) {
  await target.evaluate(() => {
    const scope = globalThis
    if (scope.sesameOriginalTabQuery) chrome.tabs.query = scope.sesameOriginalTabQuery
    delete scope.sesameOriginalTabQuery
  })
}

async function fieldValues(page) {
  return page.evaluate(() => ({
    username: document.getElementById('username').value,
    password: document.getElementById('password').value,
  }))
}

async function settleUntil(read, accept, timeoutMs) {
  const deadline = Date.now() + timeoutMs
  let value = await read()
  while (!accept(value) && Date.now() < deadline) {
    await new Promise((resolveWait) => setTimeout(resolveWait, 200))
    value = await read()
  }
  return value
}

export function checkUpgrade(from, to, key) {
  if (!key || [from, to].some(manifest => manifest.key !== key)) {
    throw new Error('Both browser packages must use the shipping extension key.')
  }
  const valid = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
  if (![from, to].every(manifest => typeof manifest.version === 'string' && valid.test(manifest.version))) {
    throw new Error('The upgrade needs two release versions.')
  }
  if (to.version.localeCompare(from.version, 'en', { numeric: true }) <= 0) {
    throw new Error('The upgrade target must be newer.')
  }
}

export function judgeReconnect(expected, actual, connection) {
  if (actual.id !== expected.id || actual.version !== expected.version) {
    return { ok: false, error: 'The browser loaded a different extension or version.' }
  }
  if (connection?.state !== 'ready' || connection?.diagnostic?.code !== 'connected' || connection?.capabilities?.desktopAvailable !== true) {
    return { ok: false, error: 'The browser did not reconnect with its existing pairing.' }
  }
  return { ok: true, value: actual.version }
}

export async function openJourney(options) {
  const { scratch, hostManifest } = options
  const profile = mkdtempSync(join(scratch, 'profile-'))
  mkdirSync(join(profile, 'NativeMessagingHosts'), { recursive: true })
  copyFileSync(hostManifest, join(profile, 'NativeMessagingHosts', 'app.usesesame.browser.json'))
  const extensionPath = join(scratch, 'extension')
  if (options.unpacked) cpSync(options.unpacked, extensionPath, { recursive: true })
  else prepareExtension(options.extensionDirectory, extensionPath)
  return launchProfile(options, profile, extensionPath)
}

async function launchProfile(options, profile, extensionPath) {
  const { extensionDirectory, environment } = options
  const { chromium } = createRequire(join(extensionDirectory, 'package.json'))('playwright-core')
  const context = await chromium.launchPersistentContext(profile, {
    executablePath: findBrowser(chromium, environment),
    env: environment,
    headless: !options.unpacked,
    args: [
      options.unpacked ? '--ozone-platform=x11' : '--headless=new',
      '--no-sandbox',
      '--disable-dev-shm-usage',
      `--disable-extensions-except=${extensionPath}`,
      `--load-extension=${extensionPath}`,
    ],
  })
  let worker
  let identity
  try {
    worker = context.serviceWorkers()[0] ?? await context.waitForEvent('serviceworker', { timeout: 30_000 })
    identity = await worker.evaluate(() => ({ id: chrome.runtime.id, version: chrome.runtime.getManifest().version }))
  } catch (error) {
    await context.close().catch(() => undefined)
    throw error
  }
  const extensionId = identity.id

  async function restart(unpacked) {
    await context.close()
    if (unpacked) {
      rmSync(extensionPath, { recursive: true })
      cpSync(unpacked, extensionPath, { recursive: true })
    }
    return launchProfile(options, profile, extensionPath)
  }

  async function pair(accept) {
    const options = await context.newPage()
    try {
      await options.goto(`chrome-extension://${extensionId}/options.html`)
      await options.getByRole('button', { name: 'Pair with desktop' }).click()
      await options.getByText(/^[0-9A-F]{4} [0-9A-F]{4} [0-9A-F]{4}$/).waitFor({ timeout: 10000 })
      await accept()
      await options.getByRole('button', { name: 'Codes match' }).click({ timeout: 10000 })
      await options.getByText('This profile is paired.').waitFor({ timeout: 10000 })
    } finally {
      await options.close()
    }
  }

  async function connect() {
    const popup = await context.newPage()
    try {
      await popup.goto(`chrome-extension://${extensionId}/popup.html`)
      return await popup.evaluate(async () => chrome.runtime.sendMessage({ type: 'sesame:connect', force: true }))
    } finally {
      await popup.close()
    }
  }

  async function openLogin(url) {
    const page = await context.newPage()
    await page.goto(url)
    const title = 'SesameStation' + randomUUID()
    await page.evaluate(value => { document.title = value }, title)
    await page.bringToFront()
    const press = () => {
      const result = spawnSync('xdotool', [
        'search', '--onlyvisible', '--sync', '--name', '^' + title,
        'windowfocus', '--sync', 'key', '--clearmodifiers', 'alt+shift+l',
      ], { timeout: 5000, stdio: 'ignore' })
      if (result.status !== 0) throw new Error('Could not send the fill shortcut to the fixture window.')
    }
    return { page, press }
  }

  async function attemptFill(url, { waitMs = 20_000, locked = false } = {}) {
    const fixture = await context.newPage()
    const popup = await context.newPage()
    try {
      await fixture.goto(url)
      const tabId = await injectContentScript(worker, fixture.url())
      if (tabId < 0) throw new Error(`The extension could not find the tab for ${url}.`)
      await pinActiveTab(worker, tabId, fixture.url())
      await popup.goto(`chrome-extension://${extensionId}/popup.html`)
      await pinActiveTab(popup, tabId, fixture.url())
      const refresh = popup.getByRole('button', { name: /check desktop connection and page again/i })
      await refresh.click()
      await settleUntil(() => refresh.isEnabled(), Boolean, 15_000)
      const button = popup.getByRole('button', { name: 'Fill login', exact: true })
      if (locked) {
        const unlock = popup.getByRole('button', { name: 'Unlock and fill login', exact: true })
        await unlock.waitFor({ timeout: 15_000 })
        const offered = await button.isVisible()
        await unlock.click()
        const waiting = popup.getByRole('button', { name: 'Unlock Sesame…', exact: true, disabled: true })
        await waiting.waitFor({ timeout: 5_000 })
        const values = await settleUntil(() => fieldValues(fixture), current => !emptyFields(current), 1_000)
        return { offered, waitingForUnlock: await waiting.isVisible(), values, page: fixture, popup }
      }
      const offered = await settleUntil(() => button.isVisible(), Boolean, 15_000)
      if (!offered) return { offered: false, feedback: '', values: await fieldValues(fixture), page: fixture, popup }
      await button.click()
      const feedback = popup.locator('.fill-feedback')
      const values = await settleUntil(() => fieldValues(fixture), (current) => current.password !== '', waitMs)
      const text = await settleUntil(
        async () => (await feedback.count() > 0 ? feedback.innerText() : ''),
        (current) => current !== '' && !/waiting for approval/i.test(current),
        values.password === '' ? waitMs : 2_000,
      )
      return { offered: true, feedback: text, values: await fieldValues(fixture), page: fixture, popup }
    } catch (error) {
      await unpinActiveTab(worker).catch(() => undefined)
      await fixture.close().catch(() => undefined)
      await popup.close().catch(() => undefined)
      throw error
    }
  }

  async function navigateWhileLocked(attempt, url, unlock) {
    await attempt.page.goto(url)
    const feedback = attempt.popup.locator('.fill-feedback')
    const text = await settleUntil(async () => await feedback.count() ? feedback.innerText() : '', Boolean, 5_000)
    const values = await fieldValues(attempt.page)
    await unlock()
    const afterUnlock = await settleUntil(() => fieldValues(attempt.page), current => !emptyFields(current), 5_000)
    return { feedback: text, values, afterUnlock }
  }

  async function waitForFill(page) {
    return settleUntil(() => fieldValues(page), values => values.username !== '' && values.password !== '', 20_000)
  }

  async function release(attempt) {
    await unpinActiveTab(worker).catch(() => undefined)
    await attempt.popup.close().catch(() => undefined)
    await attempt.page.close().catch(() => undefined)
  }

  async function capture(attempt, path) {
    await attempt.page.screenshot({ path }).catch(() => undefined)
  }

  return { context, identity, restart, pair, connect, openLogin, attemptFill, navigateWhileLocked, fieldValues, waitForFill, release, capture, close: () => context.close() }
}

function emptyFields(values) {
  return values?.username === nothingFilled.username && values.password === nothingFilled.password
}

export function judgeApprovedFill(attempt) {
  if (!attempt.offered) return { ok: false, error: 'The popup never offered Fill login.' }
  return judgeFilledValues(attempt.values)
}

function judgeFilledValues(values) {
  if (values.username !== fictionalLogin.username) return { ok: false, error: 'The username field did not receive the saved username.' }
  if (values.password !== fictionalLogin.password) return { ok: false, error: 'The password field did not receive the saved password.' }
  return { ok: true }
}

export function promptCount(approver, origin) {
  return [...approver.approvals, ...approver.refusals].filter((entry) => entry.origin === origin).length
}

export function judgeRefusedFill(attempt, promptsBefore, approver, origin) {
  if (!emptyFields(attempt.values)) {
    return { ok: false, error: `A field was filled on ${origin}.` }
  }
  if (promptCount(approver, origin) > promptsBefore) return { ok: false, error: `The desktop asked for approval for ${origin}.` }
  const hostname = new URL(origin).hostname
  const noMatch = attempt.feedback === `Sesame has no login it can fill on ${hostname}. In Sesame, check the login's website and its Browser filling setting.`
    || attempt.feedback === `Check the website and Browser filling setting for ${hostname}.`
    || attempt.feedback === 'Check the website and Browser filling setting in Sesame.'
  if (!attempt.offered || !noMatch) return { ok: false, error: `The popup did not report that no login matched: ${attempt.feedback.slice(0, 200)}` }
  return { ok: true, value: { feedback: attempt.feedback.slice(0, 160) } }
}

export function judgeLockedFill(attempt, promptsBefore, approver, origin, waitingHostname) {
  if (!emptyFields(attempt.values)) {
    return { ok: false, error: `A field was filled on ${origin} while locked.` }
  }
  if (promptCount(approver, origin) > promptsBefore) return { ok: false, error: `The desktop asked for approval for ${origin} while locked.` }
  if (waitingHostname !== null) return { ok: false, error: 'The locked vault must have no pending hostname.' }
  if (attempt.offered) return { ok: false, error: 'The popup offered a direct fill while locked.' }
  if (!attempt.waitingForUnlock) return { ok: false, error: 'The paired browser stopped waiting for unlock.' }
  return { ok: true }
}

export function judgeCancelledFill(attempt, prompts) {
  const stopped = attempt.feedback === 'Fill cancelled.' || attempt.feedback === 'Check the new page, then try again.'
  if (!stopped || prompts !== 0 || !emptyFields(attempt.values) || !emptyFields(attempt.afterUnlock)) {
    return { ok: false, error: 'Changing pages during unlock must cancel the request without filling or asking for approval.' }
  }
  return { ok: true }
}

export function judgeSingleApprovalFill(beforeApproval, values, approvals, origin) {
  if (approvals.length !== 1 || approvals[0].kind !== 'fill' || approvals[0].origin !== origin) {
    return { ok: false, error: 'Expected one fill approval for the original site.' }
  }
  if (!emptyFields(beforeApproval)) return { ok: false, error: 'The fields must be empty before approval.' }
  return judgeFilledValues(values)
}

export function stationOriginPolicy(origins) {
  const ports = origins.map((origin) => Number(new URL(origin).port))
  return (origin) => isLoopbackOrigin(origin, ports)
}
