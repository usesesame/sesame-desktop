/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import ConfirmPurgeTrashModal from './ConfirmPurgeTrashModal.svelte'

const card = { id: 'fictional-card', kind: 'card', deletedAt: 1_796_000_000 }
const note = { id: 'fictional-note', kind: 'secure_note', deletedAt: 1_796_000_100 }

beforeEach(() => {
  const root = document.createElement('div')
  root.id = 'app'
  document.body.appendChild(root)
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

test('names the previewed item and says older copies may still have it', () => {
  render(ConfirmPurgeTrashModal, { props: {
    target: { scope: 'one', id: card.id, deletedAt: card.deletedAt, name: 'Fictional travel card' },
    onCancel: vi.fn(),
    onConfirm: vi.fn(),
  } })

  expect(screen.getByRole('heading').textContent).toBe('Delete Fictional travel card for good?')
  expect(screen.getByText(/Older backups and synced copies may still have it/)).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Delete for good' })).toBeTruthy()
})

test('falls back to a plain heading when the item was not previewed', () => {
  render(ConfirmPurgeTrashModal, { props: {
    target: { scope: 'one', id: card.id, deletedAt: card.deletedAt, name: '' },
    onCancel: vi.fn(),
    onConfirm: vi.fn(),
  } })

  expect(screen.getByRole('heading').textContent).toBe('Delete this item for good?')
})

test('counts the entries the person saw and uses the singular for one', async () => {
  const view = render(ConfirmPurgeTrashModal, { props: {
    target: { scope: 'all', entries: [card, note] },
    onCancel: vi.fn(),
    onConfirm: vi.fn(),
  } })
  expect(screen.getByText(/All 2 items will be gone for good/)).toBeTruthy()

  await view.rerender({ target: { scope: 'all', entries: [card] } })
  expect(screen.getByText(/You can't restore it after this/)).toBeTruthy()
  expect(screen.queryByText(/All .* items/)).toBeNull()
})

test('disables both buttons while the purge runs and keeps the dialog open on Escape', async () => {
  const onCancel = vi.fn()
  render(ConfirmPurgeTrashModal, { props: { target: { scope: 'all', entries: [card] }, purging: true, onCancel, onConfirm: vi.fn() } })

  expect((screen.getByRole('button', { name: 'Deleting…' }) as HTMLButtonElement).disabled).toBe(true)
  expect((screen.getByRole('button', { name: 'Cancel' }) as HTMLButtonElement).disabled).toBe(true)
  await fireEvent.keyDown(window, { key: 'Escape' })
  expect(onCancel).not.toHaveBeenCalled()
})
