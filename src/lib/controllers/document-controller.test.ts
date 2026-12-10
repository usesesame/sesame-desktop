import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createAppStores } from '../stores/app-stores'
import { createDocumentController } from './document-controller'
import { createFeedbackController } from './feedback-controller'
import { createModalController } from './modal-controller'
import { createPresenceController } from './presence-controller'

const vaultApi = vi.hoisted(() => ({
  addDocumentAttachment: vi.fn(),
  deleteDocument: vi.fn(),
  getDocument: vi.fn(),
  grantPresence: vi.fn(),
  recordDiagnostic: vi.fn(),
  removeDocumentAttachment: vi.fn(),
  saveDocument: vi.fn(),
  saveDocumentAttachment: vi.fn(),
}))

vi.mock('../vault', () => ({ PRESENCE_REQUIRED: 'presenceRequired', ...vaultApi }))

const DOCUMENT = 'fictional-document'
const ATTACHMENT = 'fictional-attachment'

function harness() {
  const stores = createAppStores()
  const feedback = createFeedbackController()
  const modal = createModalController({ stores, feedback })
  const presence = createPresenceController()
  const controller = createDocumentController({ stores, feedback, modal, presence })
  controller.state.patch({ draft: { ...controller.state.value().draft, id: DOCUMENT } })
  return { controller, presence }
}

beforeEach(() => {
  vi.clearAllMocks()
  vaultApi.getDocument.mockResolvedValue({ id: DOCUMENT, title: 'Fictional document', attachments: [] })
})

describe('asking for the master password before removing an attachment', () => {
  it('opens the prompt when the vault refuses and removes the attachment once after a correct password', async () => {
    const { controller, presence } = harness()
    vaultApi.removeDocumentAttachment.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce({ id: DOCUMENT, snapshot: {} })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.removeAttachment(ATTACHMENT)
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'remove-attachment' })
    expect(controller.attachmentState.value()).toMatchObject({ attachmentError: '', removingAttachmentId: null })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.removeDocumentAttachment).toHaveBeenCalledTimes(2)
    expect(vaultApi.removeDocumentAttachment).toHaveBeenLastCalledWith(DOCUMENT, ATTACHMENT)
    expect(vaultApi.getDocument).toHaveBeenCalledWith(DOCUMENT)
  })

  it('removes nothing when the person cancels the prompt', async () => {
    const { controller, presence } = harness()
    vaultApi.removeDocumentAttachment.mockRejectedValueOnce(new Error('presenceRequired'))
    await controller.removeAttachment(ATTACHMENT)
    presence.cancel()
    expect(vaultApi.removeDocumentAttachment).toHaveBeenCalledTimes(1)
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
  })

  it('shows an error instead of a second prompt when the retry is refused too', async () => {
    const { controller, presence } = harness()
    vaultApi.removeDocumentAttachment.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.removeAttachment(ATTACHMENT)
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.removeDocumentAttachment).toHaveBeenCalledTimes(2)
    expect(presence.state.value().open).toBe(false)
    expect(controller.attachmentState.value().attachmentError).toBe('The vault changed before Sesame could remove the attachment. Try again.')
  })

  it('removes nothing when another document is open by the time the password is entered', async () => {
    const { controller, presence } = harness()
    vaultApi.removeDocumentAttachment.mockRejectedValueOnce(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.removeAttachment(ATTACHMENT)
    controller.clearSecrets()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.removeDocumentAttachment).toHaveBeenCalledTimes(1)
  })

  it('sends one removal when the button is pressed twice', async () => {
    const { controller } = harness()
    vaultApi.removeDocumentAttachment.mockResolvedValue({ id: DOCUMENT, snapshot: {} })
    await Promise.all([controller.removeAttachment(ATTACHMENT), controller.removeAttachment(ATTACHMENT)])
    expect(vaultApi.removeDocumentAttachment).toHaveBeenCalledTimes(1)
  })
})
