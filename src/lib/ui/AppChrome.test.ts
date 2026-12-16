/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import AppChrome from './AppChrome.svelte'
import Sidebar from './Sidebar.svelte'

vi.mock('../vault', () => ({ controlWindow: vi.fn() }))

afterEach(() => cleanup())

test('the window bar says Local vault when the vault is not synced', () => {
  render(AppChrome, {})
  expect(screen.getByText('Local vault')).toBeTruthy()
  expect(document.querySelector('.chrome-sync-dot')).toBeNull()
})

test('the window bar names the synced vault and its status, with a dot that carries the state', () => {
  render(AppChrome, { syncStatusLabel: 'Synced vault · Syncing…', syncTone: 'busy' })
  const status = screen.getByRole('status')
  expect(status.textContent).toContain('Synced vault · Syncing…')
  expect(status.querySelector('.chrome-sync-dot.busy')).toBeTruthy()
  expect(screen.queryByText('Local vault')).toBeNull()
})

test('a warning status gets the warning dot', () => {
  render(AppChrome, { syncStatusLabel: 'Synced vault · Offline, will retry', syncTone: 'warn' })
  expect(document.querySelector('.chrome-sync-dot.warn')).toBeTruthy()
})

test('a stop the person must act on is a button that opens Sync settings', async () => {
  const onOpenSync = vi.fn()
  render(AppChrome, { syncStatusLabel: 'Synced vault · Two devices changed this vault', syncTone: 'warn', syncAction: true, onOpenSync })
  const button = screen.getByRole('button', { name: 'Synced vault · Two devices changed this vault. Open Sync settings' })
  expect(button.getAttribute('type')).toBe('button')
  expect(button.querySelector('.chrome-sync-dot.warn')).toBeTruthy()
  button.click()
  expect(onOpenSync).toHaveBeenCalledTimes(1)
  expect(screen.getByRole('status').textContent).toContain('Two devices changed this vault')
})

test('an ordinary status stays plain text with no button', () => {
  render(AppChrome, { syncStatusLabel: 'Synced vault · Up to date', syncTone: 'ok' })
  expect(screen.queryByRole('button', { name: /Open Sync settings/ })).toBeNull()
})

test('the sidebar groups the delay with Lock vault and leaves vault and build details elsewhere', async () => {
  const onLock = vi.fn()
  render(Sidebar, { navigation: [], activeView: 'vault', autoLockMinutes: 15, onNavigate: vi.fn(), onLock })
  const lock = screen.getByRole('button', { name: 'Lock vault', description: 'Auto-lock after 15 min' })
  expect(screen.queryByText('Local vault')).toBeNull()
  expect(screen.queryByText('Sesame desktop')).toBeNull()
  await fireEvent.click(lock)
  expect(onLock).toHaveBeenCalledOnce()
})

test('the sidebar footer names the update state and opens About Sesame', async () => {
  const onOpenAbout = vi.fn()
  const props = { navigation: [], activeView: 'vault' as const, autoLockMinutes: 5, onNavigate: vi.fn(), onLock: vi.fn(), onOpenAbout }
  const { unmount } = render(Sidebar, { ...props, updateFooter: 'Update available', updateAttention: true })
  await fireEvent.click(screen.getByRole('button', { name: 'Update available' }))
  expect(onOpenAbout).toHaveBeenCalledTimes(1)
  unmount()
  render(Sidebar, { ...props })
  expect(screen.queryByRole('button', { name: /Update|Up to date|Could not check/ })).toBeNull()
})

test('the Settings icon says it needs attention and shows a dot in the narrow rail', () => {
  const props = { navigation: [{ label: '', items: [{ id: 'settings' as const, label: 'Settings', icon: 'settings' }] }], activeView: 'vault' as const, autoLockMinutes: 5, onNavigate: vi.fn(), onLock: vi.fn() }
  const { unmount } = render(Sidebar, { ...props, attentionViews: ['settings'] })
  expect(screen.getByRole('button', { name: 'Settings, needs attention' })).toBeTruthy()
  expect(document.querySelector('.nav-attention')).not.toBeNull()
  unmount()
  render(Sidebar, { ...props })
  expect(screen.getByRole('button', { name: 'Settings' })).toBeTruthy()
  expect(document.querySelector('.nav-attention')).toBeNull()
})
