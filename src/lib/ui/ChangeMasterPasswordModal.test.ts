/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import ChangeMasterPasswordModal from './ChangeMasterPasswordModal.svelte'

afterEach(cleanup)

beforeEach(() => {
  if (!document.getElementById('app')) {
    const root = document.createElement('div')
    root.id = 'app'
    document.body.appendChild(root)
  }
})

const handlers = {
  onCancel: vi.fn(),
  onVerify: vi.fn(),
  onUseRecoveryKit: vi.fn(),
  onBack: vi.fn(),
  onSave: vi.fn(),
  onDone: vi.fn(),
}

test('a new kit after a password change says the vault has a new key', async () => {
  render(ChangeMasterPasswordModal, { ...handlers, recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 0 })
  await Promise.resolve()
  expect(screen.getByText(/Your vault now uses a new encryption key\./)).toBeTruthy()
})

test('a new kit after a password change with Sync on says the key was kept and how to change it', async () => {
  render(ChangeMasterPasswordModal, { ...handlers, recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 0, keyChanged: false })
  await Promise.resolve()
  expect(screen.getByText(/Sync is on, so the vault kept its encryption key and your other devices can still open it\./)).toBeTruthy()
  expect(screen.getByText(/Someone who has the old password or kit and a copy of the vault saved before this change can still read what you save from now on\./)).toBeTruthy()
  expect(screen.getByText(/Use Change vault key in Sync to stop that\./)).toBeTruthy()
  expect(screen.queryByText(/Your vault now uses a new encryption key/)).toBeNull()
})

const details = { ...handlers, step: 'details' as const, currentPassword: 'fictional current password' }

test('the vault key tick box is hidden without Sync, and unticked with its reason when Sync is on', async () => {
  const { unmount } = render(ChangeMasterPasswordModal, details)
  await Promise.resolve()
  expect(screen.queryByLabelText('Also change the vault key on all your devices')).toBeNull()
  unmount()

  render(ChangeMasterPasswordModal, { ...details, vaultKeyChangeOffered: true })
  await Promise.resolve()
  const box = screen.getByLabelText('Also change the vault key on all your devices') as HTMLInputElement
  expect(box.checked).toBe(false)
  expect(box.disabled).toBe(false)
  expect(screen.getByText('Use this if someone may know your old password. Your other devices get the new key the next time they sync.')).toBeTruthy()
})

test('the tick box is disabled with the reason when the key change cannot start', async () => {
  const { unmount } = render(ChangeMasterPasswordModal, { ...details, vaultKeyChangeOffered: true, vaultKeyChangeBlocked: 'Sesame could not reach the Sync server, so it cannot change the vault key now.' })
  await Promise.resolve()
  expect((screen.getByLabelText('Also change the vault key on all your devices') as HTMLInputElement).disabled).toBe(true)
  expect(screen.getByText('Sesame could not reach the Sync server, so it cannot change the vault key now.')).toBeTruthy()
  unmount()

  render(ChangeMasterPasswordModal, { ...details, currentPassword: '', vaultKeyChangeOffered: true })
  await Promise.resolve()
  expect((screen.getByLabelText('Also change the vault key on all your devices') as HTMLInputElement).disabled).toBe(true)
  expect(screen.getByText(/needs your current master password/)).toBeTruthy()
})

test('the staged kit is shown first and continuing waits for the saved box', async () => {
  const onConfirmStagedKit = vi.fn()
  render(ChangeMasterPasswordModal, { ...details, vaultKeyChangeOffered: true, stagedRecoveryKit: 'FICTI-ONALS-TAGED-KITAA-BBBBB', onConfirmStagedKit })
  await Promise.resolve()
  expect(screen.getByText('Save this recovery kit. It replaces your current one once you continue. Nothing has changed yet.')).toBeTruthy()
  expect(screen.getByText('FICTI-ONALS-TAGED-KITAA-BBBBB')).toBeTruthy()
  const go = screen.getByRole('button', { name: 'Change password and vault key' }) as HTMLButtonElement
  expect(go.disabled).toBe(true)
  await fireEvent.click(screen.getByLabelText('I saved this outside Sesame.'))
  expect(go.disabled).toBe(false)
  await fireEvent.click(go)
  expect(onConfirmStagedKit).toHaveBeenCalledTimes(1)
})

test('a failed vault key change says the password changed and offers another try', async () => {
  const onRetryVaultKeyChange = vi.fn()
  render(ChangeMasterPasswordModal, { ...details, passwordChangedBeforeKey: true, stagedRecoveryKit: 'FICTI-ONALS-TAGED-KITAA-BBBBB', vaultKeyChange: 'failed' as const, vaultKeyChangeError: 'Sesame could not reach the Sync server.', onRetryVaultKeyChange })
  await Promise.resolve()
  expect(screen.getByText('Your master password changed. Sesame could not change the vault key. Your new recovery kit works.')).toBeTruthy()
  expect(screen.getByRole('alert').textContent).toBe('Sesame could not reach the Sync server.')
  await fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
  expect(onRetryVaultKeyChange).toHaveBeenCalledTimes(1)
})

test('a finished password and vault key change says both changed', async () => {
  const onFinishBoth = vi.fn()
  render(ChangeMasterPasswordModal, { ...details, passwordChangedBeforeKey: true, vaultKeyChange: 'changed' as const, onFinishBoth })
  await Promise.resolve()
  expect(screen.getByText(/Your master password and vault key changed\. Your other devices get the new key the next time they sync\./)).toBeTruthy()
  await fireEvent.click(screen.getByRole('button', { name: 'Done' }))
  expect(onFinishBoth).toHaveBeenCalledTimes(1)
})
