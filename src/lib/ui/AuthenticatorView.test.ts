/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import { copyTotpCode, listTotpCodes } from '../vault'
import { loadWebsiteIcon } from '../website-icons'
import AuthenticatorView from './AuthenticatorView.svelte'

vi.mock('../vault', () => ({ listTotpCodes: vi.fn(), copyTotpCode: vi.fn() }))
vi.mock('../website-icons', () => ({ loadWebsiteIcon: vi.fn().mockResolvedValue('') }))

afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})

function show(siteIconsEnabled = false) {
  const onOpenImport = vi.fn()
  const view = render(AuthenticatorView, { props: { onOpenImport, siteIconsEnabled } } as never)
  return { view, onOpenImport }
}

const examples = [
  { id: 'a', title: 'Northwind', initials: 'NW', site: 'north.example', code: '000000', remaining: 20, period: 30 },
  { id: 'b', title: 'Contoso', initials: 'CO', site: 'studio.example', code: '00000000', remaining: 4, period: 30 },
]

test('filtering keeps the selected code identity and respects the icon preference', async () => {
  vi.mocked(listTotpCodes).mockResolvedValueOnce(examples)
  const { view } = show()
  const input = await screen.findByRole('searchbox')
  expect(loadWebsiteIcon).not.toHaveBeenCalled()
  await fireEvent.input(input, { target: { value: 'studio' } })
  expect(screen.queryByText('Northwind')).toBeNull()
  const button = screen.getByRole('button', { name: /Copy code for Contoso/ })
  expect(button.querySelector('.expiring')).toBeTruthy()
  vi.mocked(copyTotpCode).mockRejectedValueOnce(new Error('Unavailable'))
  await fireEvent.click(button)
  expect(copyTotpCode).toHaveBeenCalledWith('b')
  expect(await screen.findByRole('alert')).toBeTruthy()
  await fireEvent.click(button)
  expect(await screen.findByText('Copied')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
  await view.rerender({ siteIconsEnabled: true })
  await waitFor(() => expect(loadWebsiteIcon).toHaveBeenCalledWith('studio.example'))
  expect(screen.getByText('CO')).toBeTruthy()
  await fireEvent.input(input, { target: { value: 'missing' } })
  expect(screen.getByText('No code matches that search.')).toBeTruthy()
  expect(button.isConnected).toBe(false)
})

test('the empty view offers import only after a successful read', async () => {
  vi.mocked(listTotpCodes).mockResolvedValueOnce([])
  const { onOpenImport } = show()
  await fireEvent.click(await screen.findByRole('button', { name: 'Import codes' }))
  expect(onOpenImport).toHaveBeenCalledOnce()
  cleanup()
  vi.mocked(listTotpCodes).mockRejectedValueOnce(new Error('Unavailable'))
  show()
  expect(await screen.findByRole('alert')).toBeTruthy()
  expect(screen.queryByRole('button')).toBeNull()
})
