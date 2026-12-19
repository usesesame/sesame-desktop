/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import BrowserPairing from './BrowserPairing.svelte'
import { manageBrowserPairing } from '../vault'

vi.mock('../vault', () => ({ manageBrowserPairing: vi.fn(async (action: string) => action === 'start' ? 'cancel:1' : '') }))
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
  expect(manageBrowserPairing).toHaveBeenLastCalledWith('cancel:1')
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

test('leaving before start completes closes only that enrollment', async () => {
  let finish!: (action: string) => void
  vi.mocked(manageBrowserPairing).mockReturnValueOnce(new Promise((resolve) => { finish = resolve }))
  const view = render(BrowserPairing)
  await click('Pair browser')
  view.unmount()
  finish('cancel:17')
  await vi.waitFor(() => expect(manageBrowserPairing).toHaveBeenLastCalledWith('cancel:17'))
})

test('completion restores the controls before the pairing window expires', async () => {
  vi.useFakeTimers()
  try {
    render(BrowserPairing)
    await click('Pair browser')
    expect(screen.getByText(/Compare the codes/)).toBeTruthy()
    await vi.advanceTimersByTimeAsync(1500)
    expect(screen.getByText('Pair browser')).toBeTruthy()
    expect(screen.getByText('Disconnect all')).toBeTruthy()
    expect(screen.getByText(/Check the extension/)).toBeTruthy()
    expect(manageBrowserPairing).toHaveBeenLastCalledWith('status')
    await vi.advanceTimersByTimeAsync(120_000)
    expect(manageBrowserPairing).toHaveBeenCalledTimes(2)
  } finally {
    vi.useRealTimers()
  }
})

test('a late status reply cannot end a newer enrollment', async () => {
  vi.useFakeTimers()
  try {
    let finish!: (token: string) => void
    render(BrowserPairing)
    await click('Pair browser')
    vi.mocked(manageBrowserPairing).mockReturnValueOnce(new Promise((resolve) => { finish = resolve }))
    await vi.advanceTimersByTimeAsync(1000)
    await click('Close pairing')
    vi.mocked(manageBrowserPairing).mockResolvedValueOnce('cancel:2')
    await click('Pair browser')
    finish('')
    await vi.advanceTimersByTimeAsync(0)
    expect(screen.getByText('Close pairing')).toBeTruthy()
    await click('Close pairing')
    expect(manageBrowserPairing).toHaveBeenLastCalledWith('cancel:2')
  } finally {
    vi.useRealTimers()
  }
})

test('a pairing completed between the last poll and the deadline is not reported as expired', async () => {
  vi.useFakeTimers()
  try {
    let active = true
    vi.mocked(manageBrowserPairing).mockImplementation(action =>
      Promise.resolve(action === 'start' || (action === 'status' && active) ? 'cancel:1' : ''))
    render(BrowserPairing)
    await click('Pair browser')
    await vi.advanceTimersByTimeAsync(119_500)
    expect(screen.getByText('Close pairing')).toBeTruthy()
    active = false
    await vi.advanceTimersByTimeAsync(500)
    expect(screen.queryByText(/expired/i)).toBeNull()
    expect(screen.getByText(/Check the extension/)).toBeTruthy()
    expect(screen.getByText('Pair browser')).toBeTruthy()
  } finally {
    vi.mocked(manageBrowserPairing).mockReset()
    vi.useRealTimers()
  }
})

test('expiry still closes the window if a status check stalls', async () => {
  vi.useFakeTimers()
  try {
    render(BrowserPairing)
    await click('Pair browser')
    vi.mocked(manageBrowserPairing).mockReturnValueOnce(new Promise(() => {}))
    await vi.advanceTimersByTimeAsync(120_000)
    expect(screen.getByText(/Check the extension/)).toBeTruthy()
    await click('Pair browser')
    expect(screen.queryByText(/Check the extension/)).toBeNull()
    await click('Close pairing')
    expect(screen.getByText('Pair browser')).toBeTruthy()
  } finally {
    vi.useRealTimers()
  }
})

test.each([
  ['a status reply', 1000],
  ['the deadline', 120_000],
] as const)('closing pairing shows no completion prompt when %s arrives first', async (_, delay) => {
  vi.useFakeTimers()
  try {
    render(BrowserPairing)
    await click('Pair browser')
    let finish!: (result: string) => void
    vi.mocked(manageBrowserPairing).mockReturnValueOnce(new Promise((resolve) => { finish = resolve }))
    if (delay === 120_000) vi.mocked(manageBrowserPairing).mockReturnValueOnce(new Promise(() => {}))
    await click('Close pairing')
    expect(manageBrowserPairing).toHaveBeenLastCalledWith('cancel:1')
    await vi.advanceTimersByTimeAsync(delay)
    const promptWhileClosing = screen.queryByText(/Check the extension/)
    finish('')
    await vi.advanceTimersByTimeAsync(0)
    expect(screen.getByText('Pair browser')).toBeTruthy()
    expect(screen.queryByText(/Check the extension/)).toBeNull()
    expect(promptWhileClosing).toBeNull()
  } finally {
    vi.useRealTimers()
  }
})

test('a failed close leaves the pairing available for retry', async () => {
  render(BrowserPairing)
  await click('Pair browser')
  vi.mocked(manageBrowserPairing).mockRejectedValueOnce(new Error('Unlock Sesame first.'))
  await click('Close pairing')
  expect(await screen.findByText(/Unlock Sesame first/)).toBeTruthy()
  await click('Close pairing')
  expect(manageBrowserPairing).toHaveBeenLastCalledWith('cancel:1')
  expect(screen.getByText('Pair browser')).toBeTruthy()
  expect(screen.queryByText(/Unlock Sesame first/)).toBeNull()
})
