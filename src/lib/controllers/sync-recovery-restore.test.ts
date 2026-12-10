/* @vitest-environment jsdom */
import { get } from 'svelte/store'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPresenceController } from './presence-controller'
import { createSyncController } from './sync-controller'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)
const vaultApi = vi.hoisted(() => ({ grantPresence: vi.fn() }))
vi.mock('../vault', () => ({ PRESENCE_REQUIRED: 'presenceRequired', ...vaultApi }))

const COPY = '1700000000-this-device-1-fictional.sesame'

function restoreCalls() {
  return core.invoke.mock.calls.filter(([command]) => command === 'sync_restore_conflict_backup')
}

function harness(refusals: number) {
  let refused = 0
  core.invoke.mockImplementation(async (command: string) => {
    if (command !== 'sync_restore_conflict_backup') return {}
    if (refused < refusals) {
      refused += 1
      throw 'presenceRequired'
    }
    return {}
  })
  const presence = createPresenceController()
  const sync = createSyncController()
  sync.attachPresence(presence)
  return { presence, sync }
}

beforeEach(() => {
  core.invoke.mockReset()
  vaultApi.grantPresence.mockReset()
  localStorage.clear()
})

describe('asking for the master password before restoring a recovery copy', () => {
  it('opens the prompt when the vault refuses and restores the same copy once after a correct password', async () => {
    const { presence, sync } = harness(1)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await sync.restoreBackup(COPY)
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'restore-recovery-copy' })
    expect(get(sync)).toMatchObject({ working: false, loadError: '' })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(restoreCalls()).toEqual([['sync_restore_conflict_backup', { name: COPY }], ['sync_restore_conflict_backup', { name: COPY }]])
    expect(get(sync).lastTransfer).toBe('Recovery copy restored. Set Sesame Sync up again to keep syncing.')
  })

  it('restores nothing when the person cancels the prompt', async () => {
    const { presence, sync } = harness(1)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await sync.restoreBackup(COPY)
    presence.cancel()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(restoreCalls()).toHaveLength(1)
  })

  it('shows an error instead of a second prompt when the retry is refused too', async () => {
    const { presence, sync } = harness(2)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await sync.restoreBackup(COPY)
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(restoreCalls()).toHaveLength(2)
    expect(presence.state.value().open).toBe(false)
    expect(get(sync).loadError).toBe('The vault changed before Sesame could restore that copy. Try again.')
  })

  it('sends one restore when the button is pressed twice', async () => {
    const { sync } = harness(0)
    await Promise.all([sync.restoreBackup(COPY), sync.restoreBackup(COPY)])
    expect(restoreCalls()).toHaveLength(1)
  })
})
