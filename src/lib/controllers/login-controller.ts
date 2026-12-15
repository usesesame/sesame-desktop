import type { AppStores } from '../stores/app-stores'
import type { BreachCheckResult, CleanupEntry, Folder, LoginInput, VaultEntry } from '../types'
import { derived } from 'svelte/store'
import {
  addItemsTag,
  autoType,
  bulkAssignFolder,
  checkLoginBreach,
  checkReleasePresence,
  copyItemField,
  copyToClipboard,
  copyTotpCode,
  createFolder,
  deleteFolder,
  getLoginCard,
  grantPresence,
  openWebsite,
  PRESENCE_REQUIRED,
  markLoginRecoveryNotApplicable,
  recordDiagnostic,
  renameFolder,
  recordItemUse,
  releaseItemField,
  revealLoginSecret,
  saveLogin,
  setItemFavourite,
} from '../vault'
import { draftFields, fieldsInput, type DraftField } from '../kept-secrets'
import { FAVOURITES_FILTER, RECENT_FILTER, rememberRecent } from '../vault-collections'
import { uniqueTags, vaultItems } from '../vault-items'
import { controllerStore } from './controller-store'
import { messageFor, type FeedbackController } from './feedback-controller'
import type { ModalController } from './modal-controller'
import { BUSY_AFTER_CHECK, type PresenceController } from './presence-controller'
import { isolatedVaultText } from '../vault-text'

const AUTO_TYPE_COUNTDOWN_SECONDS = 3
const PASSWORD_REVEAL_TIMEOUT_MS = 30_000

export type PasswordIntent = 'reveal' | 'copy' | 'autotype'

  function copyFieldLabel(field: 'username' | 'email' | 'password'): string {
  return field === 'username' ? 'Username' : field === 'email' ? 'Email' : 'Password'
}

const SAVE_ASKED_AGAIN = 'The vault changed before Sesame could save. Try again.'

function emptyLoginDraft(password = ''): LoginInput {
  return {
    title: '', url: '', urls: [], tags: [], username: '', email: '', password, folder: '', totp: undefined, backupCodes: [],
    recoveryEmail: '', recoveryPhone: '', recoveryNotApplicable: false, notes: '', keepBackupCodes: false, matchRule: 'exact',
    customFields: [],
  }
}

function loginInputFrom(draft: LoginInput): LoginInput {
  const rows = ((draft.customFields ?? []) as DraftField[]).filter((row) => row.label.trim() || row.value || row.keptFrom !== undefined)
  const { fields, keptSecrets } = fieldsInput(rows)
  return { ...draft, customFields: fields, keptSecrets }
}

interface LoginControllerOptions {
  stores: AppStores
  feedback: FeedbackController
  modal: ModalController
  presence: PresenceController
  refreshDiagnostics: () => Promise<void>
  requestDelete: (entry: CleanupEntry) => void
  requestBulkDelete: (entries: CleanupEntry[]) => void
  deleteConfirmed: (entry: CleanupEntry) => Promise<void>
}

export function createLoginController({ stores, feedback, modal, presence, refreshDiagnostics, requestDelete, requestBulkDelete, deleteConfirmed }: LoginControllerOptions) {
  const { selection, settings, totp, vault } = stores
  const state = controllerStore({
    passwordVisible: false,
    revealedPassword: '',
    revealedFields: {} as Record<string, string>,
    passwordPresenceRequired: false,
    passwordPresenceFor: '',
    passwordPresenceIntent: 'reveal' as PasswordIntent,
    passwordPresenceSecret: '',
    passwordPresenceError: '',
    savingLogin: false,
    editorTitle: 'Add a login',
    editorFocusUrl: false,
    editorHasTotp: false,
    editorBackupCodeCount: 0,
    loginDraft: emptyLoginDraft(),
    entryMenu: null as { id: string; x: number; y: number } | null,
    folderWorking: false,
    folderAction: null as { kind: 'move' | 'rename'; ids: string[]; folderId?: string; name: string } | null,
    recoveryActionWorking: false,
    // Session-only: sent only in the breach-check request itself.
    breachCheckEntryId: '',
    breachCheckOpen: false,
    breachCheckWorking: false,
    breachCheckResult: null as BreachCheckResult | null,
    breachCheckError: '',
    autoTypeEntryId: '',
    autoTypeCountdown: 0,
    multiSelect: false,
    selectedIds: [] as string[],
    bulkFolderId: '',
    bulkTag: '',
  })
  let selectionRequestToken = 0
  let revealGeneration = 0
  let autoTypeGeneration = 0
  let autoTypeTimer: ReturnType<typeof setTimeout> | null = null
  let passwordHideTimer: ReturnType<typeof setTimeout> | null = null
  const fieldHideTimers = new Map<string, ReturnType<typeof setTimeout>>()

  function hideField(key: string) {
    const timer = fieldHideTimers.get(key)
    if (timer) clearTimeout(timer)
    fieldHideTimers.delete(key)
    const { [key]: _hidden, ...rest } = state.value().revealedFields
    state.patch({ revealedFields: rest })
  }

  function hideAllFields() {
    for (const timer of fieldHideTimers.values()) clearTimeout(timer)
    fieldHideTimers.clear()
    state.patch({ revealedFields: {} })
  }

  async function revealField(key: string): Promise<void> {
    const card = vault.value().loginCard
    if (!card) return
    const requestToken = selectionRequestToken
    const stillShown = () => requestToken === selectionRequestToken && selection.value().activeItemId === card.id && vault.value().loginCard?.id === card.id
    const since = presence.session()
    try {
      const value = await releaseItemField('login', card.id, key)
      if (!stillShown() || !vault.value().status.unlocked) return
      state.patch({ revealedFields: { ...state.value().revealedFields, [key]: value } })
      const previous = fieldHideTimers.get(key)
      if (previous) clearTimeout(previous)
      fieldHideTimers.set(key, setTimeout(() => hideField(key), PASSWORD_REVEAL_TIMEOUT_MS))
    } catch (error) {
      if (!stillShown()) return
      if (presence.required(error)) presence.ask('reveal-field', () => { if (stillShown()) void revealField(key) }, since)
      else feedback.setError(error)
    }
  }

  function clearPasswordHideTimer() {
    if (passwordHideTimer) clearTimeout(passwordHideTimer)
    passwordHideTimer = null
  }

  function armPasswordHideTimer() {
    clearPasswordHideTimer()
    passwordHideTimer = setTimeout(() => {
      passwordHideTimer = null
      state.patch({ passwordVisible: false, revealedPassword: '' })
    }, PASSWORD_REVEAL_TIMEOUT_MS)
  }

  function stopAutoTypeCountdown() {
    autoTypeGeneration += 1
    if (autoTypeTimer) clearTimeout(autoTypeTimer)
    autoTypeTimer = null
  }
  function cancelAutoType() {
    stopAutoTypeCountdown()
    state.patch({ autoTypeEntryId: '', autoTypeCountdown: 0 })
    if (state.value().passwordPresenceIntent === 'autotype') {
      state.patch({ passwordPresenceRequired: false, passwordPresenceFor: '', passwordPresenceSecret: '', passwordPresenceError: '', passwordPresenceIntent: 'reveal' })
    }
  }

  const folderOptions = derived(vault, ($vault) => [...($vault.snapshot?.folders ?? [])].sort((left, right) => left.name.localeCompare(right.name)))
  const contextEntry = derived([state, vault], ([$state, $vault]) => $state.entryMenu
    ? $vault.snapshot?.entries.find((entry) => entry.id === $state.entryMenu?.id) ?? null
    : null)
  const loginIds = derived(vault, ($vault) => new Set(($vault.snapshot?.entries ?? []).map((entry) => entry.id)))

  function beginAutoTypeCountdown(id: string) {
    if (state.value().autoTypeCountdown > 0) return
    stopAutoTypeCountdown()
    state.patch({ autoTypeEntryId: id, autoTypeCountdown: AUTO_TYPE_COUNTDOWN_SECONDS })
    const tick = () => {
      const remaining = state.value().autoTypeCountdown - 1
      if (remaining <= 0) {
        state.patch({ autoTypeCountdown: 0 })
        void (async () => {
          feedback.clearError()
          try {
            await autoType(id)
            feedback.showNotice('Typed', 'Sesame sent the saved sign-in details to the focused window.')
          } catch (error) {
            feedback.setError(error instanceof Error && error.message === PRESENCE_REQUIRED ? new Error('Confirm your master password again, then start auto-type.') : error)
          } finally {
            if (state.value().autoTypeEntryId === id) state.patch({ autoTypeEntryId: '' })
          }
        })()
        return
      }
      state.patch({ autoTypeCountdown: remaining })
      autoTypeTimer = setTimeout(tick, 1000)
    }
    autoTypeTimer = setTimeout(tick, 1000)
  }

  async function readPassword(id: string, intent: PasswordIntent): Promise<string> {
    const generation = revealGeneration
    try {
      const secret = await revealLoginSecret(id)
      if (generation !== revealGeneration || !vault.value().status.unlocked) return ''
      state.patch({ passwordPresenceRequired: false })
      return secret
    } catch (error) {
      if (generation !== revealGeneration) return ''
      if (error instanceof Error && error.message === PRESENCE_REQUIRED) {
        state.patch({ passwordPresenceRequired: true, passwordPresenceFor: id, passwordPresenceIntent: intent, passwordPresenceSecret: '', passwordPresenceError: '' })
      } else {
        feedback.setError(error)
      }
      return ''
    }
  }

  async function ensureRevealed(id: string): Promise<string> {
    const secret = await readPassword(id, 'reveal')
    if (!secret || selection.value().activeItemId !== id) return ''
    state.patch({ revealedPassword: secret })
    return secret
  }

  async function copyPassword(id: string): Promise<boolean> {
    const generation = revealGeneration
    try {
      await copyItemField('login', id, 'password')
    } catch (error) {
      if (generation !== revealGeneration) return false
      if (error instanceof Error && error.message === PRESENCE_REQUIRED) {
        state.patch({ passwordPresenceRequired: true, passwordPresenceFor: id, passwordPresenceIntent: 'copy', passwordPresenceSecret: '', passwordPresenceError: '' })
      } else {
        void recordDiagnostic('clipboard', 'failed')
        void refreshDiagnostics()
        feedback.setError(error)
      }
      return false
    }
    state.patch({ passwordPresenceRequired: false })
    void markUsed(id)
    feedback.showNotice('Password copied', `Clears after ${settings.value().clipboardClearSeconds} seconds if the clipboard has not changed.`)
    return true
  }

  async function copyLoginSecret(id: string, field: string, label: string): Promise<void> {
    const since = presence.session()
    try {
      await copyItemField('login', id, field)
    } catch (error) {
      if (presence.required(error)) {
        presence.ask('copy-field', () => copyLoginSecret(id, field, label), since)
        return
      }
      void recordDiagnostic('clipboard', 'failed')
      void refreshDiagnostics()
      feedback.setError(error)
      return
    }
    if (field === 'backupCodes') void markUsed(id)
    feedback.showNotice(`${isolatedVaultText(label)} copied`, `Clears after ${settings.value().clipboardClearSeconds} seconds if the clipboard has not changed.`)
  }

  async function checkBreach(entryId: string): Promise<void> {
    state.patch({ breachCheckWorking: true, breachCheckError: '' })
    const since = presence.session()
    try {
      const result = await checkLoginBreach(entryId)
      if (vault.value().loginCard?.id !== entryId || state.value().breachCheckEntryId !== entryId) return
      state.patch({ breachCheckResult: result })
    } catch (error) {
      if (vault.value().loginCard?.id !== entryId) return
      if (presence.required(error)) {
        state.patch({ breachCheckWorking: false })
        presence.ask('check-password', () => checkBreach(entryId), since)
        return
      }
      state.patch({ breachCheckError: error instanceof Error ? error.message : 'Sesame could not reach the breach-check service. Try again.' })
    } finally {
      if (vault.value().loginCard?.id === entryId) state.patch({ breachCheckWorking: false })
    }
  }

  async function selectEntry(id: string) {
    selectionRequestToken += 1
    const requestToken = selectionRequestToken
    totp.stop()
    hideAllFields()
    if (vault.value().loginCard?.id !== id) {
      vault.patch({ loginCard: null })
      clearPasswordHideTimer()
      state.patch({ passwordVisible: false, revealedPassword: '' })
    }
    selection.patch({ activeItemId: id, activeItemKind: 'login' })
    feedback.clearError()
    if (state.value().breachCheckEntryId !== id) {
      state.patch({ breachCheckEntryId: id, breachCheckOpen: false, breachCheckWorking: false, breachCheckResult: null, breachCheckError: '' })
    }
    if (state.value().autoTypeEntryId !== id) cancelAutoType()
    try {
      const card = await getLoginCard(id)
      if (requestToken !== selectionRequestToken || selection.value().activeItemId !== id || !vault.value().status.unlocked) return
      vault.patch({ loginCard: card })
      selection.patch({ recentItemIds: rememberRecent(selection.value().recentItemIds, id) })
      clearPasswordHideTimer()
      state.patch({ passwordVisible: false, revealedPassword: '', passwordPresenceRequired: false, passwordPresenceFor: '', passwordPresenceIntent: 'reveal', passwordPresenceSecret: '', passwordPresenceError: '' })
      totp.start(card, id, (refresh) => {
        const current = vault.value().loginCard
        if (requestToken !== selectionRequestToken || selection.value().activeItemId !== id || !current) return
        vault.patch({ loginCard: { ...current, totpCode: refresh.totpCode ?? undefined, totpRemaining: refresh.totpRemaining ?? undefined } })
      }, () => {
        void recordDiagnostic('totp_refresh', 'failed')
        void refreshDiagnostics()
      })
    } catch (error) {
      if (requestToken === selectionRequestToken && selection.value().activeItemId === id) feedback.setError(error)
    }
  }

  async function copy(value: string, label: string, itemId = selection.value().activeItemId) {
    try {
      await copyToClipboard(value)
      if (itemId && ['Username', 'Email', 'Password', '2FA code', 'Backup codes'].includes(label)) void markUsed(itemId)
      const clearSeconds = settings.value().clipboardClearSeconds
      feedback.showNotice(`${isolatedVaultText(label)} copied`, `Clears after ${clearSeconds} seconds if the clipboard has not changed.`)
    } catch (error) {
      void recordDiagnostic('clipboard', 'failed')
      void refreshDiagnostics()
      feedback.setError(error)
    }
  }

  async function copyTotp(id: string) {
    try {
      await copyTotpCode(id)
    } catch (error) {
      void recordDiagnostic('clipboard', 'failed')
      void refreshDiagnostics()
      feedback.setError(error)
      return
    }
    void markUsed(id)
    feedback.showNotice('2FA code copied', `Clears after ${settings.value().clipboardClearSeconds} seconds if the clipboard has not changed.`)
  }

  async function tryOpenWebsite(url: string) {
    try {
      await openWebsite(url)
      return true
    } catch (error) {
      feedback.setError(error)
      return false
    }
  }

  async function markUsed(id: string) {
    try {
      const snapshot = await recordItemUse(id)
      vault.patch({ snapshot })
      const card = vault.value().loginCard
      const entry = snapshot.entries.find((candidate) => candidate.id === id)
      if (card?.id === id) vault.patch({ loginCard: { ...card, lastUsedAt: entry?.lastUsedAt } })
    } catch {
      void recordDiagnostic('ui', 'handled_error')
    }
  }

  async function changeFavourite(id: string, favourite: boolean) {
    try {
      const snapshot = await setItemFavourite(id, favourite)
      vault.patch({ snapshot })
      const card = vault.value().loginCard
      if (card?.id === id) vault.patch({ loginCard: { ...card, favourite } })
      feedback.showNotice(favourite ? 'Added to favourites' : 'Removed from favourites', favourite ? 'This login now stays near the top.' : 'The login remains in its folder.')
    } catch (error) {
      feedback.setError(error)
    }
  }

  async function saveDraft(draft: LoginInput, input: LoginInput, retried: boolean) {
    if (state.value().savingLogin) {
      if (retried) feedback.setError(new Error(BUSY_AFTER_CHECK))
      return
    }
    state.patch({ savingLogin: true })
    feedback.clearError()
    const since = presence.session()
    try {
      const result = await saveLogin(input)
      const folderBefore = draft.id ? vault.value().snapshot?.entries.find((entry) => entry.id === draft.id)?.folderId : undefined
      vault.patch({ snapshot: result.snapshot })
      const savedEntry = result.snapshot.entries.find((entry) => entry.id === result.id)
      if (!draft.id || savedEntry?.folderId !== folderBefore) {
        selection.patch({ collectionFilter: savedEntry?.folderId ?? null, securityFilter: null, searchQuery: '' })
      }
      modal.close('login-editor')
      state.patch({ loginDraft: emptyLoginDraft() })
      await selectEntry(result.id)
      feedback.showNotice(draft.id ? 'Login updated' : 'Login saved', `${isolatedVaultText(draft.title.trim())} is stored in your vault.`)
    } catch (error) {
      if (presence.required(error) && !retried) {
        presence.ask('save-secret', () => saveDraft(draft, input, true), since)
        return
      }
      feedback.setError(presence.required(error) ? new Error(SAVE_ASKED_AGAIN) : error)
    } finally {
      state.patch({ savingLogin: false })
    }
  }

  function closeEditor() {
    modal.close('login-editor')
    state.patch({ loginDraft: emptyLoginDraft(), editorHasTotp: false, editorBackupCodeCount: 0 })
  }

  function openEditor() {
    const card = vault.value().loginCard
    if (!card) return
    const opened = modal.open({ kind: 'login-editor' })
    if (!opened) return
    state.patch({
      loginDraft: {
        id: card.id, title: card.title, url: card.editorAddresses?.[0] ?? card.url, urls: (card.editorAddresses ?? card.urls ?? []).slice(1), tags: card.tags ?? [], username: card.username, email: card.email, password: '',
        folder: card.folder, folderId: card.folderId, totp: undefined, backupCodes: [], keepBackupCodes: (card.backupCodeCount ?? 0) > 0,
        recoveryEmail: card.recoveryEmail || '', recoveryPhone: card.recoveryPhone || '',
        recoveryNotApplicable: card.recoveryNotApplicable, notes: card.notes || '', matchRule: card.matchRule,
        customFields: draftFields(card.customFields ?? [], card.secretFields ?? []),
      },
      editorBackupCodeCount: card.backupCodeCount ?? 0,
      editorHasTotp: card.hasTotp,
      editorTitle: 'Edit login', editorFocusUrl: false,
    })
    feedback.clearError()
  }

  async function contextCard(id: string) {
    try {
      return await getLoginCard(id)
    } catch (error) {
      state.patch({ entryMenu: null })
      feedback.setError(error)
      return null
    }
  }

  async function assignFolder(ids: string[], folderId: string | undefined, message: string) {
    if (state.value().folderWorking || !ids.length) return false
    state.patch({ folderWorking: true })
    feedback.clearError()
    try {
      const snapshot = await bulkAssignFolder(ids, folderId)
      vault.patch({ snapshot })
      const card = vault.value().loginCard
      if (card && ids.includes(card.id)) {
        const folder = snapshot.folders.find((candidate) => candidate.id === folderId)
        vault.patch({ loginCard: { ...card, folderId: folder?.id, folder: folder?.name ?? '' } })
      }
      feedback.showNotice('Folders updated', message)
      return true
    } catch (error) {
      feedback.setError(error)
      return false
    } finally {
      state.patch({ folderWorking: false })
    }
  }

  function clearMultiSelect() {
    state.patch({ multiSelect: false, selectedIds: [], bulkFolderId: '', bulkTag: '' })
  }

  async function bulkMoveSelected() {
    const current = state.value()
    if (!current.selectedIds.length) return
    const folderId = current.bulkFolderId || undefined
    const folder = vault.value().snapshot?.folders.find((candidate) => candidate.id === folderId)
    const count = current.selectedIds.length
    const moved = await assignFolder(
      current.selectedIds,
      folderId,
      folder ? `${count} ${count === 1 ? 'item' : 'items'} moved to ${folder.name}.` : `${count} ${count === 1 ? 'item' : 'items'} moved to Unfiled.`,
    )
    if (moved) clearMultiSelect()
  }

  async function bulkFavouriteSelected() {
    const current = state.value()
    if (!current.selectedIds.length || current.folderWorking) return
    const entries = vaultItems(vault.value().snapshot).filter((item) => current.selectedIds.includes(item.id))
    if (!entries.length) return
    const favourite = !entries.every((entry) => entry.favourite)
    state.patch({ folderWorking: true })
    feedback.clearError()
    try {
      let snapshot = vault.value().snapshot
      for (const entry of entries) {
        if (entry.favourite === favourite) continue
        snapshot = await setItemFavourite(entry.id, favourite)
      }
      if (snapshot) vault.patch({ snapshot })
      const card = vault.value().loginCard
      if (card && current.selectedIds.includes(card.id)) vault.patch({ loginCard: { ...card, favourite } })
      const count = entries.length
      feedback.showNotice(
        favourite ? 'Added to favourites' : 'Removed from favourites',
        `${count} ${count === 1 ? 'item' : 'items'} updated.`,
      )
      clearMultiSelect()
    } catch (error) {
      feedback.setError(error)
    } finally {
      state.patch({ folderWorking: false })
    }
  }

  function bulkDeleteSelected() {
    const current = state.value()
    if (!current.selectedIds.length) return
    const entries = (vault.value().snapshot?.entries ?? [])
      .filter((entry) => current.selectedIds.includes(entry.id))
      .map((entry) => ({ id: entry.id, title: entry.title, site: entry.site, username: '', initials: entry.initials, reason: '' }))
    if (!entries.length) return
    requestBulkDelete(entries)
  }

  async function bulkTagSelected() {
    const current = state.value()
    const tag = current.bulkTag.trim()
    if (!current.selectedIds.length || current.folderWorking) return
    if (!tag) {
      feedback.setError(new Error('Enter a tag to add.'))
      return
    }
    state.patch({ folderWorking: true })
    feedback.clearError()
    try {
      const snapshot = await addItemsTag(current.selectedIds, tag)
      vault.patch({ snapshot })
      const card = vault.value().loginCard
      if (card && current.selectedIds.includes(card.id)) vault.patch({ loginCard: { ...card, tags: uniqueTags([...(card.tags ?? []), tag]) } })
      const count = current.selectedIds.length
      feedback.showNotice('Tag added', `${isolatedVaultText(tag)} added to ${count} ${count === 1 ? 'item' : 'items'}.`)
      clearMultiSelect()
    } catch (error) {
      feedback.setError(error)
    } finally {
      state.patch({ folderWorking: false })
    }
  }

  return {
    state,
    folderOptions,
    contextEntry,
    loginIds,
    selectEntry,
    copy,
    copyTotp,
    openNew(password = '') {
      const opened = modal.open({ kind: 'login-editor' })
      if (!opened) return
      state.patch({ loginDraft: emptyLoginDraft(password), editorHasTotp: false, editorTitle: 'Add a login', editorFocusUrl: false })
      feedback.clearError()
    },
    openEditor,
    openEditorWebsite() {
      openEditor()
      state.patch({ editorFocusUrl: true })
    },
    closeEditor,
    async togglePasswordReveal() {
      const card = vault.value().loginCard
      if (!card?.hasPassword) return
      if (state.value().passwordVisible) {
        clearPasswordHideTimer()
        state.patch({ passwordVisible: false, revealedPassword: '' })
        return
      }
      const secret = await ensureRevealed(card.id)
      if (secret) {
        state.patch({ passwordVisible: true })
        armPasswordHideTimer()
      }
    },
    async confirmPasswordPresence() {
      const { passwordPresenceSecret: secret, passwordPresenceFor: id, passwordPresenceIntent: intent } = state.value()
      if (!secret || !id) return
      const generation = autoTypeGeneration
      state.patch({ passwordPresenceSecret: '' })
      try {
        await grantPresence(secret)
      } catch (error) {
        if (intent === 'autotype' && generation !== autoTypeGeneration) return
        state.patch({ passwordPresenceError: messageFor(error) })
        return
      }
      if (intent === 'autotype') {
        if (generation !== autoTypeGeneration) return
        state.patch({ passwordPresenceRequired: false, passwordPresenceFor: '', passwordPresenceError: '' })
        beginAutoTypeCountdown(id)
        return
      }
      if (intent === 'copy') {
        if (await copyPassword(id)) state.patch({ passwordPresenceRequired: false, passwordPresenceFor: '', passwordPresenceError: '' })
        return
      }
      const revealed = await ensureRevealed(id)
      if (revealed) {
        state.patch({ passwordPresenceRequired: false, passwordPresenceFor: '', passwordVisible: true, passwordPresenceError: '' })
        armPasswordHideTimer()
      }
    },
    cancelPasswordPresence() {
      if (state.value().passwordPresenceIntent === 'autotype') return cancelAutoType()
      state.patch({ passwordPresenceRequired: false, passwordPresenceFor: '', passwordPresenceSecret: '', passwordPresenceError: '' })
    },
    toggleBreachCheck() {
      const card = vault.value().loginCard
      if (!card) return
      if (state.value().breachCheckEntryId !== card.id) {
        state.patch({ breachCheckEntryId: card.id, breachCheckResult: null, breachCheckError: '' })
      }
      state.patch({ breachCheckOpen: !state.value().breachCheckOpen })
    },
    async runBreachCheck() {
      const card = vault.value().loginCard
      if (!card?.hasPassword || state.value().breachCheckWorking) return
      await checkBreach(card.id)
    },
    copyBackupCodes() {
      const card = vault.value().loginCard
      if (card?.backupCodeCount) void copyLoginSecret(card.id, 'backupCodes', 'Backup codes')
    },
    copyField(key: string, label: string) {
      const card = vault.value().loginCard
      if (card) void copyLoginSecret(card.id, key, label)
    },
    revealField,
    hideField,
    async startAutoType() {
      const card = vault.value().loginCard
      if (!card || state.value().autoTypeCountdown > 0) return
      const generation = ++autoTypeGeneration
      try {
        await checkReleasePresence()
      } catch (error) {
        if (generation !== autoTypeGeneration) return
        if (error instanceof Error && error.message === PRESENCE_REQUIRED) {
          state.patch({ passwordPresenceRequired: true, passwordPresenceFor: card.id, passwordPresenceIntent: 'autotype', passwordPresenceSecret: '', passwordPresenceError: '' })
        } else {
          feedback.setError(error)
        }
        return
      }
      if (generation === autoTypeGeneration) beginAutoTypeCountdown(card.id)
    },
    cancelAutoType,
    async deleteCurrent() {
      const card = vault.value().loginCard
      if (!card) return
      closeEditor()
      await deleteConfirmed({ id: card.id, title: card.title, site: card.site, username: card.username, initials: card.initials, reason: '' })
    },
    async markRecoveryNotApplicable() {
      const card = vault.value().loginCard
      if (!card || state.value().recoveryActionWorking) return
      state.patch({ recoveryActionWorking: true })
      feedback.clearError()
      try {
        const snapshot = await markLoginRecoveryNotApplicable(card.id)
        const current = vault.value().loginCard
        if (current?.id !== card.id) return
        vault.patch({ snapshot, loginCard: { ...current, backupCodeCount: 0, recoveryEmail: undefined, recoveryPhone: undefined, recoveryNotApplicable: true } })
        feedback.showNotice('Recovery checked', `${isolatedVaultText(card.title)} is marked as having no separate recovery options.`)
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ recoveryActionWorking: false })
      }
    },
    async submit(totpEntered: boolean) {
      if (state.value().savingLogin) return
      const draft = state.value().loginDraft
      await saveDraft(draft, { ...loginInputFrom(draft), totp: totpEntered ? draft.totp : undefined, backupCodes: draft.backupCodes.flatMap((value) => value.split(/[\n,]/)).map((value) => value.trim()).filter(Boolean) }, false)
    },
    openEntryMenu(position: { x: number; y: number }, id: string) {
      state.patch({ entryMenu: { id, ...position } })
      if (selection.value().activeItemId !== id) void selectEntry(id)
    },
    closeEntryMenu() { state.patch({ entryMenu: null }) },
    openFolderManager() {
      modal.open({ kind: 'folder-manager' })
    },
    closeFolderManager() { modal.close('folder-manager') },
    async openContextSite(id: string) {
      const card = await contextCard(id)
      state.patch({ entryMenu: null })
      if (card?.url && await tryOpenWebsite(card.url)) void markUsed(id)
    },
    async openCurrentWebsite(url: string) {
      if (!await tryOpenWebsite(url)) return
      const id = selection.value().activeItemId
      if (id) void markUsed(id)
    },
    async copySelectedField(field: 'username' | 'email' | 'password') {
      const card = vault.value().loginCard
      if (!card) return
      if (field === 'password' && card.hasPassword) {
        await copyPassword(card.id)
        return
      }
      const value = field === 'password' ? '' : card[field]
      if (value) await copy(value, copyFieldLabel(field))
      else feedback.showNotice('Nothing to copy', `No ${field} is saved for this login.`)
    },
    async copyContextField(id: string, field: 'username' | 'email' | 'password') {
      const card = await contextCard(id)
      state.patch({ entryMenu: null })
      if (!card) return
      if (field === 'password' && card.hasPassword) {
        await copyPassword(id)
        return
      }
      const value = field === 'password' ? '' : card[field]
      if (value) await copy(value, copyFieldLabel(field), id)
      else feedback.showNotice('Nothing to copy', `No ${field} is saved for this login.`)
    },
    async editContext(id: string) {
      state.patch({ entryMenu: null })
      await selectEntry(id)
      openEditor()
    },
    deleteContext(entry: VaultEntry) {
      state.patch({ entryMenu: null })
      requestDelete({ id: entry.id, title: entry.title, site: entry.site, username: '', initials: entry.initials, reason: '' })
    },
    async moveContext(folderId?: string) {
      const id = state.value().entryMenu?.id
      if (!id) return
      const folder = vault.value().snapshot?.folders.find((candidate) => candidate.id === folderId)
      if (!await assignFolder([id], folderId, folder ? `Login moved to ${folder.name}.` : 'Login moved to Unfiled.')) return
      state.patch({ entryMenu: null })
      if (selection.value().collectionFilter !== null && ![FAVOURITES_FILTER, RECENT_FILTER].includes(selection.value().collectionFilter ?? '')) selection.patch({ collectionFilter: folderId ?? '' })
    },
    async bulkMove(ids: string[], folderId?: string) {
      const folder = vault.value().snapshot?.folders.find((candidate) => candidate.id === folderId)
      return assignFolder(ids, folderId, folder ? `${ids.length} ${ids.length === 1 ? 'login' : 'logins'} moved to ${folder.name}.` : `${ids.length} ${ids.length === 1 ? 'login' : 'logins'} moved to Unfiled.`)
    },
    toggleFavourite: changeFavourite,
    async toggleContextFavourite(id: string, favourite: boolean) {
      state.patch({ entryMenu: null })
      await changeFavourite(id, favourite)
    },
    startMultiSelect(id?: string) {
      state.patch({ multiSelect: true, selectedIds: id ? [id] : [], bulkFolderId: '' })
    },
    toggleMultiSelect(id: string, selected: boolean) {
      const ids = state.value().selectedIds
      state.patch({ selectedIds: selected ? [...new Set([...ids, id])] : ids.filter((candidate) => candidate !== id) })
    },
    selectVisible(ids: string[]) {
      state.patch({ multiSelect: true, selectedIds: [...new Set(ids)] })
    },
    setBulkFolderId(bulkFolderId: string) { state.patch({ bulkFolderId }) },
    setBulkTag(bulkTag: string) { state.patch({ bulkTag }) },
    bulkMoveSelected,
    bulkFavouriteSelected,
    bulkDeleteSelected,
    bulkTagSelected,
    clearMultiSelect,
    startNewFolderForContext() {
      const menu = state.value().entryMenu
      if (!menu) return
      const opened = modal.open({ kind: 'folder-name' })
      if (!opened) return
      state.patch({ folderAction: { kind: 'move', ids: [menu.id], name: '' }, entryMenu: null })
    },
    startRenameFolder(folder: Folder) {
      const opened = modal.open({ kind: 'folder-name' })
      if (!opened) return
      state.patch({ folderAction: { kind: 'rename', ids: [], folderId: folder.id, name: folder.name } })
    },
    async unfileFolder(folder: Folder) {
      if (state.value().folderWorking) return
      state.patch({ folderWorking: true })
      feedback.clearError()
      try {
        const count = (vault.value().snapshot?.entries ?? []).filter((entry) => entry.folderId === folder.id).length
        const snapshot = await deleteFolder(folder.id)
        vault.patch({ snapshot })
        if (selection.value().collectionFilter === folder.id) selection.patch({ collectionFilter: '' })
        const card = vault.value().loginCard
        if (card?.folderId === folder.id) vault.patch({ loginCard: { ...card, folderId: undefined, folder: '' } })
        feedback.showNotice('Folder removed', `${count} ${count === 1 ? 'login was' : 'logins were'} moved to Unfiled.`)
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ folderWorking: false })
      }
    },
    setFolderActionName(name: string) {
      const action = state.value().folderAction
      if (action) state.patch({ folderAction: { ...action, name } })
    },
    closeFolderAction() {
      modal.close('folder-name')
      state.patch({ folderAction: null })
    },
    async confirmFolderAction() {
      const action = state.value().folderAction
      if (!action) return
      const name = action.name.trim()
      if (!name || (action.kind === 'rename' && vault.value().snapshot?.folders.find((folder) => folder.id === action.folderId)?.name === name)) {
        modal.close('folder-name')
        state.patch({ folderAction: null })
        return
      }
      state.patch({ folderWorking: true })
      feedback.clearError()
      try {
        if (action.kind === 'rename' && action.folderId) {
          const snapshot = await renameFolder(action.folderId, name)
          vault.patch({ snapshot })
          const card = vault.value().loginCard
          if (card?.folderId === action.folderId) vault.patch({ loginCard: { ...card, folder: name } })
          feedback.showNotice('Folder renamed', `Folder renamed to ${isolatedVaultText(name)}.`)
        } else {
          let snapshot = await createFolder(name)
          const folder = snapshot.folders.find((candidate) => candidate.name.localeCompare(name, undefined, { sensitivity: 'base' }) === 0)
          if (!folder) throw new Error('Sesame created the folder but could not select it.')
          snapshot = await bulkAssignFolder(action.ids, folder.id)
          vault.patch({ snapshot })
          if (selection.value().collectionFilter !== null) selection.patch({ collectionFilter: folder.id })
          feedback.showNotice('Folder created', `Item moved to ${isolatedVaultText(folder.name)}.`)
        }
        modal.close('folder-name')
        state.patch({ folderAction: null })
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ folderWorking: false })
      }
    },
    clearSelection() {
      cancelAutoType()
      selectionRequestToken += 1
      totp.stop()
      vault.patch({ loginCard: null })
      hideAllFields()
      state.patch({ passwordVisible: false, revealedPassword: '' })
    },
    clearSecrets() {
      selectionRequestToken += 1
      revealGeneration += 1
      clearPasswordHideTimer()
      for (const timer of fieldHideTimers.values()) clearTimeout(timer)
      fieldHideTimers.clear()
      totp.stop()
      modal.closeAll()
      // A countdown in flight must not fire after the lock it was racing against.
      stopAutoTypeCountdown()
      state.set({
        passwordVisible: false, revealedPassword: '', revealedFields: {}, passwordPresenceRequired: false, passwordPresenceFor: '', passwordPresenceIntent: 'reveal', passwordPresenceSecret: '', passwordPresenceError: '',
        savingLogin: false, editorTitle: 'Add a login',
        editorFocusUrl: false, editorHasTotp: false, editorBackupCodeCount: 0, loginDraft: emptyLoginDraft(),
        entryMenu: null, folderWorking: false, folderAction: null, recoveryActionWorking: false,
        breachCheckEntryId: '', breachCheckOpen: false, breachCheckWorking: false, breachCheckResult: null, breachCheckError: '',
        autoTypeEntryId: '', autoTypeCountdown: 0,
        multiSelect: false, selectedIds: [], bulkFolderId: '', bulkTag: '',
      })
      vault.patch({ loginCard: null })
      selection.patch({ activeItemId: null, activeItemKind: null, recentItemIds: [] })
    },
  }
}

export type LoginController = ReturnType<typeof createLoginController>
