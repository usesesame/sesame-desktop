/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import HistoryView from './HistoryView.svelte'

afterEach(() => cleanup())

test('History shows the saved version count and requires a preview before restoring', async () => {
  const props = {
    items: [{ id: 'version-a', itemId: 'item-a', kind: 'login', capturedAt: 100, changed: ['title'], operation: 'edit' }],
    onPreview: vi.fn(), onCancelPreview: vi.fn(), onRestore: vi.fn(),
  }
  const view = render(HistoryView, { props } as never)
  expect(screen.getByText('1 saved version')).toBeTruthy()
  await fireEvent.click(screen.getByRole('button', { name: /Removed login/ }))
  await fireEvent.click(screen.getByRole('button', { name: /Preview this login/ }))
  expect(props.onPreview).toHaveBeenCalledWith('version-a')
  expect(screen.queryByRole('button', { name: 'Restore this version' })).toBeNull()
  await view.rerender({ previewId: 'version-a', preview: { title: 'Northwind', detail: 'north.example' } } as never)
  await fireEvent.click(screen.getByRole('button', { name: 'Restore this version' }))
  expect(props.onRestore).toHaveBeenCalledWith('version-a')
})
