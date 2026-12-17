/* @vitest-environment jsdom */
import { tick } from 'svelte'
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { createFeedbackController } from '../controllers/feedback-controller'
import { createLoginController } from '../controllers/login-controller'
import { createModalController } from '../controllers/modal-controller'
import { createPresenceController } from '../controllers/presence-controller'
import { APP_STORES, createAppStores } from '../stores/app-stores'
import type { LoginCard, VaultSnapshot } from '../types'
import type { VaultItem } from '../vault-items'
import VaultView from './VaultView.svelte'
import WorkspaceShell from './WorkspaceShell.svelte'

const vaultApi = vi.hoisted(() => ({
  addItemsTag: vi.fn(),
  autoType: vi.fn(),
  checkReleasePresence: vi.fn(),
  bulkAssignFolder: vi.fn(),
  checkPasswordBreach: vi.fn(),
  clearWebsiteIconCache: vi.fn(),
  copyToClipboard: vi.fn(),
  copyItemField: vi.fn(),
  createFolder: vi.fn(),
  deleteFolder: vi.fn(),
  getLoginCard: vi.fn(),
  getLoginSummary: vi.fn(),
  getPlatformCapabilities: vi.fn(),
  getWebsiteIcon: vi.fn(),
  grantPresence: vi.fn(),
  openWebsite: vi.fn(),
  recordDiagnostic: vi.fn(),
  recordItemUse: vi.fn(),
  refreshTotp: vi.fn(),
  renameFolder: vi.fn(),
  revealLoginSecret: vi.fn(),
  saveLogin: vi.fn(),
  setItemFavourite: vi.fn(),
}))

vi.mock('../vault', () => ({
  previewMode: false,
  PRESENCE_REQUIRED: 'presenceRequired',
  ...vaultApi,
}))

afterEach(() => {
  vi.unstubAllGlobals()
  cleanup()
  document.body.replaceChildren()
})

beforeEach(() => {
  vi.clearAllMocks()
  vaultApi.getLoginSummary.mockReset()
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    addListener: () => {},
    removeListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia
  if (!document.getElementById('app')) {
    const root = document.createElement('div')
    root.id = 'app'
    document.body.appendChild(root)
  }
})

function item(id: string, title: string, overrides: Partial<VaultItem> = {}): VaultItem {
  return { id, kind: 'login', title, subtitle: '', initials: 'F', folder: '', favourite: false, updatedAt: 1, tags: [], issueKinds: [], ...overrides }
}

function vaultProps(overrides: Record<string, unknown> = {}) {
  const items = [item('login-a', 'Northwind'), item('login-b', 'Contoso'), item('login-c', 'Fabrikam')]
  return {
    allItems: items,
    visibleItems: items,
    recentItems: [],
    onSelectItem: vi.fn(),
    onAddItem: vi.fn(),
    onToggleAddMenu: vi.fn(),
    onToggleFilterMenu: vi.fn(),
    onOpenNewLogin: vi.fn(),
    onImport: vi.fn(),
    onClearSearch: vi.fn(),
    onSearch: vi.fn(),
    onSetSortMode: vi.fn(),
    onClearSecurityFilter: vi.fn(),
    onSetCategory: vi.fn(),
    onShowCollection: vi.fn(),
    onOrganizeFolders: vi.fn(),
    onOpenContextMenu: vi.fn(),
    onOpenLoginEditor: vi.fn(),
    onOpenItemEditor: vi.fn(),
    onDeleteItem: vi.fn(),
    onMoveItem: vi.fn(),
    onItemCopy: vi.fn(),
    onOpenRecoveryNotApplicable: vi.fn(),
    onToggleBreachCheck: vi.fn(),
    onRunBreachCheck: vi.fn(),
    onRevealPassword: async () => {},
    onCopyPassword: vi.fn(),
    onConfirmPasswordPresence: vi.fn(),
    onCancelPasswordPresence: vi.fn(),
    onStartAutoType: vi.fn(),
    onCancelAutoType: vi.fn(),
    onCopy: vi.fn(),
    onOpenWebsite: vi.fn(),
    onGoSecurity: vi.fn(),
    onAddWebsite: vi.fn(),
    onOpenDuplicateReview: vi.fn(),
    onToggleFavourite: vi.fn(),
    onStartMultiSelect: vi.fn(),
    onToggleMultiSelect: vi.fn(),
    onSelectVisible: vi.fn(),
    onSetBulkFolderId: vi.fn(),
    onBulkMove: vi.fn(),
    onBulkFavourite: vi.fn(),
    onBulkDelete: vi.fn(),
    onSetBulkTag: vi.fn(),
    onBulkTag: vi.fn(),
    onCancelMultiSelect: vi.fn(),
    focusResultsToken: 0,
    ...overrides,
  }
}

function renderVault(overrides: Record<string, unknown> = {}) {
  const stores = createAppStores()
  const props = vaultProps(overrides)
  const rendered = render(VaultView, {
    props,
    context: new Map([[APP_STORES, stores]]),
  } as never)
  return { rendered, stores, props }
}

function renderReveal() {
  const stores = createAppStores()
  const loginCard = { id: 'login-a', title: 'Northwind', username: 'alpha@example.test', email: '', hasPassword: true, favourite: false } as LoginCard
  stores.vault.patch({
    status: { exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false, revision: 1 },
    snapshot: {
      vaultName: 'Fictional vault',
      revision: 1,
      folders: [],
      entries: [{ id: 'login-a', title: 'Northwind', site: '', initials: 'N', folder: '', favourite: false, updatedAt: 1, tags: [], issueKinds: [], passwordScore: 0, passwordIssues: [] }],
      items: [],
      trash: [],
      history: [],
      security: { good: 0, needsAttention: 0 },
    } as unknown as VaultSnapshot,
    loginCard,
  })
  stores.selection.patch({ activeItemId: 'login-a', activeItemKind: 'login' })
  const feedback = createFeedbackController()
  const controller = createLoginController({
    stores,
    feedback,
    modal: createModalController({ stores, feedback }),
    presence: createPresenceController(),
    refreshDiagnostics: async () => {},
    requestDelete: () => {},
    requestBulkDelete: () => {},
    deleteConfirmed: vi.fn(),
  })
  const rendered = render(VaultView, {
    props: vaultProps({
      passwordVisible: false,
      revealedPassword: '',
      onRevealPassword: () => controller.togglePasswordReveal(),
      onCancelAutoType: controller.cancelAutoType,
      onConfirmPasswordPresence: () => void controller.confirmPasswordPresence(),
      onCancelPasswordPresence: () => controller.cancelPasswordPresence(),
    }),
    context: new Map([[APP_STORES, stores]]),
  } as never)
  return { rendered, controller, stores }
}

function rowButtons(container: HTMLElement): HTMLButtonElement[] {
  return [...container.querySelectorAll<HTMLButtonElement>('.entry-row-main')]
}

test('the bulk toolbar forwards move, favourite, and delete actions', async () => {
  const onBulkMove = vi.fn()
  const onBulkFavourite = vi.fn()
  const onBulkDelete = vi.fn()
  renderVault({ multiSelect: true, selectedIds: ['login-a', 'login-b'], onBulkMove, onBulkFavourite, onBulkDelete })
  await Promise.resolve()

  expect(screen.queryByRole('button', { name: 'Destination collection' })).toBeNull()
  expect(screen.queryByLabelText('Tag to add to the selected items')).toBeNull()
  await fireEvent.click(screen.getByRole('button', { name: 'Move' }))
  expect(onBulkMove).not.toHaveBeenCalled()
  await fireEvent.click(screen.getByRole('button', { name: 'Confirm move' }))
  await fireEvent.click(screen.getByRole('button', { name: 'Back to selection' }))
  await fireEvent.click(screen.getByRole('button', { name: 'Favourite' }))
  await fireEvent.click(screen.getByRole('button', { name: 'Delete' }))

  expect(onBulkMove).toHaveBeenCalledOnce()
  expect(onBulkFavourite).toHaveBeenCalledOnce()
  expect(onBulkDelete).toHaveBeenCalledOnce()
})

test('the bulk tag control reports typed text and sends the tag', async () => {
  const onSetBulkTag = vi.fn()
  const onBulkTag = vi.fn()
  renderVault({ multiSelect: true, selectedIds: ['login-a'], bulkTag: 'Travel', onSetBulkTag, onBulkTag })
  await Promise.resolve()

  await fireEvent.click(screen.getByRole('button', { name: 'Tag' }))
  const input = screen.getByLabelText('Tag to add to the selected items') as HTMLInputElement
  expect(document.activeElement).toBe(input)
  expect(input.value).toBe('Travel')
  await fireEvent.input(input, { target: { value: 'Work' } })
  expect(onSetBulkTag).toHaveBeenCalledWith('Work')
  await fireEvent.click(screen.getByRole('button', { name: 'Add tag' }))
  expect(onBulkTag).toHaveBeenCalledOnce()
})

test('the bulk tag button waits for a selected item and a tag', async () => {
  renderVault({ multiSelect: true, selectedIds: [], bulkTag: 'Travel' })
  await Promise.resolve()
  expect((screen.getByRole('button', { name: 'Tag' }) as HTMLButtonElement).disabled).toBe(true)

  cleanup()
  renderVault({ multiSelect: true, selectedIds: ['login-a'], bulkTag: '   ' })
  await Promise.resolve()
  await fireEvent.click(screen.getByRole('button', { name: 'Tag' }))
  expect((screen.getByRole('button', { name: 'Add tag' }) as HTMLButtonElement).disabled).toBe(true)
})

test('Escape leaves a bulk editor without committing or exiting selection', async () => {
  const { props, rendered } = renderVault({ multiSelect: true, selectedIds: ['login-a'] })
  const all = screen.getByRole('checkbox', { name: 'Select all visible items' }) as HTMLInputElement
  expect(all.indeterminate).toBe(true)
  await fireEvent.click(screen.getByRole('button', { name: 'Move' }))
  const destination = screen.getByRole('button', { name: 'Destination collection' })
  expect(document.activeElement).toBe(destination)
  await fireEvent.click(destination)
  await fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
  expect(document.activeElement).toBe(destination)
  await fireEvent.keyDown(destination, { key: 'Escape' })
  expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Move' }))
  expect(props.onBulkMove).not.toHaveBeenCalled()
  expect(props.onCancelMultiSelect).not.toHaveBeenCalled()
  await fireEvent.click(screen.getByRole('button', { name: 'Tag' }))
  await rendered.rerender({ selectedIds: [] })
  expect(screen.queryByLabelText('Tag to add to the selected items')).toBeNull()
  expect(props.onBulkTag).not.toHaveBeenCalled()
})

test('selection keeps bulk delete disabled for a mix of logins and cards', () => {
  const items = [item('a', 'One'), item('b', 'Two', { kind: 'card' })]
  renderVault({ allItems: items, visibleItems: items, multiSelect: true, selectedIds: ['a', 'b'] })
  expect(screen.getByRole('button', { name: 'Delete' }).hasAttribute('disabled')).toBe(true)
})

test('arrow keys move focus and selection through the visible rows', async () => {
  const onSelectItem = vi.fn()
  const { rendered } = renderVault({ onSelectItem })
  await fireEvent.click(screen.getByRole('button', { name: 'List view' }))
  const rows = rowButtons(rendered.container)

  rows[0].focus()
  await fireEvent.keyDown(rows[0], { key: 'ArrowDown' })
  expect(document.activeElement).toBe(rows[1])
  expect(onSelectItem).toHaveBeenLastCalledWith('login-b', 'login')
  await fireEvent.keyDown(rows[1], { key: 'ArrowDown' })
  expect(document.activeElement).toBe(rows[2])
  await fireEvent.keyDown(rows[2], { key: 'ArrowUp' })
  expect(document.activeElement).toBe(rows[1])
  expect(onSelectItem).toHaveBeenLastCalledWith('login-b', 'login')
  await fireEvent.keyDown(rows[1], { key: 'End' })
  expect(document.activeElement).toBe(rows[2])
  expect(onSelectItem).toHaveBeenLastCalledWith('login-c', 'login')
  await fireEvent.keyDown(rows[2], { key: 'Home' })
  expect(document.activeElement).toBe(rows[0])
})

test('arrow keys in multi-select mode move focus without toggling selection', async () => {
  const onSelectItem = vi.fn()
  const onToggleMultiSelect = vi.fn()
  const { rendered } = renderVault({ multiSelect: true, selectedIds: ['login-a'], onSelectItem, onToggleMultiSelect })
  await fireEvent.click(screen.getByRole('button', { name: 'List view' }))
  const rows = rowButtons(rendered.container)

  rows[0].focus()
  await fireEvent.keyDown(rows[0], { key: 'ArrowDown' })

  expect(document.activeElement).toBe(rows[1])
  expect(onSelectItem).not.toHaveBeenCalled()
  expect(onToggleMultiSelect).not.toHaveBeenCalled()
})

test('an arrow key on a select checkbox leaves focus and selection alone', async () => {
  const onToggleMultiSelect = vi.fn()
  const { rendered } = renderVault({ multiSelect: true, selectedIds: ['login-a'], onToggleMultiSelect })
  await Promise.resolve()
  const box = rendered.container.querySelector<HTMLInputElement>('.entry-select-box')
  expect(box).toBeTruthy()
  box!.focus()

  await fireEvent.keyDown(box!, { key: 'ArrowDown' })

  expect(document.activeElement).toBe(box)
  expect(onToggleMultiSelect).not.toHaveBeenCalled()
})

test('the context menu key still opens the row menu', async () => {
  const onOpenContextMenu = vi.fn()
  const { rendered } = renderVault({ onOpenContextMenu })
  await Promise.resolve()
  const rows = rowButtons(rendered.container)

  await fireEvent.keyDown(rows[0], { key: 'ContextMenu' })

  expect(onOpenContextMenu).toHaveBeenCalledOnce()
})

test('the focus results token moves focus to the first row', async () => {
  const onSelectItem = vi.fn()
  const { rendered } = renderVault({ onSelectItem })
  await Promise.resolve()
  const rows = rowButtons(rendered.container)

  await rendered.rerender({ focusResultsToken: 1 } as never)
  await vi.waitFor(() => expect(document.activeElement).toBe(rows[0]))
  expect(onSelectItem).toHaveBeenLastCalledWith('login-a', 'login')
})

test('a row that needs attention exposes a named status marker with its label', async () => {
  const items = [item('login-a', 'Northwind', { securityLevel: 'needs-work' }), item('login-b', 'Contoso')]
  const { rendered } = renderVault({ allItems: items, visibleItems: items })
  await Promise.resolve()

  const marker = screen.getByRole('img', { name: 'Needs attention' })
  expect(marker).toBeTruthy()
  expect(marker.querySelector('.entry-warning-label')?.textContent).toBe('Needs attention')
  expect(rendered.container.querySelectorAll('.entry-warning')).toHaveLength(1)
})

test('the show control asks the vault again after the password is hidden', async () => {
  let reveals = 0
  vaultApi.revealLoginSecret.mockImplementation(async () => {
    reveals += 1
    return reveals === 1 ? 'fictional-alpha-secret' : 'fictional-alpha-rotated'
  })
  const { rendered, controller } = renderReveal()
  await Promise.resolve()

  await fireEvent.click(screen.getByRole('button', { name: 'Show password' }))
  await vi.waitFor(() => expect(controller.state.value().passwordVisible).toBe(true))
  await rendered.rerender({ passwordVisible: true, revealedPassword: controller.state.value().revealedPassword })
  expect(screen.getByText('fictional-alpha-secret')).toBeTruthy()

  await fireEvent.click(screen.getByRole('button', { name: 'Hide password' }))
  await vi.waitFor(() => expect(controller.state.value().passwordVisible).toBe(false))
  expect(controller.state.value().revealedPassword).toBe('')
  await rendered.rerender({ passwordVisible: false, revealedPassword: controller.state.value().revealedPassword })
  expect(screen.queryByText('fictional-alpha-secret')).toBeNull()

  await fireEvent.click(screen.getByRole('button', { name: 'Show password' }))
  await vi.waitFor(() => expect(vaultApi.revealLoginSecret).toHaveBeenCalledTimes(2))
  await vi.waitFor(() => expect(controller.state.value().revealedPassword).toBe('fictional-alpha-rotated'))
  await rendered.rerender({ passwordVisible: true, revealedPassword: controller.state.value().revealedPassword })
  expect(screen.getByText('fictional-alpha-rotated')).toBeTruthy()
})

test('a direction override in a title, site or folder cannot turn the row around', async () => {
  const items = [item('login-a', 'Mallory \u202Egnp.exe\u202C Item', { subtitle: 'north\u202Eelpmaxe.wind', folder: 'Work\u2067 Notes' })]
  const { rendered } = renderVault({ allItems: items, visibleItems: items })
  await Promise.resolve()

  const row = rendered.container.querySelector('.entry-row-main') as HTMLElement
  expect(row.textContent).not.toMatch(/[\u202A-\u202E\u2066-\u2069]/)
  const parts = [...row.querySelectorAll('.entry-title bdi')].map((part) => part.textContent)
  expect(parts).toEqual(['Mallory ?gnp.exe? Item', 'north?elpmaxe.wind', 'Work? Notes'])
})

test('a revealed password is shown exactly, isolated, and called out when it hides a character', async () => {
  const { rendered } = renderReveal()
  await rendered.rerender({ passwordVisible: true, revealedPassword: 'fictional\u202Eterces' })
  const code = rendered.container.querySelector('.credential-row code:not(.concealed) .secret-text bdi') as HTMLElement
  expect(code.textContent).toBe('fictional\u202Eterces')
  expect(rendered.container.querySelector('.secret-text-note')?.textContent).toBe('Has a character you cannot see')

  await rendered.rerender({ passwordVisible: true, revealedPassword: 'fictional-plain-secret' })
  expect(rendered.container.querySelector('.secret-text bdi')?.textContent).toBe('fictional-plain-secret')
  expect(rendered.container.querySelector('.secret-text-note')).toBeNull()
})

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((done) => { resolve = done })
  return { promise, resolve }
}

function observeRows() {
  const targets = new Map<Element, (visible: boolean) => void>()
  vi.stubGlobal('IntersectionObserver', class {
    constructor(private callback: (entries: Partial<IntersectionObserverEntry>[]) => void) {}
    observe(node: Element) {
      targets.set(node, (isIntersecting) => this.callback([{ target: node, isIntersecting }]))
    }
    disconnect() {}
  })
  return (visible: boolean) => targets.forEach((notify) => notify(visible))
}

function unlock(stores: ReturnType<typeof createAppStores>, revision = 1) {
  stores.vault.patch({
    status: { ...stores.vault.value().status, unlocked: true },
    snapshot: { revision, folders: [], entries: [], items: [], security: { needsAttention: 0 } } as unknown as VaultSnapshot,
  })
}

test('only visible unlocked logins get account labels, including their favourite and selection controls', async () => {
  const intersect = observeRows()
  const items = [item('a', 'Example', { subtitle: 'example.test' }), item('b', 'Example', { subtitle: 'example.test' }), item('c', 'Note', { kind: 'secure_note' })]
  vaultApi.getLoginSummary.mockImplementation(async (id) => ({ id, username: id === 'a' ? 'alex@home.test' : 'alex\u202E@studio.test' }))
  const { rendered, stores } = renderVault({ allItems: items, visibleItems: items })
  unlock(stores)
  await Promise.resolve()
  expect(vaultApi.getLoginSummary).not.toHaveBeenCalled()
  intersect(true)
  await screen.findByText('alex?@studio.test')
  expect(vaultApi.getLoginSummary).toHaveBeenCalledTimes(2)
  expect(vaultApi.getWebsiteIcon).not.toHaveBeenCalled()
  expect(screen.getByRole('button', { name: /Add Example.*alex@home.test/ })).toBeTruthy()
  expect(screen.getByRole('checkbox', { name: /Select Example.*alex\?@studio.test/ })).toBeTruthy()
  expect(rowButtons(rendered.container)[1].querySelector('.entry-subtitle bdi')?.textContent).toBe('alex?@studio.test')
  intersect(false)
  await Promise.resolve()
  expect(screen.queryByText('alex@home.test')).toBeNull()
})

test('stale, mismatched and unavailable summaries fall back to the site, even after lock', async () => {
  const intersect = observeRows()
  const items = [item('a', 'Example', { subtitle: 'example.test' })]
  const stale = deferred<{ id: string, username: string }>()
  const pending = deferred<{ id: string, username: string }>()
  vaultApi.getLoginSummary.mockReturnValueOnce(stale.promise)
    .mockResolvedValueOnce({ id: 'b', username: 'different' })
    .mockRejectedValueOnce(new Error('Unavailable'))
    .mockReturnValueOnce(pending.promise)
  const { stores, rendered } = renderVault({ allItems: items, visibleItems: items })
  unlock(stores)
  await Promise.resolve()
  intersect(true)
  await vi.waitFor(() => expect(vaultApi.getLoginSummary).toHaveBeenCalledTimes(1))
  unlock(stores, 2)
  await vi.waitFor(() => expect(vaultApi.getLoginSummary).toHaveBeenCalledTimes(2))
  stale.resolve({ id: 'a', username: 'old' })
  await stale.promise
  await Promise.resolve()
  expect(rowButtons(rendered.container)[0].querySelector('.entry-subtitle')?.textContent).toBe('example.test')
  unlock(stores, 3)
  await vi.waitFor(() => expect(vaultApi.getLoginSummary).toHaveBeenCalledTimes(3))
  expect(screen.getByText('example.test')).toBeTruthy()
  unlock(stores, 4)
  await vi.waitFor(() => expect(vaultApi.getLoginSummary).toHaveBeenCalledTimes(4))
  stores.vault.patch({ status: { ...stores.vault.value().status, unlocked: false }, snapshot: null })
  await Promise.resolve()
  pending.resolve({ id: 'a', username: 'late' })
  await pending.promise
  await Promise.resolve()
  expect(screen.getByText('example.test')).toBeTruthy()
  expect(screen.queryByText('late')).toBeNull()
})

test('a filtered search can broaden its scope without losing the query or keyboard focus', async () => {
  const { props, stores } = renderVault({ visibleItems: [] })
  stores.selection.patch({ searchQuery: 'alex', collectionFilter: '', categoryFilter: 'login' })
  await fireEvent.click(await screen.findByRole('button', { name: 'Search all items' }))
  expect(props.onClearSearch).not.toHaveBeenCalled()
  expect(props.onSetCategory).toHaveBeenCalledWith(null)
  expect(props.onShowCollection).toHaveBeenCalledWith(null)
  expect(document.activeElement).toBe(screen.getByRole('textbox'))
  await fireEvent.click(screen.getByRole('button', { name: 'Clear search' }))
  expect(props.onClearSearch).toHaveBeenCalledOnce()
  expect(document.activeElement).toBe(screen.getByRole('textbox'))
})

test('a narrow search keeps rows visible until activation and restores the current result or search', async () => {
  const media = window.matchMedia
  window.matchMedia = (query) => ({ ...media(query), matches: query === '(max-width: 960px)' })
  const { rendered, stores, props } = renderVault()
  props.onSelectItem.mockImplementation((id) => stores.selection.patch({ activeItemId: id, activeItemKind: 'login' }))
  const search = screen.getByRole('textbox')
  search.focus()
  await fireEvent.keyDown(search, { key: 'ArrowDown' })
  const rows = rowButtons(rendered.container)
  expect(document.activeElement).toBe(rows[0])
  await fireEvent.keyDown(rows[0], { key: 'ArrowDown' })
  expect(document.activeElement).toBe(rows[1])
  expect(rendered.container.querySelector('.pane-list')).toBeTruthy()
  await fireEvent.click(rows[1])
  const back = screen.getByRole('button', { name: 'Back to items' })
  expect(document.activeElement).toBe(back)
  await fireEvent.keyDown(back, { key: 'Escape' })
  expect(document.activeElement).toBe(rows[1])
  await fireEvent.click(rows[1])
  await rendered.rerender({ visibleItems: [props.visibleItems[0]] } as never)
  await fireEvent.click(back)
  expect(document.activeElement).toBe(search)
  await fireEvent.click(rows[0])
  await rendered.rerender({ focusSearchToken: 1 } as never)
  expect(rendered.container.querySelector('.pane-list')).toBeTruthy()
  expect(document.activeElement).toBe(search)
})

test('a previous jump to results is not replayed when reopening the vault', async () => {
  const { props } = renderVault({ focusResultsToken: 2 })
  await Promise.resolve()
  await Promise.resolve()
  expect(props.onSelectItem).not.toHaveBeenCalled()
})

test('removing the focused favourite returns focus to search without opening a different login', async () => {
  const { rendered, props } = renderVault()
  const star = rendered.container.querySelector<HTMLButtonElement>('.entry-favourite')!
  star.focus()
  await rendered.rerender({ visibleItems: props.visibleItems.slice(1) } as never)
  expect(document.activeElement).toBe(screen.getByRole('textbox'))
  expect(props.onSelectItem).not.toHaveBeenCalled()
})

test('the sort menu sends keyboard focus to the selected option and Escape restores it', async () => {
  renderVault()
  const sort = screen.getByRole('button', { name: 'Sort items' })
  sort.focus()
  await fireEvent.keyDown(sort, { key: 'ArrowDown' })
  expect(document.activeElement).toBe(screen.getByRole('option', { selected: true }))
  await fireEvent.keyDown(document.activeElement!, { key: 'Escape' })
  expect(document.activeElement).toBe(sort)
})

test('a late site icon cannot replace the next site and a broken image leaves local initials', async () => {
  const pending = deferred<string>()
  vaultApi.getWebsiteIcon.mockReturnValueOnce(pending.promise).mockResolvedValueOnce('data:image/png;base64,AA==')
  const items = [item('a', 'Example', { subtitle: 'first.test', initials: 'EX' })]
  const { rendered } = renderVault({ allItems: items, visibleItems: items, siteIconsEnabled: true })
  await vi.waitFor(() => expect(vaultApi.getWebsiteIcon).toHaveBeenCalledWith('first.test'))
  await rendered.rerender({ visibleItems: [{ ...items[0], subtitle: 'second.test' }] } as never)
  await vi.waitFor(() => expect(rendered.container.querySelector('.entry-avatar img')).toBeTruthy())
  const image = rendered.container.querySelector('.entry-avatar img')!
  await fireEvent.error(image)
  pending.resolve('data:image/png;base64,AQ==')
  await pending.promise
  await new Promise((done) => setTimeout(done, 0))
  expect(rendered.container.querySelector('.entry-avatar')?.textContent).toBe('EX')
  expect(vaultApi.getWebsiteIcon).toHaveBeenLastCalledWith('second.test')
})

test('a dialog and an auto-type countdown take precedence over returning to the list', async () => {
  const media = window.matchMedia
  window.matchMedia = (query) => ({ ...media(query), matches: query === '(max-width: 960px)' })
  const { rendered, props } = renderVault({ autoTypeCountdown: 3 })
  await fireEvent.click(rowButtons(rendered.container)[0])
  const dialog = document.createElement('div')
  dialog.setAttribute('role', 'dialog')
  document.body.appendChild(dialog)
  await fireEvent.keyDown(dialog, { key: 'Escape' })
  expect(props.onCancelAutoType).not.toHaveBeenCalled()
  await fireEvent.keyDown(screen.getByRole('button', { name: 'Back to items' }), { key: 'Escape' })
  expect(props.onCancelAutoType).toHaveBeenCalledOnce()
  expect(rendered.container.querySelector('.pane-detail')).toBeTruthy()
})

test('pending and failed native lookups do not announce a definitive empty result', async () => {
  const { rendered, stores } = renderVault({ visibleItems: [], searchStatus: 'searching' })
  stores.selection.patch({ searchQuery: 'studio' })
  await Promise.resolve()
  expect(screen.getByRole('status').textContent).toContain('Searching')
  expect(screen.queryByText('No matching items')).toBeNull()
  await rendered.rerender({ searchStatus: 'partial' } as never)
  expect(screen.getByText('Search was incomplete')).toBeTruthy()
  expect(screen.queryByText('No matching items')).toBeNull()
})

test('the overview follows grid positions without wrapping into the wrong account', async () => {
  const { rendered, stores, props } = renderVault()
  props.onSelectItem.mockImplementation((id) => stores.selection.patch({ activeItemId: id, activeItemKind: 'login' }))
  const rows = rowButtons(rendered.container)
  expect(screen.getByRole('button', { name: 'Grid view', pressed: true })).toBeTruthy()
  rows[0].focus()
  for (const [key, index] of [['ArrowLeft', 0], ['ArrowRight', 1], ['ArrowUp', 1], ['ArrowRight', 1], ['ArrowDown', 2], ['ArrowUp', 0], ['ArrowDown', 2], ['ArrowRight', 2]] as const) {
    await fireEvent.keyDown(document.activeElement!, { key })
    expect(document.activeElement).toBe(rows[index])
    expect(rendered.container.querySelector('.pane-list')).toBeTruthy()
  }
  await fireEvent.click(rows[2])
  const back = screen.getByRole('button', { name: 'Back to items' })
  expect(document.activeElement).toBe(back)
  await fireEvent.keyDown(back, { key: 'Escape' })
  expect(document.activeElement).toBe(rows[2])
  expect(screen.getByRole('button', { name: 'Grid view', pressed: true })).toBeTruthy()
})

test('the overview offers real folders and preserves the query when switching collection', async () => {
  const { stores, props } = renderVault()
  stores.vault.patch({ snapshot: { folders: [{ id: 'library', name: 'Library' }], security: { needsAttention: 0 }, entries: [] } as unknown as VaultSnapshot })
  stores.selection.patch({ searchQuery: 'alex' })
  await tick()
  const group = screen.getByRole('group', { name: 'Collections' })
  expect(group.textContent).not.toContain('Personal')
  await fireEvent.click(screen.getByRole('button', { name: 'Library' }))
  expect(props.onShowCollection).toHaveBeenCalledWith('library')
  expect(props.onClearSearch).not.toHaveBeenCalled()
  await fireEvent.click(screen.getByRole('button', { name: 'All items' }))
  expect(props.onShowCollection).toHaveBeenLastCalledWith(null)
})

test('recently used shows the effective sort and restores the previous preference', async () => {
  const { stores, props } = renderVault()
  const sort = screen.getByRole('button', { name: 'Sort items' })
  await fireEvent.click(sort)
  stores.selection.patch({ collectionFilter: '$recent', sortMode: 'updated' })
  await tick()
  expect(sort.textContent).toContain('Recently used')
  expect(sort.hasAttribute('disabled')).toBe(true)
  expect(screen.queryByRole('listbox')).toBeNull()
  stores.selection.patch({ collectionFilter: null })
  await tick()
  expect(sort.textContent).toContain('Recently changed')
  expect(props.onSetSortMode).not.toHaveBeenCalled()
})

test('filters show independent choices and can be reset together while keeping the query', async () => {
  const { stores, props } = renderVault({ filterMenuOpen: true })
  stores.selection.patch({ searchQuery: 'alex', categoryFilter: 'login', collectionFilter: '' })
  await tick()
  expect(screen.getByRole('group', { name: 'Types' })).toBeTruthy()
  expect(screen.getByRole('menuitemradio', { name: /Logins/, checked: true })).toBeTruthy()
  expect(screen.getByRole('menuitemradio', { name: /Unfiled/, checked: true })).toBeTruthy()
  await fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }))
  expect(props.onSetCategory).toHaveBeenCalledWith(null)
  expect(props.onShowCollection).toHaveBeenCalledWith(null)
  expect(props.onClearSearch).not.toHaveBeenCalled()
  expect(document.activeElement).toBe(screen.getByRole('textbox'))
})

test('opening row actions preserves the overview and normal activation still opens details', async () => {
  const { rendered, stores, props } = renderVault()
  props.onOpenContextMenu.mockImplementation((_, id) => stores.selection.patch({ activeItemId: id, activeItemKind: 'login' }))
  const row = rowButtons(rendered.container)[1]
  await fireEvent.contextMenu(row, { clientX: 180, clientY: 210 })
  expect(props.onOpenContextMenu).toHaveBeenCalledWith({ x: 180, y: 210 }, 'login-b')
  expect(document.activeElement).toBe(row)
  expect(screen.getByRole('button', { name: 'Grid view', pressed: true })).toBeTruthy()
  await fireEvent.click(row)
  expect(screen.getByRole('button', { name: 'Back to items' })).toBeTruthy()
})

test.each(['back', 'search', 'navigation'])('leaving the details via %s cancels auto-type', async (route) => {
  const { rendered, props } = renderVault({ autoTypeCountdown: 3, autoTypeEntryId: 'login-a' })
  await fireEvent.click(rowButtons(rendered.container)[0])
  expect(props.onCancelAutoType).not.toHaveBeenCalled()
  if (route === 'back') await fireEvent.click(screen.getByRole('button', { name: 'Back to items' }))
  if (route === 'search') await fireEvent.focus(screen.getByLabelText('Search saved items'))
  if (route === 'navigation') rendered.unmount()
  expect(props.onCancelAutoType).toHaveBeenCalledOnce()
})

test('item shortcuts cannot copy a hidden login or a different row from the one in focus', async () => {
  const { rendered, controller, stores } = renderReveal()
  const edit = vi.fn()
  render(WorkspaceShell, {
    context: new Map([[APP_STORES, stores]]),
    props: {
      navigation: [],
      canUseItemShortcut: (target: HTMLElement | null) => rendered.component.canUseItemShortcut(target),
      onCopyPassword: () => void controller.copySelectedField('password'),
      onEditSelected: edit,
    },
  } as never)
  await rendered.rerender({ recentItems: [item('login-b', 'Contoso')] } as never)
  const recent = rendered.container.querySelector<HTMLButtonElement>('.recent-chip')!
  recent.focus()
  await fireEvent.keyDown(recent, { key: 'c', ctrlKey: true })
  expect(vaultApi.copyItemField).not.toHaveBeenCalled()
  const [first, second] = rowButtons(rendered.container)
  second.focus()
  await fireEvent.keyDown(second, { key: 'c', ctrlKey: true })
  expect(vaultApi.copyItemField).not.toHaveBeenCalled()
  await fireEvent.focus(screen.getByLabelText('Search saved items'))
  await rendered.rerender({ visibleItems: [item('login-b', 'Contoso')] } as never)
  second.focus()
  await fireEvent.keyDown(second, { key: 'c', ctrlKey: true })
  await fireEvent.keyDown(document.body, { key: 'e', ctrlKey: true })
  expect(vaultApi.copyItemField).not.toHaveBeenCalled()
  expect(edit).not.toHaveBeenCalled()
  expect(first.isConnected).toBe(false)
  await rendered.rerender({ visibleItems: [item('login-a', 'Northwind')] } as never)
  const [active] = rowButtons(rendered.container)
  active.focus()
  await fireEvent.keyDown(active, { key: 'c', ctrlKey: true })
  expect(vaultApi.copyItemField).toHaveBeenCalledWith('login', 'login-a', 'password')
})

test('returning to the overview stops a running countdown before it can type', async () => {
  vi.useFakeTimers()
  try {
    const { controller } = renderReveal()
    vaultApi.checkReleasePresence.mockResolvedValue(undefined)
    await controller.startAutoType()
    expect(controller.state.value().autoTypeCountdown).toBe(3)
    await fireEvent.click(screen.getByRole('button', { name: 'Back to items' }))
    expect(controller.state.value().autoTypeCountdown).toBe(0)
    await vi.advanceTimersByTimeAsync(5000)
    expect(vaultApi.autoType).not.toHaveBeenCalled()
  } finally {
    vi.useRealTimers()
  }
})

test('the filter menu counts items once and uses the same label on the active filter', async () => {
  const allItems = [
    item('a', 'Alpine', { securityLevel: 'needs-work', tags: ['Work', 'work'], favourite: true, folderId: 'desk' }),
    item('b', 'Brook', { securityLevel: 'good', tags: ['WORK'], lastUsedAt: 123 }),
    item('c', 'Coast', { kind: 'card', tags: ['Travel'] }),
  ]
  const { stores, props } = renderVault({ allItems, visibleItems: allItems, filterMenuOpen: true })
  stores.vault.patch({ snapshot: { folders: [{ id: 'desk', name: 'Desk' }], security: { needsAttention: 1 }, entries: [] } as unknown as VaultSnapshot })
  await tick()
  for (const [label, count, filter] of [
    ['Needs attention', 1, '$attention'], ['Favourites', 1, '$favourites'], ['Recently used', 1, '$recent'],
    ['Desk', 1, 'desk'], ['Unfiled', 2, ''], ['Work', 2, 'tag:Work'], ['Travel', 1, 'tag:Travel'],
  ] as const) {
    const option = screen.getByRole('menuitemradio', { name: new RegExp(label + ' ' + count) })
    await fireEvent.click(option)
    expect(props.onShowCollection).toHaveBeenLastCalledWith(filter)
    stores.selection.patch({ collectionFilter: filter })
    await tick()
    expect(option.getAttribute('aria-checked')).toBe('true')
    expect(screen.getByRole('button', { name: 'Remove ' + label + ' filter' })).toBeTruthy()
    expect(screen.getByRole('button', { name: 'Filter items, currently ' + label })).toBeTruthy()
  }
})

test('find selects the current query without leaving its collection or taking over other inputs', async () => {
  const { stores, props } = renderVault()
  stores.selection.patch({ searchQuery: 'mail', collectionFilter: '$attention' })
  await tick()
  const search = screen.getByLabelText('Search saved items') as HTMLInputElement
  const other = document.body.appendChild(document.createElement('input'))
  other.focus()
  await fireEvent.keyDown(other, { key: 'f', ctrlKey: true })
  const dialog = document.body.appendChild(document.createElement('div'))
  dialog.setAttribute('role', 'dialog')
  await fireEvent.keyDown(dialog, { key: 'f', ctrlKey: true })
  await fireEvent.keyDown(document.body, { key: 'f', ctrlKey: true, isComposing: true })
  expect(document.activeElement).toBe(other)
  await fireEvent.keyDown(document.body, { key: 'f', ctrlKey: true })
  expect(document.activeElement).toBe(search)
  expect([search.selectionStart, search.selectionEnd]).toEqual([0, 4])
  expect(props.onShowCollection).not.toHaveBeenCalled()
  expect(props.onClearSearch).not.toHaveBeenCalled()
})

test('a tag opened from a login stays checked under the first spelling in the menu', async () => {
  const allItems = [item('a', 'Alpine', { tags: ['Work'] }), item('b', 'Brook', { tags: ['work'] })]
  const { stores, rendered } = renderVault({ allItems, filterMenuOpen: true })
  stores.selection.patch({ collectionFilter: 'tag:work' })
  await tick()
  expect(screen.getByRole('menuitemradio', { name: 'Work 2' }).getAttribute('aria-checked')).toBe('true')
  expect(screen.getByRole('button', { name: 'Remove Work filter' })).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Filter items, currently Work' })).toBeTruthy()
  expect(screen.getByRole('heading', { name: 'Work' })).toBeTruthy()
  await rendered.rerender({ allItems: [item('c', 'Coast')], visibleItems: [] } as never)
  expect(screen.getByRole('button', { name: 'Remove work filter' })).toBeTruthy()
})
