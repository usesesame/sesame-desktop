/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { platformCapabilities } from '../platform'
import type { PlatformCapabilities } from '../types'
import WelcomeScreen from './WelcomeScreen.svelte'

const linux = (overrides: Partial<PlatformCapabilities> = {}): PlatformCapabilities => ({
  os: 'linux',
  pinUnlock: false,
  biometricUnlock: false,
  autoType: false,
  browserIntegration: false,
  sessionAutoLock: false,
  systemIdle: false,
  screenLockMonitoring: false,
  quickAccessShortcut: false,
  accountLinking: false,
  desktopUpdates: false,
  windowControls: false,
  ...overrides,
})

beforeEach(() => {
  platformCapabilities.set(linux())
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

function renderWelcome(overrides: Record<string, unknown> = {}) {
  const onStart = vi.fn()
  const onRestoreBackup = vi.fn()
  render(WelcomeScreen, { props: { onStart, onRestoreBackup, ...overrides } } as never)
  return { onStart, onRestoreBackup }
}

test('start setup and restore from a backup each call their handler', async () => {
  const { onStart, onRestoreBackup } = renderWelcome()

  await fireEvent.click(screen.getByRole('button', { name: 'Start setup' }))
  expect(onStart).toHaveBeenCalledTimes(1)
  expect(onRestoreBackup).not.toHaveBeenCalled()

  await fireEvent.click(screen.getByRole('button', { name: 'Restore from a backup' }))
  expect(onRestoreBackup).toHaveBeenCalledTimes(1)
})

test('a failed restore is announced instead of leaving the screen silent', () => {
  renderWelcome({ errorMessage: 'That backup could not be read. Keep the file and try again.' })

  expect(screen.getByRole('alert').textContent).toBe('That backup could not be read. Keep the file and try again.')
})

test('the heading receives focus on arrival', async () => {
  renderWelcome()
  await vi.waitFor(() => expect(document.activeElement).toBe(screen.getByRole('heading', { name: 'Welcome to Sesame' })))
})

test('the PIN step appears only when the platform offers an everyday unlock', () => {
  renderWelcome()
  expect(screen.queryByText(/Pick a PIN/)).toBeNull()

  cleanup()
  platformCapabilities.set(linux({ pinUnlock: true }))
  renderWelcome()
  expect(screen.getByText('Pick a PIN for everyday unlock.')).toBeTruthy()
})

test('Windows Hello is named when the platform has it', () => {
  platformCapabilities.set(linux({ pinUnlock: true, biometricUnlock: true }))
  renderWelcome()
  expect(screen.getByText('Pick a PIN or Windows Hello for everyday unlock.')).toBeTruthy()
})

test('someone who already uses Sesame elsewhere learns to set up here and join from Settings', () => {
  renderWelcome()
  const line = screen.getByText(/Already use Sync/)
  expect(line.textContent).toContain('Finish setup, then open Sync in Settings to replace this vault with your synced one.')
  expect(screen.getAllByRole('button').map((button) => button.textContent?.trim())).toEqual(['Start setup', 'Restore from a backup'])
})

test('the welcome explains local storage and offers only available setup choices', () => {
  renderWelcome()
  expect(screen.getAllByRole('listitem')).toHaveLength(2)
  expect(document.querySelector('#welcome-description')?.textContent).toContain('on this computer unless you turn on Sync')
  cleanup()
  platformCapabilities.set(linux({ pinUnlock: true }))
  renderWelcome()
  expect(screen.getAllByRole('listitem')).toHaveLength(3)
  expect(screen.getByText(/Pick a PIN/)).toBeTruthy()
})

test('the opening artwork is decorative and setup can start immediately', async () => {
  const { onStart } = renderWelcome()
  const scene = screen.getByRole('main').querySelector('.opening-scene')
  expect(scene?.getAttribute('aria-hidden')).toBe('true')
  expect(scene?.getAttribute('focusable')).toBe('false')
  expect(scene?.classList.contains('arriving')).toBe(true)
  await fireEvent.click(screen.getByRole('button', { name: 'Start setup' }))
  expect(onStart).toHaveBeenCalledOnce()
  cleanup()
  expect(scene?.isConnected).toBe(false)
})
