/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { tick } from 'svelte'
import { afterEach, expect, test, vi } from 'vitest'
import TrashView from './TrashView.svelte'

const now = Math.floor(Date.now() / 1000)
const card = { id: 'fictional-card', kind: 'card', deletedAt: now - 60 }
const wifi = { id: 'fictional-wifi', kind: 'wifi_network', deletedAt: now - 30 }

afterEach(() => cleanup())

function props(overrides: Record<string, unknown> = {}) {
  return {
    items: [card, wifi],
    onPreview: vi.fn(),
    onCancelPreview: vi.fn(),
    onRestore: vi.fn(),
    onDeleteForever: vi.fn(),
    onEmptyTrash: vi.fn(),
    ...overrides,
  }
}

test('rows name the kind in words and hand the right entry to each action', async () => {
  const view = props()
  render(TrashView, { props: view })

  expect(screen.getByText('Deleted card')).toBeTruthy()
  expect(screen.getByText('Deleted Wi-Fi network')).toBeTruthy()
  await fireEvent.click(screen.getByRole('button', { name: 'Delete this Wi-Fi network for good' }))
  expect(view.onDeleteForever).toHaveBeenCalledWith(wifi)
  await fireEvent.click(screen.getByRole('button', { name: 'Empty trash' }))
  expect(view.onEmptyTrash).toHaveBeenCalledWith([card, wifi])
})

test('after a purge removes the focused row, focus stays in Trash', async () => {
  const component = render(TrashView, { props: props({ purging: true }) })
  const trigger = screen.getByRole('button', { name: 'Delete this card for good' })
  trigger.focus()

  await component.rerender({ items: [wifi], purging: false })
  await tick()
  await tick()

  expect(document.querySelector('.trash-list')?.contains(document.activeElement)).toBe(true)
})

test('a failed purge with its dialog still open leaves focus alone', async () => {
  const component = render(TrashView, { props: props({ purging: true }) })
  const shell = document.createElement('div')
  shell.setAttribute('data-modal-shell', '')
  document.body.appendChild(shell)
  ;(document.activeElement as HTMLElement | null)?.blur()

  await component.rerender({ purging: false })
  await tick()
  await tick()

  expect(document.activeElement).toBe(document.body)
  shell.remove()
})

test('after the trash is emptied, focus lands on the Trash view', async () => {
  const component = render(TrashView, { props: props({ purging: true }) })
  screen.getByRole('button', { name: 'Empty trash' }).focus()

  await component.rerender({ items: [], purging: false })
  await tick()
  await tick()

  expect(document.activeElement).toBe(document.querySelector('.trash-view'))
})
