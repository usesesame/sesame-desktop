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

    const first = screen.getByRole('menuitem', { name: 'Copy username' })
    const second = screen.getByRole('menuitem', { name: 'Copy password' })
    const last = screen.getByRole('menuitem', { name: 'Delete Login' })

    await waitFor(() => expect(document.activeElement).toBe(first))

    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(second)

    await fireEvent.keyDown(document.activeElement!, { key: 'End' })
    expect(document.activeElement).toBe(last)

    await fireEvent.keyDown(document.activeElement!, { key: 'Home' })
    expect(document.activeElement).toBe(first)

    await fireEvent.keyDown(document.activeElement!, { key: 'End' })
    expect(document.activeElement).toBe(last)

    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowDown' })
    expect(document.activeElement).toBe(first)

    await fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
    expect(onClose).toHaveBeenCalledOnce()
  })

  it('opens and closes the folder submenu with ArrowRight, ArrowLeft, and Escape without dismissing the parent menu', async () => {
    const { onClose, onMove } = renderMenu()

    const folderTrigger = screen.getByRole('menuitem', { name: 'Move to folder' })
    expect(folderTrigger.hasAttribute('aria-controls')).toBe(false)
    folderTrigger.focus()

    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' })
    const workOption = await screen.findByRole('menuitemradio', { name: 'Work' })
    expect(folderTrigger.getAttribute('aria-controls')).toBe(screen.getByRole('menu', { name: 'Folders' }).id)
    const homeOption = screen.getByRole('menuitemradio', { name: 'Home' })
    expect(workOption.getAttribute('aria-checked')).toBe('true')
    expect(homeOption.getAttribute('aria-checked')).toBe('false')
    expect(screen.queryByRole('menuitem', { name: 'Delete Login' })).toBeNull()
    expect(document.activeElement).toBe(workOption)

    const outer = vi.fn()
    window.addEventListener('keydown', outer)
    await fireEvent.keyDown(workOption, { key: 'Escape' })
    window.removeEventListener('keydown', outer)
    expect(outer).not.toHaveBeenCalled()
    await waitFor(() => expect(screen.queryByRole('menu', { name: 'Folders' })).toBeNull())
    expect(document.activeElement).toBe(folderTrigger)
    expect(onClose).not.toHaveBeenCalled()

    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' })
    const homeAgain = await screen.findByRole('menuitemradio', { name: 'Home' })
    await fireEvent.click(homeAgain)
    expect(onMove).toHaveBeenCalledWith('folder-home')

    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowLeft' })
    await waitFor(() => expect(screen.queryByRole('menu', { name: 'Folders' })).toBeNull())
    expect(document.activeElement).toBe(folderTrigger)
  })
})

it('groups copy actions and shows the folder alongside the site', async () => {
  const copy = vi.fn()
  renderMenu({ onCopyPassword: copy })
  expect(screen.getByRole('group', { name: 'Copy' })).toBeTruthy()
  expect(screen.getByText('Work')).toBeTruthy()
  await fireEvent.click(screen.getByRole('menuitem', { name: 'Copy password' }))
  expect(copy).toHaveBeenCalledOnce()
})

it('allows pointer users to step back from folders without dismissing the menu', async () => {
  const { onClose, onMove } = renderMenu({ kind: 'card' })
  expect(screen.queryByRole('group', { name: 'Copy' })).toBeNull()
  const move = screen.getByRole('menuitem', { name: 'Move to folder' })
  await fireEvent.click(move)
  await fireEvent.click(screen.getByRole('menuitem', { name: 'Back to actions' }))
  expect(document.activeElement).toBe(move)
  expect(onMove).not.toHaveBeenCalled()
  expect(onClose).not.toHaveBeenCalled()
})

it('moves sideways within copy choices without sending a copy command', async () => {
  const copy = vi.fn()
  renderMenu({ onCopyUsername: copy, onCopyPassword: copy, onCopyEmail: copy })
  const username = screen.getByRole('menuitem', { name: 'Copy username' })
  await waitFor(() => expect(document.activeElement).toBe(username))
  await fireEvent.keyDown(username, { key: 'ArrowLeft' })
  expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Copy email' }))
  await fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' })
  expect(document.activeElement).toBe(username)
  expect(copy).not.toHaveBeenCalled()
})

it('keeps copy, navigation and editing disabled while busy', () => {
  renderMenu({ working: true })
  for (const button of screen.getAllByRole('menuitem')) expect(button.hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('menuitemcheckbox').hasAttribute('disabled')).toBe(true)
})

it('focuses a busy menu so Escape can close it without activating an action', async () => {
  const trigger = document.body.appendChild(document.createElement('button'))
  trigger.focus()
  const { onClose, onMove } = renderMenu({ working: true })
  const menu = screen.getByRole('menu')
  await waitFor(() => expect(document.activeElement === menu).toBe(true))
  await fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
  expect(onClose).toHaveBeenCalledOnce()
  expect(onMove).not.toHaveBeenCalled()
})
