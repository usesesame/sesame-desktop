/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import SyncPanel from './SyncPanel.svelte'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)

afterEach(cleanup)

const status = {
  enrolled: true,
  state: 'approved',
  needsNewKey: false,
  alarm: null,
  devices: [{ deviceId: 'd1', label: 'Fictional laptop', state: 'approved', isThisDevice: true, addedIndex: 1, newerKey: true }],
}
const idle = { phase: 'idle', halt: '', conflictRevision: 0, pending: false, lastSuccessRevision: 3, consecutiveFailures: 0, downloadsApplied: 0 }

function answer(coordinator: Record<string, unknown>) {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return status
    if (command === 'sync_coordinator_status') return { ...idle, ...coordinator }
    throw new Error(`unexpected ${command}`)
  })
}

test('a stopped Sync says it needs attention instead of calling itself active', async () => {
  answer({ phase: 'halted', halt: 'too_large', vaultBytes: 12 * 1024 * 1024, limitBytes: 10 * 1024 * 1024 })
  render(SyncPanel)
  await waitFor(() => expect(screen.getByText('Needs attention')).toBeTruthy())
  const line = screen.getAllByRole('status')[0].textContent ?? ''
  expect(line).toMatch(/^This vault is 12 MB, and Sesame Sync accepts a vault up to 10 MB\./)
  expect(line).not.toContain('Sync is active')
})

test('a busy server keeps the active summary and says Sesame will try again', async () => {
  answer({ phase: 'busy', retryAfterSeconds: 30, pending: true })
  render(SyncPanel)
  await waitFor(() => expect(screen.getAllByRole('status')[0].textContent).toContain('Sesame will try again shortly.'))
  expect(screen.getByText('Active')).toBeTruthy()
  expect(screen.getAllByRole('status')[0].textContent).toMatch(/^Sync is active/)
})

test('the recovery copy note says when copies are saved and how many are kept', async () => {
  answer({})
  render(SyncPanel)
  await waitFor(() => expect(screen.getByText('Recovery copies')).toBeTruthy())
  expect(screen.getByText(/before Sync replaces it and before you restore a copy/).textContent).toBe(
    'Sesame saves a copy of this vault on this device before Sync replaces it and before you restore a copy. It keeps up to 12 copies and removes the oldest first.',
  )
})

test('a server error and checks that do not verify each get their own line and no alarm', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return { ...status, refreshError: 'sync_busy:30:Sesame Sync is busy right now.', invalidCheckpoints: 1 }
    if (command === 'sync_coordinator_status') return idle
    throw new Error(`unexpected ${command}`)
  })
  render(SyncPanel)
  await waitFor(() => expect(screen.getByText('Sesame Sync is busy right now.')).toBeTruthy())
  expect(screen.getByText('The service sent a check from another device that does not verify, so Sesame ignored it.')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
})

test('turning Sync off on a removed device asks for the master password and sends it', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return { ...status, state: 'removed' }
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_disable') return null
    throw new Error(`unexpected ${command}`)
  })
  render(SyncPanel)
  await fireEvent.click(await screen.findByRole('button', { name: 'Turn Sync off here' }))
  expect(core.invoke.mock.calls.some((call) => call[0] === 'sync_disable')).toBe(false)
  const confirm = screen.getByRole('button', { name: 'Turn Sync off' }) as HTMLButtonElement
  expect(confirm.disabled).toBe(true)
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional master password' } })
  await fireEvent.click(confirm)
  await waitFor(() =>
    expect(core.invoke).toHaveBeenCalledWith('sync_disable', { masterPassword: 'fictional master password', force: true }),
  )
})
