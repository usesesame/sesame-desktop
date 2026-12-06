import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createAppStores } from '../stores/app-stores'
import { createFeedbackController } from './feedback-controller'
import { createModalController } from './modal-controller'
import { createTrashController } from './trash-controller'

const vaultApi = vi.hoisted(() => ({
  deleteTrashedItem: vi.fn(),
  emptyTrash: vi.fn(),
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
  const controller = createTrashController({ stores, feedback, modals })
  return { controller, feedback, modals, stores }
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
