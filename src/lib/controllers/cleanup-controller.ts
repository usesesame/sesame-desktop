import type { AppStores } from '../stores/app-stores'
import type { BreachScanReport, CleanupEntry, DuplicateGroup, IssueKind, MergeChoices, MergeComparison, SecurityFilter } from '../types'
import {
  cancelLoginBreachScan,
  deleteLocalVault,
  deleteLogin,
  exportVaultCsv,
  exportVaultJson,
  getDuplicateGroups,
  getLoginBreachScanStatus,
  getMergeComparison,
  grantPresence,
  mergeDuplicateLogins,
  onBreachScanFinished,
  onBreachScanProgress,
  PRESENCE_REQUIRED,
  recordDiagnostic,
  startLoginBreachScan,
} from '../vault'
import { controllerStore } from './controller-store'
import type { FeedbackController } from './feedback-controller'
import type { ModalController } from './modal-controller'
import { BUSY_AFTER_CHECK, type PresenceController } from './presence-controller'
import { undoDeleteAction } from './undo-delete'
import { isolatedVaultText } from '../vault-text'

interface CleanupControllerOptions {
  stores: AppStores
  feedback: FeedbackController
  modal: ModalController
  presence: PresenceController
  selectEntry: (id: string) => Promise<void>
  editEntry: (entry: CleanupEntry) => Promise<void>
  clearLoginSelection: () => void
  refreshDiagnostics: () => Promise<void>
  onVaultDeleted: (message: string) => void
}

const SCAN_ASKED_AGAIN = 'The vault changed before the check could start. Try again.'
const MERGE_ASKED_AGAIN = 'The vault changed before Sesame could merge. Try again.'

export function createCleanupController(options: CleanupControllerOptions) {
  const { stores, feedback, modal } = options
  const { selection, totp, vault } = stores
  const state = controllerStore({
    duplicateReviewOpen: false,
    duplicateGroups: [] as DuplicateGroup[],
    duplicateGroupId: undefined as string | undefined,
    duplicateSelectedIds: [] as string[],
    duplicateReviewLoading: false,
    cleanupWorking: false,
    deleteCandidate: null as CleanupEntry | null,
    deleteBatch: [] as CleanupEntry[],
    mergeCandidate: null as { group: DuplicateGroup; entries: CleanupEntry[] } | null,
    mergeKeepId: '',
    mergeComparison: null as MergeComparison | null,
    mergeChoices: {} as MergeChoices,
    readableExportConfirmed: false,
    completeExportConfirmed: false,
    pendingExport: 'csv' as 'csv' | 'json',
    exportPresenceRequired: false,
    exportPresencePassword: '',
    deleteVaultPassword: '',
    dataActionWorking: false,
    breachScan: null as BreachScanReport | null,
    breachScanError: '',
  })

  function matchesFilter(issueKinds: IssueKind[], filter: Exclude<SecurityFilter, null>) {
    return issueKinds.includes(filter)
  }

  let breachScanDisposed = false
  let scanSession = 0
  let stopBreachScanProgress: (() => void) | undefined
  let stopBreachScanFinished: (() => void) | undefined

  async function refreshBreachScan() {
    const session = scanSession
    try {
      const report = await getLoginBreachScanStatus()
      if (!breachScanDisposed && session === scanSession) state.patch({ breachScan: report })
    } catch {
      void recordDiagnostic('ui', 'handled_error')
      void options.refreshDiagnostics()
    }
  }

  let duplicateLoadGeneration = 0

  async function loadDuplicateGroups() {
    const generation = ++duplicateLoadGeneration
    state.patch({ duplicateReviewLoading: true })
    feedback.clearError()
    try {
      const groups = await getDuplicateGroups()
      if (generation !== duplicateLoadGeneration || !vault.value().status.unlocked) return
      state.patch({
        duplicateGroups: groups,
        duplicateGroupId: groups[0]?.id,
        duplicateSelectedIds: groups[0]?.entries.map((entry) => entry.id) ?? [],
      })
    } catch (error) {
      if (generation !== duplicateLoadGeneration) return
      void recordDiagnostic('ui', 'handled_error')
      void options.refreshDiagnostics()
      feedback.setError(error)
    } finally {
      if (generation === duplicateLoadGeneration) state.patch({ duplicateReviewLoading: false })
    }
  }

  async function runExport(kind: 'csv' | 'json') {
    state.patch({ dataActionWorking: true, pendingExport: kind })
    feedback.clearError()
    try {
      if (kind === 'json') {
        const fileName = await exportVaultJson()
        if (fileName) {
          feedback.showNotice('Complete export created', `${fileName} holds every item in your vault, including passwords, and it is not encrypted. Store it carefully and delete it when you no longer need it.`)
        }
      } else {
        const fileNames = await exportVaultCsv()
        if (fileNames?.length) {
          feedback.showNotice(
            'Readable export created',
            fileNames.length > 1
              ? `${fileNames.join(' and ')} contain unencrypted vault data. Open them as data, because a spreadsheet can run a cell that starts with a formula character.`
              : `${fileNames[0]} contains unencrypted login data. Open it as data, because a spreadsheet can run a cell that starts with a formula character.`,
          )
        }
      }
      state.patch({ exportPresenceRequired: false, exportPresencePassword: '' })
    } catch (error) {
      if (error instanceof Error && error.message === PRESENCE_REQUIRED) {
        state.patch({ exportPresenceRequired: true })
        feedback.setErrorMessage('Confirm your master password before Sesame writes a readable copy of your vault.')
      } else {
        feedback.setError(error)
      }
    } finally {
      state.patch({ dataActionWorking: false })
    }
  }

  async function deleteTargets(candidate: CleanupEntry, targets: CleanupEntry[]) {
    state.patch({ cleanupWorking: true })
    feedback.clearError()
    let lastSnapshot: Awaited<ReturnType<typeof deleteLogin>>['snapshot'] | null = null
    let deleted = 0
    try {
      for (const target of targets) {
        lastSnapshot = (await deleteLogin(target.id)).snapshot
        deleted += 1
        if (!vault.value().status.unlocked) break
      }
      if (lastSnapshot) vault.patch({ snapshot: lastSnapshot })
      modal.close('delete-login')
      state.patch({ deleteCandidate: null, deleteBatch: [] })
      if (deleted !== targets.length) {
        if (vault.value().status.unlocked) {
          feedback.setErrorMessage('Sesame removed some logins before the vault locked. The rest were left untouched.')
        }
        return
      }
      const openCardDeleted = targets.some((target) => vault.value().loginCard?.id === target.id)
      if (openCardDeleted) {
        options.clearLoginSelection()
        if (lastSnapshot?.entries[0]) await options.selectEntry(lastSnapshot.entries[0].id)
      }
      if (state.value().duplicateReviewOpen) await loadDuplicateGroups()
      feedback.showNotice(
        targets.length === 1 ? 'Login deleted' : 'Logins deleted',
        targets.length === 1
          ? `${isolatedVaultText(candidate.title)} is in Trash for 30 days.`
          : `${targets.length} logins are in Trash for 30 days.`,
        undoDeleteAction(targets.map((target) => target.id), { stores, feedback }),
      )
    } catch (error) {
      if (lastSnapshot) vault.patch({ snapshot: lastSnapshot })
      if (deleted > 0 && deleted < targets.length) {
        state.patch({ deleteCandidate: targets[deleted], deleteBatch: targets.slice(deleted) })
      }
      void recordDiagnostic('vault_save', 'failed')
      void options.refreshDiagnostics()
      feedback.setError(error)
    } finally {
      state.patch({ cleanupWorking: false })
    }
  }

  async function startScan(retried: boolean) {
    if (state.value().breachScan?.phase === 'running') return
    const previous = state.value().breachScan
    const session = scanSession
    state.patch({ breachScanError: '', breachScan: { phase: 'running', checked: 0, total: 0, results: [] } })
    const since = options.presence.session()
    try {
      const report = await startLoginBreachScan()
      if (!breachScanDisposed && session === scanSession) state.patch({ breachScan: report })
    } catch (error) {
      if (breachScanDisposed || session !== scanSession) return
      if (options.presence.required(error) && !retried) {
        state.patch({ breachScan: previous })
        options.presence.ask('scan-passwords', () => {
          if (session === scanSession) return startScan(true)
        }, since)
        return
      }
      state.patch({
        breachScan: options.presence.required(error) ? previous : null,
        breachScanError: options.presence.required(error) ? SCAN_ASKED_AGAIN : error instanceof Error ? error.message : 'Sesame could not start the breach check.',
      })
    }
  }

  let mergeSession = 0

  async function merge(request: { keepId: string; removeIds: string[]; choices: MergeChoices }, retried: boolean) {
    const session = mergeSession
    if (state.value().cleanupWorking) {
      if (retried) feedback.setError(new Error(BUSY_AFTER_CHECK))
      return
    }
    state.patch({ cleanupWorking: true })
    feedback.clearError()
    const since = options.presence.session()
    try {
      const result = await mergeDuplicateLogins(request.keepId, request.removeIds, request.choices)
      vault.patch({ snapshot: result.snapshot })
      modal.close('merge')
      state.patch({ mergeCandidate: null, mergeKeepId: '', mergeComparison: null, mergeChoices: {} })
      if (vault.value().loginCard && request.removeIds.includes(vault.value().loginCard!.id)) {
        totp.stop()
        await options.selectEntry(result.id)
      }
      await loadDuplicateGroups()
      const undo = result.revisionBackupName ? ` You can undo this by restoring ${result.revisionBackupName}.` : ''
      feedback.showNotice('Duplicates merged', `Sesame kept the values you chose.${undo}`)
    } catch (error) {
      if (session !== mergeSession) return
      if (options.presence.required(error) && !retried) {
        modal.close('merge')
        options.presence.ask('merge-duplicates', () => {
          if (session === mergeSession) return merge(request, true)
        }, since)
        return
      }
      feedback.setError(options.presence.required(error) ? new Error(MERGE_ASKED_AGAIN) : error)
    } finally {
      state.patch({ cleanupWorking: false })
    }
  }

  return {
    state,
    loadDuplicateGroups,
    setDuplicateReviewOpen(open: boolean) { state.patch({ duplicateReviewOpen: open }) },
    async openDuplicateReview() {
      selection.patch({ activeView: 'security' })
      state.patch({ duplicateReviewOpen: true })
      await loadDuplicateGroups()
    },
    selectDuplicateGroup(groupId: string) {
      state.patch({
        duplicateGroupId: groupId,
        duplicateSelectedIds: state.value().duplicateGroups.find((group) => group.id === groupId)?.entries.map((entry) => entry.id) ?? [],
      })
    },
    selectDuplicateEntry(entryId: string, selected: boolean) {
      const ids = state.value().duplicateSelectedIds
      state.patch({ duplicateSelectedIds: selected ? [...new Set([...ids, entryId])] : ids.filter((id) => id !== entryId) })
    },
    async editCleanupEntry(entry: CleanupEntry) {
      await options.editEntry(entry)
      state.patch({ duplicateReviewOpen: false })
      selection.patch({ activeView: 'vault' })
    },
    requestDelete(entry: CleanupEntry) {
      const opened = modal.open({ kind: 'delete-login', entryId: entry.id })
      if (opened) state.patch({ deleteCandidate: entry, deleteBatch: [] })
    },
    requestBulkDelete(entries: CleanupEntry[]) {
      const [first] = entries
      if (!first) return
      const opened = modal.open({ kind: 'delete-login', entryId: first.id })
      if (opened) state.patch({ deleteCandidate: first, deleteBatch: entries })
    },
    cancelDelete() {
      modal.close('delete-login')
      state.patch({ deleteCandidate: null, deleteBatch: [] })
    },
    async requestMerge(group: DuplicateGroup, entries: CleanupEntry[]) {
      const opened = modal.open({ kind: 'merge' })
      if (!opened) return
      state.patch({ mergeCandidate: { group, entries }, mergeKeepId: entries[0]?.id ?? '', mergeChoices: {}, mergeComparison: null })
      try {
        state.patch({ mergeComparison: await getMergeComparison(entries.map((entry) => entry.id)) })
      } catch (error) {
        feedback.setError(error)
      }
    },
    setMergeKeepId(mergeKeepId: string) { state.patch({ mergeKeepId }) },
    setMergeChoices(mergeChoices: MergeChoices) { state.patch({ mergeChoices }) },
    cancelMerge() {
      modal.close('merge')
      state.patch({ mergeCandidate: null, mergeComparison: null, mergeChoices: {}, mergeKeepId: '' })
    },
    async confirmDelete() {
      const candidate = state.value().deleteCandidate
      if (!candidate || state.value().cleanupWorking) return
      const batch = state.value().deleteBatch
      await deleteTargets(candidate, batch.length ? batch : [candidate])
    },
    async deleteConfirmed(entry: CleanupEntry) {
      if (state.value().cleanupWorking) return
      state.patch({ deleteCandidate: entry, deleteBatch: [] })
      await deleteTargets(entry, [entry])
    },
    async confirmMerge() {
      const { mergeCandidate, mergeKeepId, mergeChoices } = state.value()
      if (!mergeCandidate || !mergeKeepId) return
      const removeIds = mergeCandidate.entries.map((entry) => entry.id).filter((id) => id !== mergeKeepId)
      await merge({ keepId: mergeKeepId, removeIds, choices: mergeChoices }, false)
    },
    clearSecurityFilter() { selection.patch({ securityFilter: null }) },
    async showSecurityFilter(filter: Exclude<SecurityFilter, null>) {
      selection.patch({ securityFilter: filter, categoryFilter: 'login', collectionFilter: null, searchQuery: '', activeView: 'vault' })
      const first = (vault.value().snapshot?.entries ?? [])
        .filter((entry) => matchesFilter(entry.issueKinds, filter))
        .sort((left, right) => left.title.localeCompare(right.title, undefined, { sensitivity: 'base' }))[0]
      if (first) await options.selectEntry(first.id)
    },
    showCards() {
      selection.patch({ categoryFilter: 'card', securityFilter: null, collectionFilter: null, searchQuery: '', activeView: 'vault' })
    },
    async openLogin(id: string) {
      if (!(vault.value().snapshot?.entries ?? []).some((entry) => entry.id === id)) return
      selection.patch({ categoryFilter: 'login', securityFilter: null, collectionFilter: null, searchQuery: '', activeView: 'vault' })
      await options.selectEntry(id)
    },
    async startBreachScan() {
      await startScan(false)
    },
    async cancelBreachScan() {
      if (state.value().breachScan?.phase !== 'running') return
      try {
        await cancelLoginBreachScan()
      } catch {
        void recordDiagnostic('ui', 'handled_error')
        state.patch({ breachScanError: 'Sesame could not cancel the breach check. It is still running.' })
      }
    },
    async refreshBreachScan() {
      await refreshBreachScan()
    },
    start() {
      breachScanDisposed = false
      void onBreachScanProgress((progress) => {
        const current = state.value().breachScan
        if (!current || current.phase !== 'running') return
        state.patch({ breachScan: { ...current, phase: 'running', checked: progress.checked, total: progress.total } })
      })
        .then((stop) => { if (breachScanDisposed) stop(); else stopBreachScanProgress = stop })
        .catch(() => void recordDiagnostic('renderer', 'breach_scan_listener_failed'))
      void onBreachScanFinished(() => { if (!breachScanDisposed) void refreshBreachScan() })
        .then((stop) => { if (breachScanDisposed) stop(); else stopBreachScanFinished = stop })
        .catch(() => void recordDiagnostic('renderer', 'breach_scan_listener_failed'))
      void refreshBreachScan()
      return () => {
        breachScanDisposed = true
        stopBreachScanProgress?.()
        stopBreachScanFinished?.()
        stopBreachScanProgress = undefined
        stopBreachScanFinished = undefined
      }
    },
    openDataControls() {
      state.patch({ readableExportConfirmed: false, completeExportConfirmed: false, exportPresenceRequired: false, exportPresencePassword: '' })
      modal.open({ kind: 'data-controls' })
    },
    closeDataControls() { modal.close('data-controls') },
    setReadableExportConfirmed(readableExportConfirmed: boolean) { state.patch({ readableExportConfirmed }) },
    setCompleteExportConfirmed(completeExportConfirmed: boolean) { state.patch({ completeExportConfirmed }) },
    openDeleteVault() {
      modal.close('data-controls')
      state.patch({ deleteVaultPassword: '' })
      modal.open({ kind: 'delete-vault' })
    },
    closeDeleteVault() {
      modal.close('delete-vault')
      state.patch({ deleteVaultPassword: '' })
    },
    setDeleteVaultPassword(deleteVaultPassword: string) { state.patch({ deleteVaultPassword }) },
    async exportReadableVault() {
      if (!state.value().readableExportConfirmed) return
      await runExport('csv')
    },
    async exportCompleteVault() {
      if (!state.value().completeExportConfirmed) return
      await runExport('json')
    },
    async confirmExportPresence() {
      const secret = state.value().exportPresencePassword
      if (!secret || state.value().dataActionWorking) return
      state.patch({ dataActionWorking: true })
      feedback.clearError()
      try {
        await grantPresence(secret)
        state.patch({ exportPresencePassword: '' })
        await runExport(state.value().pendingExport)
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ dataActionWorking: false })
      }
    },
    async confirmDeleteVault() {
      const masterPassword = state.value().deleteVaultPassword
      if (!masterPassword) return
      state.patch({ dataActionWorking: true })
      feedback.clearError()
      try {
        await deleteLocalVault(masterPassword)
        options.clearLoginSelection()
        state.patch({
          duplicateReviewOpen: false, duplicateGroups: [], deleteVaultPassword: '',
        })
        options.onVaultDeleted('The local vault and Sesame backups were removed from this device.')
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ dataActionWorking: false })
      }
    },
    clearSecrets() {
      duplicateLoadGeneration += 1
      scanSession += 1
      mergeSession += 1
      modal.closeAll()
      state.set({
        duplicateReviewOpen: false, duplicateGroups: [], duplicateGroupId: undefined, duplicateSelectedIds: [],
        duplicateReviewLoading: false, cleanupWorking: false, deleteCandidate: null, deleteBatch: [], mergeCandidate: null,
        mergeKeepId: '', mergeComparison: null, mergeChoices: {}, readableExportConfirmed: false, completeExportConfirmed: false,
        pendingExport: 'csv', exportPresenceRequired: false, exportPresencePassword: '',
        deleteVaultPassword: '', dataActionWorking: false, breachScan: null, breachScanError: '',
      })
    },
  }
}
