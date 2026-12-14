/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import EntryContextMenu from './EntryContextMenu.svelte'

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

function renderMenu(overrides: Record<string, unknown> = {}) {
  const onClose = vi.fn()
  const onMove = vi.fn()
  render(EntryContextMenu, {
    props: {
      entry: {
        id: 'fictional-login-1',
        title: 'Northwind',
        site: 'northwind.example',
        initials: 'NW',
        folderId: 'folder-work',
        folder: 'Work',
        favourite: false,
        issueKinds: [],
      },
      folders: [
        { id: 'folder-work', name: 'Work' },
        { id: 'folder-home', name: 'Home' },
      ],
      onClose,
      onOpen: vi.fn(),
      onCopyUsername: vi.fn(),
      onCopyEmail: vi.fn(),
      onCopyPassword: vi.fn(),
      onEdit: vi.fn(),
      onDelete: vi.fn(),
      onMove,
      onNewFolder: vi.fn(),
      onToggleFavourite: vi.fn(),
      ...overrides,
    },
  })
  return { onClose, onMove }
}

describe('EntryContextMenu', () => {
  it('navigates items with arrow, Home, and End keys and closes on Escape', async () => {
    const { onClose } = renderMenu()

    const first = screen.getByRole('menuitem', { name: 'Open site' })
    const second = screen.getByRole('menuitem', { name: 'Copy username' })
    const last = screen.getByRole('menuitem', { name: 'Delete Login' })

    await waitFor(() => expect(document.activeElement).toBe(first))

    await fireEvent.keyDown(window, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(second)

    await fireEvent.keyDown(window, { key: 'End' })
    expect(document.activeElement).toBe(last)

    await fireEvent.keyDown(window, { key: 'Home' })
    expect(document.activeElement).toBe(first)

    await fireEvent.keyDown(window, { key: 'End' })
    expect(document.activeElement).toBe(last)

    await fireEvent.keyDown(window, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(first)

    await fireEvent.keyDown(window, { key: 'Escape' })
    expect(onClose).toHaveBeenCalledOnce()
  })

  it('opens and closes the folder submenu with ArrowRight, ArrowLeft, and Escape without dismissing the parent menu', async () => {
    const { onClose, onMove } = renderMenu()

    const folderTrigger = screen.getByRole('menuitem', { name: 'Move to folder' })
    folderTrigger.focus()

    await fireEvent.keyDown(window, { key: 'ArrowRight' })
    const workOption = await screen.findByRole('menuitemradio', { name: 'Work' })
    const homeOption = screen.getByRole('menuitemradio', { name: 'Home' })
    expect(workOption.getAttribute('aria-checked')).toBe('true')
    expect(homeOption.getAttribute('aria-checked')).toBe('false')
    expect(document.activeElement).toBe(workOption)

    await fireEvent.keyDown(window, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('menu', { name: 'Folders' })).toBeNull())
    expect(document.activeElement).toBe(folderTrigger)
    expect(onClose).not.toHaveBeenCalled()

    await fireEvent.keyDown(window, { key: 'ArrowRight' })
    const homeAgain = await screen.findByRole('menuitemradio', { name: 'Home' })
    await fireEvent.click(homeAgain)
    expect(onMove).toHaveBeenCalledWith('folder-home')

    await fireEvent.keyDown(window, { key: 'ArrowLeft' })
    await waitFor(() => expect(screen.queryByRole('menu', { name: 'Folders' })).toBeNull())
    expect(document.activeElement).toBe(folderTrigger)
  })
})
