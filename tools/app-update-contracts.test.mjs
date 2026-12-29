import assert from 'node:assert/strict'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import test from 'node:test'

import { approvalMessage, askTerminal, judgeAddedItem, judgeEveryItem, judgeSameItems, lockedMessage, parseItems, proveUpdate, requiredUpdateSteps, updateFixture, updateRecord } from './app-update-journey.mjs'
import { windowsScreen, x11Screen } from './app-screen.mjs'
import { assertCleanWindowsMachine, helperStampMarker, leftoverFiles, linuxSystem, stampedHelper, updaterArguments, windowsSystem } from './app-update-systems.mjs'
import { chromeHostManifestPath } from './desktop-e2e-bridge.mjs'
import { parseArguments, versionOf } from './test-app-update.mjs'

const root = path.resolve(import.meta.dirname, '..')
const password = 'fictional password'
const title = 'Fictional new login'
const earlier = ['previous.published', 'previous.app', 'candidate.app', 'update.version_order']

async function rehearse(t, faults = {}) {
  const folder = await mkdtemp(path.join(tmpdir(), 'sesame-update-rehearsal-'))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const vault = path.join(folder, 'vault.sesame')
  const state = { items: [['one', 'login', 'Harbour'], ['two', 'login', 'Lighthouse']], formatVersion: 11, writes: 0 }
  const save = () => writeFile(vault, JSON.stringify({ ...state, writes: ++state.writes }))
  await save()
  let generation = 'previous'
  let starts = 0
  const open = async (name) => {
    assert.equal(name, generation)
    starts += 1
    let locked = faults.opensUnlocked !== true
    let tries = 0
    const messages = []
    return {
      screen: {
        unlock: async (typed) => {
          if (typed !== password || (name === 'previous' && ++tries <= (faults.slowStart ?? 0))) return
          locked = false
          if (name === 'previous' && !faults.previousNeverSaves) await save()
          messages.push(approvalMessage)
        },
        approve: async () => { messages.push('approved') },
        addLogin: async (added) => {
          if (faults.addsNothing) return save()
          state.items.push(['three', 'login', added])
          await save()
        },
        lock: async () => { locked = faults.staysUnlocked !== true },
      },
      ask: ([command]) => {
        assert.equal(name, 'candidate')
        messages.length = 0
        messages.push(locked ? lockedMessage : approvalMessage)
        const first = messages[0]
        return {
          firstLine: () => first,
          said: async (message) => { if (!messages.includes(message)) throw new Error(`never said ${message}`) },
          answer: async () => {
            assert.ok(messages.includes('approved'))
            if (command === 'get') return faults.otherField ? 'someone else\n' : 'frida\n'
            const forgets = (faults.losesItem && name === 'candidate') || (faults.forgetsAfterRestart && starts === 3)
            return state.items.slice(forgets ? 1 : 0).map((item) => `${item.join('\t')}\n`).join('')
          },
          stop: () => {},
        }
      },
    }
  }
  const steps = earlier.map((name) => ({ name, ok: true }))
  await proveUpdate({
    steps,
    fixture: { password, item: 'Harbour', field: 'username', value: 'frida', ids: ['one', 'two'] },
    vault,
    addTitle: title,
    open,
    close: async () => (faults.crashes === starts ? { ok: false, error: 'The app crashed.' } : { ok: true }),
    update: async () => {
      generation = 'candidate'
      if (faults.updateTouchesVault) await save()
    },
    installedApp: async () => { if (faults.notInstalled) throw new Error('The installed program is not the one in the updated package.') },
    savedWithin: 150,
    browserHelper: async () => (faults.oldHelper ? faults.oldHelper.answer : true),
  }).catch(() => {})
  return updateRecord({ platform: 'linux', format: 'deb', previous: {}, candidate: {}, steps, startedAt: '' })
}

test('the update proof passes when the updated app keeps every item, the new one and the lock', async (t) => {
  const record = await rehearse(t)
  assert.deepEqual(record.steps.map(({ name }) => name), requiredUpdateSteps)
  assert.equal(record.result, 'passed')
  assert.equal((await rehearse(t, { slowStart: 1 })).result, 'passed')
})

test('the update proof stops at the step where an update goes wrong', async (t) => {
  const faults = {
    'previous.unlocks_and_saves_the_vault': { previousNeverSaves: true },
    'previous.stop': { crashes: 1 },
    'update.vault_untouched': { updateTouchesVault: true },
    'update.installed': { notInstalled: true },
    'candidate.unlocks_and_reads_every_item': { losesItem: true },
    'candidate.reads_a_field': { otherField: true },
    'candidate.brings_its_browser_helper': { oldHelper: { answer: false } },
    'candidate.adds_an_item_and_locks': { addsNothing: true },
    'candidate.stop': { crashes: 2 },
    'candidate.keeps_the_item_after_a_restart': { forgetsAfterRestart: true },
    'candidate.last_stop': { crashes: 3 },
  }
  assert.deepEqual([...earlier, ...Object.keys(faults)], requiredUpdateSteps)
  for (const [name, fault] of Object.entries(faults)) {
    const record = await rehearse(t, fault)
    assert.equal(record.result, 'failed', name)
    assert.deepEqual(record.steps.filter((step) => !step.ok).map((step) => step.name), [name])
  }
  const saysNothing = await rehearse(t, { oldHelper: { answer: undefined } })
  assert.match(saysNothing.steps.at(-1).error, /not pointed at the helper/)
  const unlocked = await rehearse(t, { opensUnlocked: true })
  assert.equal(unlocked.steps.at(-1).name, 'candidate.unlocks_and_reads_every_item')
  const neverLocks = await rehearse(t, { staysUnlocked: true })
  assert.equal(neverLocks.steps.at(-1).name, 'candidate.adds_an_item_and_locks')
  assert.match(neverLocks.steps.at(-1).error, /never said|not locked/)
})

test('a record that leaves out, repeats or fails a step is no proof', () => {
  const steps = requiredUpdateSteps.map((name) => ({ name, ok: true }))
  const result = (list) => updateRecord({ platform: 'linux', format: 'deb', previous: {}, candidate: {}, steps: list, startedAt: '' }).result
  assert.equal(result(steps), 'passed')
  for (const [index, step] of steps.entries()) {
    assert.equal(result(steps.toSpliced(index, 1)), 'failed', step.name)
    assert.equal(result(steps.with(index, { ...step, ok: false })), 'failed', step.name)
    assert.equal(result([...steps, step]), 'failed', step.name)
  }
  assert.equal(result([...steps, { name: 'package.remove', ok: false }]), 'failed')
})

test('items are compared by everything the terminal says about them', () => {
  const before = parseItems('two\tlogin\tLighthouse\none\tlogin\tHarbour\n')
  assert.deepEqual(before, [['one', 'login', 'Harbour'], ['two', 'login', 'Lighthouse']])
  assert.equal(judgeSameItems(before, parseItems('one\tlogin\tHarbour\r\ntwo\tlogin\tLighthouse\r\n')).ok, true)
  for (const output of ['one\tlogin\tHarbour\n', 'one\tlogin\tHarbour\ntwo\tnote\tLighthouse\n', 'one\tlogin\tHarbour\ntwo\tlogin\tLighthouse\nthree\tlogin\tMore\n', '']) {
    assert.equal(judgeSameItems(before, parseItems(output)).ok, false, output)
  }
  assert.equal(judgeSameItems([], []).ok, false)
  assert.equal(judgeEveryItem(before, ['two', 'one']).ok, true)
  for (const ids of [[], ['one'], ['one', 'three'], ['one', 'two', 'three'], ['one', 'one']]) assert.equal(judgeEveryItem(before, ids).ok, false, ids.join())
  const added = ['three', 'login', title]
  assert.equal(judgeAddedItem(before, [...before, added], title).ok, true)
  assert.equal(judgeAddedItem(before, before, title).ok, false)
  assert.equal(judgeAddedItem(before, [...before, added, added], title).ok, false)
  assert.equal(judgeAddedItem(before, [before[0], added], title).ok, false)
})

test('a terminal that ends early or says something else is reported', async () => {
  const script = (code) => [process.execPath, '-e', code, '--']
  const ask = (code) => askTerminal(script(code), ['list'], process.env)
  const answered = ask(`console.error('${lockedMessage}');console.log('one\\tlogin\\tHarbour')`)
  await answered.said(lockedMessage)
  assert.equal(answered.firstLine(), lockedMessage)
  assert.equal(await answered.answer(), 'one\tlogin\tHarbour\n')
  const refused = ask(`console.error('Denied in Sesame.');process.exit(5)`)
  await assert.rejects(refused.said(lockedMessage), /never said .*Denied in Sesame/)
  await assert.rejects(refused.answer(), /ended with 5/)
  const waiting = ask('setInterval(() => {}, 1000)')
  await assert.rejects(waiting.said(lockedMessage, 300), /Timed out/)
  waiting.stop()
  await assert.rejects(askTerminal(['/fictional/missing/program'], ['list'], process.env).answer(), /ENOENT/)
})

test('the update proof uses the newest fixture vault and what is really in it', async () => {
  const fixture = await updateFixture(root)
  assert.equal(path.basename(fixture.file), 'v0.5.3.sesame')
  assert.deepEqual(fixture.ids, ['login-alpha', 'login-empty', 'identity-alpha', 'note-alpha', 'card-alpha', 'wifi-alpha', 'ssh-alpha', 'license-alpha', 'document-alpha', 'custom-alpha'])
  assert.ok((await readFile(fixture.file)).length > 0)
})

test('the Linux update proof needs two packages of one kind and their names', () => {
  const given = ['--previous', 'a/Sesame_1.2.2_amd64.deb', '--previous-sums', 'sums', '--package', 'b/Sesame_1.2.3_amd64.deb', '--out', 'out']
  assert.equal(parseArguments(given).format, 'deb')
  assert.throws(() => parseArguments(given.slice(2)), /Usage/)
  assert.throws(() => parseArguments([...given, '--force']), /Usage/)
  assert.throws(() => parseArguments(given.with(5, 'b/Sesame-1.2.3-1.x86_64.rpm')), /same format/)
  assert.throws(() => parseArguments([...given.with(1, 'a/Sesame_1.2.2_amd64.AppImage').with(5, 'b/Sesame_1.2.3_amd64.AppImage'), '--extracted']), /Only a deb/)
  assert.equal(versionOf('b/Sesame-1.2.3-1.x86_64.rpm'), '1.2.3')
  assert.equal(versionOf('b/Sesame_1.2.3_amd64.AppImage'), '1.2.3')
  assert.throws(() => versionOf('b/sesame.deb'), /does not name its version/)
  const windows = given.with(1, 'a/Sesame_1.2.2_x64-setup.exe').with(5, 'b/Sesame_1.2.3_x64-setup.exe')
  assert.equal(parseArguments(windows).platform, 'windows')
  assert.equal(versionOf('b/Sesame_1.2.3_x64-setup.exe'), '1.2.3')
  assert.throws(() => parseArguments([...windows, '--extracted']), /Only a deb/)
})

test('the Linux update proof unpacks an AppImage that was just downloaded', { skip: process.platform === 'win32' }, async (t) => {
  const folder = await mkdtemp(path.join(tmpdir(), 'sesame-update-download-'))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const download = path.join(folder, 'Sesame_1.2.3_amd64.AppImage')
  await writeFile(download, '#!/bin/sh\nmkdir -p squashfs-root/usr/bin && echo "$1" > squashfs-root/usr/bin/sesame\n', { mode: 0o644 })
  const system = linuxSystem({ format: 'appimage', extracted: false, workRoot: folder, runtimeRoot: folder })
  const { program } = await system.unpack(download, path.join(folder, 'previous'))
  assert.equal(await readFile(program, 'utf8'), '--appimage-extract\n')
})

async function helperTrial(t, format) {
  const folder = await mkdtemp(path.join(tmpdir(), 'sesame-update-helper-'))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const system = linuxSystem({ format, extracted: false, workRoot: folder, runtimeRoot: folder })
  const contents = { program: path.join(folder, 'sesame'), helper: path.join(folder, 'sesame-browser-host') }
  const installed = { program: path.join(folder, 'Sesame.AppImage') }
  const registered = path.join(folder, 'registered', 'sesame-browser-host')
  const manifest = chromeHostManifestPath({ XDG_CONFIG_HOME: path.join(folder, 'browser-config') })
  await mkdir(path.dirname(manifest), { recursive: true })
  await mkdir(path.dirname(registered))
  await writeFile(contents.program, 'fictional new app')
  await writeFile(contents.helper, 'fictional new helper')
  const check = () => system.bringsItsHelper(installed, contents)
  assert.equal(await check(), false)
  await writeFile(manifest, JSON.stringify({ path: registered }))
  return async (helper, appImage = installed.program) => {
    await writeFile(registered, helper)
    await writeFile(path.join(path.dirname(registered), 'app.json'), JSON.stringify({ appImage }))
    return check()
  }
}

for (const format of ['deb', 'rpm']) {
  test(`browsers have to reach the helper of the updated ${format}`, async (t) => {
    const registered = await helperTrial(t, format)
    assert.equal(await registered('fictional new helper'), true)
    assert.equal(await registered('fictional old helper'), false)
  })
}

test('browsers have to reach the helper of the updated Windows app', async (t) => {
  const folder = await mkdtemp(path.join(tmpdir(), 'sesame-update-windows-'))
  const before = { ProgramFiles: process.env.ProgramFiles, LOCALAPPDATA: process.env.LOCALAPPDATA }
  t.after(async () => {
    for (const [name, value] of Object.entries(before)) {
      if (value === undefined) delete process.env[name]
      else process.env[name] = value
    }
    await rm(folder, { recursive: true, force: true })
  })
  for (const name of Object.keys(before)) process.env[name] = path.join(folder, name)
  const manifest = path.join(folder, 'manifest.json')
  const registered = path.join(folder, 'registered.exe')
  const contents = { helper: path.join(folder, 'packaged.exe') }
  await writeFile(contents.helper, 'fictional new helper')
  await writeFile(manifest, JSON.stringify({ path: registered }))
  const asked = []
  const check = (found) => windowsSystem({ throwaway: true }, async (key) => {
    asked.push(key)
    return found
  }).bringsItsHelper({}, contents)
  await writeFile(registered, 'fictional new helper')
  assert.equal(await check(manifest), true)
  assert.equal(await check(undefined), false)
  await writeFile(registered, 'fictional old helper')
  assert.equal(await check(manifest), false)
  assert.deepEqual([...new Set(asked)], ['HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\app.usesesame.browser'])
})

test('browsers reach the updated AppImage only through a helper stamped for it', async (t) => {
  const identity = await readFile(path.join(root, 'src-tauri', 'sesame-platform', 'src', 'browser_host', 'identity.rs'), 'utf8')
  assert.ok(identity.includes(`const DESKTOP_MARKER: &[u8; 16] = b"${helperStampMarker}";`))

  const registered = await helperTrial(t, 'appimage')
  const stamped = (helper, app) => stampedHelper(Buffer.from(helper), Buffer.from(app))
  const right = stamped('fictional new helper', 'fictional new app')
  assert.equal(await registered(right), true)
  assert.equal(await registered(right, '/elsewhere/Sesame.AppImage'), false)
  for (const wrong of [stamped('fictional old helper', 'fictional new app'), stamped('fictional new helper', 'fictional old app'), 'fictional new helper']) {
    assert.equal(await registered(wrong), false)
  }
})

test('the Windows proof never touches a machine that someone uses', async (t) => {
  const folder = await mkdtemp(path.join(tmpdir(), 'sesame-used-machine-'))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const missing = path.join(folder, 'missing')
  assert.doesNotThrow(() => assertCleanWindowsMachine({ throwaway: true }, [missing]))
  assert.throws(() => assertCleanWindowsMachine({ throwaway: false }, [missing]), /whole machine/)
  assert.throws(() => assertCleanWindowsMachine({ throwaway: true }, [missing, folder]), /not clean/)
})

test('an update leaves nothing of the older app in the Windows folder', () => {
  const brought = ['sesame.exe', 'cli\\sesame.exe', 'licenses\\LICENSE']
  assert.deepEqual(leftoverFiles(['Sesame.exe', 'uninstall.exe', 'cli/sesame.exe', 'licenses/LICENSE'], brought), [])
  assert.deepEqual(leftoverFiles([...brought, 'uninstall.exe', 'verify-updater-artifact.exe'], brought), ['verify-updater-artifact.exe'])
})

test('the Windows proof starts the installer the way the published updater does', async () => {
  const updater = await readFile(path.join(root, 'src-tauri', 'sesame-platform', 'src', 'held_installer.rs'), 'utf8')
  assert.ok(updater.includes(`assert_eq!(installer_parameters(&[]), "${updaterArguments.join(' ')}");`))
})

test('the Windows keyboard helper is asked one thing at a time and its refusals stop the proof', async () => {
  const helper = (code) => windowsScreen('sesame.exe', [process.execPath, '-e', code])
  const screen = helper(`
    const seen = []
    require('readline').createInterface({ input: process.stdin }).on('line', (line) => {
      const { action, value } = JSON.parse(line)
      seen.push(action + ':' + value)
      console.log(JSON.stringify(value === 'seen' ? { ok: false, error: seen.join(' ') } : { ok: true, value: action === 'focus' ? 42 : null }))
    })`)
  assert.equal(await screen.opened(), 42)
  await screen.unlock('fictional')
  await assert.rejects(screen.unlock('seen'), /^Error: focus: focus: press:ctrl\+a type:fictional press:Return focus: press:ctrl\+a type:seen$/)
  screen.close()
  await assert.rejects(helper('process.exit(3)').opened(), /keyboard helper stopped: it ended with 3/)
  const script = await readFile(path.join(root, 'tools', 'windows-screen.ps1'), 'utf8')
  assert.match(script, /\$process\.Path -eq \$Program/)
  assert.match(script, /function Send-Chord \{\r?\n {2}param\(\[int\[\]\]\$Chord\)\r?\n {2}if \(\[Sesame\.Screen\]::GetForegroundWindow\(\) -ne \$script:window\) \{ throw /)
})

test('the Linux screen keeps looking when another window closes during the search, and reports any other problem', { skip: process.platform === 'win32' }, async (t) => {
  const folder = await mkdtemp(path.join(tmpdir(), 'sesame-window-search-'))
  t.after(() => rm(folder, { recursive: true, force: true }))
  const screen = async (script) => {
    await writeFile(path.join(folder, 'xdotool'), `#!/bin/sh\n${script}\n`, { mode: 0o755 })
    return x11Screen({ PATH: `${folder}${path.delimiter}${process.env.PATH}` })
  }
  const closing = await screen(`test -e '${folder}/closed' && exit 0; touch '${folder}/closed'; echo 'X Error of failed request:  BadWindow' >&2; exit 1`)
  assert.equal(await closing.opened(), true)
  const broken = await screen("echo 'Error: Can not open display' >&2; exit 1")
  await assert.rejects(broken.opened(), /Can not open display/)
})
