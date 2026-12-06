import type { AppStores } from '../stores/app-stores'
import type { ItemPreview, TrashSummary } from '../types'
import { deleteTrashedItem, emptyTrash, previewTrashedItem, recordDiagnostic, restoreTrashedItem } from '../vault'
import { controllerStore } from './controller-store'
import type { FeedbackController } from './feedback-controller'
import type { ModalController } from './modal-controller'

interface TrashControllerOptions {
  stores: AppStores
  feedback: FeedbackController
  modals: ModalController
}

export type PurgeTarget =
  | { scope: 'one'; id: string; deletedAt: number; name: string }
  | { scope: 'all'; entries: TrashSummary[] }

/// Restore is never blind: a non-secret preview for that one id comes first.
export function createTrashController({ stores, feedback, modals }: TrashControllerOptions) {
  const { vault } = stores
  const state = controllerStore({
    restoringId: null as string | null,
    previewingId: null as string | null,
    previewId: null as string | null,
    preview: null as ItemPreview | null,
    purgeTarget: null as PurgeTarget | null,
    purging: false,
  })

  function closePurge() {
    state.patch({ purgeTarget: null })
    modals.close('purge-trash')
  }

  return {
    state,
    async preview(id: string) {
      state.patch({ previewingId: id })
      feedback.clearError()
      try {
        const preview = await previewTrashedItem(id)
        state.patch({ previewId: id, preview })
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ previewingId: null })
      }
    },
    cancelPreview() {
      state.patch({ previewId: null, preview: null })
    },
    async restore(id: string) {
      state.patch({ restoringId: id })
      feedback.clearError()
      try {
        const result = await restoreTrashedItem(id)
        vault.patch({ snapshot: result.snapshot })
        state.patch({ previewId: null, preview: null })
        feedback.showNotice('Item restored', 'The deleted item is back in your vault.')
      } catch (error) {
        void recordDiagnostic('vault_save', 'failed')
        feedback.setError(error)
      } finally {
        state.patch({ restoringId: null })
      }
    },
    openPurgeOne(item: TrashSummary) {
      if (state.value().purging) return
      const current = state.value()
      const name = current.previewId === item.id && current.preview?.title ? current.preview.title : ''
      if (modals.open({ kind: 'purge-trash' })) {
        state.patch({ purgeTarget: { scope: 'one', id: item.id, deletedAt: item.deletedAt, name } })
      }
    },
    openPurgeAll(entries: TrashSummary[]) {
      if (state.value().purging || entries.length === 0) return
      if (modals.open({ kind: 'purge-trash' })) state.patch({ purgeTarget: { scope: 'all', entries: [...entries] } })
    },
    cancelPurge() {
      if (state.value().purging) return
      closePurge()
    },
    async confirmPurge() {
      const { purgeTarget, purging, previewId } = state.value()
      if (purging || !purgeTarget) return
      state.patch({ purging: true })
      feedback.clearError()
      try {
        const snapshot = purgeTarget.scope === 'one'
          ? await deleteTrashedItem(purgeTarget.id, purgeTarget.deletedAt)
          : await emptyTrash(purgeTarget.entries)
        vault.patch({ snapshot })
        if (purgeTarget.scope === 'all' || previewId === purgeTarget.id) state.patch({ previewId: null, preview: null })
        closePurge()
        if (purgeTarget.scope === 'one') feedback.showNotice('Deleted for good', 'It can no longer be restored.')
        else if (snapshot.trash.length > 0) feedback.showNotice('Deleted for good', 'Items deleted since you opened this are still in Trash.')
        else if (purgeTarget.entries.length === 1) feedback.showNotice('Trash emptied', 'It can no longer be restored.')
        else feedback.showNotice('Trash emptied', 'They can no longer be restored.')
      } catch (error) {
        void recordDiagnostic('vault_save', 'failed')
        feedback.setError(error)
      } finally {
        state.patch({ purging: false })
      }
    },
    clearSecrets() {
      state.set({ restoringId: null, previewingId: null, previewId: null, preview: null, purgeTarget: null, purging: false })
    },
  }
}
