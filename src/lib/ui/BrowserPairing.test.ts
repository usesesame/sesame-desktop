/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import BrowserPairing from './BrowserPairing.svelte'
import { manageBrowserPairing } from '../vault'

vi.mock('../vault', () => ({ manageBrowserPairing: vi.fn(async () => {}) }))
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

function click(name: string) {
  return fireEvent.click(screen.getByRole('button', { name }))
}

test('pairing starts only on request and closes on leaving settings', async () => {
  const view = render(BrowserPairing)
  expect(manageBrowserPairing).not.toHaveBeenCalled()
  await click('Pair browser')
  expect(await screen.findByText(/Compare the codes/)).toBeTruthy()
  expect(manageBrowserPairing).toHaveBeenCalledWith('start')
  view.unmount()
  expect(manageBrowserPairing).toHaveBeenLastCalledWith('cancel')
})

test('disconnecting all browsers takes confirmation and permits cancellation', async () => {
  render(BrowserPairing)
  await click('Disconnect all')
  await click('Cancel')
  expect(manageBrowserPairing).not.toHaveBeenCalled()
  await click('Disconnect all')
  await click('Disconnect all')
  expect(await screen.findByText(/have been disconnected/)).toBeTruthy()
  expect(manageBrowserPairing).toHaveBeenCalledExactlyOnceWith('forget')
})

test('a refused attempt leaves pairing closed', async () => {
  vi.mocked(manageBrowserPairing).mockRejectedValueOnce(new Error('Unlock Sesame first.'))
  render(BrowserPairing)
  await click('Pair browser')
  expect(await screen.findByText(/Unlock Sesame first/)).toBeTruthy()
  expect(screen.queryByText('Close pairing')).toBeNull()
})
