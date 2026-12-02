/* @vitest-environment jsdom */
import { get } from 'svelte/store'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createSyncController, describeSyncForChrome } from './sync-controller'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)

const status = (overrides: Record<string, unknown> = {}) => ({
  enrolled: true,
  state: 'approved',
  vaultEpoch: 1,
  revision: 0,
  devices: [{ deviceId: 'd1', label: 'Fictional desktop', state: 'approved', isThisDevice: true, addedIndex: 1, newerKey: true }],
  needsNewKey: false,
  alarm: null,
  confirmedAt: null,
  floorConfirmedAt: null,
  ...overrides,
})

const idle = { phase: 'idle', halt: '', conflictRevision: 0, pending: false, lastSuccessRevision: 0, consecutiveFailures: 0, downloadsApplied: 0 }
const retrying = { ...idle, phase: 'retrying', consecutiveFailures: 1, trouble: 'unreachable', reason: 'Sesame could not reach the Sync server. Check this computer\'s connection, and if you run the server, check that it is running.' }
const UNREACHABLE = 'Sesame could not reach the Sync server. Check this computer\'s connection, and if you run the server, check that it is running.'
const TURNED_OFF = 'Sesame Sync is turned off on this server, so this device cannot sync. Your vault on this device still works. If you run the server, turn Sync on in the server console. Otherwise ask whoever runs it to turn Sync on.'

function answer(responses: Record<string, unknown>) {
  core.invoke.mockImplementation(async (command: string) => {
    if (!(command in responses)) return {}
    const value = responses[command]
    if (value instanceof Error) throw value.message
    return typeof value === 'function' ? (value as () => unknown)() : value
  })
}

function commands() {
  return core.invoke.mock.calls.map((call) => call[0])
}

describe('turning Sync on', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  it('uploads the vault even when the handler is called detached from its controller', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: { revision: 1, vaultEpoch: 1, entryCount: 2 } })
    const sync = createSyncController()
    const detached = sync.enable
    await detached('Fictional desktop')
    expect(commands()).toContain('sync_upload_vault')
    expect(commands().indexOf('sync_upload_vault')).toBeGreaterThan(commands().indexOf('sync_create_vault'))
    expect(get(sync).error).toBe('')
    expect(get(sync).lastTransfer).toBe('Uploaded at revision 1, 2 logins.')
  })

  it('every handler the controller hands out works without its object', () => {
    const sync = createSyncController() as unknown as Record<string, unknown>
    for (const [name, value] of Object.entries(sync)) {
      if (typeof value !== 'function') continue
      const code = String(value).replace(/`(?:[^`\\]|\\.)*`|'(?:[^'\\]|\\.)*'|"(?:[^"\\]|\\.)*"/g, '""')
      expect(code, name).not.toMatch(/\bthis\b/)
    }
  })

  it('keeps Sync on and names the failure in the panel when the first upload cannot reach the server, and Sync now retries', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error(UNREACHABLE), sync_now: idle })
    const sync = createSyncController()
    const enable = sync.enable
    await enable('Fictional desktop')
    const state = get(sync)
    expect(state.enrolled).toBe(true)
    expect(state.state).toBe('approved')
    expect(state.working).toBe(false)
    expect(state.enableOpen).toBe(false)
    expect(state.error).toBe('')
    expect(state.loadError).toBe(`${UNREACHABLE} Sync is on, but this vault is not on the server yet. Choose Sync now to upload it.`)
    expect(state.lastTransfer).toBe('')
    expect(state.activity).toBe('pending')
    expect(describeSyncForChrome(state)?.label).toBe('Synced vault · Changes not synced yet')
    const syncNow = sync.syncNow
    await syncNow()
    expect(core.invoke).toHaveBeenCalledWith('sync_now', { manual: true })
  })
})

describe('after a failed first upload', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  it('drops the not on the server yet line once a background run brings the vault up to date', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error(UNREACHABLE) })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    expect(get(sync).loadError).toContain('not on the server yet')
    answer({ sync_now: { ...idle, lastSuccessRevision: 1 } })
    await sync.autoSync()
    expect(get(sync).loadError).toBe('')
    expect(get(sync).activity).toBe('synced')
  })

  it('keeps the line while a background run still fails', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error(UNREACHABLE) })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    answer({ sync_now: retrying })
    await sync.autoSync()
    expect(get(sync).loadError).toContain('not on the server yet')
  })

  it('drops the line when Sync now succeeds even if the refresh after it fails', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error(UNREACHABLE) })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    answer({ sync_now: { ...idle, lastSuccessRevision: 1 }, sync_status: new Error(UNREACHABLE) })
    await sync.syncNow()
    expect(get(sync).loadError).not.toContain('not on the server yet')
  })
})

describe('a first upload refused for its size', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  it('names the size and does not send the person to Sync now, which would fail the same way', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error('sync_too_large:12582912:10485760:This vault is too large to sync.') })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    const state = get(sync)
    expect(state.loadError).toContain('This vault is 12 MB, and Sesame Sync accepts a vault up to 10 MB.')
    expect(state.loadError).not.toContain('Choose Sync now')
    expect(state.firstUploadPending).toBe(false)
  })
})

describe('a first upload whose answer never came', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  it('says the server may have taken it and never that the vault is not on the server', async () => {
    const reason = 'The Sync server did not answer, so it may have taken this change. Sesame checks on the next sync.'
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error(`sync_no_answer:${reason}`) })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    const state = get(sync)
    expect(state.loadError).toBe(reason)
    expect(state.loadError).not.toContain('not on the server yet')
    expect(state.firstUploadPending).toBe(false)
  })
})

describe('the pending first upload when Sync leaves this vault', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  async function failedFirstUpload() {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: idle, sync_upload_vault: new Error(UNREACHABLE) })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    expect(get(sync).firstUploadPending).toBe(true)
    return sync
  }

  it('is forgotten when Sync is turned off on this device', async () => {
    const sync = await failedFirstUpload()
    answer({ sync_disable: null, sync_status: status({ enrolled: false, state: 'not_enrolled', devices: [] }), sync_coordinator_status: idle })
    await sync.leave('fictional master password', false)
    expect(get(sync).firstUploadPending).toBe(false)
  })

  it('is forgotten when this device joins another vault', async () => {
    const sync = await failedFirstUpload()
    answer({ sync_join_with_code: { recoveryKit: 'K7Q2M-X9P4T-H3R5W-J8L2N-F6V8C' }, sync_status: status({ revision: 5 }), sync_coordinator_status: { ...idle, lastSuccessRevision: 5 } })
    await sync.join('ABCDEFGHJK', 'Fictional desktop', 'fictional master password')
    expect(get(sync).firstUploadPending).toBe(false)
  })

  it('is forgotten when Sync is reset for the account', async () => {
    const sync = await failedFirstUpload()
    answer({ sync_reset_vault: null, sync_status: status({ enrolled: false, state: 'not_enrolled', devices: [] }), sync_coordinator_status: idle })
    await sync.resetVault('fictional master password')
    expect(get(sync).firstUploadPending).toBe(false)
  })

  it('is forgotten when a refresh finds this device is no longer set up', async () => {
    const sync = await failedFirstUpload()
    answer({ sync_status: status({ enrolled: true, state: 'removed', devices: [] }), sync_coordinator_status: idle })
    await sync.refresh()
    expect(get(sync).firstUploadPending).toBe(false)
  })
})

describe('the transfer line', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  it('goes away when a later run moves the vault on, in the background or by Sync now', async () => {
    answer({ sync_create_vault: status(), sync_status: status(), sync_coordinator_status: { ...idle, lastSuccessRevision: 1 }, sync_upload_vault: { revision: 1, vaultEpoch: 1, entryCount: 0 } })
    const sync = createSyncController()
    await sync.enable('Fictional desktop')
    expect(get(sync).lastTransfer).toBe('Uploaded at revision 1, 0 logins.')
    answer({ sync_now: { ...idle, lastSuccessRevision: 1 } })
    await sync.autoSync()
    expect(get(sync).lastTransfer).toBe('Uploaded at revision 1, 0 logins.')
    answer({ sync_now: { ...idle, lastSuccessRevision: 3 } })
    await sync.autoSync()
    expect(get(sync).lastTransfer).toBe('')
    answer({ sync_now: { ...idle, lastSuccessRevision: 3, downloadsApplied: 0 }, sync_download_vault: { revision: 4, vaultEpoch: 1, entryCount: 1 }, sync_status: status(), sync_coordinator_status: { ...idle, lastSuccessRevision: 4 } })
    await sync.pull()
    expect(get(sync).lastTransfer).toBe('Updated from Sync at revision 4, 1 login.')
    answer({ sync_now: { ...idle, lastSuccessRevision: 4, downloadsApplied: 1 }, sync_status: status(), sync_coordinator_status: { ...idle, lastSuccessRevision: 4, downloadsApplied: 1 } })
    await sync.syncNow()
    expect(get(sync).lastTransfer).toBe('')
  })
})

describe('a newer state replaces older trouble', () => {
  beforeEach(() => {
    core.invoke.mockReset()
    localStorage.clear()
  })

  it('marks a failed refresh so the panel stops showing the older retry line', async () => {
    answer({ sync_status: status(), sync_coordinator_status: retrying })
    const sync = createSyncController()
    await sync.refresh()
    expect(get(sync).refreshFailed).toBe(false)
    answer({ sync_status: new Error(TURNED_OFF), sync_coordinator_status: retrying })
    await sync.refresh()
    expect(get(sync).refreshFailed).toBe(true)
    expect(get(sync).loadError).toBe(TURNED_OFF)
  })

  it('clears a failed refresh once a newer sync run answers', async () => {
    answer({ sync_status: new Error(TURNED_OFF), sync_coordinator_status: retrying, sync_local_status: { state: 'approved', revision: 1 } })
    const sync = createSyncController()
    await sync.loadLocal()
    await sync.refresh()
    expect(get(sync).refreshFailed).toBe(true)
    answer({ sync_status: new Error(TURNED_OFF), sync_now: { ...idle, phase: 'halted', halt: 'sync_off', reason: TURNED_OFF } })
    await sync.autoSync()
    expect(get(sync).refreshFailed).toBe(false)
    expect(get(sync).loadError).toBe('')
    expect(get(sync).coordinator.halt).toBe('sync_off')
  })

  it('sets what the window shows from the answer to Sync now', async () => {
    answer({ sync_now: retrying, sync_status: status(), sync_coordinator_status: retrying })
    const sync = createSyncController()
    await sync.syncNow()
    expect(get(sync).activity).toBe('offline')
  })
})

describe('the title bar during a failing sync', () => {
  const base = { enrolled: true, state: 'approved', alarm: '', needsNewKey: false }

  it('never says up to date while the last attempt is failing or stopped', () => {
    for (const activity of ['synced', 'pending', 'idle'] as const) {
      expect(describeSyncForChrome({ ...base, activity, coordinator: { phase: 'retrying', halt: '', trouble: 'unreachable' } })?.label).toBe('Synced vault · Offline, will retry')
      expect(describeSyncForChrome({ ...base, activity, coordinator: { phase: 'gave_up', halt: '', trouble: 'server_error' } })?.label).toBe('Synced vault · Could not sync, will retry')
      expect(describeSyncForChrome({ ...base, activity, coordinator: { phase: 'halted', halt: 'sync_off', trouble: '' } })?.label).toBe('Synced vault · Sync is switched off')
    }
    expect(describeSyncForChrome({ ...base, activity: 'synced', refreshFailed: true, coordinator: { phase: 'idle', halt: '', trouble: '' } })?.label).toBe('Synced vault · Could not sync, will retry')
    expect(describeSyncForChrome({ ...base, activity: 'offline', refreshFailed: true, coordinator: { phase: 'retrying', halt: '', trouble: 'unreachable' } })?.label).toBe('Synced vault · Could not sync, will retry')
    expect(describeSyncForChrome({ ...base, activity: 'offline', refreshFailed: true, coordinator: { phase: 'halted', halt: 'sync_off', trouble: '' } })?.label).toBe('Synced vault · Sync is switched off')
    expect(describeSyncForChrome({ ...base, activity: 'synced', coordinator: { phase: 'idle', halt: '', trouble: '' } })?.label).toBe('Synced vault · Up to date')
    expect(describeSyncForChrome({ ...base, activity: 'syncing', coordinator: { phase: 'retrying', halt: '', trouble: 'unreachable' } })?.label).toBe('Synced vault · Syncing…')
  })
})
