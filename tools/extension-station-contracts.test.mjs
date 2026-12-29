import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import test from 'node:test'

import { directLaunchRejected } from './test-browser-host-pipe.mjs'
import {
  checkUpgrade,
  fictionalLogin,
  judgeApprovedFill,
  judgeCancelledFill,
  judgeLockedFill,
  judgeReconnect,
  judgeRefusedFill,
  judgeSingleApprovalFill,
  promptCount,
  stationOriginPolicy,
} from './extension-journey.mjs'
import {
  brokerSocketFits,
  createApprover,
  createCallQueue,
  decideApproval,
  isLoopbackOrigin,
  judgeStation,
  parseExtensionPin,
  requiredStationSteps,
  stationTargetDirectory,
  stationTauriConfig,
} from './extension-station.mjs'
import { screenActions } from './app-screen.mjs'
import { answerInWindow, nativeDriver, nativeStationPrograms, nativeStationSteps } from './native-extension-app.mjs'

const read = (...parts) => readFileSync(join(process.cwd(), ...parts), 'utf8')
const ci = read('.github', 'workflows', 'ci.yml')
const nightly = read('.github', 'workflows', 'extension-nightly.yml')
const stationJob = ci.match(/\n {2}extension-station:\n[\s\S]*?(?=\n {2}[a-z-]+:\n)/)?.[0] ?? ''
const origin = 'http://127.0.0.1:41000'
const otherOrigin = 'http://127.0.0.1:41001'
const noPause = () => new Promise((resolveWait) => setImmediate(resolveWait))

function fillEvent(overrides = {}) {
  return {
    approvalId: 'approval-1',
    origin,
    candidates: [{ id: 'login-1', savedOrigin: origin }],
    ...overrides,
  }
}

test('the cargo target folder follows CARGO_TARGET_DIR and falls back to the repository target', () => {
  assert.equal(stationTargetDirectory('/work/desktop', {}), join('/work/desktop', 'src-tauri', 'target'))
  assert.equal(stationTargetDirectory('/work/desktop', { CARGO_TARGET_DIR: '/scratch/target' }), resolve('/scratch/target'))
  assert.equal(stationTargetDirectory('/work/desktop', { CARGO_TARGET_DIR: 'relative' }), resolve('/work/desktop', 'relative'))
})

test('the station config is the test-featured config without sidecars and with its own web interface', () => {
  const wdioConfig = JSON.parse(read('src-tauri', 'tauri.wdio.conf.json'))
  const config = stationTauriConfig({
    wdioConfig,
    unstagedConfig: '{"bundle":{"externalBin":[],"resources":[]}}',
    frontendDist: '/scratch/dist',
  })
  assert.deepEqual(config.build, { frontendDist: '/scratch/dist' })
  assert.deepEqual(config.bundle.externalBin, [])
  assert.deepEqual(config.bundle.resources, [])
  assert.equal(config.bundle.createUpdaterArtifacts, false)
  assert.deepEqual(config.app.security.capabilities, ['main-capability', 'desktop-e2e-capability'])
  assert.equal(config.identifier, wdioConfig.identifier)
  assert.ok(wdioConfig.build.beforeBuildCommand, 'the input must not be changed')
})

test('the extension pin names the extension repository, a release tag and a full commit', () => {
  const pin = parseExtensionPin(read('src-tauri', 'contracts', 'browser', 'extension-pin.json'))
  assert.equal(pin.repository, 'usesesame/sesame-browser-extension')
  assert.match(pin.commit, /^[0-9a-f]{40}$/)
  assert.match(pin.tag, /^v\d+\.\d+\.\d+$/)
})

test('a pin that is not exactly a repository, a release tag and a full commit is refused', () => {
  const good = { repository: 'usesesame/sesame-browser-extension', tag: 'v0.3.1', commit: 'a'.repeat(40) }
  assert.doesNotThrow(() => parseExtensionPin(JSON.stringify(good)))
  for (const bad of [
    { ...good, commit: 'main' },
    { ...good, commit: 'a'.repeat(39) },
    { ...good, tag: 'main' },
    { ...good, tag: 'v0.3' },
    { ...good, repository: 'someone/else' },
    { ...good, olderCommit: 'a'.repeat(40) },
    { repository: good.repository, commit: good.commit },
  ]) {
    assert.throws(() => parseExtensionPin(JSON.stringify(bad)), `${JSON.stringify(bad)} was accepted`)
  }
})

test('bridge calls run one at a time and a failed call does not block the next', async () => {
  let running = 0
  let highest = 0
  const order = []
  const call = createCallQueue(async (command) => {
    running += 1
    highest = Math.max(highest, running)
    await new Promise((resolveWait) => setTimeout(resolveWait, 5))
    running -= 1
    order.push(command)
    if (command === 'broken') throw new Error('broken')
    return { ok: true, value: command }
  })
  const results = await Promise.allSettled([call('one'), call('broken'), call('three')])
  assert.equal(highest, 1)
  assert.deepEqual(order, ['one', 'broken', 'three'])
  assert.equal(results[1].status, 'rejected')
  assert.equal(results[2].value.value, 'three')
})

test('a fill is approved only for an allowed origin and a login saved for exactly that origin', () => {
  const allows = (candidate) => candidate === origin
  assert.deepEqual(decideApproval('fill', fillEvent(), allows), {
    approved: true,
    command: 'resolve_browser_fill',
    args: { approvalId: 'approval-1', loginId: 'login-1' },
  })
  assert.equal(decideApproval('fill', fillEvent({ origin: otherOrigin }), allows).approved, false)
  assert.equal(decideApproval('fill', fillEvent({ candidates: [{ id: 'login-2', savedOrigin: otherOrigin }] }), allows).approved, false)
  assert.equal(decideApproval('fill', fillEvent({ candidates: [] }), allows).approved, false)
})

test('a created or saved login is approved only for an allowed origin', () => {
  const allows = (candidate) => candidate === origin
  assert.deepEqual(decideApproval('create', { approvalId: 'a', origin }, allows).args, { approvalId: 'a', approved: true })
  assert.equal(decideApproval('create', { approvalId: 'a', origin: otherOrigin }, allows).approved, false)
  assert.deepEqual(decideApproval('save', { approvalId: 'a', origin, kind: 'new' }, allows).args, { approvalId: 'a', approved: true, selectedId: null })
  assert.deepEqual(
    decideApproval('save', { approvalId: 'a', origin, kind: 'update', candidates: [{ id: 'login-1' }] }, allows).args,
    { approvalId: 'a', approved: true, selectedId: 'login-1' },
  )
  assert.equal(decideApproval('save', { approvalId: 'a', origin, kind: 'update', candidates: [] }, allows).approved, false)
  assert.equal(decideApproval('save', { approvalId: 'a', origin: otherOrigin, kind: 'new' }, allows).approved, false)
})

function scriptedDesktop({ pending, waits = [0], rejectFirst = 0 }) {
  const calls = []
  let rejected = 0
  const call = async (command, args = {}) => {
    calls.push({ command, args })
    if (command === 'get_pending_browser_fill') return { ok: true, value: pending.value }
    if (command.startsWith('get_pending_')) return { ok: true, value: null }
    if (command === 'get_browser_approval_wait') return { ok: true, value: waits.shift() ?? 0 }
    if (command === 'resolve_browser_fill' && args.loginId !== null) {
      if (rejected < rejectFirst) {
        rejected += 1
        return { ok: false, error: 'Wait a moment after Sesame comes forward, then approve again.' }
      }
      pending.value = null
      return { ok: true }
    }
    pending.value = null
    return { ok: true }
  }
  return { call, calls }
}

async function settleApprover(approver) {
  approver.start()
  const deadline = Date.now() + 5_000
  const settled = () => approver.approvals.length + approver.refusals.length + approver.failures.length > 0
  while (!settled() && Date.now() < deadline) await new Promise((resolveWait) => setTimeout(resolveWait, 1))
  await approver.stop()
}

test('the approver waits out the desktop focus delay and keeps trying while it answers too soon', async () => {
  const pauses = []
  const desktop = scriptedDesktop({ pending: { value: fillEvent() }, waits: [300, 0, 0], rejectFirst: 2 })
  const approver = createApprover({ call: desktop.call, intervalMs: 1, pause: (milliseconds) => { pauses.push(milliseconds); return noPause() } })
  approver.allow((candidate) => candidate === origin)
  await settleApprover(approver)
  assert.deepEqual(approver.approvals, [{ kind: 'fill', origin }])
  assert.deepEqual(approver.failures, [])
  assert.ok(pauses.includes(325), 'the approver did not wait for the reported delay')
  assert.equal(desktop.calls.filter((entry) => entry.command === 'resolve_browser_fill').length, 3)
})

test('the approver declines a prompt for an origin it was not told to expect and records it', async () => {
  const desktop = scriptedDesktop({ pending: { value: fillEvent({ origin: otherOrigin, candidates: [{ id: 'login-2', savedOrigin: otherOrigin }] }) } })
  const approver = createApprover({ call: desktop.call, intervalMs: 1, pause: noPause })
  approver.allow((candidate) => candidate === origin)
  await settleApprover(approver)
  assert.deepEqual(approver.approvals, [])
  assert.equal(approver.refusals.length, 1)
  assert.equal(approver.refusals[0].origin, otherOrigin)
  const decline = desktop.calls.find((entry) => entry.command === 'resolve_browser_fill')
  assert.deepEqual(decline.args, { approvalId: 'approval-1', loginId: null })
})

test('the approver records a failure that is not the focus delay and does not retry it', async () => {
  const calls = []
  const call = async (command, args = {}) => {
    calls.push(command)
    if (command === 'get_pending_browser_fill') return { ok: true, value: fillEvent() }
    if (command.startsWith('get_pending_')) return { ok: true, value: null }
    if (command === 'get_browser_approval_wait') return { ok: true, value: 0 }
    return { ok: false, error: `That browser approval is no longer available. ${args.approvalId}` }
  }
  const approver = createApprover({ call, intervalMs: 1, pause: noPause })
  approver.allow((candidate) => candidate === origin)
  await settleApprover(approver)
  assert.equal(approver.failures.length, 1)
  assert.equal(calls.filter((command) => command === 'resolve_browser_fill').length, 1)
})

test('stopping the approver waits for an approval that is still being answered', async () => {
  let release
  const held = new Promise((resolveHeld) => { release = resolveHeld })
  const call = async (command) => {
    if (command === 'get_pending_browser_fill') return { ok: true, value: fillEvent() }
    if (command.startsWith('get_pending_')) return { ok: true, value: null }
    if (command === 'get_browser_approval_wait') return { ok: true, value: 0 }
    await held
    return { ok: false, error: 'That browser approval is no longer available.' }
  }
  const approver = createApprover({ call, intervalMs: 1, pause: noPause })
  approver.allow((candidate) => candidate === origin)
  approver.start()
  await new Promise((resolveWait) => setTimeout(resolveWait, 20))
  assert.deepEqual(approver.failures, [])
  const stopping = approver.stop()
  release()
  await stopping
  assert.equal(approver.failures.length, 1)
})

test('the station stops the approver before it judges the approvals', () => {
  const source = readFileSync('tools/test-extension-native-host.mjs', 'utf8')
  const stop = source.indexOf('await approver.stop()')
  const judged = source.indexOf('const clean = approver.failures.length === 0')
  assert.ok(stop >= 0 && judged > stop, 'the approvals are judged while a prompt may still be answered')
})

test('the approver refuses everything until it is told which origins to expect', async () => {
  const desktop = scriptedDesktop({ pending: { value: fillEvent() } })
  const approver = createApprover({ call: desktop.call, intervalMs: 1, pause: noPause })
  await settleApprover(approver)
  assert.deepEqual(approver.approvals, [])
  assert.equal(approver.refusals.length, 1)
})

test('only loopback http origins on the listed ports are expected', () => {
  assert.equal(isLoopbackOrigin(origin), true)
  assert.equal(isLoopbackOrigin(origin, [41000]), true)
  assert.equal(isLoopbackOrigin(otherOrigin, [41000]), false)
  for (const bad of ['https://127.0.0.1:41000', 'http://localhost:41000', 'http://127.0.0.1:41000.evil.test', 'http://127.0.0.1', 'http://127.0.0.1:41000/path']) {
    assert.equal(isLoopbackOrigin(bad), false, bad)
  }
  assert.equal(stationOriginPolicy([origin])(origin), true)
  assert.equal(stationOriginPolicy([origin])(otherOrigin), false)
})

test('the station passes only when every required step ran and passed', () => {
  const passing = requiredStationSteps.map((name) => ({ name, ok: true }))
  assert.deepEqual(judgeStation(passing), { ok: true, missing: [], failed: [] })
  assert.deepEqual(judgeStation(passing.slice(1)).missing, [requiredStationSteps[0]])
  assert.equal(judgeStation(passing.slice(1)).ok, false)
  const failing = passing.map((step) => (step.name === 'fill.approved' ? { ...step, ok: false } : step))
  assert.deepEqual(judgeStation(failing).failed, ['fill.approved'])
  assert.equal(judgeStation([...passing, { name: 'station.error', ok: false }]).ok, false)
})

test('every journey the station promises is a required step', () => {
  for (const name of ['extension.connect', 'extension.reconnect', 'fill.approved', 'fill.other-origin', 'fill.locked', 'fill.navigation', 'fill.resumed', 'approvals.expected']) {
    assert.ok(requiredStationSteps.includes(name), `${name} is not required`)
  }
})

test('a filled page counts only when both fields hold the saved login', () => {
  const good = { offered: true, values: { username: fictionalLogin.username, password: fictionalLogin.password } }
  assert.equal(judgeApprovedFill(good).ok, true)
  assert.equal(judgeApprovedFill({ ...good, offered: false }).ok, false)
  assert.equal(judgeApprovedFill({ ...good, values: { ...good.values, password: `${fictionalLogin.password}x` } }).ok, false)
  assert.equal(judgeApprovedFill({ ...good, values: { ...good.values, username: '' } }).ok, false)
  assert.doesNotMatch(JSON.stringify(judgeApprovedFill({ ...good, values: { ...good.values, password: 'other' } })), new RegExp(fictionalLogin.password))
})

test('a refusal counts only when nothing was filled, no approval was asked for and the popup said no login matched', () => {
  const approver = { approvals: [], refusals: [] }
  const refused = { offered: true, values: { username: '', password: '' }, feedback: "Sesame has no login it can fill on 127.0.0.1. In Sesame, check the login's website and its Browser filling setting." }
  assert.equal(judgeRefusedFill(refused, 0, approver, otherOrigin).ok, true)
  const updated = { ...refused, feedback: 'Check the website and Browser filling setting for 127.0.0.1.' }
  assert.equal(judgeRefusedFill(updated, 0, approver, otherOrigin).ok, true)
  const current = { ...refused, feedback: 'Check the website and Browser filling setting in Sesame.' }
  assert.equal(judgeRefusedFill(current, 0, approver, otherOrigin).ok, true)
  assert.equal(judgeRefusedFill({ ...updated, offered: false }, 0, approver, otherOrigin).ok, false)
  assert.equal(judgeRefusedFill({ ...updated, feedback: 'Check the website and Browser filling setting for other.test.' }, 0, approver, otherOrigin).ok, false)
  assert.equal(judgeRefusedFill({ ...updated, feedback: 'No login form found.' }, 0, approver, otherOrigin).ok, false)
  assert.equal(judgeRefusedFill({ ...refused, values: { username: '', password: 'filled' } }, 0, approver, otherOrigin).ok, false)
  assert.equal(judgeRefusedFill({ ...refused, values: { username: 'filled', password: '' } }, 0, approver, otherOrigin).ok, false)
  assert.equal(judgeRefusedFill({ ...refused, feedback: 'Username and password filled.' }, 0, approver, otherOrigin).ok, false)
  const asked = { approvals: [{ kind: 'fill', origin: otherOrigin }], refusals: [] }
  assert.equal(judgeRefusedFill(refused, 0, asked, otherOrigin).ok, false)
  assert.equal(judgeRefusedFill(refused, 1, asked, otherOrigin).ok, true, 'an earlier approval must not count against a later attempt')
  assert.equal(promptCount(asked, origin), 0)
  assert.equal(promptCount(asked, otherOrigin), 1)
})

test('a locked profile can ask to unlock without requesting a login', () => {
  const approver = { approvals: [], refusals: [] }
  const attempt = { offered: false, waitingForUnlock: true, values: { username: '', password: '' } }
  assert.equal(judgeLockedFill(attempt, 0, approver, origin, null).ok, true)
  for (const change of [
    { waitingForUnlock: false, statusHeading: 'Unlock or pair Sesame' },
    { waitingForUnlock: undefined, feedback: 'Unlock and fill login' },
    { offered: true },
    { values: { username: 'filled', password: '' } },
    { values: { username: '', password: 'filled' } },
  ]) assert.equal(judgeLockedFill({ ...attempt, ...change }, 0, approver, origin, null).ok, false)
  for (const pending of ['127.0.0.1', undefined]) {
    assert.equal(judgeLockedFill(attempt, 0, approver, origin, pending).ok, false)
  }
  approver.approvals.push({ kind: 'fill', origin })
  assert.equal(judgeLockedFill(attempt, 0, approver, origin, null).ok, false)
  assert.equal(judgeLockedFill(attempt, 1, approver, origin, null).ok, true)
})

test('navigation must cancel the pending fill and leave both fields empty', () => {
  const empty = { username: '', password: '' }
  const cancelled = { feedback: 'Fill cancelled.', values: empty, afterUnlock: empty }
  assert.equal(judgeCancelledFill(cancelled, 0).ok, true)
  assert.equal(judgeCancelledFill({ ...cancelled, feedback: 'Check the new page, then try again.' }, 0).ok, true)
  assert.equal(judgeCancelledFill(cancelled, 1).ok, false)
  for (const change of [
    { afterUnlock: undefined }, { afterUnlock: { ...empty, password: 'filled' } }, { afterUnlock: { ...empty, username: 'filled' } },
    { feedback: '' }, { feedback: 'Unlock Sesame…' }, { feedback: 'Desktop disconnected.' },
    { values: { username: 'filled', password: '' } }, { values: { username: '', password: 'filled' } },
  ]) assert.equal(judgeCancelledFill({ ...cancelled, ...change }, 0).ok, false)
})

test('a resumed login needs one new fill approval for the original page and nothing filled before approval', () => {
  const fill = { kind: 'fill', origin }
  const empty = { username: '', password: '' }
  const values = { username: fictionalLogin.username, password: fictionalLogin.password }
  assert.equal(judgeSingleApprovalFill(empty, values, [fill], origin).ok, true)
  for (const approvals of [[], [fill, fill], [{ ...fill, origin: otherOrigin }], [{ kind: 'save', origin }]]) {
    assert.equal(judgeSingleApprovalFill(empty, values, approvals, origin).ok, false)
  }
  for (const partial of [{ ...empty, username: values.username }, { ...empty, password: values.password }]) {
    assert.equal(judgeSingleApprovalFill(partial, values, [fill], origin).ok, false)
    assert.equal(judgeSingleApprovalFill(empty, partial, [fill], origin).ok, false)
  }
  assert.equal(judgeSingleApprovalFill(undefined, values, [fill], origin).ok, false)
})

test('the station observes the form before answering a pending approval', async () => {
  const desktop = scriptedDesktop({ pending: { value: fillEvent() } })
  const approver = createApprover({ call: desktop.call, intervalMs: 1, pause: noPause })
  const observations = []
  approver.allow(candidate => candidate === origin, async () => {
    await noPause()
    observations.push(desktop.calls.some(entry => entry.command === 'resolve_browser_fill'))
  })
  await settleApprover(approver)
  assert.deepEqual(observations, [false])
  assert.deepEqual(approver.approvals, [{ kind: 'fill', origin }])
})

test('the desktop broker socket must fit the Unix path limit', () => {
  assert.equal(brokerSocketFits('/tmp/sesame-extension-native-host-AbC123/runtime'), true)
  assert.equal(brokerSocketFits(`/tmp/${'x'.repeat(120)}/runtime`), false)
})

test('the harness drives the test-featured build and never the shipped one', () => {
  const harness = read('tools', 'test-extension-native-host.mjs')
  assert.match(harness, /--features', 'wdio,browser-helper-dev,tauri\/custom-protocol'/)
  assert.match(harness, /tauri\.wdio\.conf\.json/)
  assert.match(harness, /VITE_SESAME_WDIO: 'true'/)
  assert.match(harness, /launchApp\(/)
  assert.doesNotMatch(harness, /--release/)
})

test('the harness fails when the extension suite matches no test and when the desktop never asked for an approval', () => {
  const harness = read('tools', 'test-extension-native-host.mjs')
  assert.match(harness, /matched no native-host test/)
  assert.match(harness, /The desktop never asked for an approval/)
})

for (const [name, text] of [['ci.yml extension-station', stationJob], ['extension-nightly.yml', nightly]]) {
  test(`${name} pins every action by full commit and keeps credentials out of checkouts`, () => {
    const uses = [...text.matchAll(/uses: ([^\s]+)/g)].map((match) => match[1])
    assert.ok(uses.length >= 5)
    const own = './.github/actions/package-browser'
    assert.equal(uses.filter((reference) => reference === own).length, 1)
    for (const reference of uses.filter((entry) => entry !== own)) assert.match(reference, /^[\w.-]+\/[\w.-]+@[0-9a-f]{40}$/, `${reference} is not pinned by commit`)
    const checkouts = text.split('actions/checkout@').slice(1)
    assert.ok(checkouts.length >= 2, 'both repositories must be checked out')
    for (const checkout of checkouts) assert.match(checkout.split('\n\n')[0], /persist-credentials: false/)
  })

  test(`${name} has a timeout, builds under a virtual display and uploads evidence only on failure`, () => {
    assert.match(text, /timeout-minutes: \d+/)
    assert.match(text, /xvfb-run -a dbus-run-session -- node tools\/test-extension-native-host\.mjs/)
    assert.match(text, /--extension-directory sesame-browser-extension/)
    assert.match(text, /--evidence-directory extension-station-evidence/)
    assert.match(text, /npx playwright-core install --with-deps chromium/)
    assert.match(text, /if: failure\(\)\n\s+with:\n\s+name: extension-station-evidence/)
    assert.match(text, /path: sesame-browser-extension/)
    assert.doesNotMatch(text, /--release|tauri build/)
  })
}

function stepsOf(job) {
  return job.split(/\n(?= {6}- )/).slice(1).filter((step) => !step.startsWith('  #'))
}

const forApp = (step) => step.match(/^ {8}if: (.+)$/m)?.[1] ?? ''
const onNative = "steps.app.outputs.linux == 'native'"
const onTauri = "steps.app.outputs.linux == 'tauri'"

test('both stations fill from the real extension through the app that Linux ships', () => {
  for (const job of [stationJob, nightly]) {
    const list = stepsOf(job)
    const chosen = list.findIndex((step) => /^ {6}- name: [^\n]+\n {8}id: app\n {8}run: node tools\/release-app\.mjs\s*$/.test(step))
    const native = list.findIndex((step) => /test-extension-native-host\.mjs --native/.test(step))
    const older = list.findIndex((step) => /dbus-run-session -- node tools\/test-extension-native-host\.mjs/.test(step))
    const browser = list.findIndex((step) => step.includes('uses: ./.github/actions/package-browser'))
    assert.ok(chosen > 0 && browser > chosen && native > browser && older > chosen)
    assert.equal(forApp(list[native]), onNative)
    assert.equal(forApp(list[browser]), onNative)
    assert.equal(forApp(list[older]), onTauri)
    assert.match(list[native], /\n {10}node tools\/build-native-test-app\.mjs\n {10}bash tools\/run-in-login-session\.sh xvfb-run -a node tools\/test-extension-native-host\.mjs --native \\\n +--app-directory src-lattice\/target\/test-bridge\/app \\\n +--extension-directory sesame-browser-extension \\\n +--evidence-directory extension-station-evidence\s*$/)
    for (const step of list) {
      assert.ok(['', onNative, onTauri, 'failure()'].includes(forApp(step)), forApp(step))
      assert.doesNotMatch(step, /continue-on-error/)
    }
  }
})

test('the pull request station ends within twenty minutes', () => {
  assert.ok(Number(stationJob.match(/timeout-minutes: (\d+)/)[1]) <= 20)
})

test('only the nightly station may leave the pinned extension', () => {
  const action = read('.github', 'actions', 'package-browser', 'action.yml')
  assert.match(action, /default: ''\n/)
  assert.match(action, /ref: \$\{\{ inputs\.extension-ref \|\| steps\.extension\.outputs\.commit \}\}/)
  for (const file of ['ci.yml', 'release-early-access.yml', 'release-linux-early-access.yml', 'native-beta.yml', 'extension-nightly.yml']) {
    assert.equal(/extension-ref/.test(read('.github', 'workflows', file)), file === 'extension-nightly.yml', file)
  }
  assert.match(nightly, /package-browser\n +if: [^\n]+\n +with:\n +extension-ref: main\n/)
})

test('the native station starts its browser from a path the shipped helper accepts', () => {
  const action = read('.github', 'actions', 'package-browser', 'action.yml')
  const browser = action.match(/SESAME_BROWSER_TEST_EXECUTABLE=(\S+?)'/)[1]
  const launcher = read('src-tauri', 'sesame-platform', 'src', 'browser_host', 'linux_launcher.rs')
  assert.ok(launcher.slice(launcher.indexOf('fn installed_browser'), launcher.indexOf('fn launching_browser')).includes(`"${browser}"`))
  assert.doesNotMatch(read('tools', 'build-native-test-app.mjs'), /SESAME_BROWSER_TEST_EXECUTABLE|wdio/)
})

test('the nightly workflow runs every night and on demand against the extension main branch with read-only access', () => {
  assert.match(nightly, /^on:\n {2}schedule:\n {4}- cron: '\d+ \d+ \* \* \*'\n {2}workflow_dispatch:/m)
  assert.match(nightly, /^permissions:\n {2}contents: read$/m)
  assert.doesNotMatch(nightly, /contents: write|pull-requests: write|secrets\./)
  assert.match(nightly, /repository: usesesame\/sesame-browser-extension\n\s+ref: main\n\s+path: sesame-browser-extension/)
  assert.match(nightly, /group: extension-nightly\n\s+cancel-in-progress: false/)
})

test('the pull request job runs the extension commit that the pin file names', () => {
  assert.ok(stationJob.length > 0, 'ci.yml has no extension-station job')
  assert.ok(stationJob.includes('src-tauri/contracts/browser/extension-pin.json'))
  assert.match(stationJob, /repository: \$\{\{ steps\.extension-pin\.outputs\.repository \}\}/)
  assert.match(stationJob, /ref: \$\{\{ steps\.extension-pin\.outputs\.commit \}\}/)
  assert.match(ci, /^permissions:\n {2}contents: read$/m)
  assert.match(ci, /^on:\n {2}pull_request:/m)
})

test('the workflows and the harness share one command and one evidence folder', () => {
  const evidence = [stationJob, nightly].map((text) => text.match(/--evidence-directory (\S+)/)[1])
  assert.equal(evidence[0], evidence[1])
  const scripts = JSON.parse(read('package.json')).scripts
  assert.equal(scripts['desktop:host:test:linux'], 'node tools/test-extension-native-host.mjs')
})

test('the approver answers the native dialog for an approval and never for a refusal', async () => {
  const approved = scriptedDesktop({ pending: { value: fillEvent() } })
  const answered = []
  const approver = createApprover({ call: approved.call, answerNativeDialog: async (kind) => { answered.push(kind) }, intervalMs: 1, pause: noPause })
  approver.allow((candidate) => candidate === origin)
  await settleApprover(approver)
  assert.deepEqual(approver.approvals, [{ kind: 'fill', origin }])
  assert.ok(answered.length >= 1 && answered.every((kind) => kind === 'fill'))

  const refused = scriptedDesktop({ pending: { value: fillEvent({ origin: otherOrigin, candidates: [{ id: 'login-2', savedOrigin: otherOrigin }] }) } })
  const untouched = []
  const declining = createApprover({ call: refused.call, answerNativeDialog: async (kind) => { untouched.push(kind) }, intervalMs: 1, pause: noPause })
  declining.allow((candidate) => candidate === origin)
  await settleApprover(declining)
  assert.deepEqual(untouched, [])
})

test('both stations can answer the native dialog', () => {
  assert.match(stationJob, /\bxdotool\b/)
  assert.match(nightly, /\bxdotool\b/)
  assert.match(read('tools', 'test-extension-native-host.mjs'), /spawnSync\('xdotool', \['version'\]/)
  assert.match(read('tools', 'test-extension-native-host.mjs'), /answerNativeDialog/)
})

test('an approval that fails early stops looking for the native dialog', async () => {
  const desktop = scriptedDesktop({ pending: { value: fillEvent() }, rejectFirst: 1 })
  let cancelled = 0
  const approver = createApprover({
    call: desktop.call,
    answerNativeDialog: () => Object.assign(Promise.resolve(), { cancel: () => { cancelled += 1 } }),
    intervalMs: 1,
    pause: noPause,
  })
  approver.allow((candidate) => candidate === origin)
  await settleApprover(approver)
  assert.ok(cancelled >= 1)
})

test('a direct launch can close stdin before the probe writes only if the host explicitly rejected it', () => {
  const clean = { status: 0, signal: null, stdout: Buffer.alloc(0) }
  const closed = { ...clean, error: { code: 'EPIPE' } }
  const started = { operation: 'browser_host', code: 'host_started', session: 'probe' }
  const rejected = { ...started, code: 'host_origin_rejected' }
  const events = [started, rejected]
  assert.equal(directLaunchRejected(clean, events), true)
  assert.equal(directLaunchRejected(closed, events), true)
  for (const result of [
    { ...closed, stdout: Buffer.from([1]) },
    { ...closed, status: 1 },
    { ...closed, signal: 'SIGTERM' },
    { ...closed, error: { code: 'ETIMEDOUT' } },
    { ...closed, error: { code: 'ENOENT' } },
  ]) assert.equal(directLaunchRejected(result, events), false)
})

test('silence without the matching rejection does not prove a direct launch was refused', () => {
  const clean = { status: 0, signal: null, stdout: Buffer.alloc(0) }
  const started = { operation: 'browser_host', code: 'host_started', session: 'probe' }
  const rejected = { ...started, code: 'host_origin_rejected' }
  for (const events of [
    [], [rejected], [started, { ...rejected, session: 'other' }],
    [started, { ...rejected, code: 'host_no_request' }],
    [started, { ...rejected, operation: 'terminal' }],
    [started, rejected, { ...started, code: 'host_response_sent' }],
  ]) assert.equal(directLaunchRejected(clean, events), false)
})

test('reopening a paired profile requires the expected extension, version and a ready desktop', () => {
  const expected = { id: 'a'.repeat(32), version: '0.5.3' }
  const ready = { state: 'ready', diagnostic: { code: 'connected' }, capabilities: { desktopAvailable: true } }
  assert.ok(judgeReconnect(expected, expected, ready).ok)
  for (const mismatch of [{ id: 'b'.repeat(32) }, { version: '0.5.1' }]) {
    assert.equal(judgeReconnect(expected, { ...expected, ...mismatch }, ready).ok, false)
  }
  for (const connection of [null, { ...ready, state: 'offline' }, { ...ready, diagnostic: { code: 'pairing-required' } }, { ...ready, capabilities: {} }]) {
    assert.equal(judgeReconnect(expected, expected, connection).ok, false)
  }
})

test('an upgrade requires a newer release with the same shipping key', () => {
  const from = { key: 'fixture', version: '0.5.9' }
  const to = { key: 'fixture', version: '0.5.10' }
  checkUpgrade(from, to, from.key)
  for (const version of ['0.5.8', '0.5.9', '0.5.10-beta', '0.5.010', null]) {
    assert.throws(() => checkUpgrade(from, { ...to, version }, from.key))
  }
  assert.throws(() => checkUpgrade(from, to, 'another'))
  assert.throws(() => checkUpgrade(from, { ...to, key: undefined }, from.key))
})

test('the native station also requires a restart and an unlock in the window', () => {
  assert.deepEqual(nativeStationSteps, ['app.stop', 'app.reopen', 'vault.unlock'])
  const harness = read('tools', 'test-extension-native-host.mjs')
  assert.match(harness, /\.\.\.\(options\.native \? nativeStationSteps : \[\]\)/)
  assert.match(harness, /if \(options\.native\) await reopenLocked\(/)
})

test('the native station refuses a folder without a native test build', () => {
  const folder = mkdtempSync(join(tmpdir(), 'sesame-station-app-'))
  try {
    assert.throws(() => nativeStationPrograms(folder), /sesame is missing/)
    const write = (name, bytes) => writeFileSync(join(folder, name), bytes)
    write('sesame', '\x7fELF SESAME_DESKTOP_E2E_PORT')
    assert.throws(() => nativeStationPrograms(folder), /sesame-browser-host is missing/)
    write('sesame-browser-host', '\x7fELF')
    assert.deepEqual(nativeStationPrograms(folder), { app: join(folder, 'sesame'), host: join(folder, 'sesame-browser-host') })
    write('sesame', '\x7fELF')
    assert.throws(() => nativeStationPrograms(folder), /no test bridge/)
    write('sesame', '\x7fELF __TAURI_INTERNALS__ SESAME_DESKTOP_E2E_PORT')
    assert.throws(() => nativeStationPrograms(folder), /is the tauri app/)
  } finally {
    rmSync(folder, { recursive: true, force: true })
  }
})

function scriptedWindow({ event, answers = true }) {
  const actions = []
  let waiting = event
  const act = (name) => async () => {
    actions.push(name)
    if (answers) waiting = null
  }
  const call = async (command) => {
    if (command === 'get_pending_browser_fill') return { ok: true, value: waiting }
    if (command.startsWith('get_pending_')) return { ok: true, value: null }
    return { ok: false, error: `unknown command ${command}` }
  }
  return { actions, call, screen: { approve: act('approve'), decline: act('decline') } }
}

test('the native station answers in the window and checks that the request is gone', async () => {
  for (const [event, allowed, expected] of [
    [fillEvent(), origin, 'approve'],
    [fillEvent(), otherOrigin, 'decline'],
  ]) {
    const window = scriptedWindow({ event })
    const approver = createApprover({ call: window.call, send: answerInWindow({ ...window, wait: noPause }), intervalMs: 1, pause: noPause })
    approver.allow((candidate) => candidate === allowed)
    await settleApprover(approver)
    assert.deepEqual(window.actions, [expected])
    assert.equal(approver.approvals.length, expected === 'approve' ? 1 : 0)
    assert.equal(approver.refusals.length, expected === 'decline' ? 1 : 0)
    assert.deepEqual(approver.failures, [])
  }
})

test('a request that stays in the window fails the native station', async () => {
  for (const allowed of [origin, otherOrigin]) {
    const window = scriptedWindow({ event: fillEvent(), answers: false })
    const approver = createApprover({ call: window.call, send: answerInWindow({ ...window, wait: noPause }), intervalMs: 1, pause: noPause })
    approver.allow((candidate) => candidate === allowed)
    approver.start()
    const deadline = Date.now() + 5_000
    while (approver.failures.length === 0 && Date.now() < deadline) await noPause()
    await approver.stop()
    assert.match(approver.failures.join(), /still shows the request/)
    assert.deepEqual(approver.approvals, [])
  }
})

test('the native station never guesses between two logins', async () => {
  const second = { id: 'login-2', savedOrigin: origin }
  const window = scriptedWindow({ event: fillEvent({ candidates: [...fillEvent().candidates, second] }) })
  const approver = createApprover({ call: window.call, send: answerInWindow({ ...window, wait: noPause }), intervalMs: 1, pause: noPause })
  approver.allow((candidate) => candidate === origin)
  await settleApprover(approver)
  assert.deepEqual(window.actions, [])
  assert.match(approver.failures[0], /more than one login/)
})

test('the native station believes the app about the lock and not its own key presses', async () => {
  const pressed = []
  let unlocked = false
  let deaf = false
  const press = (name, after) => async (...given) => {
    pressed.push([name, ...given])
    if (!deaf) unlocked = after
  }
  const driver = nativeDriver({
    call: async (command) => (command === 'get_vault_status' ? { ok: true, value: { exists: true, unlocked } } : { ok: false, error: command }),
    screen: { opened: async () => {}, confirm: async () => {}, unlock: press('unlock', true), lock: press('lock', false) },
    masterPassword: 'fictional station words',
    wait: noPause,
  })
  assert.equal((await driver.unlock()).ok, true)
  assert.equal((await driver.lock()).ok, true)
  assert.deepEqual(pressed, [['unlock', 'fictional station words'], ['lock']])
  deaf = true
  assert.match((await driver.unlock()).error, /not open/)
  deaf = false
  await driver.unlock()
  deaf = true
  assert.match((await driver.lock()).error, /not locked/)
})

test('pairing answers one question, a fill answers two and a refusal never leaves the refusing button', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] })
  const keys = []
  const screen = screenActions({ focus: async () => {}, press: async (key) => { keys.push(key) }, type: async () => {} })
  const pressedBy = async (action) => {
    keys.length = 0
    let done = false
    const running = action().then(() => { done = true })
    while (!done) {
      context.mock.timers.tick(5_000)
      await new Promise((resolveTurn) => setImmediate(resolveTurn))
    }
    await running
    return [...keys]
  }
  assert.deepEqual(await pressedBy(screen.confirm), ['Tab', 'Return'])
  assert.deepEqual(await pressedBy(screen.approve), ['Tab', 'Return', 'Tab', 'Return'])
  assert.deepEqual(await pressedBy(screen.decline), ['Return'])
})
