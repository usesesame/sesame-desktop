import type { AppStores } from '../stores/app-stores'
import type { LegacyField, SecretView, VaultSnapshot } from '../types'
import { recordDiagnostic } from '../vault'
import { controllerStore } from './controller-store'
import type { FeedbackController } from './feedback-controller'
import type { ActiveModal, ModalController, ModalKind } from './modal-controller'
import { BUSY_AFTER_CHECK, type PresenceController } from './presence-controller'
import { undoDeleteAction } from './undo-delete'
import { isolatedVaultText } from '../vault-text'

export interface RecordControllerOptions {
  stores: AppStores
  feedback: FeedbackController
  modal: ModalController
  presence: PresenceController
}

const SAVE_ASKED_AGAIN = 'The vault changed before Sesame could save. Try again.'

interface RecordLike {
  id: string
  legacyFields?: LegacyField[]
}

export interface RecordConfig<TItem extends RecordLike, TInput extends { id?: string }> {
  editorModal: NonNullable<ActiveModal>
  deleteModalKind: ModalKind
  deleteModal(id: string): NonNullable<ActiveModal>
  emptyDraft(): TInput
  draftFrom(item: SecretView<TItem>): TInput
  draftTitle(draft: TInput): string
  api: {
    get(id: string): Promise<SecretView<TItem>>
    save(input: TInput): Promise<{ id: string; snapshot: VaultSnapshot }>
    delete(id: string): Promise<{ deletedId: string; snapshot: VaultSnapshot }>
  }
  copy: {
    addTitle: string
    editTitle: string
    savedNotice(isNew: boolean, title: string): { title: string; body: string }
    deletedNotice(title: string): { title: string; body: string }
  }
}

/// Full records fetch one at a time; the draft must not survive a lock.
export function createRecordController<TItem extends RecordLike, TInput extends { id?: string }>(
  { stores, feedback, modal, presence }: RecordControllerOptions,
  config: RecordConfig<TItem, TInput>,
) {
  const { vault } = stores
  const editorModalKind = config.editorModal.kind
  const state = controllerStore({
    draft: config.emptyDraft(),
    editorTitle: config.copy.addTitle,
    saving: false,
    loading: false,
    legacyFields: [] as LegacyField[],
    deleteCandidate: null as { id: string; title: string } | null,
    deleteWorking: false,
  })

  let editorRequest = 0

  function closeEditor() {
    editorRequest += 1
    modal.close(editorModalKind)
    state.patch({ draft: config.emptyDraft(), legacyFields: [] })
  }

  async function saveDraft(draft: TInput, retried: boolean) {
    if (state.value().saving) {
      if (retried) feedback.setError(new Error(BUSY_AFTER_CHECK))
      return
    }
    state.patch({ saving: true })
    feedback.clearError()
    const since = presence.session()
    try {
      const result = await config.api.save(draft)
      vault.patch({ snapshot: result.snapshot })
      closeEditor()
      const notice = config.copy.savedNotice(!draft.id, isolatedVaultText(config.draftTitle(draft)))
      feedback.showNotice(notice.title, notice.body)
    } catch (error) {
      if (presence.required(error) && !retried) {
        presence.ask('save-secret', () => saveDraft(draft, true), since)
        return
      }
      feedback.setError(presence.required(error) ? new Error(SAVE_ASKED_AGAIN) : error)
    } finally {
      state.patch({ saving: false })
    }
  }

  return {
    state,
    openNew() {
      const opened = modal.open(config.editorModal)
      if (!opened) return
      editorRequest += 1
      state.patch({ draft: config.emptyDraft(), editorTitle: config.copy.addTitle, legacyFields: [] })
      feedback.clearError()
    },
    async openEditor(id: string) {
      const opened = modal.open(config.editorModal)
      if (!opened) return
      const request = ++editorRequest
      state.patch({ loading: true })
      feedback.clearError()
      try {
        const item = await config.api.get(id)
        if (request !== editorRequest) return
        state.patch({ draft: config.draftFrom(item), editorTitle: config.copy.editTitle, legacyFields: item.legacyFields ?? [] })
      } catch (error) {
        if (request !== editorRequest) return
        modal.close(editorModalKind)
        feedback.setError(error)
      } finally {
        if (request === editorRequest) state.patch({ loading: false })
      }
    },
    closeEditor,
    setDraft(draft: TInput) {
      state.patch({ draft })
    },
    async save() {
      await saveDraft(state.value().draft, false)
    },
    requestDelete(id: string, title: string) {
      const opened = modal.open(config.deleteModal(id))
      if (opened) state.patch({ deleteCandidate: { id, title } })
    },
    cancelDelete() {
      modal.close(config.deleteModalKind)
      state.patch({ deleteCandidate: null })
    },
    async confirmDelete() {
      const candidate = state.value().deleteCandidate
      if (!candidate) return
      state.patch({ deleteWorking: true })
      feedback.clearError()
      try {
        const result = await config.api.delete(candidate.id)
        vault.patch({ snapshot: result.snapshot })
        modal.close(config.deleteModalKind)
        state.patch({ deleteCandidate: null })
        const notice = config.copy.deletedNotice(isolatedVaultText(candidate.title))
        feedback.showNotice(notice.title, notice.body, undoDeleteAction([candidate.id], { stores, feedback }))
      } catch (error) {
        void recordDiagnostic('vault_save', 'failed')
        feedback.setError(error)
      } finally {
        state.patch({ deleteWorking: false })
      }
    },
    clearSecrets() {
      modal.closeAll()
      state.set({
        draft: config.emptyDraft(),
        editorTitle: config.copy.addTitle,
        saving: false,
        loading: false,
        legacyFields: [],
        deleteCandidate: null,
        deleteWorking: false,
      })
    },
  }
}

export type RecordController<TItem extends RecordLike, TInput extends { id?: string }> = ReturnType<
  typeof createRecordController<TItem, TInput>
>
