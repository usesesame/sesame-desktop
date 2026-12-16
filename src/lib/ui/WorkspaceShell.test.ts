/* @vitest-environment jsdom */
import { cleanup, fireEvent, render } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { APP_STORES, createAppStores } from '../stores/app-stores'
import type { LoginCard, VaultSnapshot } from '../types'
import WorkspaceShell from './WorkspaceShell.svelte'

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

beforeEach(() => {
  if (!document.getElementById('app')) {
    const root = document.createElement('div')
    root.id = 'app'
    document.body.appendChild(root)
  }
})

function loginCard(overrides: Partial<LoginCard> = {}): LoginCard {
  return { id: 'login-a', title: 'Northwind', site: '', initials: 'N', hasPassword: true, favourite: false, ...overrides } as LoginCard
}

function renderShell(overrides: Record<string, unknown> = {}, stores = createAppStores()) {
  stores.vault.patch({
    status: { exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false, revision: 1 },
  })
  const props = {
    navigation: [],
    onNavigate: vi.fn(),
    onLock: vi.fn(),
    onDismissNotice: vi.fn(),
    onDismissError: vi.fn(),
    onFocusResults: vi.fn(),
    onCopyTotp: vi.fn(),
    onOpenSelectedSite: vi.fn(),
    canUseItemShortcut: () => true,
    onCopyPassword: vi.fn(),
    onCopyUsername: vi.fn(),
    onCopySelectedItem: vi.fn(),
    onEditSelected: vi.fn(),
    ...overrides,
  }
  const rendered = render(WorkspaceShell, {
    props,
    context: new Map([[APP_STORES, stores]]),
  } as never)
  return { rendered, stores, props }
}

test('Ctrl T copies the one-time code only when the selected login has one', async () => {
  const { props, stores } = renderShell()
  await fireEvent.keyDown(document.body, { key: 't', ctrlKey: true })
  expect(props.onCopyTotp).not.toHaveBeenCalled()

  stores.vault.patch({ loginCard: loginCard({ totpCode: '123456' }) })
  await fireEvent.keyDown(document.body, { key: 't', ctrlKey: true })
  expect(props.onCopyTotp).toHaveBeenCalledOnce()
})

test('Ctrl O opens the selected site only when the login has a url', async () => {
  const { props, stores } = renderShell()
  await fireEvent.keyDown(document.body, { key: 'o', ctrlKey: true })
  expect(props.onOpenSelectedSite).not.toHaveBeenCalled()

  stores.vault.patch({ loginCard: loginCard({ url: 'https://northwind.example' }) })
  await fireEvent.keyDown(document.body, { key: 'o', ctrlKey: true })
  expect(props.onOpenSelectedSite).toHaveBeenCalledOnce()
})

test('Ctrl J jumps to the search results from inside the search field', async () => {
  const { props } = renderShell()
  const input = document.createElement('input')
  document.body.appendChild(input)

  await fireEvent.keyDown(input, { key: 'j', ctrlKey: true })

  expect(props.onFocusResults).toHaveBeenCalledOnce()
})

test('Ctrl J stays quiet while the vault is locked or another view is open', async () => {
  const stores = createAppStores()
  const { props } = renderShell({}, stores)
  stores.vault.patch({ status: { exists: true, unlocked: false, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false, revision: 1 } })
  await fireEvent.keyDown(document.body, { key: 'j', ctrlKey: true })
  expect(props.onFocusResults).not.toHaveBeenCalled()

  stores.vault.patch({ status: { exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false, revision: 1 } })
  stores.selection.patch({ activeView: 'settings' })
  await fireEvent.keyDown(document.body, { key: 'j', ctrlKey: true })
  expect(props.onFocusResults).not.toHaveBeenCalled()
})

test('Ctrl C copies the password of the open login', async () => {
  const { props, stores } = renderShell()
  stores.vault.patch({ loginCard: loginCard() })
  await fireEvent.keyDown(document.body, { key: 'c', ctrlKey: true })
  expect(props.onCopyPassword).toHaveBeenCalledOnce()
})

test('Ctrl C leaves text the person has selected to the ordinary copy instead of replacing the clipboard with the password', async () => {
  const { props, stores } = renderShell()
  stores.vault.patch({ loginCard: loginCard() })
  const note = document.createElement('p')
  note.textContent = 'A line from the notes that I want to copy'
  document.body.appendChild(note)
  const range = document.createRange()
  range.selectNodeContents(note)
  window.getSelection()?.removeAllRanges()
  window.getSelection()?.addRange(range)
  const event = new KeyboardEvent('keydown', { key: 'c', ctrlKey: true, bubbles: true, cancelable: true })
  document.body.dispatchEvent(event)
  expect(props.onCopyPassword).not.toHaveBeenCalled()
  expect(event.defaultPrevented).toBe(false)
  window.getSelection()?.removeAllRanges()
})

test('Ctrl C and Ctrl E work on a selected card, not only on logins', async () => {
  const { props, stores } = renderShell()
  stores.selection.patch({ activeView: 'vault' })
  await fireEvent.keyDown(document.body, { key: 'c', ctrlKey: true })
  await fireEvent.keyDown(document.body, { key: 'e', ctrlKey: true })
  expect(props.onCopySelectedItem).not.toHaveBeenCalled()
  expect(props.onEditSelected).not.toHaveBeenCalled()

  stores.selection.patch({ activeItemId: 'card-a', activeItemKind: 'card' })
  await fireEvent.keyDown(document.body, { key: 'c', ctrlKey: true })
  await fireEvent.keyDown(document.body, { key: 'e', ctrlKey: true })
  expect(props.onCopySelectedItem).toHaveBeenCalledOnce()
  expect(props.onEditSelected).toHaveBeenCalledOnce()
  expect(props.onCopyPassword).not.toHaveBeenCalled()
})

test('Ctrl Shift C copies nothing from a card, and Ctrl C leaves selected text alone', async () => {
  const { props, stores } = renderShell()
  stores.selection.patch({ activeView: 'vault', activeItemId: 'card-a', activeItemKind: 'card' })
  await fireEvent.keyDown(document.body, { key: 'c', ctrlKey: true, shiftKey: true })
  expect(props.onCopySelectedItem).not.toHaveBeenCalled()
  expect(props.onCopyUsername).not.toHaveBeenCalled()

  const text = document.createElement('p')
  text.textContent = 'Fictional selected text'
  document.body.appendChild(text)
  window.getSelection()?.selectAllChildren(text)
  await fireEvent.keyDown(document.body, { key: 'c', ctrlKey: true })
  expect(props.onCopySelectedItem).not.toHaveBeenCalled()
  window.getSelection()?.removeAllRanges()
})

test('Ctrl C on a selected login still copies the login password', async () => {
  const { props, stores } = renderShell()
  stores.selection.patch({ activeView: 'vault', activeItemId: 'login-a', activeItemKind: 'login' })
  stores.vault.patch({ loginCard: loginCard() })
  await fireEvent.keyDown(document.body, { key: 'c', ctrlKey: true })
  expect(props.onCopyPassword).toHaveBeenCalledOnce()
  expect(props.onCopySelectedItem).not.toHaveBeenCalled()
})

test('the Security destination reports the actual finding count and keeps its action', async () => {
  const stores = createAppStores()
  stores.vault.patch({ snapshot: { security: { needsAttention: 2 } } as VaultSnapshot })
  const { rendered, props } = renderShell({ navigation: [{ items: [{ id: 'security', label: 'Security', icon: 'shield-alert' }] }] }, stores)
  await fireEvent.click(rendered.getByRole('button', { name: 'Security, 2 findings' }))
  expect(props.onNavigate).toHaveBeenCalledWith('security')
  stores.vault.patch({ snapshot: null })
  expect(await rendered.findByRole('button', { name: 'Security' })).toBeTruthy()
})

test('rapid navigation updates the current button immediately and reuses one decorative highlight', async () => {
  const stores = createAppStores()
  const items = [
    { id: 'vault', label: 'Vault', icon: 'vault' },
    { id: 'tools', label: 'Tools', icon: 'key' },
    { id: 'settings', label: 'Settings', icon: 'settings' },
  ] as const
  const { rendered } = renderShell({
    navigation: [{ items }],
    onNavigate: (activeView: typeof items[number]['id']) => stores.selection.patch({ activeView }),
  }, stores)
  const nav = rendered.getByRole('navigation', { name: 'Primary navigation' })
  const marker = nav.querySelector('.segment-marker')
  expect(marker?.getAttribute('aria-hidden')).toBe('true')
  for (const name of ['Settings', 'Vault', 'Tools']) {
    const button = rendered.getByRole('button', { name })
    await fireEvent.click(button)
    expect(nav.querySelectorAll('[aria-current="page"]')).toHaveLength(1)
    expect(nav.querySelector('[aria-current="page"]')).toBe(button)
    expect(button.classList.contains('active')).toBe(true)
    expect(nav.querySelectorAll('.segment-marker')).toHaveLength(1)
    expect(nav.querySelector('.segment-marker')).toBe(marker)
  }
})

test('all non-vault destinations use the shared workspace, including duplicate review', async () => {
  const { rendered, stores } = renderShell()
  const workspace = rendered.container.querySelector('.workspace')!
  for (const activeView of ['authenticator', 'security', 'tools', 'backups', 'activity', 'history', 'trash', 'settings'] as const) {
    stores.selection.patch({ activeView })
    await Promise.resolve()
    expect(workspace.classList.contains('utility-workspace'), activeView).toBe(true)
    expect(workspace.classList.contains('vault-workspace')).toBe(false)
  }
  stores.selection.patch({ activeView: 'security' })
  await rendered.rerender({ duplicateReviewOpen: true })
  expect(workspace.matches('.utility-workspace.cleanup-workspace')).toBe(true)
  stores.selection.patch({ activeView: 'vault' })
  await Promise.resolve()
  expect(workspace.matches('.vault-workspace:not(.utility-workspace)')).toBe(true)
})

test('Ctrl K searches all items from the vault search field and respects key capture', async () => {
  const onOpenSearch = vi.fn()
  renderShell({ onOpenSearch })
  const input = document.body.appendChild(document.createElement('input'))
  await fireEvent.keyDown(input, { key: 'k', ctrlKey: true })
  input.dataset.vaultSearch = ''
  await fireEvent.keyDown(input, { key: 'k', ctrlKey: true, isComposing: true })
  input.addEventListener('keydown', (event) => event.preventDefault(), { once: true })
  await fireEvent.keyDown(input, { key: 'k', ctrlKey: true })
  expect(onOpenSearch).not.toHaveBeenCalled()
  await fireEvent.keyDown(input, { key: 'k', ctrlKey: true })
  expect(onOpenSearch).toHaveBeenCalledOnce()
})
