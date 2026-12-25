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

test('the recovery copy note sits inside the collapsed troubleshooting disclosure and says how many are kept', async () => {
  answer({})
  render(SyncPanel)
  const disclosure = (await screen.findByText('Troubleshooting and recovery')).closest('details') as HTMLDetailsElement
  expect(disclosure.open).toBe(false)
  await fireEvent.click(screen.getByText('Troubleshooting and recovery'))
  await waitFor(() => expect(screen.getByText('Recovery copies')).toBeTruthy())
  expect(screen.getByText(/Keeps up to 12 local vault copies/).textContent).toBe(
    'Keeps up to 12 local vault copies saved before Sync replaces or restores it.',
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

test('a device with older Sync keys is asked for the master password before the synced copy is deleted', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return { ...status, state: 'older_keys' }
    if (command === 'sync_coordinator_status') return { ...idle, phase: 'halted', halt: 'set_up_again' }
    if (command === 'sync_reset_vault') return null
    throw new Error(`unexpected ${command}`)
  })
  render(SyncPanel)
  await fireEvent.click(await screen.findByRole('button', { name: 'Set Sync up again' }))
  expect(screen.getByRole('status').textContent).toBe('This device uses older Sync keys this version cannot open.')
  expect(screen.getByText(/This deletes the synced copy on the server/)).toBeTruthy()
  expect(core.invoke.mock.calls.some((call) => call[0] === 'sync_reset_vault')).toBe(false)
  const confirm = screen.getByRole('button', { name: 'Delete the synced copy and start again' }) as HTMLButtonElement
  expect(confirm.disabled).toBe(true)
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional master password' } })
  await fireEvent.click(confirm)
  await waitFor(() =>
    expect(core.invoke).toHaveBeenCalledWith('sync_reset_vault', { masterPassword: 'fictional master password' }),
  )
})

test('a device whose Sync records do not match its keys can turn Sync off with the master password', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return { ...status, state: 'mismatch' }
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_disable') return null
    throw new Error(`unexpected ${command}`)
  })
  render(SyncPanel)
  await fireEvent.click(await screen.findByRole('button', { name: 'Turn Sync off here' }))
  expect(screen.getByText(/Sesame cannot trust the Sync records saved on this device\./)).toBeTruthy()
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional master password' } })
  await fireEvent.click(screen.getByRole('button', { name: 'Turn Sync off' }))
  await waitFor(() =>
    expect(core.invoke).toHaveBeenCalledWith('sync_disable', { masterPassword: 'fictional master password', force: true }),
  )
})

test('a device with older Sync keys can turn Sync off here without deleting the synced copy', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return { ...status, state: 'older_keys' }
    if (command === 'sync_coordinator_status') return { ...idle, phase: 'halted', halt: 'set_up_again' }
    if (command === 'sync_disable') return null
    throw new Error(`unexpected ${command}`)
  })
  render(SyncPanel)
  await fireEvent.click(await screen.findByRole('button', { name: 'Turn Sync off here' }))
  expect(screen.getByText(/Choose this if another device already reset Sync/)).toBeTruthy()
  expect((screen.getByRole('button', { name: 'Set Sync up again' }) as HTMLButtonElement).disabled).toBe(true)
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional master password' } })
  await fireEvent.click(screen.getByRole('button', { name: 'Turn Sync off' }))
  await waitFor(() =>
    expect(core.invoke).toHaveBeenCalledWith('sync_disable', { masterPassword: 'fictional master password', force: true }),
  )
  expect(core.invoke.mock.calls.some((call) => call[0] === 'sync_reset_vault')).toBe(false)
})

test('a paused join can be stopped with the master password', async () => {
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return { ...status, enrolled: false, state: 'joining' }
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_disable') return null
    throw new Error(`unexpected ${command}`)
  })
  render(SyncPanel)
  await fireEvent.click(await screen.findByRole('button', { name: 'Stop joining' }))
  expect(screen.getByText(/This stops joining\./)).toBeTruthy()
  expect(core.invoke.mock.calls.some((call) => call[0] === 'sync_disable')).toBe(false)
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional master password' } })
  await fireEvent.click(screen.getAllByRole('button', { name: 'Stop joining' }).at(-1) as HTMLButtonElement)
  await waitFor(() =>
    expect(core.invoke).toHaveBeenCalledWith('sync_disable', { masterPassword: 'fictional master password', force: true }),
  )
})

test('collapsing the troubleshooting disclosure stays closed across refreshes and clears open password forms', async () => {
  const olderKeyStatus = {
    ...status,
    enrolled: true,
    state: 'approved',
    devices: [{ deviceId: 'dev-1', label: 'This laptop', state: 'approved', isThisDevice: true, newerKey: false }],
  }
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return olderKeyStatus
    if (command === 'sync_coordinator_status') return idle
    throw new Error(`unexpected ${command}`)
  })
  const { container } = render(SyncPanel)
  const details = (await waitFor(() => {
    const el = container.querySelector('details.sync-troubleshooting') as HTMLDetailsElement | null
    expect(el?.open).toBe(true)
    return el
  })) as HTMLDetailsElement

  await fireEvent.click(screen.getByRole('button', { name: 'Turn Sync off' }))
  const passwordInput = screen.getByLabelText('Master password') as HTMLInputElement
  await fireEvent.input(passwordInput, { target: { value: 'fictional master password' } })
  expect(passwordInput.value).toBe('fictional master password')

  details.open = false
  await fireEvent(details, new Event('toggle'))
  expect(screen.queryByLabelText('Master password')).toBeNull()

  await fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
  await waitFor(() => expect(core.invoke).toHaveBeenCalledWith('sync_status'))
  expect(details.open).toBe(false)

  details.open = true
  await fireEvent(details, new Event('toggle'))
  await fireEvent.click(screen.getByRole('button', { name: 'Turn Sync off' }))
  expect((screen.getByLabelText('Master password') as HTMLInputElement).value).toBe('')
})

test('collapsing the troubleshooting disclosure cancels an open vault-key rotation form', async () => {
  const newerKeysStatus = {
    ...status,
    enrolled: true,
    state: 'approved',
    devices: [
      { deviceId: 'dev-1', label: 'This laptop', state: 'approved', isThisDevice: true, newerKey: true },
      { deviceId: 'dev-2', label: 'Other laptop', state: 'approved', isThisDevice: false, newerKey: true },
    ],
  }
  core.invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_status') return newerKeysStatus
    if (command === 'sync_coordinator_status') return idle
    if (command === 'sync_cancel_key_change') return null
    throw new Error(`unexpected ${command}`)
  })
  const { container } = render(SyncPanel)
  const details = (await waitFor(() => {
    const el = container.querySelector('details.sync-troubleshooting') as HTMLDetailsElement | null
    expect(el).not.toBeNull()
    return el
  })) as HTMLDetailsElement

  details.open = true
  await fireEvent(details, new Event('toggle'))
  await fireEvent.click(screen.getByRole('button', { name: 'Change the vault key' }))
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional master password' } })

  details.open = false
  await fireEvent(details, new Event('toggle'))
  expect(screen.queryByLabelText('Master password')).toBeNull()
  await waitFor(() => expect(core.invoke).toHaveBeenCalledWith('sync_cancel_key_change'))
})

test.each([
  { open: 'Remove', confirm: 'Remove device', command: 'sync_remove_device' },
  { open: 'Change the vault key', confirm: 'Change vault key', command: 'sync_rotate_vault_key' },
])('$confirm can be tried again with the same password after a running sync delays it', async ({ open, confirm, command }) => {
  const passwords: unknown[] = []
  core.invoke.mockImplementation(async (name: string, args?: Record<string, unknown>) => {
    if (name === 'sync_status') {
      return { ...status, devices: [...status.devices, { deviceId: 'd2', label: 'Fictional phone', state: 'approved', isThisDevice: false, addedIndex: 2, newerKey: true }] }
    }
    if (name === 'sync_coordinator_status') return idle
    if (name === 'sync_prepare_key_change') return { recoveryKit: 'FICTIONAL-KIT' }
    if (name === command) {
      passwords.push(args?.masterPassword)
      if (passwords.length === 1) return Promise.reject('Sesame is already syncing. Try again in a moment.')
      return {}
    }
    throw new Error(`unexpected ${name}`)
  })
  render(SyncPanel)
  await fireEvent.click(await screen.findByRole('button', { name: open }))
  await fireEvent.input(screen.getByLabelText('Master password'), { target: { value: 'fictional password' } })
  await fireEvent.click(screen.getByRole('button', { name: 'Show the new recovery kit' }))
  await fireEvent.click(await screen.findByLabelText('I have saved the new recovery kit'))
  await fireEvent.click(screen.getByRole('button', { name: confirm }))
  await waitFor(() => expect(passwords).toHaveLength(1))
  await waitFor(() => expect((screen.getByRole('button', { name: confirm }) as HTMLButtonElement).disabled).toBe(false))
  expect(screen.getByText('FICTIONAL-KIT')).toBeTruthy()
  await fireEvent.click(screen.getByRole('button', { name: confirm }))
  await waitFor(() => expect(passwords).toEqual(['fictional password', 'fictional password']))
  await waitFor(() => expect(screen.queryByText('FICTIONAL-KIT')).toBeNull())
})

test('removing a device and changing the key wait until this device has the new key', async () => {
  core.invoke.mockImplementation(async (name: string) => {
    if (name === 'sync_status') {
      return { ...status, needsNewKey: true, devices: [...status.devices, { deviceId: 'd2', label: 'Fictional phone', state: 'approved', isThisDevice: false, addedIndex: 2, newerKey: true }] }
    }
    if (name === 'sync_coordinator_status') return idle
    throw new Error(`unexpected ${name}`)
  })
  render(SyncPanel)
  await screen.findByText('Take the new vault key')
  for (const name of ['Remove', 'Change the vault key']) {
    expect((screen.getByRole('button', { name }) as HTMLButtonElement).disabled).toBe(true)
  }
})
