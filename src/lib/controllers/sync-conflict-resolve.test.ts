/* @vitest-environment jsdom */
import { get } from 'svelte/store'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPresenceController } from './presence-controller'
import { createSyncController } from './sync-controller'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)
const vaultApi = vi.hoisted(() => ({ grantPresence: vi.fn() }))
vi.mock('../vault', () => ({ PRESENCE_REQUIRED: 'presenceRequired', ...vaultApi }))

const side = { deviceLabel: 'Fictional laptop', revision: 7, changedAt: '', entryCount: 3 }

function resolveCalls() {
  return core.invoke.mock.calls.filter(([command]) => command === 'sync_resolve_conflict')
}

async function inConflict(refusals: number) {
  let refused = 0
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_upload_vault') throw 'sync_conflict:7'
    if (command === 'sync_conflict_details') return { thisDevice: side, otherDevice: side }
    if (command === 'sync_resolve_conflict') {
      if (refused < refusals) {
        refused += 1
        throw 'presenceRequired'
      }
      return { recoveryCopies: ['a.sesame', 'b.sesame'], removedOldCopies: 0 }
    }
    return {}
  })
  const presence = createPresenceController()
  const sync = createSyncController()
  sync.attachPresence(presence)
  await sync.push()
  await vi.waitFor(() => expect(get(sync).conflictDetailsLoaded).toBe(true))
  return { presence, sync }
}

async function enterPassword(presence: ReturnType<typeof createPresenceController>) {
  presence.state.patch({ secret: 'fictional master password' })
  await presence.confirm()
}

beforeEach(() => {
  core.invoke.mockReset()
  vaultApi.grantPresence.mockReset()
  localStorage.clear()
})

describe('asking for the master password before resolving a Sync conflict', () => {
  it('opens the prompt over the conflict and keeps the same choice once after a correct password', async () => {
    const { presence, sync } = await inConflict(1)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await sync.resolveConflict('other')
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'resolve-conflict' })
    expect(get(sync)).toMatchObject({ working: false, error: '', conflictOpen: true })

    await enterPassword(presence)

    expect(resolveCalls()).toEqual([['sync_resolve_conflict', { keep: 'other' }], ['sync_resolve_conflict', { keep: 'other' }]])
    expect(get(sync).conflictOpen).toBe(false)
    expect(get(sync).lastTransfer).toBe('Resolved. A recovery copy of each vault is saved on this device.')
  })

  it('keeps nothing when the person cancels or types the wrong password', async () => {
    const { presence, sync } = await inConflict(1)
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password is not right.'))
    await sync.resolveConflict('this')
    await enterPassword(presence)
    expect(presence.state.value()).toMatchObject({ open: true, error: 'That master password is not right.' })
    presence.cancel()
    expect(resolveCalls()).toHaveLength(1)
    expect(get(sync).conflictOpen).toBe(true)
  })

  it('shows an error instead of asking again when the retry is refused too', async () => {
    const { presence, sync } = await inConflict(2)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await sync.resolveConflict('this')
    await enterPassword(presence)
    expect(resolveCalls()).toHaveLength(2)
    expect(presence.state.value().open).toBe(false)
    expect(get(sync).error).toBe('The vault changed before Sesame could resolve the difference. Try again.')
  })

  it('resolves nothing when the conflict closed while the prompt was open', async () => {
    const { presence, sync } = await inConflict(1)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await sync.resolveConflict('other')
    sync.closeConflict()
    await enterPassword(presence)
    expect(resolveCalls()).toHaveLength(1)
  })

  it('closes the conflict and refreshes when there is nothing left to resolve', async () => {
    const { sync } = await inConflict(0)
    const fallback = core.invoke.getMockImplementation()
    core.invoke.mockImplementation(async (command: string, args?: unknown) => {
      if (command === 'sync_resolve_conflict') {
        throw 'sync_no_conflict:There is no difference to resolve. Sesame Sync will carry on by itself.'
      }
      return fallback?.(command, args)
    })
    const statusCalls = () => core.invoke.mock.calls.filter(([command]) => command === 'sync_status').length
    const before = statusCalls()
    await sync.resolveConflict('this')
    expect(get(sync)).toMatchObject({
      working: false,
      error: '',
      conflictOpen: false,
      lastTransfer: 'There is no difference to resolve. Sesame Sync will carry on by itself.',
    })
    expect(statusCalls()).toBe(before + 1)
  })

  it('sends one request when a choice is pressed twice', async () => {
    const { sync } = await inConflict(0)
    await Promise.all([sync.resolveConflict('this'), sync.resolveConflict('this')])
    expect(resolveCalls()).toHaveLength(1)
  })
})
