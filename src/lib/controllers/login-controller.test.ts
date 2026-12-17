/* @vitest-environment jsdom */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { LoginCard, VaultSnapshot } from '../types'
import { createAppStores } from '../stores/app-stores'
import { createFeedbackController } from './feedback-controller'
import { createLoginController } from './login-controller'
import { createModalController } from './modal-controller'
import { createPresenceController } from './presence-controller'

const vaultApi = vi.hoisted(() => ({
  addItemsTag: vi.fn(),
  autoType: vi.fn(),
  bulkAssignFolder: vi.fn(),
  checkLoginBreach: vi.fn(),
  checkReleasePresence: vi.fn(),
  copyItemField: vi.fn(),
  copyToClipboard: vi.fn(),
  copyTotpCode: vi.fn(),
  createFolder: vi.fn(),
  deleteFolder: vi.fn(),
  getLoginCard: vi.fn(),
  grantPresence: vi.fn(),
  openWebsite: vi.fn(),
  recordDiagnostic: vi.fn(),
  recordItemUse: vi.fn(),
  refreshTotp: vi.fn(),
  releaseItemField: vi.fn(),
  renameFolder: vi.fn(),
  revealLoginSecret: vi.fn(),
  saveLogin: vi.fn(),
  markLoginRecoveryNotApplicable: vi.fn(),
  setItemFavourite: vi.fn(),
}))

vi.mock('../vault', () => ({
  previewMode: false,
  PRESENCE_REQUIRED: 'presenceRequired',
  ...vaultApi,
}))

const STATUS = { exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false, revision: 1 }

const secrets: Record<string, string> = {
  'login-a': 'fictional-alpha-secret',
  'login-b': 'fictional-bravo-secret',
}

function card(id: string): LoginCard {
  return { id, title: `Fictional ${id}`, username: `${id}@example.test`, email: '', hasPassword: true } as unknown as LoginCard
}

function snapshotWith(entries: Array<{ id: string; title: string; tags?: string[] }>): VaultSnapshot {
  return {
    vaultName: 'Fictional vault',
    revision: 1,
    folders: [],
    entries: entries.map((entry, index) => ({
      id: entry.id,
      title: entry.title,
      site: '',
      initials: 'F',
      folder: '',
      favourite: false,
      updatedAt: index,
      tags: entry.tags ?? [],
      issueKinds: [],
    })),
    items: [],
    trash: [],
    history: [],
    security: { good: 0, needsAttention: 0 },
  } as unknown as VaultSnapshot
}

function harness(activeItemId = 'login-a') {
  const stores = createAppStores()
  stores.vault.patch({
    status: STATUS,
    snapshot: snapshotWith([
      { id: 'login-a', title: 'Northwind' },
      { id: 'login-b', title: 'Contoso' },
    ]),
    loginCard: card(activeItemId),
  })
  stores.selection.patch({ activeItemId, activeItemKind: 'login' })
  const feedback = createFeedbackController()
  const deleted: string[][] = []
  const presence = createPresenceController()
  const controller = createLoginController({
    stores,
    feedback,
    modal: createModalController({ stores, feedback }),
    presence,
    refreshDiagnostics: async () => {},
    requestDelete: () => {},
    requestBulkDelete: (entries) => deleted.push(entries.map((entry) => entry.id)),
    deleteConfirmed: vi.fn(),
  })
  return { stores, feedback, controller, deleted, presence }
}

function requirePresenceOnce(id: string) {
  let granted = false
  vaultApi.grantPresence.mockImplementation(async () => { granted = true })
  vaultApi.revealLoginSecret.mockImplementation(async (requested: string) => {
    if (requested === id && !granted) throw new Error('presenceRequired')
    return secrets[requested]
  })
  vaultApi.copyItemField.mockImplementation(async (_kind: string, requested: string) => {
    if (requested === id && !granted) throw new Error('presenceRequired')
  })
}

beforeEach(() => {
  vi.clearAllMocks()
  vaultApi.revealLoginSecret.mockImplementation(async (id: string) => secrets[id])
  vaultApi.getLoginCard.mockImplementation(async (id: string) => card(id))
  vaultApi.recordItemUse.mockResolvedValue({ entries: [], folders: [] })
  vaultApi.copyToClipboard.mockResolvedValue(undefined)
  vaultApi.copyItemField.mockResolvedValue(undefined)
})

afterEach(() => {
  vi.useRealTimers()
})

describe('copying a one-time code', () => {
  it('asks the vault for the code of the login so the copy is recorded', async () => {
    vaultApi.copyTotpCode.mockResolvedValue(undefined)
    const { controller, feedback } = harness()

    await controller.copyTotp('login-a')

    expect(vaultApi.copyTotpCode).toHaveBeenCalledWith('login-a')
    expect(vaultApi.copyToClipboard).not.toHaveBeenCalled()
    expect(feedback.state.value().notice?.title).toBe('2FA code copied')
  })

  it('shows the error when the copy fails', async () => {
    vaultApi.copyTotpCode.mockRejectedValue(new Error('This login has no 2FA code.'))
    const { controller, feedback } = harness()

    await controller.copyTotp('login-a')

    expect(feedback.state.value().errorMessage).toBe('This login has no 2FA code.')
  })
})

describe('copying a login password', () => {
  it('copies without revealing or caching the password', async () => {
    const { controller } = harness()

    await controller.copySelectedField('password')

    expect(vaultApi.copyItemField).toHaveBeenCalledWith('login', 'login-a', 'password')
    expect(vaultApi.copyToClipboard).not.toHaveBeenCalled()
    expect(vaultApi.revealLoginSecret).not.toHaveBeenCalled()
    expect(controller.state.value()).toMatchObject({ passwordVisible: false, revealedPassword: '' })
  })

  it('copies after the master password check and keeps the password hidden', async () => {
    requirePresenceOnce('login-a')
    const { controller } = harness()

    await controller.copySelectedField('password')
    expect(vaultApi.copyItemField).toHaveBeenCalledTimes(1)
    expect(controller.state.value()).toMatchObject({ passwordPresenceRequired: true, passwordPresenceIntent: 'copy', passwordPresenceFor: 'login-a' })

    controller.state.patch({ passwordPresenceSecret: 'fictional master password' })
    await controller.confirmPasswordPresence()

    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password')
    expect(vaultApi.copyItemField).toHaveBeenCalledTimes(2)
    expect(vaultApi.copyToClipboard).not.toHaveBeenCalled()
    expect(controller.state.value()).toMatchObject({ passwordPresenceRequired: false, passwordVisible: false, revealedPassword: '' })
  })

  it('still reveals after the master password check when the user asked to show it', async () => {
    requirePresenceOnce('login-a')
    const { controller } = harness()

    await controller.togglePasswordReveal()
    expect(controller.state.value().passwordPresenceIntent).toBe('reveal')
    controller.state.patch({ passwordPresenceSecret: 'fictional master password' })
    await controller.confirmPasswordPresence()

    expect(vaultApi.copyToClipboard).not.toHaveBeenCalled()
    expect(vaultApi.revealLoginSecret).toHaveBeenCalledTimes(2)
    expect(controller.state.value()).toMatchObject({ passwordVisible: true, revealedPassword: 'fictional-alpha-secret' })
  })

  it('copies the password of a login that is not selected from the context menu', async () => {
    const { controller } = harness('login-a')

    await controller.copyContextField('login-b', 'password')

    expect(vaultApi.copyItemField).toHaveBeenCalledWith('login', 'login-b', 'password')
    expect(vaultApi.recordItemUse).toHaveBeenCalledWith('login-b')
  })

  it('never copies the revealed password of another login after a cancelled check', async () => {
    const { controller } = harness('login-a')
    await controller.togglePasswordReveal()
    expect(controller.state.value().revealedPassword).toBe('fictional-alpha-secret')

    requirePresenceOnce('login-b')
    await controller.copyContextField('login-b', 'password')
    controller.cancelPasswordPresence()
    vaultApi.copyItemField.mockResolvedValue(undefined)
    await controller.copyContextField('login-b', 'password')

    expect(vaultApi.copyItemField).toHaveBeenLastCalledWith('login', 'login-b', 'password')
    expect(vaultApi.copyToClipboard).not.toHaveBeenCalled()
  })

  it('keeps the check open when the master password is wrong', async () => {
    requirePresenceOnce('login-a')
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password did not match.'))
    const { controller } = harness()

    await controller.copySelectedField('password')
    controller.state.patch({ passwordPresenceSecret: 'wrong fictional password' })
    await controller.confirmPasswordPresence()

    expect(vaultApi.copyItemField).toHaveBeenCalledTimes(1)
    expect(controller.state.value()).toMatchObject({ passwordPresenceRequired: true, passwordPresenceError: 'That master password did not match.', passwordVisible: false })
  })

  it('drops a pending copy when the vault locks', async () => {
    requirePresenceOnce('login-a')
    const { controller } = harness()

    await controller.copySelectedField('password')
    controller.clearSecrets()
    controller.state.patch({ passwordPresenceSecret: 'fictional master password' })
    await controller.confirmPasswordPresence()

    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.copyItemField).toHaveBeenCalledTimes(1)
  })
})

describe('revealing a login password', () => {
  it('asks the vault for the secret again when the same password is shown a second time', async () => {
    let reveals = 0
    vaultApi.revealLoginSecret.mockImplementation(async () => {
      reveals += 1
      return reveals === 1 ? 'fictional-alpha-secret' : 'fictional-alpha-rotated'
    })
    const { controller } = harness()

    await controller.togglePasswordReveal()
    expect(controller.state.value()).toMatchObject({ passwordVisible: true, revealedPassword: 'fictional-alpha-secret' })

    await controller.togglePasswordReveal()
    expect(controller.state.value()).toMatchObject({ passwordVisible: false, revealedPassword: '' })

    await controller.togglePasswordReveal()

    expect(vaultApi.revealLoginSecret).toHaveBeenCalledTimes(2)
    expect(vaultApi.revealLoginSecret).toHaveBeenLastCalledWith('login-a')
    expect(controller.state.value()).toMatchObject({ passwordVisible: true, revealedPassword: 'fictional-alpha-rotated' })
  })

  it('clears the shown password when the reveal times out', async () => {
    vi.useFakeTimers()
    const { controller } = harness()

    await controller.togglePasswordReveal()
    expect(controller.state.value()).toMatchObject({ passwordVisible: true, revealedPassword: 'fictional-alpha-secret' })

    vi.advanceTimersByTime(30_000)

    expect(controller.state.value()).toMatchObject({ passwordVisible: false, revealedPassword: '' })
  })

  it('asks for the master password again when the presence window has closed', async () => {
    let presenceOpen = true
    vaultApi.revealLoginSecret.mockImplementation(async () => {
      if (!presenceOpen) throw new Error('presenceRequired')
      return 'fictional-alpha-secret'
    })
    const { controller } = harness()

    await controller.togglePasswordReveal()
    await controller.togglePasswordReveal()
    presenceOpen = false

    await controller.togglePasswordReveal()

    expect(vaultApi.revealLoginSecret).toHaveBeenCalledTimes(2)
    expect(controller.state.value()).toMatchObject({
      passwordVisible: false,
      passwordPresenceRequired: true,
      passwordPresenceFor: 'login-a',
      passwordPresenceIntent: 'reveal',
    })
  })

  it('drops the shown password when another login is selected', async () => {
    const { controller } = harness('login-a')
    await controller.togglePasswordReveal()
    expect(controller.state.value().revealedPassword).toBe('fictional-alpha-secret')

    await controller.selectEntry('login-b')

    expect(controller.state.value()).toMatchObject({ passwordVisible: false, revealedPassword: '' })
  })

  it('drops the shown password when the vault locks', async () => {
    const { controller } = harness()
    await controller.togglePasswordReveal()
    expect(controller.state.value().revealedPassword).toBe('fictional-alpha-secret')

    controller.clearSecrets()

    expect(controller.state.value()).toMatchObject({ passwordVisible: false, revealedPassword: '', passwordPresenceRequired: false })
  })
})

describe('bulk item actions', () => {
  it('adds the entered tag to every selected item', async () => {
    const { stores, feedback, controller } = harness()
    const updated = snapshotWith([
      { id: 'login-a', title: 'Northwind', tags: ['Travel'] },
      { id: 'login-b', title: 'Contoso', tags: ['Travel'] },
    ])
    vaultApi.addItemsTag.mockResolvedValue(updated)
    controller.startMultiSelect('login-a')
    controller.toggleMultiSelect('login-b', true)
    controller.setBulkTag('Travel')

    await controller.bulkTagSelected()

    expect(vaultApi.addItemsTag).toHaveBeenCalledWith(['login-a', 'login-b'], 'Travel')
    expect(stores.vault.value().snapshot).toBe(updated)
    expect(feedback.state.value().notice?.title).toBe('Tag added')
    expect(controller.state.value().multiSelect).toBe(false)
    expect(controller.state.value().bulkTag).toBe('')
  })

  it('refuses an empty tag before calling the backend', async () => {
    const { feedback, controller } = harness()
    controller.startMultiSelect('login-a')
    controller.setBulkTag('   ')

    await controller.bulkTagSelected()

    expect(vaultApi.addItemsTag).not.toHaveBeenCalled()
    expect(feedback.state.value().errorMessage).toBe('Enter a tag to add.')
  })

  it('moves the selected items through the existing folder command', async () => {
    const { stores, controller } = harness()
    const updated = snapshotWith([{ id: 'login-a', title: 'Northwind' }])
    vaultApi.bulkAssignFolder.mockResolvedValue(updated)
    controller.startMultiSelect('login-a')
    controller.setBulkFolderId('folder-1')

    await controller.bulkMoveSelected()

    expect(vaultApi.bulkAssignFolder).toHaveBeenCalledWith(['login-a'], 'folder-1')
    expect(stores.vault.value().snapshot).toBe(updated)
    expect(controller.state.value().multiSelect).toBe(false)
  })

  it('favourites every selected item', async () => {
    const { controller } = harness()
    const updated = snapshotWith([
      { id: 'login-a', title: 'Northwind' },
      { id: 'login-b', title: 'Contoso' },
    ])
    vaultApi.setItemFavourite.mockResolvedValue(updated)
    controller.startMultiSelect('login-a')
    controller.toggleMultiSelect('login-b', true)

    await controller.bulkFavouriteSelected()

    expect(vaultApi.setItemFavourite).toHaveBeenCalledTimes(2)
    expect(vaultApi.setItemFavourite).toHaveBeenCalledWith('login-a', true)
    expect(vaultApi.setItemFavourite).toHaveBeenCalledWith('login-b', true)
    expect(controller.state.value().multiSelect).toBe(false)
  })

  it('routes bulk delete through the approval path', () => {
    const { controller, deleted } = harness()
    controller.startMultiSelect('login-a')
    controller.toggleMultiSelect('login-b', true)

    controller.bulkDeleteSelected()

    expect(deleted).toEqual([['login-a', 'login-b']])
    expect(vaultApi.addItemsTag).not.toHaveBeenCalled()
  })
})

describe('auto-type', () => {
  it.each(['countdown', 'check', 'grant', 'selection', 'lock'])('leaving the login during %s cannot type later', async (step) => {
    vi.useFakeTimers()
    const { controller } = harness()
    let finish!: () => void
    const pending = new Promise<void>((resolve) => { finish = resolve })
    if (step === 'grant') {
      vaultApi.checkReleasePresence.mockRejectedValueOnce(new Error('presenceRequired'))
      vaultApi.grantPresence.mockReturnValueOnce(pending)
      await controller.startAutoType()
      controller.state.patch({ passwordPresenceSecret: 'fictional master password' })
    } else {
      vaultApi.checkReleasePresence.mockReturnValueOnce(step === 'countdown' ? Promise.resolve() : pending)
    }
    const running = step === 'grant' ? controller.confirmPasswordPresence() : controller.startAutoType()
    if (step === 'countdown') await running
    if (step === 'selection') controller.clearSelection()
    else if (step === 'lock') controller.clearSecrets()
    else controller.cancelAutoType()
    finish()
    await running
    await vi.advanceTimersByTimeAsync(5_000)
    expect(vaultApi.autoType).not.toHaveBeenCalled()
    expect(controller.state.value()).toMatchObject({ autoTypeCountdown: 0, passwordPresenceRequired: false })
  })

  it('asks for the master password before the countdown and types after it', async () => {
    vi.useFakeTimers()
    vaultApi.checkReleasePresence.mockRejectedValueOnce(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.autoType.mockResolvedValue(undefined)
    const { controller } = harness()

    await controller.startAutoType()

    expect(controller.state.value()).toMatchObject({ passwordPresenceRequired: true, passwordPresenceIntent: 'autotype', autoTypeCountdown: 0 })
    await vi.advanceTimersByTimeAsync(5_000)
    expect(vaultApi.autoType).not.toHaveBeenCalled()

    controller.state.patch({ passwordPresenceSecret: 'fictional master password' })
    await controller.confirmPasswordPresence()
    expect(controller.state.value()).toMatchObject({ passwordPresenceRequired: false, autoTypeCountdown: 3 })
    expect(vaultApi.autoType).not.toHaveBeenCalled()

    await vi.advanceTimersByTimeAsync(3_000)
    expect(vaultApi.autoType).toHaveBeenCalledWith('login-a')
  })

  it('starts the countdown at once while presence is still granted', async () => {
    vi.useFakeTimers()
    vaultApi.checkReleasePresence.mockResolvedValue(undefined)
    const { controller } = harness()

    await controller.startAutoType()

    expect(controller.state.value()).toMatchObject({ passwordPresenceRequired: false, autoTypeCountdown: 3 })
    controller.cancelAutoType()
  })

  it('never types after a cancelled master password check', async () => {
    vi.useFakeTimers()
    vaultApi.checkReleasePresence.mockRejectedValueOnce(new Error('presenceRequired'))
    const { controller } = harness()

    await controller.startAutoType()
    controller.cancelPasswordPresence()
    await vi.advanceTimersByTimeAsync(10_000)

    expect(vaultApi.autoType).not.toHaveBeenCalled()
  })
})

describe('secrets other than the password', () => {
  it('copies the backup codes in the host and passes nothing through the window', async () => {
    const { controller, stores } = harness()
    stores.vault.patch({ loginCard: { ...card('login-a'), backupCodeCount: 3 } })

    controller.copyBackupCodes()
    await vi.waitFor(() => expect(vaultApi.copyItemField).toHaveBeenCalledWith('login', 'login-a', 'backupCodes'))

    expect(vaultApi.copyToClipboard).not.toHaveBeenCalled()
  })

  it('does nothing for backup codes a login does not hold', () => {
    const { controller } = harness()

    controller.copyBackupCodes()

    expect(vaultApi.copyItemField).not.toHaveBeenCalled()
  })

  it('asks for the master password before copying backup codes and copies after the grant', async () => {
    const { controller, stores, presence } = harness()
    stores.vault.patch({ loginCard: { ...card('login-a'), backupCodeCount: 3 } })
    let granted = false
    vaultApi.grantPresence.mockImplementation(async () => { granted = true })
    vaultApi.copyItemField.mockImplementation(async () => {
      if (!granted) throw new Error('presenceRequired')
    })

    controller.copyBackupCodes()
    await vi.waitFor(() => expect(presence.state.value().open).toBe(true))
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(vaultApi.copyItemField).toHaveBeenCalledTimes(2)
  })

  it('copies a hidden custom field in the host by its slot', async () => {
    const { controller } = harness()

    controller.copyField('field:1', 'Security answer')
    await vi.waitFor(() => expect(vaultApi.copyItemField).toHaveBeenCalledWith('login', 'login-a', 'field:1'))
  })

  it('reveals a hidden custom field only after the master password check', async () => {
    const { controller, presence } = harness()
    let granted = false
    vaultApi.grantPresence.mockImplementation(async () => { granted = true })
    vaultApi.releaseItemField.mockImplementation(async () => {
      if (!granted) throw new Error('presenceRequired')
      return 'fictional-hidden-answer'
    })

    await controller.revealField('field:1')
    expect(controller.state.value().revealedFields).toEqual({})
    expect(presence.state.value().open).toBe(true)
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    await vi.waitFor(() => expect(controller.state.value().revealedFields).toEqual({ 'field:1': 'fictional-hidden-answer' }))
    expect(vaultApi.releaseItemField).toHaveBeenLastCalledWith('login', 'login-a', 'field:1')
  })

  it('drops revealed custom fields when another login is selected or the vault locks', async () => {
    const { controller } = harness()
    vaultApi.releaseItemField.mockResolvedValue('fictional-hidden-answer')

    await controller.revealField('field:0')
    expect(controller.state.value().revealedFields['field:0']).toBe('fictional-hidden-answer')
    const selecting = controller.selectEntry('login-b')
    expect(controller.state.value().revealedFields).toEqual({})
    await selecting

    await controller.revealField('field:0')
    controller.clearSecrets()
    expect(controller.state.value().revealedFields).toEqual({})
  })

  it('drops a reveal that finishes after another login is selected', async () => {
    const { controller } = harness()
    let finish: (value: string) => void = () => {}
    vaultApi.releaseItemField.mockReturnValue(new Promise<string>((resolve) => { finish = resolve }))

    const revealing = controller.revealField('field:0')
    const selecting = controller.selectEntry('login-b')
    finish('fictional-hidden-answer')
    await revealing
    await selecting

    expect(controller.state.value().revealedFields).toEqual({})
  })

  it('does not ask for the master password for a login that is no longer shown', async () => {
    const { controller, presence } = harness()
    let fail: (error: Error) => void = () => {}
    vaultApi.releaseItemField.mockReturnValue(new Promise<string>((_, reject) => { fail = reject }))

    const revealing = controller.revealField('field:0')
    const selecting = controller.selectEntry('login-b')
    fail(new Error('presenceRequired'))
    await revealing
    await selecting

    expect(presence.state.value().open).toBe(false)
  })

  it('opens the editor with hidden values kept and sends only their slots back', async () => {
    const { controller, stores } = harness()
    stores.vault.patch({
      loginCard: {
        ...card('login-a'),
        customFields: [
          { label: 'Member number', value: 'fictional-42', kind: 'text' },
          { label: 'Security answer', value: '', kind: 'secret' },
        ],
        secretFields: ['field:1'],
      },
    })
    vaultApi.saveLogin.mockResolvedValue({ id: 'login-a', snapshot: { entries: [], folders: [] } })

    controller.openEditor()
    const draft = controller.state.value().loginDraft
    expect(draft.customFields).toEqual([
      { label: 'Member number', value: 'fictional-42', kind: 'text' },
      { label: 'Security answer', value: '', kind: 'secret', keptFrom: 1 },
    ])
    controller.state.patch({ loginDraft: { ...draft, customFields: [draft.customFields![1], { label: '', value: '', kind: 'text' }] } })
    await controller.submit(false)

    expect(vaultApi.saveLogin).toHaveBeenCalledWith(expect.objectContaining({
      customFields: [{ label: 'Security answer', value: '', kind: 'secret' }],
      keptSecrets: ['field:0<-1'],
    }))
  })

  it('marks recovery by id without resubmitting legacy addresses or other fields', async () => {
    const { controller, stores } = harness()
    const editorAddresses = ['https://[', 'https://bad host']
    stores.vault.patch({ loginCard: { ...card('login-a'), url: '', urls: [], editorAddresses } })
    vaultApi.markLoginRecoveryNotApplicable.mockResolvedValue({ entries: [], folders: [] })

    await controller.markRecoveryNotApplicable()

    expect(vaultApi.markLoginRecoveryNotApplicable).toHaveBeenCalledExactlyOnceWith('login-a')
    expect(vaultApi.saveLogin).not.toHaveBeenCalled()
    expect(stores.vault.value().loginCard).toMatchObject({ editorAddresses, recoveryNotApplicable: true })
  })

  it('keeps the selected login when recovery finishes for another item', async () => {
    const { controller, stores } = harness()
    vaultApi.markLoginRecoveryNotApplicable.mockResolvedValue(snapshotWith([]))
    const pending = controller.markRecoveryNotApplicable()
    stores.vault.patch({ loginCard: card('login-b') })
    await pending

    expect(stores.vault.value().loginCard).toEqual(card('login-b'))
    expect(controller.state.value().recoveryActionWorking).toBe(false)
  })

  it('checks the password for breaches in the host without revealing it', async () => {
    const { controller } = harness()
    vaultApi.checkLoginBreach.mockResolvedValue({ breached: true, count: 4 })
    controller.toggleBreachCheck()

    await controller.runBreachCheck()

    expect(vaultApi.checkLoginBreach).toHaveBeenCalledWith('login-a')
    expect(vaultApi.revealLoginSecret).not.toHaveBeenCalled()
    expect(controller.state.value()).toMatchObject({ breachCheckResult: { breached: true, count: 4 }, revealedPassword: '' })
  })

  it('asks for the master password before a breach check and runs it after the grant', async () => {
    const { controller, presence } = harness()
    let granted = false
    vaultApi.grantPresence.mockImplementation(async () => { granted = true })
    vaultApi.checkLoginBreach.mockImplementation(async () => {
      if (!granted) throw new Error('presenceRequired')
      return { breached: false, count: 0 }
    })
    controller.toggleBreachCheck()

    await controller.runBreachCheck()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'check-password' })
    expect(controller.state.value().breachCheckWorking).toBe(false)

    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(controller.state.value().breachCheckResult).toEqual({ breached: false, count: 0 })
  })

  it('keeps an invalid website available for repair in the editor', () => {
    const { controller, stores } = harness()
    const editorAddresses = { url: 'https://[', urls: ['https://bad host'] }
    stores.vault.patch({ loginCard: { ...card('login-a'), url: '', urls: [], editorAddresses: [editorAddresses.url, ...editorAddresses.urls] } })
    controller.openEditor()
    expect(controller.state.value().loginDraft).toMatchObject(editorAddresses)
  })

  it('opens the editor without backup codes and keeps the saved ones unless told otherwise', async () => {
    const { controller, stores } = harness()
    stores.vault.patch({ loginCard: { ...card('login-a'), backupCodeCount: 2 } })

    controller.openEditor()

    expect(controller.state.value().loginDraft).toMatchObject({ backupCodes: [], keepBackupCodes: true })
    expect(controller.state.value().editorBackupCodeCount).toBe(2)
  })

  it('sends the keep flag with a save so the host retains the codes', async () => {
    const { controller, stores } = harness()
    stores.vault.patch({ loginCard: { ...card('login-a'), backupCodeCount: 2 } })
    vaultApi.saveLogin.mockResolvedValue({ id: 'login-a', snapshot: { entries: [], folders: [] } })

    controller.openEditor()
    await controller.submit(false)

    expect(vaultApi.saveLogin).toHaveBeenCalledWith(expect.objectContaining({ backupCodes: [], keepBackupCodes: true }))
  })
  it('keeps the search and filters after editing a login that stays in its folder', async () => {
    const { controller, stores } = harness()
    stores.selection.patch({ collectionFilter: 'folder-1', securityFilter: 'reused-password', searchQuery: 'north' })
    const before = snapshotWith([{ id: 'login-a', title: 'Northwind' }])
    before.entries[0].folderId = 'folder-1'
    stores.vault.patch({ snapshot: before })
    const after = snapshotWith([{ id: 'login-a', title: 'Northwind' }])
    after.entries[0].folderId = 'folder-1'
    vaultApi.saveLogin.mockResolvedValue({ id: 'login-a', snapshot: after })
    vaultApi.getLoginCard.mockResolvedValue(card('login-a'))

    controller.openEditor()
    await controller.submit(false)

    expect(stores.selection.value()).toMatchObject({ collectionFilter: 'folder-1', securityFilter: 'reused-password', searchQuery: 'north' })
  })

  it('follows a login to its new folder when an edit moves it', async () => {
    const { controller, stores } = harness()
    stores.selection.patch({ collectionFilter: 'folder-1', securityFilter: 'reused-password', searchQuery: 'north' })
    const before = snapshotWith([{ id: 'login-a', title: 'Northwind' }])
    before.entries[0].folderId = 'folder-1'
    stores.vault.patch({ snapshot: before })
    const after = snapshotWith([{ id: 'login-a', title: 'Northwind' }])
    after.entries[0].folderId = 'folder-2'
    vaultApi.saveLogin.mockResolvedValue({ id: 'login-a', snapshot: after })
    vaultApi.getLoginCard.mockResolvedValue(card('login-a'))

    controller.openEditor()
    await controller.submit(false)

    expect(stores.selection.value()).toMatchObject({ collectionFilter: 'folder-2', securityFilter: null, searchQuery: '' })
  })

  it('shows a new login by clearing the search and opening its folder', async () => {
    const { controller, stores } = harness()
    stores.selection.patch({ collectionFilter: 'folder-1', securityFilter: 'reused-password', searchQuery: 'north' })
    const after = snapshotWith([{ id: 'login-a', title: 'Northwind' }, { id: 'login-new', title: 'Fresh' }])
    after.entries[1].folderId = 'folder-2'
    vaultApi.saveLogin.mockResolvedValue({ id: 'login-new', snapshot: after })
    vaultApi.getLoginCard.mockResolvedValue(card('login-new'))

    controller.openNew()
    await controller.submit(false)

    expect(stores.selection.value()).toMatchObject({ collectionFilter: 'folder-2', securityFilter: null, searchQuery: '' })
  })
  it('says so when the site cannot be opened from the page and does not count it as used', async () => {
    const { controller, stores, feedback } = harness()
    vaultApi.openWebsite.mockRejectedValue(new Error('That address cannot be opened.'))

    await controller.openCurrentWebsite('northwind')

    expect(feedback.state.value().errorMessage).toBe('That address cannot be opened.')
    expect(vaultApi.recordItemUse).not.toHaveBeenCalled()
    expect(stores.selection.value().activeItemId).toBe('login-a')
  })

  it('says so when the site cannot be opened from the item menu and does not count it as used', async () => {
    const { controller, feedback } = harness()
    vaultApi.getLoginCard.mockResolvedValue({ ...card('login-a'), url: 'northwind' })
    vaultApi.openWebsite.mockRejectedValue(new Error('That address cannot be opened.'))

    await controller.openContextSite('login-a')

    expect(feedback.state.value().errorMessage).toBe('That address cannot be opened.')
    expect(vaultApi.recordItemUse).not.toHaveBeenCalled()
  })

  it('counts the login as used after the site opened', async () => {
    const { controller } = harness()
    vaultApi.openWebsite.mockResolvedValue(undefined)

    await controller.openCurrentWebsite('https://northwind.example')

    expect(vaultApi.openWebsite).toHaveBeenCalledWith('https://northwind.example')
    expect(vaultApi.recordItemUse).toHaveBeenCalledWith('login-a')
  })
})

describe('asking for the master password before a save that sets a secret', () => {
  const saved = { id: 'login-new', snapshot: snapshotWith([{ id: 'login-new', title: 'Fresh' }]) }

  function typedDraft(controller: ReturnType<typeof harness>['controller']) {
    controller.openNew('fictional-typed-secret')
    controller.state.patch({ loginDraft: { ...controller.state.value().loginDraft, title: 'Fresh', url: 'https://fresh.example' } })
    return controller.state.value().loginDraft
  }

  it('ignores a second submit while a save is in flight', async () => {
    const { controller } = harness()
    let release: (value: typeof saved) => void = () => {}
    vaultApi.saveLogin.mockImplementation(() => new Promise((resolve) => { release = resolve }))
    vaultApi.getLoginCard.mockResolvedValue(card('login-new'))
    typedDraft(controller)
    const first = controller.submit(false)
    await controller.submit(false)
    release(saved)
    await first
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1)
  })

  it('says so when another login save is still running once the password is accepted', async () => {
    const { controller, presence, feedback } = harness()
    vaultApi.saveLogin.mockRejectedValueOnce(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    typedDraft(controller)

    await controller.submit(false)
    controller.state.patch({ savingLogin: true })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1)
    expect(feedback.state.value().errorMessage).toBe('Sesame was busy with something else. Try again.')
    feedback.destroy()
  })

  it('keeps the typed draft, opens the prompt and saves once after a correct password', async () => {
    const { controller, presence, feedback } = harness()
    vaultApi.saveLogin.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce(saved)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.getLoginCard.mockResolvedValue(card('login-new'))
    const draft = typedDraft(controller)

    await controller.submit(false)
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'save-secret' })
    expect(controller.state.value().loginDraft).toEqual(draft)
    expect(controller.state.value().savingLogin).toBe(false)
    expect(feedback.state.value().errorMessage).toBe('')

    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(2)
    expect(vaultApi.saveLogin.mock.calls[1][0]).toEqual(vaultApi.saveLogin.mock.calls[0][0])
    expect(vaultApi.saveLogin.mock.calls[1][0]).toMatchObject({ password: 'fictional-typed-secret' })
    expect(feedback.state.value().notice?.title).toBe('Login saved')
  })

  it('opens no prompt for a refusal that arrives after the vault locked', async () => {
    const { controller, presence } = harness()
    let refuse: () => void = () => {}
    vaultApi.saveLogin.mockImplementationOnce(() => new Promise((_, reject) => { refuse = () => reject(new Error('presenceRequired')) }))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    typedDraft(controller)
    const saving = controller.submit(false)
    await vi.waitFor(() => expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1))
    presence.clearSecrets()
    controller.clearSecrets()
    refuse()
    await saving
    expect(presence.state.value().open).toBe(false)
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1)
  })

  it('saves nothing after a wrong password or a cancel', async () => {
    const { controller, presence } = harness()
    vaultApi.saveLogin.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password does not open this vault.'))
    const draft = typedDraft(controller)
    await controller.submit(false)
    presence.state.patch({ secret: 'fictional wrong password' })
    await presence.confirm()
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1)
    presence.cancel()
    await presence.confirm()
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1)
    expect(controller.state.value().loginDraft).toEqual(draft)
  })

  it('shows an error instead of asking again when the retry is refused too', async () => {
    const { controller, presence, feedback } = harness()
    vaultApi.saveLogin.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    typedDraft(controller)
    await controller.submit(false)
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(2)
    expect(presence.state.value().open).toBe(false)
    expect(feedback.state.value().errorMessage).toBe('The vault changed before Sesame could save. Try again.')
  })

  it('runs no retry after the vault locks with the prompt open', async () => {
    const { controller, presence } = harness()
    vaultApi.saveLogin.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    typedDraft(controller)
    await controller.submit(false)
    presence.clearSecrets()
    controller.clearSecrets()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.saveLogin).toHaveBeenCalledTimes(1)
  })
})


it('removes the previous login and copy target while the next selection loads or fails', async () => {
  const { controller, stores } = harness()
  await controller.togglePasswordReveal()
  let reject!: (reason: Error) => void
  vaultApi.getLoginCard.mockReturnValueOnce(new Promise((_, fail) => { reject = fail }))
  const selecting = controller.selectEntry('login-b')
  expect(stores.vault.value().loginCard).toBeNull()
  expect(controller.state.value().revealedPassword).toBe('')
  await controller.copySelectedField('password')
  expect(vaultApi.copyItemField).not.toHaveBeenCalled()
  reject(new Error('Unavailable'))
  await selecting
  expect(stores.vault.value().loginCard).toBeNull()
})

it.each(['$attention', 'tag:Work', '$recent', '$favourites', ''])('keeps non-folder filters after moving an item from %s', async (collectionFilter) => {
  const { stores, controller } = harness()
  const updated = snapshotWith([{ id: 'login-a', title: 'Northwind' }])
  updated.folders = [{ id: 'desk', name: 'Desk' }]
  vaultApi.bulkAssignFolder.mockResolvedValue(updated)
  vaultApi.createFolder.mockResolvedValue(updated)
  stores.selection.patch({ collectionFilter, activeItemId: 'login-a' })
  controller.openEntryMenu({ x: 1, y: 1 }, 'login-a')
  await controller.moveContext('desk')
  expect(stores.selection.value().collectionFilter).toBe(collectionFilter || 'desk')
  stores.selection.patch({ collectionFilter })
  controller.openEntryMenu({ x: 1, y: 1 }, 'login-a')
  controller.startNewFolderForContext()
  controller.setFolderActionName('Desk')
  await controller.confirmFolderAction()
  expect(stores.selection.value().collectionFilter).toBe(collectionFilter || 'desk')
})
