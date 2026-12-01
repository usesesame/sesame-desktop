/* @vitest-environment jsdom */
import { cleanup, render, screen } from '@testing-library/svelte'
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
