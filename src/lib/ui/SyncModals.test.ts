/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { platformCapabilities } from '../platform'
import type { PlatformCapabilities } from '../types'
import SyncConflictModal from './SyncConflictModal.svelte'
import SyncEnableModal from './SyncEnableModal.svelte'
import SyncJoinModal from './SyncJoinModal.svelte'
import SyncPairingModal from './SyncPairingModal.svelte'
import joinSource from '../../../src-tauri/sesame-app/src/application/sync_join.rs?raw'

beforeEach(() => {
  const root = document.createElement('div')
  root.id = 'app'
  document.body.appendChild(root)
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

const side = (overrides = {}) => ({ deviceLabel: 'Fictional laptop', revision: 4, changedAt: '', entryCount: 12, ...overrides })

test('the enable screen says plainly that no independent review has happened', () => {
  render(SyncEnableModal, { open: true, onCancel: vi.fn(), onEnable: vi.fn() })
  expect(screen.getByRole('note').textContent).toMatch(/has not had an independent security review/)
  expect(document.body.textContent).not.toMatch(/\b(audited|secure by|production-ready)\b/i)
})

test('enabling Sync explains the backup needed if every approved device is lost', () => {
  render(SyncEnableModal, { open: true, onCancel: vi.fn(), onEnable: vi.fn() })
  expect(document.body.textContent).toMatch(/Keep a vault backup and your recovery kit/)
  expect(document.body.textContent).toMatch(/need an approved device to add another one/)
  expect(document.body.textContent).not.toMatch(/recovery kit is the only way back/)
})

test('turning on Sync needs the recovery kit confirmation and a device name', async () => {
  const onEnable = vi.fn()
  render(SyncEnableModal, { open: true, onCancel: vi.fn(), onEnable })
  const turnOn = screen.getByRole('button', { name: 'Turn on Sync' }) as HTMLButtonElement
  expect(turnOn.disabled).toBe(true)
  await fireEvent.click(screen.getByRole('checkbox'))
  expect(turnOn.disabled).toBe(false)
  const name = screen.getByRole('textbox') as HTMLInputElement
  await fireEvent.input(name, { target: { value: '   ' } })
  expect(turnOn.disabled).toBe(true)
  await fireEvent.input(name, { target: { value: '  Fictional laptop  ' } })
  await fireEvent.click(turnOn)
  expect(onEnable).toHaveBeenCalledWith('Fictional laptop')
})

test('the enable screen locks its controls while working and shows an error', () => {
  render(SyncEnableModal, { open: true, working: true, error: 'The service said no.', onCancel: vi.fn(), onEnable: vi.fn() })
  expect((screen.getByRole('button', { name: 'Cancel' }) as HTMLButtonElement).disabled).toBe(true)
  expect((screen.getByRole('button', { name: 'Turning on Sync…' }) as HTMLButtonElement).disabled).toBe(true)
  expect(screen.getByRole('alert').textContent).toBe('The service said no.')
})

test('joining needs a ten character code, a name and the master password', async () => {
  const onJoin = vi.fn()
  render(SyncJoinModal, { open: true, onCancel: vi.fn(), onJoin })
  const join = screen.getByRole('button', { name: 'Join vault' }) as HTMLButtonElement
  const code = document.querySelector<HTMLInputElement>('input[name="sync-code"]')!
  const password = document.querySelector<HTMLInputElement>('input[name="sync-master-password"]')!
  await fireEvent.input(code, { target: { value: 'ABCDE-FGH' } })
  await fireEvent.input(password, { target: { value: 'fictional master password' } })
  expect(join.disabled).toBe(true)
  await fireEvent.input(code, { target: { value: 'ABCDE-FGHJK' } })
  expect(join.disabled).toBe(false)
  await fireEvent.input(password, { target: { value: '' } })
  expect(join.disabled).toBe(true)
  await fireEvent.input(password, { target: { value: 'fictional master password' } })
  await fireEvent.click(join)
  expect(onJoin).toHaveBeenCalledWith('ABCDE-FGHJK', 'This computer', 'fictional master password')
})

test('joining clears the code and password when the screen closes and reopens', async () => {
  const { rerender } = render(SyncJoinModal, { open: true, onCancel: vi.fn(), onJoin: vi.fn() })
  await fireEvent.input(document.querySelector('input[name="sync-code"]')!, { target: { value: 'ABCDEFGHJK' } })
  await fireEvent.input(document.querySelector('input[name="sync-master-password"]')!, { target: { value: 'fictional master password' } })
  await rerender({ open: false })
  await rerender({ open: true })
  expect((document.querySelector('input[name="sync-code"]') as HTMLInputElement).value).toBe('')
  expect((document.querySelector('input[name="sync-master-password"]') as HTMLInputElement).value).toBe('')
})

test('finishing an approved join needs the master password and no new code', async () => {
  const onJoin = vi.fn()
  render(SyncJoinModal, { open: true, resuming: true, onCancel: vi.fn(), onJoin })
  expect(screen.getByRole('heading', { name: 'Finish joining' })).toBeTruthy()
  expect(document.querySelector('input[name="sync-code"]')).toBeNull()
  expect(document.querySelector('input[name="sync-device-name"]')).toBeNull()
  const finish = screen.getByRole('button', { name: 'Finish joining' }) as HTMLButtonElement
  expect(finish.disabled).toBe(true)
  await fireEvent.input(document.querySelector('input[name="sync-master-password"]')!, { target: { value: 'fictional master password' } })
  expect(finish.disabled).toBe(false)
  await fireEvent.click(finish)
  expect(onJoin).toHaveBeenCalledWith('', 'This computer', 'fictional master password')
})

test('joining shows the wait and the error and cannot be submitted twice', () => {
  render(SyncJoinModal, { open: true, working: true, error: 'The other device did not answer in time.', onCancel: vi.fn(), onJoin: vi.fn() })
  expect(screen.getByRole('status').textContent).toMatch(/Waiting for the other device/)
  expect(screen.getByRole('alert').textContent).toMatch(/did not answer/)
  expect((screen.getByRole('button', { name: 'Joining…' }) as HTMLButtonElement).disabled).toBe(true)
})

test('the pairing code is grouped, counts down and says it never reaches the server', () => {
  render(SyncPairingModal, { open: true, code: 'ABCDEFGHJK', phase: 'waiting', secondsLeft: 125, onClose: vi.fn(), onRetry: vi.fn(), onStart: vi.fn() })
  expect(screen.getByLabelText('Pairing code').textContent).toBe('ABCDE FGHJK')
  expect(document.body.textContent).toMatch(/expires in 2:05/)
  expect(document.body.textContent).toMatch(/never sent to the server/)
})

test('a finished pairing names the device and offers Done', async () => {
  const onClose = vi.fn()
  render(SyncPairingModal, { open: true, phase: 'done', doneLabel: 'Fictional phone', onClose, onRetry: vi.fn(), onStart: vi.fn() })
  expect(screen.getByRole('status').textContent).toMatch(/Fictional phone was added to this vault/)
  await fireEvent.click(screen.getByRole('button', { name: 'Done' }))
  expect(onClose).toHaveBeenCalled()
})

test('a failed pairing offers a new code and shows no old one', async () => {
  const onRetry = vi.fn()
  render(SyncPairingModal, { open: true, phase: 'idle', error: 'Pairing was cancelled.', onClose: vi.fn(), onRetry, onStart: vi.fn() })
  expect(screen.queryByLabelText('Pairing code')).toBeNull()
  await fireEvent.click(screen.getByRole('button', { name: 'Show a new code' }))
  expect(onRetry).toHaveBeenCalled()
})

test('the conflict screen preselects no side and keeps the button off until both sides are read', async () => {
  const onKeep = vi.fn()
  const { rerender } = render(SyncConflictModal, {
    open: true, thisDevice: side(), otherDevice: side({ deviceLabel: 'Fictional phone', revision: 5 }), detailsLoaded: false,
    onCancel: vi.fn(), onKeep,
  })
  const radios = screen.getAllByRole('radio') as HTMLInputElement[]
  expect(radios.map((radio) => radio.checked)).toEqual([false, false])
  const keep = screen.getByRole('button', { name: 'Keep selected version' }) as HTMLButtonElement
  await fireEvent.click(radios[1])
  expect(keep.disabled).toBe(true)
  await rerender({ detailsLoaded: true })
  expect(keep.disabled).toBe(false)
  await fireEvent.click(keep)
  expect(onKeep).toHaveBeenCalledWith('other')
})

test('the conflict screen forgets the choice when it closes', async () => {
  const { rerender } = render(SyncConflictModal, {
    open: true, thisDevice: side(), otherDevice: side({ revision: 5 }), detailsLoaded: true, onCancel: vi.fn(), onKeep: vi.fn(),
  })
  await fireEvent.click(screen.getAllByRole('radio')[0])
  await rerender({ open: false })
  await rerender({ open: true })
  expect((screen.getAllByRole('radio') as HTMLInputElement[]).map((radio) => radio.checked)).toEqual([false, false])
})

test('the conflict screen shows both sides as they are', () => {
  render(SyncConflictModal, {
    open: true, thisDevice: side({ revision: 4, entryCount: 12 }), otherDevice: side({ deviceLabel: 'Fictional phone', revision: 5, entryCount: 14 }),
    detailsLoaded: true, onCancel: vi.fn(), onKeep: vi.fn(),
  })
  expect(document.body.textContent).toMatch(/Revision 4/)
  expect(document.body.textContent).toMatch(/12 logins/)
  expect(document.body.textContent).toMatch(/Fictional phone/)
  expect(document.body.textContent).toMatch(/Revision 5/)
  expect(document.body.textContent).toMatch(/14 logins/)
})

test('Escape does not close the enable screen while Sync is being turned on', async () => {
  const onCancel = vi.fn()
  const view = render(SyncEnableModal, { open: true, working: true, onCancel, onEnable: vi.fn() })
  await Promise.resolve()
  await fireEvent.keyDown(window, { key: 'Escape' })
  expect(onCancel).not.toHaveBeenCalled()
  await view.rerender({ open: true, working: false, onCancel, onEnable: vi.fn() })
  await fireEvent.keyDown(window, { key: 'Escape' })
  expect(onCancel).toHaveBeenCalledOnce()
})

test('Escape does not close the conflict screen while a choice is being applied', async () => {
  const onCancel = vi.fn()
  const view = render(SyncConflictModal, { open: true, thisDevice: side(), otherDevice: side(), working: true, detailsLoaded: true, onCancel, onKeep: vi.fn() })
  await Promise.resolve()
  await fireEvent.keyDown(window, { key: 'Escape' })
  expect(onCancel).not.toHaveBeenCalled()
  await view.rerender({ open: true, thisDevice: side(), otherDevice: side(), working: false, detailsLoaded: true, onCancel, onKeep: vi.fn() })
  await fireEvent.keyDown(window, { key: 'Escape' })
  expect(onCancel).toHaveBeenCalledOnce()
})

const desktop = (overrides: Partial<PlatformCapabilities> = {}): PlatformCapabilities => ({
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
  ...overrides,
})

test('before joining it says where the code comes from and what happens to the vault here', () => {
  platformCapabilities.set(desktop())
  render(SyncJoinModal, { open: true, onCancel: vi.fn(), onJoin: vi.fn() })
  const lede = (document.querySelector('.modal-lede')?.textContent ?? '').replace(/\s+/g, ' ')
  expect(lede).toContain('open Settings, choose Sync and then Add a device')
  expect(lede).toContain('Joining replaces what is in Sesame on this device with the synced vault.')
  expect(lede).toContain('Sesame first saves a copy of the current vault under Recovery copies. That copy opens with your master password and the recovery kit you have now, but Sesame cannot restore it over the synced vault.')
  expect(lede).toContain('You keep your master password and get a new recovery kit.')
  expect(lede).not.toContain('saved first as a recovery copy')
  expect(lede).not.toMatch(/PIN|Windows Hello/)
})

test('joining names the everyday unlock it turns off where the platform has one', () => {
  platformCapabilities.set(desktop({ pinUnlock: true }))
  render(SyncJoinModal, { open: true, onCancel: vi.fn(), onJoin: vi.fn() })
  expect(document.body.textContent?.replace(/\s+/g, ' ')).toContain('Joining turns off PIN unlock, so set your PIN again afterwards.')
  cleanup()
  platformCapabilities.set(desktop({ pinUnlock: true, biometricUnlock: true }))
  render(SyncJoinModal, { open: true, onCancel: vi.fn(), onJoin: vi.fn() })
  expect(document.body.textContent?.replace(/\s+/g, ' ')).toContain('Joining turns off PIN and Windows Hello unlock, so set them up again afterwards.')
})

test('while joining it says what the other device must do and how long the code lasts', () => {
  render(SyncJoinModal, { open: true, working: true, onCancel: vi.fn(), onJoin: vi.fn() })
  const wait = screen.getByRole('status').textContent ?? ''
  expect(wait).toContain('Waiting for the other device.')
  expect(wait).toContain('Keep Add a device open on that device until this one has joined.')
  expect(wait).toContain('The code works once and lasts 10 minutes from when the other device showed it.')
  expect(wait).not.toMatch(/connection|network|online|internet/i)
})

test('an expired code says so and what to do, without blaming the connection', () => {
  const join = joinSource
  const expired = join.match(/pub const CODE_EXPIRED: &str =\s*"([^"]+)";/)?.[1] ?? ''
  expect(expired).toBe('The code has expired and this device was not added. On the other device, choose Add a device again to get a new code, then type it here.')
  expect(join).toMatch(/started\.elapsed\(\) >= PAIRING_WINDOW \{\s*return Err\(CODE_EXPIRED\.into\(\)\);/)
  render(SyncJoinModal, { open: true, error: expired, onCancel: vi.fn(), onJoin: vi.fn() })
  expect(screen.getByRole('alert').textContent).not.toMatch(/connection|network|online|internet/i)
})

test('the pairing code stays first and the steps for the other computer follow it', () => {
  render(SyncPairingModal, { open: true, code: 'ABCDEFGHJK', phase: 'waiting', secondsLeft: 600, onClose: vi.fn(), onRetry: vi.fn(), onStart: vi.fn() })
  const code = screen.getByLabelText('Pairing code')
  const steps = screen.getByRole('list', { name: 'On the other computer' })
  expect(code.compareDocumentPosition(steps) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  expect([...steps.querySelectorAll('li')].map((item) => item.textContent)).toEqual([
    'Install Sesame and set it up.',
    'In Settings, under Sync, link it to the same Sesame account or server as this computer.',
    'Choose Join with a code and type this code.',
  ])
  expect(document.body.textContent?.replace(/\s+/g, ' ')).toContain('If the code runs out first, choose Show a new code here.')
  expect(document.body.textContent).toMatch(/expires in 10:00/)
})

test('a code that ran out says Sesame could not confirm a device was added, not that pairing could not start', async () => {
  const view = render(SyncPairingModal, { open: true, code: 'ABCDEFGHJK', phase: 'waiting', secondsLeft: 3, onClose: vi.fn(), onRetry: vi.fn(), onStart: vi.fn() })
  await view.rerender({ open: true, code: '', phase: 'idle', secondsLeft: 0, error: 'No device entered the code in time.', onClose: vi.fn(), onRetry: vi.fn(), onStart: vi.fn() })
  expect(screen.queryByText('Sesame could not start pairing.')).toBeNull()
  expect(screen.getByText('Sesame could not confirm that a device was added with that code. Close this window and check the devices list before you show a new code.')).toBeTruthy()
  expect(screen.queryByText('No device was added with that code.')).toBeNull()
  await view.rerender({ open: true, code: '', phase: 'starting', error: '', onClose: vi.fn(), onRetry: vi.fn() })
  await view.rerender({ open: true, code: '', phase: 'idle', error: 'Sesame could not reach the service.', onClose: vi.fn(), onRetry: vi.fn() })
  expect(screen.getByText('Sesame could not start pairing.')).toBeTruthy()
})
