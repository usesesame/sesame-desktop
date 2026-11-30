/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { platformCapabilities } from '../platform'
import type { PlatformCapabilities, ServiceConnectionStatus } from '../types'
import SyncSettings from './SyncSettings.svelte'
import wire from '../../../src-tauri/sesame-sync/src/wire.rs?raw'
import offerSource from '../sync-offer.ts?raw'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)

const linux: PlatformCapabilities = {
  os: 'linux',
  pinUnlock: false,
  biometricUnlock: false,
  autoType: false,
  browserIntegration: false,
  sessionAutoLock: false,
  systemIdle: false,
  screenLockMonitoring: false,
  quickAccessShortcut: false,
  accountLinking: true,
  desktopUpdates: false,
  windowControls: false,
}

const NOT_LINKED: ServiceConnectionStatus = { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }
const ACCOUNT: ServiceConnectionStatus = { state: 'connected', connected: true, online: true, deviceName: 'Fictional desktop', syncAvailable: true, browserHelperAvailable: false }
const OWN_SERVER: ServiceConnectionStatus = { ...ACCOUNT, serverAddress: 'https://sesame.example.test', serverName: 'Fictional home server', serverFingerprint: 'a'.repeat(64) }

const idle = { phase: 'idle', halt: '', conflictRevision: 0, pending: false, lastSuccessRevision: 0, consecutiveFailures: 0, downloadsApplied: 0 }

function syncStatus(state: string) {
  const enrolled = state === 'approved' || state === 'joining'
  return {
    enrolled,
    state,
    vaultEpoch: 1,
    revision: 0,
    needsNewKey: false,
    alarm: null,
    confirmedAt: null,
    devices: state === 'approved' ? [{ deviceId: 'd1', label: 'Fictional laptop', state: 'approved', isThisDevice: true, addedIndex: 1, newerKey: true }] : [],
  }
}

function answer(state: string, offer: boolean | null | 'never' = true) {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return syncStatus(state)
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_server_offers_sync') {
      if (offer === 'never') return new Promise(() => undefined)
      return offer
    }
    throw new Error(`unexpected ${command}`)
  })
}

function show(serviceConnection: ServiceConnectionStatus) {
  render(SyncSettings, {
    props: {
      serviceConnection,
      onLinkService: vi.fn(),
      onInspectServer: vi.fn(async () => null),
      onConnectServer: vi.fn(async () => false),
      onDisconnectService: vi.fn(),
      onRefreshService: vi.fn(),
    },
  } as never)
}

function steps() {
  return screen.getAllByRole('listitem').filter((item) => item.classList.contains('sync-step'))
}

function text(element: Element | null | undefined): string {
  return (element?.textContent ?? '').replace(/\s+/g, ' ')
}

function offerChecks() {
  return core.invoke.mock.calls.filter(([command]) => command === 'sync_server_offers_sync').length
}

beforeEach(() => {
  core.invoke.mockReset()
  platformCapabilities.set(linux)
  const root = document.createElement('div')
  root.id = 'app'
  document.body.appendChild(root)
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

test('a desktop that is not linked sees the link step first and nothing to start yet', async () => {
  answer('not_enrolled')
  show(NOT_LINKED)
  await waitFor(() => expect(core.invoke).toHaveBeenCalledWith('sync_status'))

  const headings = screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent)
  expect(headings.indexOf('Set up Sync')).toBe(0)
  expect(headings.indexOf('Set up Sync')).toBeLessThan(headings.indexOf('Sesame Sync'))

  const [link, vault] = steps()
  expect(link.getAttribute('aria-current')).toBe('step')
  expect(within(link).getByText('Link this desktop')).toBeTruthy()
  expect(text(link)).toContain('Link it to your Sesame account, or pair it with your own server.')
  expect(text(link)).toContain('one-time code from usesesame.app/account')
  expect(within(link).getByLabelText('One-time desktop code')).toBeTruthy()
  expect(within(link).getByText('Sesame account', { selector: 'strong' })).toBeTruthy()
  expect(within(link).queryByText('Not linked')).toBeNull()
  expect(within(link).getByLabelText('Pairing link or server address')).toBeTruthy()
  expect(text(link)).not.toContain('Done')

  expect(vault.getAttribute('aria-current')).toBeNull()
  expect(text(vault)).toContain('You can do this once this desktop is linked.')
  expect(screen.queryByRole('button', { name: 'Start a new synced vault' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Join with a code' })).toBeNull()
  expect(screen.getAllByRole('heading', { name: 'Your own server' })).toHaveLength(1)
  expect(screen.queryByRole('heading', { name: 'Sesame account', level: 3 })).toBeNull()
  expect(offerChecks()).toBe(0)
  expect(screen.queryByText('Not set up on this device')).toBeNull()
  expect(screen.getByText('Not independently reviewed')).toBeTruthy()
})

test('a linked desktop whose server has Sync off is not offered setup', async () => {
  answer('not_enrolled', false)
  show(ACCOUNT)
  await waitFor(() => expect(text(steps()[1])).toContain('Sesame Sync is not open for this account yet'))

  const [link, vault] = steps()
  expect(text(link)).toContain('Done. This desktop is linked to your Sesame account.')
  expect(vault.getAttribute('aria-current')).toBe('step')
  expect(text(vault)).toContain('Your vault on this device still works, and you can choose Check again at any time. Check again')
  expect(screen.queryByRole('button', { name: 'Start a new synced vault' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Join with a code' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Set up' })).toBeNull()
})

test('a paired server with Sync off gets the sentence for a server someone runs', async () => {
  answer('not_enrolled', false)
  show(OWN_SERVER)
  await waitFor(() => expect(text(steps()[1])).toContain('Sesame Sync is turned off on this server'))
  expect(text(steps()[0])).toContain('Done. This desktop is paired with Fictional home server.')
  expect(text(steps()[1])).toContain('Otherwise ask whoever runs it to turn Sync on. After Sync is on, choose Check again. Check again')
  expect(screen.queryByRole('button', { name: 'Start a new synced vault' })).toBeNull()
})

test('Check again reads the server settings once more and offers setup when Sync is now on', async () => {
  let offered = false
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return syncStatus('not_enrolled')
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_server_offers_sync') return offered
    throw new Error(`unexpected ${command}`)
  })
  show(ACCOUNT)
  const again = await screen.findByRole('button', { name: 'Check again' })
  expect(again.className).toContain('text-button')
  expect(offerChecks()).toBe(1)
  offered = true
  await fireEvent.click(again)
  expect(await screen.findByRole('button', { name: 'Start a new synced vault' })).toBeTruthy()
  expect(offerChecks()).toBe(2)
  expect(screen.queryByRole('button', { name: 'Check again' })).toBeNull()
})

test('an account whose server has no synced vault is offered only a new one', async () => {
  answer('no_vault', true)
  show(ACCOUNT)
  const start = await screen.findByRole('button', { name: 'Start a new synced vault' })
  expect(start.className).toContain('primary-button')
  expect(screen.queryByRole('button', { name: 'Join with a code' })).toBeNull()
  const vault = text(steps()[1])
  expect(vault).toContain('The server has no synced vault for this account, either because none was set up yet or because it was reset.')
  expect(vault).toContain('Start one here, and the vault on this device becomes the synced vault.')
  expect(vault).not.toContain('This is the first device you are syncing.')
  expect(vault).not.toContain('Another device already syncs this vault.')
})

test('the Sync off sentences are the ones the Sync client already uses', () => {
  const constant = (name: string) => wire.match(new RegExp(`pub const ${name}: &str = "([^"]+)";`))?.[1] ?? ''
  const notOpen = constant('SYNC_NOT_OPEN')
  const turnedOff = constant('SYNC_TURNED_OFF')
  expect(notOpen).not.toBe('')
  expect(offerSource).toContain(turnedOff)
  expect(offerSource).toContain(notOpen.slice(0, notOpen.indexOf(', and Sesame checks again')))
  expect(offerSource).not.toContain('Sync now')
})

test('while Sesame reads the server settings it offers nothing it may take back', async () => {
  answer('not_enrolled', 'never')
  show(ACCOUNT)
  await waitFor(() => expect(text(steps()[1])).toContain('Sesame is checking whether Sync is on for this server.'))
  expect(screen.queryByRole('button', { name: 'Start a new synced vault' })).toBeNull()
})

test('a linked first device gets both choices with equal weight and one sentence each', async () => {
  answer('not_enrolled', true)
  show(ACCOUNT)
  const start = await screen.findByRole('button', { name: 'Start a new synced vault' })
  const join = screen.getByRole('button', { name: 'Join with a code' })
  expect(screen.getAllByRole('button', { name: 'Start a new synced vault' })).toHaveLength(1)
  expect(screen.getAllByRole('button', { name: 'Join with a code' })).toHaveLength(1)
  expect(start.className).toBe(join.className)
  expect(text(start.closest('.sync-step-choice'))).toContain('This is the first device you are syncing.')
  expect(text(join.closest('.sync-step-choice'))).toContain('Another device already syncs this vault.')

  const vault = steps()[1]
  expect(vault.getAttribute('aria-current')).toBe('step')
  expect(text(vault)).toContain('On that device, open Settings, choose Sync and then Add a device.')
  expect(text(vault)).toContain('Joining replaces the vault on this device with the synced vault.')
  expect(text(vault)).toContain('Sesame first saves a copy of this vault under Recovery copies. That copy opens with your master password and the recovery kit you have now, but Sesame cannot restore it over the synced vault.')
  expect(text(vault)).toContain('You keep your master password and get a new recovery kit.')
  expect(screen.queryByRole('button', { name: 'Set up' })).toBeNull()

  await fireEvent.click(start)
  expect(await screen.findByRole('heading', { name: 'Turn on Sync' })).toBeTruthy()
})

test('a server whose settings could not be verified still lets the person try', async () => {
  answer('not_enrolled', null)
  show(OWN_SERVER)
  expect(await screen.findByRole('button', { name: 'Join with a code' })).toBeTruthy()
  expect(offerChecks()).toBe(1)
})

test('the Sync panel still reports a problem while setup is not started', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') throw 'Sesame could not read its local Sync files.'
    if (command === 'sync_server_offers_sync') return true
    return idle
  })
  show(ACCOUNT)
  expect(await screen.findByText('Sesame could not read its local Sync files.')).toBeTruthy()
  expect(screen.getByText('Not set up on this device')).toBeTruthy()
})

test('a paused join holds the one action that finishes it', async () => {
  answer('joining', true)
  show(ACCOUNT)
  const finish = await screen.findByRole('button', { name: 'Finish joining' })
  expect(screen.getAllByRole('button', { name: 'Finish joining' })).toHaveLength(1)
  expect(finish.className).toContain('primary-button')
  expect(text(steps()[1])).toContain('Joining is paused on this device. Finish it with your master password.')
  expect(screen.queryByText('Joining is paused')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Start a new synced vault' })).toBeNull()
  await fireEvent.click(finish)
  expect(await screen.findByRole('heading', { name: 'Finish joining' })).toBeTruthy()
})

test('a device that already syncs shows no setup steps', async () => {
  answer('approved', true)
  show(ACCOUNT)
  expect(await screen.findByRole('button', { name: 'Sync now' })).toBeTruthy()
  expect(screen.queryByRole('heading', { name: 'Set up Sync' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Join with a code' })).toBeNull()
  expect(screen.queryByRole('heading', { name: 'Sesame account' })).toBeNull()
  expect(screen.queryByRole('heading', { name: 'Your own server' })).toBeNull()
})

test('the copy from before joining is listed with what opens it and no restore button', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return syncStatus('approved')
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_list_conflict_backups') {
      return [
        { name: 'a-before-join-0-x.sesame', side: 'before-join', revision: 0, entryCount: 0, createdAt: '20260101T000000Z' },
        { name: 'b-this-device-4-y.sesame', side: 'this-device', revision: 4, entryCount: 3, createdAt: '20260102T000000Z' },
      ]
    }
    throw new Error(`unexpected ${command}`)
  })
  show(ACCOUNT)
  await fireEvent.click(await screen.findByRole('button', { name: 'Show' }))
  const before = (await screen.findByText('Vault from before joining')).closest('li') as HTMLElement
  expect(text(before)).toContain('It opens with the master password and recovery kit this device had before joining. Sesame cannot restore it over the synced vault. It keeps the newest three copies from before joining and removes older ones.')
  expect(within(before).queryByRole('button', { name: 'Restore' })).toBeNull()
  expect(text(before)).not.toContain('logins')
  const other = screen.getByText(/This device, version/).closest('li') as HTMLElement
  expect(within(other).getByRole('button', { name: 'Restore' })).toBeTruthy()
})
