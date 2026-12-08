/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import SyncPanel from './SyncPanel.svelte'
import { syncController } from '../sync'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)

const TURNED_OFF = 'Sync is off on this server. Your vault here still works. Turn Sync on in the server console, or ask whoever runs the server.'
const REACH = 'Sesame could not reach the Sync server. Check this computer\'s connection, and if you run the server, check that it is running.'

const status = {
  enrolled: true,
  state: 'approved',
  vaultEpoch: 1,
  revision: 4,
  devices: [{ deviceId: 'd1', label: 'Fictional desktop', state: 'approved', isThisDevice: true, addedIndex: 1, newerKey: true }],
  needsNewKey: false,
  alarm: null,
  confirmedAt: null,
}
const idle = { phase: 'idle', halt: '', conflictRevision: 0, pending: false, lastSuccessRevision: 4, consecutiveFailures: 0, downloadsApplied: 0 }
const retrying = { ...idle, phase: 'retrying', consecutiveFailures: 1, trouble: 'unreachable', reason: REACH }
const turnedOff = { ...idle, phase: 'halted', halt: 'sync_off', reason: TURNED_OFF }

function answer(responses: Record<string, unknown>) {
  core.invoke.mockImplementation(async (command: string) => {
    if (!(command in responses)) return {}
    const value = responses[command]
    if (value instanceof Error) throw value.message
    return value
  })
}

function showPanel() {
  render(SyncPanel)
}

function panelText(): string {
  return (document.querySelector('.settings-list')?.textContent ?? '').replace(/\s+/g, ' ')
}

function count(haystack: string, needle: string): number {
  return haystack.split(needle).length - 1
}

beforeEach(() => {
  core.invoke.mockReset()
  localStorage.clear()
  const root = document.createElement('div')
  root.id = 'app'
  document.body.appendChild(root)
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

test('a refresh that brings a new answer replaces the older retry line and the Active label', async () => {
  answer({ sync_status: status, sync_coordinator_status: retrying })
  showPanel()
  await waitFor(() => expect(panelText()).toContain('attempt 1'))
  answer({ sync_status: new Error(TURNED_OFF), sync_coordinator_status: retrying })
  await fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
  await waitFor(() => expect(panelText()).toContain('Sync is off on this server'))
  expect(panelText()).not.toContain('attempt 1')
  expect(panelText()).not.toContain(REACH)
  expect(screen.queryByText('Active')).toBeNull()
  expect(screen.getByText('Needs attention')).toBeTruthy()
  expect(count(panelText(), 'Sync is off on this server')).toBe(1)
})

test('the turned-off message shows once and names the action the tab offers', async () => {
  answer({ sync_status: new Error(TURNED_OFF), sync_coordinator_status: turnedOff })
  showPanel()
  await waitFor(() => expect(core.invoke).toHaveBeenCalledWith('sync_status'))
  answer({ sync_status: new Error(TURNED_OFF), sync_coordinator_status: turnedOff, sync_now: turnedOff })
  await syncController.syncNow()
  await waitFor(() => expect(screen.getByText('Needs attention')).toBeTruthy())
  expect(count(panelText(), 'Sync is off on this server')).toBe(1)
  expect(panelText()).toContain('After Sync is on, choose Sync now.')
  expect(panelText()).not.toContain('Check again')
  expect(screen.getByRole('button', { name: 'Sync now' })).toBeTruthy()
})

test('a first upload that failed after Sync was turned on is named in the panel', async () => {
  answer({ sync_create_vault: status, sync_status: status, sync_coordinator_status: { ...idle, lastSuccessRevision: 0 }, sync_upload_vault: new Error(REACH) })
  showPanel()
  const enable = syncController.enable
  await enable('Fictional desktop')
  await waitFor(() => expect(panelText()).toContain('Sync is on, but this vault is not on the server yet. Choose Sync now to upload it.'))
  expect(panelText()).toContain(REACH)
  expect(screen.getByRole('button', { name: 'Sync now' })).toBeTruthy()
})

test('a transfer line is hidden while Sync is failing or stopped', async () => {
  answer({ sync_status: status, sync_coordinator_status: { ...idle, lastSuccessRevision: 1 } })
  showPanel()
  await waitFor(() => expect(core.invoke).toHaveBeenCalledWith('sync_status'))
  await syncController.dismissRecoveryKit()
  answer({ sync_create_vault: status, sync_status: status, sync_coordinator_status: { ...idle, lastSuccessRevision: 1 }, sync_upload_vault: { revision: 1, vaultEpoch: 1, entryCount: 0 } })
  await syncController.enable('Fictional desktop')
  await waitFor(() => expect(panelText()).toContain('Uploaded at revision 1, 0 logins.'))
  for (const coordinator of [retrying, { ...idle, phase: 'gave_up', consecutiveFailures: 5, reason: REACH }, turnedOff].map((value) => ({ ...value, lastSuccessRevision: 1 }))) {
    answer({ sync_now: coordinator, sync_status: status, sync_coordinator_status: coordinator })
    await syncController.syncNow()
    await waitFor(() => expect(panelText()).not.toContain('Uploaded at revision 1'))
  }
})

test('the not on the server yet sentence stays after a Refresh until an upload succeeds', async () => {
  answer({ sync_create_vault: status, sync_status: status, sync_coordinator_status: { ...idle, lastSuccessRevision: 0 }, sync_upload_vault: new Error(REACH) })
  showPanel()
  await syncController.enable('Fictional desktop')
  await waitFor(() => expect(panelText()).toContain('this vault is not on the server yet'))
  answer({ sync_status: status, sync_coordinator_status: { ...idle, lastSuccessRevision: 0 } })
  await fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
  await waitFor(() => expect(core.invoke).toHaveBeenCalledWith('sync_status'))
  await new Promise((resolve) => setTimeout(resolve, 0))
  expect(panelText()).toContain('Sync is on, but this vault is not on the server yet. Choose Sync now to upload it.')
  expect(count(panelText(), 'this vault is not on the server yet')).toBe(1)
  answer({ sync_now: { ...idle, lastSuccessRevision: 1 }, sync_status: status, sync_coordinator_status: { ...idle, lastSuccessRevision: 1 } })
  await syncController.syncNow()
  await waitFor(() => expect(panelText()).not.toContain('this vault is not on the server yet'))
})

test('a refused Check again says why under the password field', async () => {
  const forked = { ...status, alarm: 'Fictional disagreement about revision 2.' }
  answer({ sync_status: forked, sync_coordinator_status: { ...idle, phase: 'halted', halt: 'fork' }, sync_check_fork_again: new Error('That master password is not correct.') })
  showPanel()
  await waitFor(() => expect(screen.getByRole('button', { name: 'Check again' })).toBeTruthy())
  await fireEvent.click(screen.getByRole('button', { name: 'Check again' }))
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional wrong password' } })
  const buttons = screen.getAllByRole('button', { name: 'Check again' })
  await fireEvent.click(buttons[buttons.length - 1])
  await waitFor(() => expect(screen.getAllByRole('alert').map((node) => node.textContent)).toContain('That master password is not correct.'))
})

test('a kit stays on screen with an error when its confirmation is not saved', async () => {
  answer({ sync_status: status, sync_coordinator_status: idle, sync_take_new_key: { recoveryKit: 'FICTIONAL-KIT', kitGeneration: 2 }, sync_confirm_new_kit: new Error('Fictional IPC failure') })
  showPanel()
  await syncController.takeNewKey('fictional password')
  await waitFor(() => expect(panelText()).toContain('FICTIONAL-KIT'))
  await fireEvent.click(screen.getByRole('button', { name: 'I have written it down' }))
  await waitFor(() => expect(screen.getAllByRole('alert').map((node) => node.textContent)).toContain('Sesame could not save that. Try again.'))
  expect(panelText()).toContain('FICTIONAL-KIT')
  expect(core.invoke).toHaveBeenCalledWith('sync_confirm_new_kit', { generation: 2 })
})
