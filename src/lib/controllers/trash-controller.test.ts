import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createAppStores } from '../stores/app-stores'
import { createFeedbackController } from './feedback-controller'
import { createModalController } from './modal-controller'
import { createPresenceController } from './presence-controller'
import { createTrashController } from './trash-controller'

const vaultApi = vi.hoisted(() => ({
  deleteTrashedItem: vi.fn(),
  emptyTrash: vi.fn(),
  grantPresence: vi.fn(),
  PRESENCE_REQUIRED: 'presenceRequired',
  previewTrashedItem: vi.fn(),
  recordDiagnostic: vi.fn(),
  restoreTrashedItem: vi.fn(),
}))

vi.mock('../vault', () => vaultApi)

const item = { id: 'fictional-card', kind: 'card', deletedAt: 1_796_000_000 }

function harness() {
  const stores = createAppStores()
  const feedback = createFeedbackController()
  const modals = createModalController({ stores, feedback })
  const presence = createPresenceController()
  const controller = createTrashController({ stores, feedback, modals, presence })
  return { controller, feedback, modals, presence, stores }
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('deleting from Trash for good', () => {
  it('asks first and sends nothing until the person confirms', () => {
    const { controller, modals } = harness()
    controller.openPurgeOne(item)
    expect(modals.state.value().active).toEqual({ kind: 'purge-trash' })
    expect(controller.state.value().purgeTarget).toEqual({ scope: 'one', id: item.id, deletedAt: item.deletedAt, name: '' })
    controller.cancelPurge()
    expect(modals.state.value().active).toBeNull()
    expect(vaultApi.deleteTrashedItem).not.toHaveBeenCalled()
  })

  it('names the item when the person previewed it', async () => {
    const { controller } = harness()
    vaultApi.previewTrashedItem.mockResolvedValue({ kind: 'card', title: 'Fictional travel card' })
    await controller.preview(item.id)
    controller.openPurgeOne(item)
    expect(controller.state.value().purgeTarget).toMatchObject({ name: 'Fictional travel card' })
  })

  it('sends one request when confirm is pressed twice', async () => {
    const { controller } = harness()
    let finish: (value: unknown) => void = () => {}
    vaultApi.deleteTrashedItem.mockReturnValue(new Promise((resolve) => { finish = resolve }))
    controller.openPurgeOne(item)
    const first = controller.confirmPurge()
    const second = controller.confirmPurge()
    controller.cancelPurge()
    expect(controller.state.value().purgeTarget).not.toBeNull()
    finish({ trash: [] })
    await Promise.all([first, second])
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(1)
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledWith(item.id, item.deletedAt)
  })

  it('stores the new snapshot, drops the preview of that item and closes', async () => {
    const { controller, feedback, modals, stores } = harness()
    vaultApi.previewTrashedItem.mockResolvedValue({ kind: 'card', title: 'Fictional travel card' })
    vaultApi.deleteTrashedItem.mockResolvedValue({ trash: [] })
    await controller.preview(item.id)
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    expect(stores.vault.value().snapshot).toEqual({ trash: [] })
    expect(controller.state.value()).toMatchObject({ previewId: null, preview: null, purgeTarget: null, purging: false })
    expect(modals.state.value().active).toBeNull()
    expect(feedback.state.value().notice?.title).toBe('Deleted for good')
  })

  it('keeps the dialog open with the error when the vault refuses', async () => {
    const { controller, feedback, modals } = harness()
    vaultApi.deleteTrashedItem.mockRejectedValue(new Error('That deleted item is no longer in trash.'))
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    expect(modals.state.value().active).toEqual({ kind: 'purge-trash' })
    expect(feedback.state.value().errorMessage).toBe('That deleted item is no longer in trash.')
    expect(controller.state.value().purging).toBe(false)
  })

  it('empties the whole trash only after the person confirms', async () => {
    const { controller, feedback } = harness()
    vaultApi.emptyTrash.mockResolvedValue({ trash: [] })
    const second = { ...item, id: 'fictional-trash-second', deletedAt: item.deletedAt + 5 }
    controller.openPurgeAll([])
    expect(controller.state.value().purgeTarget).toBeNull()
    const shown = [item, second]
    controller.openPurgeAll(shown)
    shown.push({ ...item, id: 'fictional-trash-late', deletedAt: item.deletedAt + 9 })
    expect(controller.state.value().purgeTarget).toEqual({ scope: 'all', entries: [item, second] })
    expect(vaultApi.emptyTrash).not.toHaveBeenCalled()
    await controller.confirmPurge()
    expect(vaultApi.emptyTrash).toHaveBeenCalledWith([item, second])
    expect(vaultApi.deleteTrashedItem).not.toHaveBeenCalled()
    expect(feedback.state.value().notice).toMatchObject({ title: 'Trash emptied', message: 'They can no longer be restored.' })
  })

  it('does not say the trash is empty when entries deleted since then remain', async () => {
    const { controller, feedback } = harness()
    const late = { ...item, id: 'fictional-trash-late', deletedAt: item.deletedAt + 9 }
    vaultApi.emptyTrash.mockResolvedValue({ trash: [late] })
    controller.openPurgeAll([item])
    await controller.confirmPurge()
    expect(feedback.state.value().notice).toMatchObject({ title: 'Deleted for good', message: 'Items deleted since you opened this are still in Trash.' })
  })

  it('says item rather than items when the trash held one entry', async () => {
    const { controller, feedback } = harness()
    vaultApi.emptyTrash.mockResolvedValue({ trash: [] })
    controller.openPurgeAll([item])
    await controller.confirmPurge()
    expect(feedback.state.value().notice?.message).toBe('It can no longer be restored.')
  })

  it('forgets the target and the preview on lock', async () => {
    const { controller } = harness()
    vaultApi.previewTrashedItem.mockResolvedValue({ kind: 'card', title: 'Fictional travel card' })
    await controller.preview(item.id)
    controller.openPurgeOne(item)
    controller.clearSecrets()
    expect(controller.state.value()).toMatchObject({ preview: null, purgeTarget: null })
  })
})

describe('asking for the master password before deleting for good', () => {
  const refused = () => Promise.reject(new Error('presenceRequired'))

  it('says so when another purge is still running once the password is accepted', async () => {
    const { controller, feedback, presence } = harness()
    vaultApi.deleteTrashedItem.mockImplementationOnce(refused)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    controller.state.patch({ purging: true })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(1)
    expect(feedback.state.value().errorMessage).toBe('Sesame was busy with something else. Try again.')
    feedback.destroy()
  })

  it('opens the prompt when the vault refuses and purges once after a correct password', async () => {
    const { controller, feedback, modals, presence, stores } = harness()
    vaultApi.deleteTrashedItem.mockImplementationOnce(refused).mockResolvedValueOnce({ trash: [] })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    expect(modals.state.value().active).toBeNull()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'delete-for-good' })
    expect(feedback.state.value().errorMessage).toBe('')
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(1)

    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password')
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(2)
    expect(vaultApi.deleteTrashedItem).toHaveBeenLastCalledWith(item.id, item.deletedAt)
    expect(stores.vault.value().snapshot).toEqual({ trash: [] })
    expect(presence.state.value().open).toBe(false)
    expect(feedback.state.value().notice?.title).toBe('Deleted for good')
  })

  it('retries emptying with the same shown entries', async () => {
    const { controller, presence } = harness()
    const shown = [item, { ...item, id: 'fictional-trash-second', deletedAt: item.deletedAt + 5 }]
    vaultApi.emptyTrash.mockImplementationOnce(refused).mockResolvedValueOnce({ trash: [] })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openPurgeAll(shown)
    await controller.confirmPurge()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.emptyTrash).toHaveBeenCalledTimes(2)
    expect(vaultApi.emptyTrash).toHaveBeenNthCalledWith(1, shown)
    expect(vaultApi.emptyTrash).toHaveBeenNthCalledWith(2, shown)
  })

  it('purges nothing after a wrong password', async () => {
    const { controller, presence } = harness()
    vaultApi.deleteTrashedItem.mockImplementation(refused)
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password does not open this vault.'))
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    presence.state.patch({ secret: 'fictional wrong password' })
    await presence.confirm()
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(1)
    expect(presence.state.value()).toMatchObject({ open: true, error: 'That master password does not open this vault.' })
  })

  it('purges nothing when the prompt is cancelled or the vault locks', async () => {
    const { controller, presence } = harness()
    vaultApi.deleteTrashedItem.mockImplementation(refused)
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    presence.cancel()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(1)

    controller.openPurgeOne(item)
    await controller.confirmPurge()
    presence.clearSecrets()
    controller.clearSecrets()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(2)
  })

  it('shows an error instead of asking again when the retry is refused too', async () => {
    const { controller, feedback, presence } = harness()
    vaultApi.deleteTrashedItem.mockImplementation(refused)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(2)
    expect(presence.state.value().open).toBe(false)
    expect(feedback.state.value().errorMessage).toBe('The vault changed before Sesame could delete. Try again.')
    expect(vaultApi.recordDiagnostic).not.toHaveBeenCalled()
    expect(controller.state.value().purging).toBe(false)
  })

  it('sends one retry when the purge is confirmed again while it runs', async () => {
    const { controller, presence } = harness()
    let finish: (value: unknown) => void = () => {}
    vaultApi.deleteTrashedItem.mockImplementationOnce(refused).mockReturnValueOnce(new Promise((resolve) => { finish = resolve }))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    presence.state.patch({ secret: 'fictional master password' })
    const retry = presence.confirm()
    await vi.waitFor(() => expect(controller.state.value().purging).toBe(true))
    controller.openPurgeOne(item)
    await controller.confirmPurge()
    finish({ trash: [] })
    await retry
    expect(vaultApi.deleteTrashedItem).toHaveBeenCalledTimes(2)
  })
})
