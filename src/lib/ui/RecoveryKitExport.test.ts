/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'

const core = vi.hoisted(() => {
  Object.assign(window, { __TAURI_INTERNALS__: {} })
  return { invoke: vi.fn() }
})

vi.mock('@tauri-apps/api/core', () => core)
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }))

const { default: RecoveryKitScreen } = await import('./RecoveryKitScreen.svelte')
const { exportRecoveryKit, PRESENCE_REQUIRED } = await import('../vault')

afterEach(() => {
  cleanup()
  core.invoke.mockReset()
  document.body.replaceChildren()
})

async function save() {
  render(RecoveryKitScreen, { props: {
    recoveryKit: 'AAAAA-BBBBB',
    onContinue: vi.fn(),
    onSaveToFile: exportRecoveryKit,
  } })
  await fireEvent.click(screen.getByRole('button', { name: 'Save to a file' }))
}

const calls = () => core.invoke.mock.calls.map(([name]) => name)
const choose = 'choose_recovery_kit_destination'
const write = 'export_recovery_kit'
const grant = 'grant_presence'
const submission = async () => {
  await fireEvent.input(await screen.findByLabelText('Master password'), { target: { value: 'fictional test input' } })
  await fireEvent.click(screen.getByRole('button', { name: 'Choose file' }))
}

test('first setup checks the master password before choosing a file and still requires kit verification', async () => {
  core.invoke.mockRejectedValueOnce(PRESENCE_REQUIRED).mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce({ token: 'fictional' }).mockResolvedValueOnce('example.txt')
  await save()
  await submission()
  expect((await screen.findByRole('status')).textContent).toContain('example.txt')
  expect(calls()).toEqual([choose, grant, choose, write])
  expect((screen.getByRole('button', { name: 'Continue' }) as HTMLButtonElement).disabled).toBe(true)
})

test('an incorrect password and cancellation both leave the kit unsaved', async () => {
  core.invoke.mockRejectedValueOnce(PRESENCE_REQUIRED).mockRejectedValueOnce('Incorrect master password.')
  await save()
  await submission()
  await screen.findByRole('alert')
  await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
  expect(calls()).toEqual([choose, grant])
  expect(screen.queryByRole('status')).toBeNull()
})

test('an expired grant discards the old destination, and cancelling a fresh chooser stops the export', async () => {
  core.invoke.mockResolvedValueOnce({ token: 'old' }).mockRejectedValueOnce(PRESENCE_REQUIRED)
    .mockResolvedValueOnce(undefined).mockResolvedValueOnce(null)
  await save()
  await submission()
  await waitFor(() => expect(calls()).toEqual([choose, write, grant, choose]))
  expect(screen.queryByRole('status')).toBeNull()
})

test('a late file choice cannot export after the setup screen is closed', async () => {
  let finish!: (file: { token: string }) => void
  core.invoke.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await save()
  cleanup()
  finish({ token: 'late' })
  await new Promise(resolve => setTimeout(resolve, 0))
  expect(calls()).toEqual([choose])
})

test('cancelling during password confirmation prevents a late grant from opening the chooser', async () => {
  let finish!: () => void
  core.invoke.mockRejectedValueOnce(PRESENCE_REQUIRED)
    .mockReturnValueOnce(new Promise<void>(resolve => { finish = resolve }))
    .mockResolvedValueOnce({ token: 'fictional' })
  await save()
  await submission()
  expect(calls()).toEqual([choose, grant])
  await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
  finish()
  await new Promise(resolve => setTimeout(resolve, 0))
  expect(calls()).toEqual([choose, grant])
  expect(screen.queryByRole('status')).toBeNull()
})

test('another click while choosing a file cannot start a second export', async () => {
  let cancel!: () => void
  core.invoke.mockReturnValueOnce(new Promise<null>(resolve => { cancel = () => resolve(null) }))
    .mockResolvedValueOnce({ token: 'fictional' })
  await save()
  const button = screen.getByRole('button', { name: /Sav/ })
  button.click()
  cancel()
  await screen.findByRole('button', { name: 'Save to a file' })
  expect(screen.queryByRole('status')).toBeNull()
  expect(calls()).toEqual([choose])
})
