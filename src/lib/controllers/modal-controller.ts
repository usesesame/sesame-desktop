import type { AppStores } from '../stores/app-stores'
import type { FeedbackController } from './feedback-controller'
import { controllerStore } from './controller-store'

export type ActiveModal =
  | { kind: 'pin-setup' }
  | { kind: 'remove-pin' }
  | { kind: 'change-master-password' }
  | { kind: 'import' }
  | { kind: 'restore' }
  | { kind: 'backup-drill' }
  | { kind: 'login-editor' }
  | { kind: 'delete-login'; entryId: string }
  | { kind: 'identity-editor' }
  | { kind: 'delete-identity'; identityId: string }
  | { kind: 'secure-note-editor' }
  | { kind: 'delete-secure-note'; noteId: string }
  | { kind: 'card-editor' }
  | { kind: 'delete-card'; cardId: string }
  | { kind: 'wifi-network-editor' }
  | { kind: 'delete-wifi-network'; networkId: string }
  | { kind: 'ssh-key-editor' }
  | { kind: 'delete-ssh-key'; keyId: string }
  | { kind: 'software-license-editor' }
  | { kind: 'delete-software-license'; licenseId: string }
  | { kind: 'document-editor' }
  | { kind: 'delete-document'; documentId: string }
  | { kind: 'custom-record-editor' }
  | { kind: 'delete-custom-record'; recordId: string }
  | { kind: 'data-controls' }
  | { kind: 'delete-vault' }
  | { kind: 'merge' }
  | { kind: 'folder-manager' }
  | { kind: 'folder-name' }
  | { kind: 'purge-trash' }
  | null

export type ModalKind = NonNullable<ActiveModal>['kind']

export interface ModalState {
  active: ActiveModal
}

export interface ModalControllerOptions {
  stores: AppStores
  feedback: FeedbackController
}

export interface ModalController {
  state: ReturnType<typeof controllerStore<ModalState>>
  open(modal: ActiveModal): boolean
  close(kind?: ModalKind): void
  closeAll(): void
  lockCleared(): void
  browserFillMayShow(): boolean
  identityFillMayShow(): boolean
  cardFillMayShow(): boolean
  totpFillMayShow(): boolean
  browserSaveMayShow(): boolean
  browserChangeMayShow(): boolean
  browserCreateMayShow(): boolean
  terminalMayShow(): boolean
}

export function createModalController({ stores, feedback }: ModalControllerOptions): ModalController {
  const state = controllerStore<ModalState>({ active: null })

  function open(modal: ActiveModal): boolean {
    if (modal === null) return true
    if (otherBrowserRequestOpen() || stores.terminalApproval.value().request !== null) return false
    const current = state.value().active
    if (current !== null && modalKindsConflict(current.kind, modal.kind)) {
      return false
    }
    clearSecretBearingModal(current)
    state.patch({ active: modal })
    feedback.clearError()
    return true
  }

  function close(kind?: ModalKind) {
    const current = state.value().active
    if (current === null) return
    if (kind && current.kind !== kind) return
    clearSecretBearingModal(current)
    state.patch({ active: null })
  }

  function closeAll() {
    const current = state.value().active
    if (current) clearSecretBearingModal(current)
    state.patch({ active: null })
  }

  function lockCleared() {
    closeAll()
  }

  function otherBrowserRequestOpen(own?: string): boolean {
    return (own !== 'browserFill' && stores.browserFill.value().request !== null)
      || (own !== 'browserIdentityFill' && stores.browserIdentityFill.value().request !== null)
      || (own !== 'browserCardFill' && stores.browserCardFill.value().request !== null)
      || (own !== 'browserTotpFill' && stores.browserTotpFill.value().request !== null)
      || (own !== 'browserSave' && stores.browserSave.value().request !== null)
      || (own !== 'browserChange' && stores.browserChange.value().request !== null)
      || (own !== 'browserCreate' && stores.browserCreate.value().request !== null)
  }

  function browserFillMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserFill')
  }

  function identityFillMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserIdentityFill')
  }

  function cardFillMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserCardFill')
  }

  function totpFillMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserTotpFill')
  }

  function browserSaveMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserSave')
  }

  function browserChangeMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserChange')
  }

  function browserCreateMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen('browserCreate')
  }

  function terminalMayShow(): boolean {
    return state.value().active === null && !otherBrowserRequestOpen()
  }

  return {
    state,
    open,
    close,
    closeAll,
    lockCleared,
    browserFillMayShow,
    identityFillMayShow,
    cardFillMayShow,
    totpFillMayShow,
    browserSaveMayShow,
    browserChangeMayShow,
    browserCreateMayShow,
    terminalMayShow,
  }
}

function modalKindsConflict(a: NonNullable<ActiveModal>['kind'], b: NonNullable<ActiveModal>['kind']): boolean {
  if (a === 'restore' || b === 'restore') return true
  if (a === 'delete-login' || b === 'delete-login') return true
  if (a === 'purge-trash' || b === 'purge-trash') return true
  return a === b
}

function clearSecretBearingModal(modal: ActiveModal) {
  void modal
}
