import { invoke } from '@tauri-apps/api/core'
import type { SyncConflictSide } from '../types'
import { PRESENCE_REQUIRED } from '../vault'
import { controllerStore } from './controller-store'
import { BUSY_AFTER_CHECK, type PresenceController } from './presence-controller'

export type SyncActivity = 'idle' | 'pending' | 'syncing' | 'synced' | 'waiting' | 'offline' | 'failing' | 'attention'

export interface SyncControllerState {
  activity: SyncActivity
  lastSyncedAt: number
  enableOpen: boolean
  pairingOpen: boolean
  joinOpen: boolean
  conflictOpen: boolean
  working: boolean
  error: string
  loadError: string
  refreshFailed: boolean
  firstUploadPending: boolean
  lastTransfer: string
  enrolled: boolean
  state: string
  needsNewKey: boolean
  alarm: string
  refreshError: string
  invalidCheckpoints: number
  confirmedAt: number
  peerChecksSkipped: boolean
  floorCheckedAt: number
  devices: SyncDeviceView[]
  pairingCode: string
  allowOlderKeys: boolean
  olderKeyRefused: boolean
  pairingSecondsLeft: number
  pairingPhase: 'idle' | 'password' | 'starting' | 'waiting' | 'done'
  pairingDone: string
  conflictDetailsLoaded: boolean
  conflictDetailsError: string
  coordinator: SyncCoordinatorView
  backups: SyncBackupView[]
  removalRecoveryKit: string
  kitGeneration: number
  kitConfirmError: string
  preparedRecoveryKit: string
  conflictThisDevice: SyncConflictSide
  conflictOtherDevice: SyncConflictSide
}

export interface SyncCoordinatorView {
  phase: string
  halt: string
  conflictRevision: number
  retryAfterSeconds?: number
  vaultBytes?: number
  limitBytes?: number
  pending: boolean
  lastSuccessRevision: number
  consecutiveFailures: number
  downloadsApplied: number
  trouble?: string
  reason?: string
}

export interface SyncBackupView {
  name: string
  side: string
  revision: number
  entryCount: number
  createdAt: string
}

export interface SyncDeviceView {
  deviceId: string
  label: string
  state: string
  isThisDevice: boolean
  addedIndex: number
  newerKey: boolean
}

interface SyncTransferResult {
  revision: number
  vaultEpoch: number
  entryCount: number
}

function describe(action: string, result: SyncTransferResult): string {
  const entries = `${result.entryCount} ${result.entryCount === 1 ? 'login' : 'logins'}`
  return `${action} at revision ${result.revision}, ${entries}.`
}

interface SyncStatusView {
  enrolled: boolean
  state: string
  vaultEpoch: number
  revision: number
  devices: SyncDeviceView[]
  needsNewKey: boolean
  alarm: string | null
  refreshError?: string | null
  invalidCheckpoints?: number
  confirmedAt: number | null
  floorConfirmedAt?: number | null
  peerChecksSkipped?: boolean
}

const emptySide: SyncConflictSide = {
  deviceLabel: '',
  revision: 0,
  changedAt: '',
  entryCount: 0,
}

const initialState: SyncControllerState = {
  activity: 'idle',
  lastSyncedAt: 0,
  enableOpen: false,
  pairingOpen: false,
  joinOpen: false,
  conflictOpen: false,
  working: false,
  error: '',
  loadError: '',
  refreshFailed: false,
  firstUploadPending: false,
  lastTransfer: '',
  enrolled: false,
  state: 'not_enrolled',
  needsNewKey: false,
  alarm: '',
  refreshError: '',
  invalidCheckpoints: 0,
  confirmedAt: 0,
  floorCheckedAt: 0,
  peerChecksSkipped: false,
  devices: [],
  pairingCode: '',
  allowOlderKeys: false,
  olderKeyRefused: false,
  pairingSecondsLeft: 0,
  pairingPhase: 'idle',
  pairingDone: '',
  coordinator: {
    phase: 'idle',
    halt: '',
    conflictRevision: 0,
    pending: false,
    lastSuccessRevision: 0,
    consecutiveFailures: 0,
    downloadsApplied: 0,
  },
  backups: [],
  removalRecoveryKit: '',
  kitGeneration: 0,
  kitConfirmError: '',
  preparedRecoveryKit: '',
  conflictDetailsLoaded: false,
  conflictDetailsError: '',
  conflictThisDevice: emptySide,
  conflictOtherDevice: emptySide,
}

const CACHE_KEY = 'sesame-sync-cache-v1'
const ALREADY_SYNCING = 'Sesame is already syncing. Try again in a moment.'
const BACKGROUND_INTERVAL_MS = 5 * 60 * 1000
const BACKOFF_FIRST_MS = 60 * 1000
const BACKOFF_MAX_MS = 30 * 60 * 1000
const RECHECK_MS = BACKOFF_MAX_MS
const RECHECKABLE_HALTS = new Set([
  'not_entitled',
  'payment_due',
  'incompatible',
  'floor_damaged',
  'link_ended',
  'too_large',
  'sync_off',
  'account_suspended',
  'storage_full',
  'server_full',
  'newer_vault',
  'server_outdated',
  'not_linked',
  'waiting_for_new_key',
])

export function isRecheckableHalt(halt: string): boolean {
  return RECHECKABLE_HALTS.has(halt)
}

export function autoSyncBackoffMs(failures: number): number {
  if (failures <= 0) return 0
  return Math.min(BACKOFF_FIRST_MS * 2 ** (failures - 1), BACKOFF_MAX_MS)
}
const CHANGE_DELAY_MS = 600

function readCache(): Pick<SyncControllerState, 'enrolled' | 'state'> | null {
  try {
    const raw = window.localStorage.getItem(CACHE_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as { enrolled?: unknown; state?: unknown }
    if (typeof parsed.enrolled !== 'boolean' || typeof parsed.state !== 'string') return null
    return { enrolled: parsed.enrolled, state: parsed.state }
  } catch {
    return null
  }
}

function writeCache(enrolled: boolean, state: string) {
  try {
    window.localStorage.setItem(CACHE_KEY, JSON.stringify({ enrolled, state }))
  } catch {
    return
  }
}

const ENTITLEMENT_PREFIX = 'sync_not_entitled:'
const BUSY_PREFIX = 'sync_busy:'
const NO_ANSWER_PREFIX = 'sync_no_answer:'
const TOO_LARGE_PREFIX = 'sync_too_large:'
const NO_CONFLICT_PREFIX = 'sync_no_conflict:'
const MEBIBYTE = 1024 * 1024

const TRASH_NOTE = 'Deleted items stay in the trash for 30 days and still count toward the vault\'s size.'

function megabytes(bytes: number): string {
  const value = Math.round((bytes / MEBIBYTE) * 10) / 10
  return `${Number.isInteger(value) ? value.toFixed(0) : value.toFixed(1)} MB`
}

export function describeTooLarge(vaultBytes: number, limitBytes: number, stopped: boolean): string {
  const size = vaultBytes > 0
    ? limitBytes > 0
      ? `This vault is ${megabytes(vaultBytes)}, and Sesame Sync accepts a vault up to ${megabytes(limitBytes)}.`
      : `This vault is ${megabytes(vaultBytes)}, which is more than the space this Sync server gives it.`
    : 'This vault is too large for Sesame Sync.'
  const next = stopped
    ? 'Sync stopped and tries again after the vault changes. Remove large attachments from documents to make it smaller.'
    : 'Remove large attachments from documents to make it smaller, then try again.'
  return `${size} ${next} ${TRASH_NOTE}`
}

export function syncErrorText(error: unknown, fallback: string): string {
  const message = typeof error === 'string' ? error : fallback
  if (message.startsWith(ENTITLEMENT_PREFIX)) return message.slice(ENTITLEMENT_PREFIX.length)
  if (message.startsWith(NO_ANSWER_PREFIX)) return message.slice(NO_ANSWER_PREFIX.length)
  if (message.startsWith(NO_CONFLICT_PREFIX)) return message.slice(NO_CONFLICT_PREFIX.length)
  if (message.startsWith(BUSY_PREFIX)) {
    const text = message.slice(BUSY_PREFIX.length).split(':').slice(1).join(':')
    return text || 'Sesame Sync is busy right now. Try again in a few seconds.'
  }
  if (message.startsWith(TOO_LARGE_PREFIX)) {
    const [vaultBytes, limitBytes] = message.slice(TOO_LARGE_PREFIX.length).split(':').map((value) => Number.parseInt(value, 10))
    return describeTooLarge(Number.isFinite(vaultBytes) ? vaultBytes : 0, Number.isFinite(limitBytes) ? limitBytes : 0, false)
  }
  return message
}


export type SyncChromeTone = 'ok' | 'busy' | 'warn'

export const SYNC_OFF_ACTION = 'After Sync is on, choose Sync now.'
export const FIRST_UPLOAD_RETRY = 'Sync is on, but this vault is not on the server yet. Choose Sync now to upload it.'

export function describeCoordinatorState(state: {
  phase: string
  halt: string
  consecutiveFailures: number
  lastSuccessRevision: number
  vaultBytes?: number
  limitBytes?: number
  trouble?: string
  reason?: string
}): string {
  if (state.phase === 'paused') return 'Sync is paused while the vault is locked.'
  if (state.phase === 'halted') {
    if (state.reason) return state.halt === 'sync_off' && !state.reason.includes('Sync now') ? `${state.reason} ${SYNC_OFF_ACTION}` : state.reason
    switch (state.halt) {
      case 'revoked':
        return 'This device was removed from the vault. Turn Sync off here and join again with a code.'
      case 'not_entitled':
        return 'Your subscription does not cover Sesame Sync. You can still download and remove devices.'
      case 'payment_due':
        return 'Sesame Sync is paused because the last payment for your plan did not go through. Update your payment method on the Sync plan page of your Sesame account.'
      case 'incompatible':
        return 'Sesame Sync needs a newer version of this app.'
      case 'floor_damaged':
        return "Sesame couldn't read its Sync version file. If Sync stays refused after the next update check, close Sesame and delete sync-floor.json, sync-floor.json.tag and sync-floor.json.next from its data folder."
      case 'fork':
        return 'Your devices disagree about this vault. Sync is paused and nothing was changed here.'
      case 'history_not_kept':
        return 'This device was away too long to catch up. Turn Sync off here, remove this device from another one, and join again with a code.'
      case 'set_up_again':
        return 'This device cannot use its Sync keys with the records saved here. Open Sync in Settings to set it up again.'
      case 'conflict':
        return 'Two devices changed this vault. Choose which version to keep.'
      case 'needs_new_key':
        return 'This device needs the new vault key. Open Sync and take it.'
      case 'locked':
        return 'Unlock Sesame to keep syncing.'
      case 'too_large':
        return describeTooLarge(state.vaultBytes ?? 0, state.limitBytes ?? 0, true)
      default:
        return 'Sesame Sync stopped.'
    }
  }
  if (state.phase === 'gave_up') {
    const reason = state.reason || 'Sesame could not sync.'
    return `${reason} Sesame stopped after several tries. It tries again every 30 minutes, and Sync now tries right away.`
  }
  if (state.phase === 'busy') return 'Sesame Sync is busy right now. Sesame will try again shortly.'
  if (state.phase === 'retrying') {
    const reason = state.reason || 'Sesame could not sync.'
    return `${reason} Sesame is trying again, attempt ${state.consecutiveFailures}.`
  }
  if (state.phase === 'working') return 'Syncing…'
  if (state.lastSuccessRevision > 0) return `Up to date at version ${state.lastSuccessRevision}.`
  return ''
}

export function describeInvalidCheckpoints(count: number): string {
  if (count <= 0) return ''
  if (count === 1) return 'The service sent a check from another device that does not verify, so Sesame ignored it.'
  return `The service sent ${count} checks from other devices that do not verify, so Sesame ignored them.`
}

export function describeFloorCheck(state: string, floorCheckedAt: number): string {
  if (state !== 'approved') return ''
  if (floorCheckedAt === 0) return 'Sesame has not yet checked the minimum Sync version. It checks when it looks for an update.'
  return `Sesame last checked the minimum Sync version on ${new Date(floorCheckedAt * 1000).toLocaleString()}.`
}

const STOP_LABELS: Record<string, string> = {
  conflict: 'Two devices changed this vault',
  revoked: 'This device was removed',
  not_entitled: 'Not included in your plan',
  payment_due: 'Payment did not go through',
  incompatible: 'Update Sesame to sync',
  floor_damaged: 'Sync version file is damaged',
  too_large: 'Vault too large to sync',
  link_ended: 'Desktop is no longer linked',
  sync_off: 'Sync is switched off',
  account_suspended: 'Account suspended',
  storage_full: 'No space left for this vault',
  server_full: 'Sync server is full',
  newer_vault: 'Cannot read this vault',
  server_key_changed: 'Server key changed',
  server_outdated: 'Sync server needs an update',
  not_linked: 'Desktop is not linked',
  waiting_for_new_key: 'Waiting for the new key',
}

export interface SyncChromeStatus {
  label: string
  tone: SyncChromeTone
  action?: boolean
}

const TROUBLE_ACTIVITY: Record<string, SyncActivity> = {
  retrying: 'offline',
  gave_up: 'failing',
  busy: 'waiting',
  halted: 'attention',
}

export function describeSyncForChrome(
  state: Pick<SyncControllerState, 'enrolled' | 'state' | 'activity' | 'alarm' | 'needsNewKey'> & {
    coordinator?: Pick<SyncCoordinatorView, 'phase' | 'halt' | 'trouble'>
    refreshFailed?: boolean
  },
): SyncChromeStatus | undefined {
  if (!state.enrolled || state.state !== 'approved') return undefined
  if (state.alarm) return { label: 'Synced vault · Devices disagree, sync paused', tone: 'warn', action: true }
  if (state.needsNewKey) return { label: 'Synced vault · Needs the new key', tone: 'warn', action: true }
  const phase = state.coordinator?.phase ?? ''
  const trouble = state.refreshFailed && phase !== 'halted' ? 'failing' : TROUBLE_ACTIVITY[phase]
  const activity: SyncActivity = state.activity === 'syncing'
    ? 'syncing'
    : trouble ?? (state.refreshFailed && state.activity !== 'pending' ? 'failing' : state.activity)
  switch (activity) {
    case 'pending':
      return { label: 'Synced vault · Changes not synced yet', tone: 'busy' }
    case 'syncing':
      return { label: 'Synced vault · Syncing…', tone: 'busy' }
    case 'waiting':
      return { label: 'Synced vault · Server busy, will retry', tone: 'busy' }
    case 'offline':
      return state.coordinator?.trouble && state.coordinator.trouble !== 'unreachable'
        ? { label: 'Synced vault · Could not sync, will retry', tone: 'warn' }
        : { label: 'Synced vault · Offline, will retry', tone: 'warn' }
    case 'failing':
      return { label: 'Synced vault · Could not sync, will retry', tone: 'warn' }
    case 'attention': {
      const words = STOP_LABELS[state.coordinator?.halt ?? ''] ?? 'Needs attention'
      return { label: `Synced vault · ${words}`, tone: 'warn', action: true }
    }
    case 'synced':
      return { label: 'Synced vault · Up to date', tone: 'ok' }
    default:
      return { label: 'Synced vault', tone: 'ok' }
  }
}

const RESTORE_ASKED_AGAIN = 'The vault changed before Sesame could restore that copy. Try again.'
const RESOLVE_ASKED_AGAIN = 'The vault changed before Sesame could resolve the difference. Try again.'

function refusedForPresence(error: unknown) {
  return error === PRESENCE_REQUIRED || (error instanceof Error && error.message === PRESENCE_REQUIRED)
}

export function createSyncController() {
  const store = controllerStore({ ...initialState, ...(readCache() ?? {}) })
  const kitAfterFailure = (error: unknown) =>
    error === ALREADY_SYNCING ? store.value().preparedRecoveryKit : ''
  let keyChangeRequest = 0
  let presence: PresenceController | null = null

  async function restoreBackup(name: string, retried: boolean) {
    if (store.value().working) {
      if (retried) store.patch({ loadError: BUSY_AFTER_CHECK })
      return
    }
    store.patch({ working: true, loadError: '' })
    const since = presence?.session() ?? -1
    try {
      await invoke('sync_restore_conflict_backup', { name })
      store.patch({
        working: false,
        lastTransfer: 'Recovery copy restored. Set Sesame Sync up again to keep syncing.',
      })
      await refresh()
    } catch (error) {
      if (refusedForPresence(error) && presence && !retried) {
        store.patch({ working: false })
        presence.ask('restore-recovery-copy', () => restoreBackup(name, true), since)
        return
      }
      store.patch({
        working: false,
        loadError: refusedForPresence(error)
          ? RESTORE_ASKED_AGAIN
          : syncErrorText(error, 'Sesame could not restore that copy.'),
      })
    }
  }

  async function resolveConflict(choice: 'this' | 'other', retried: boolean) {
    const current = store.value()
    if (!current.conflictDetailsLoaded || (retried && !current.conflictOpen)) return
    if (current.working) {
      if (retried) store.patch({ error: BUSY_AFTER_CHECK })
      return
    }
    store.patch({ working: true, error: '' })
    const since = presence?.session() ?? -1
    try {
      const result = await invoke<{ recoveryCopies: string[]; removedOldCopies?: number }>('sync_resolve_conflict', {
        keep: choice,
      })
      const removed = result.removedOldCopies ?? 0
      const base =
        result.recoveryCopies.length === 2
          ? 'Resolved. A recovery copy of each vault is saved on this device.'
          : 'Resolved.'
      store.patch({
        working: false,
        conflictOpen: false,
        lastTransfer: removed > 0 ? `${base} Sesame removed ${removed} older recovery ${removed === 1 ? 'copy' : 'copies'} to stay within its limit.` : base,
      })
      if (choice === 'other') notifyVaultApplied()
      await refresh()
    } catch (error) {
      if (refusedForPresence(error) && presence && !retried) {
        store.patch({ working: false })
        presence.ask('resolve-conflict', () => resolveConflict(choice, true), since)
        return
      }
      if (refusedForPresence(error)) {
        store.patch({ working: false, error: RESOLVE_ASKED_AGAIN })
        return
      }
      if (typeof error === 'string' && error.startsWith(NO_CONFLICT_PREFIX)) {
        store.patch({ working: false, error: '', conflictOpen: false, lastTransfer: error.slice(NO_CONFLICT_PREFIX.length) })
        await refresh()
        return
      }
      fail(error)
    }
  }

  function fail(error: unknown) {
    const message = typeof error === 'string' ? error : 'Sesame Sync could not complete that.'
    if (message.startsWith('sync_conflict:')) {
      const revision = Number.parseInt(message.slice('sync_conflict:'.length), 10)
      store.patch({
        working: false,
        error: '',
        conflictOpen: true,
        conflictOtherDevice: {
          ...emptySide,
          deviceLabel: 'Another device',
          revision: Number.isFinite(revision) ? revision : 0,
        },
      })
      store.patch({ conflictDetailsLoaded: false, conflictDetailsError: '' })
      void loadConflictDetails()
      return
    }
    const forkPrefix = 'sync_fork:'
    if (message.startsWith(forkPrefix)) {
      store.patch({ working: false, error: '', alarm: message.slice(forkPrefix.length) })
      return
    }
    store.patch({ working: false, error: syncErrorText(message, message) })
  }

  async function loadConflictDetails() {
    try {
      const detail = await invoke<{
        thisDevice: SyncConflictSide
        otherDevice: SyncConflictSide
      }>('sync_conflict_details')
      store.patch({
        conflictThisDevice: detail.thisDevice,
        conflictOtherDevice: detail.otherDevice,
        conflictDetailsLoaded: true,
      })
    } catch {
      store.patch({
        conflictDetailsLoaded: false,
        conflictDetailsError:
          'Sesame could not read both versions. Check your connection and open this again.',
      })
    }
  }

  const appliedListeners = new Set<() => void>()
  let downloadsSeen = 0

  function notifyVaultApplied() {
    for (const listener of appliedListeners) listener()
  }

  function noteCoordinator(coordinator: SyncCoordinatorView) {
    if (coordinator.downloadsApplied > downloadsSeen) {
      downloadsSeen = coordinator.downloadsApplied
      notifyVaultApplied()
    }
  }

  async function loadCoordinator() {
    try {
      const coordinator = await invoke<SyncCoordinatorView>('sync_coordinator_status')
      store.patch({ coordinator })
      noteCoordinator(coordinator)
    } catch {
      // The panel keeps its last known state rather than claiming idle.
    }
  }

  async function loadLocal(): Promise<boolean | undefined> {
    try {
      const local = await invoke<{ state: string; revision: number; unsynced?: boolean }>('sync_local_status')
      const enrolled = local.state !== 'not_enrolled'
      const { activity, coordinator } = store.value()
      const unsynced = local.state === 'approved' && local.unsynced === true
      const halted = coordinator.phase === 'halted'
      const marked = halted ? 'attention' : 'pending'
      store.patch({
        enrolled,
        state: local.state,
        ...(local.state === 'approved' ? {} : { firstUploadPending: false }),
        activity: unsynced && activity !== 'syncing' ? marked : activity === 'pending' && !unsynced ? 'synced' : activity,
      })
      writeCache(enrolled, local.state)
      return unsynced
    } catch {
      return undefined
    }
  }

  async function refresh() {
    store.patch({ working: true })
    try {
      const status = await invoke<SyncStatusView>('sync_status')
      writeCache(status.enrolled, status.state)
      store.patch({
        enrolled: status.enrolled,
        state: status.state,
        needsNewKey: status.needsNewKey,
        alarm: status.alarm ?? '',
        refreshError: status.refreshError ? syncErrorText(status.refreshError, status.refreshError) : '',
        invalidCheckpoints: status.invalidCheckpoints ?? 0,
        confirmedAt: status.confirmedAt ?? 0,
        floorCheckedAt: status.floorConfirmedAt ?? 0,
        peerChecksSkipped: status.peerChecksSkipped ?? false,
        devices: status.devices,
        error: '',
        working: false,
        loadError: '',
        refreshFailed: false,
        ...(status.state === 'approved' ? {} : { firstUploadPending: false }),
      })
      await loadCoordinator()
    } catch (error) {
      store.patch({
        working: false,
        refreshFailed: true,
        loadError:
          syncErrorText(error, 'Sesame could not read the Sync status.'),
      })
    }
  }

  function noteRun(status: SyncCoordinatorView): Partial<SyncControllerState> {
    const { refreshFailed, firstUploadPending, coordinator: previous } = store.value()
    const uploaded = firstUploadPending && status.phase === 'idle' && status.lastSuccessRevision > 0
    const replaced = refreshFailed || uploaded
    const movedOn = status.lastSuccessRevision !== previous.lastSuccessRevision || status.downloadsApplied > previous.downloadsApplied
    return {
      coordinator: status,
      activity: activityFor(status),
      ...(movedOn ? { lastTransfer: '' } : {}),
      ...(refreshFailed ? { refreshFailed: false } : {}),
      ...(uploaded ? { firstUploadPending: false } : {}),
      ...(replaced ? { loadError: '' } : {}),
    }
  }

  async function upload(first: boolean) {
    store.patch({ working: true, error: '', loadError: '' })
    try {
      const result = await invoke<SyncTransferResult>('sync_upload_vault')
      store.patch({ working: false, firstUploadPending: false, lastTransfer: describe('Uploaded', result) })
      await refresh()
    } catch (error) {
      const coded = typeof error === 'string' && (error.startsWith('sync_conflict:') || error.startsWith('sync_fork:'))
      if (!first || coded) {
        fail(error)
        return
      }
      const tooLarge = typeof error === 'string' && error.startsWith(TOO_LARGE_PREFIX)
      const unanswered = typeof error === 'string' && error.startsWith(NO_ANSWER_PREFIX)
      const reason = syncErrorText(error, 'Sesame could not upload this vault.')
      const retry = !tooLarge && !unanswered
      store.patch({
        working: false,
        activity: 'pending',
        firstUploadPending: retry,
        lastTransfer: '',
        loadError: retry ? `${reason} ${FIRST_UPLOAD_RETRY}` : reason,
      })
    }
  }

  let countdown: ReturnType<typeof setInterval> | undefined
  let changeTimer: ReturnType<typeof setTimeout> | undefined
  let busyTimer: ReturnType<typeof setTimeout> | undefined
  let vaultChangedSinceRun = false
  let rerun = false
  let lastAutoAttemptAt = 0
  let busyUntil = 0
  let generation = 0
  let recheckOnStart = false

  function activityFor(status: SyncCoordinatorView): SyncActivity {
    switch (status.phase) {
      case 'working':
        return 'syncing'
      case 'busy':
        return 'waiting'
      case 'retrying':
        return 'offline'
      case 'gave_up':
        return 'failing'
      case 'paused':
        return 'idle'
      case 'halted':
        return 'attention'
      default:
        return 'synced'
    }
  }

  function stopCountdown() {
    if (countdown !== undefined) {
      clearInterval(countdown)
      countdown = undefined
    }
  }

  function scheduleAfterBusy(status: SyncCoordinatorView, runGeneration: number) {
    const wait = status.phase === 'busy' ? Math.max(1, status.retryAfterSeconds ?? 0) * 1000 : 0
    busyUntil = wait > 0 ? Date.now() + wait : 0
    if (runGeneration !== generation) return
    if (busyTimer !== undefined) clearTimeout(busyTimer)
    busyTimer = undefined
    if (wait === 0) return
    busyTimer = setTimeout(() => {
      busyTimer = undefined
      busyUntil = 0
      void api.autoSync()
    }, wait)
  }

  const api = {
    subscribe: store.subscribe,
    refresh,
    onVaultApplied(listener: () => void) {
      appliedListeners.add(listener)
      return () => {
        appliedListeners.delete(listener)
      }
    },
    openEnable() {
      store.patch({ enableOpen: true, error: '' })
    },
    closeEnable() {
      store.patch({ enableOpen: false, error: '' })
    },
    async enable(label: string) {
      store.patch({ working: true, error: '' })
      try {
        await invoke('sync_create_vault', { label })
        store.patch({ working: false, enableOpen: false, lastTransfer: 'Sync is on for this vault.' })
        await refresh()
        await upload(true)
      } catch (error) {
        fail(error)
      }
    },
    openJoin() {
      store.patch({ joinOpen: true, error: '' })
    },
    closeJoin() {
      store.patch({ joinOpen: false, error: '' })
    },
    async join(code: string, label: string, masterPassword: string) {
      store.patch({ working: true, error: '' })
      try {
        const result = await invoke<{ recoveryKit: string }>('sync_join_with_code', {
          code,
          label,
          masterPassword,
        })
        store.patch({
          working: false,
          joinOpen: false,
          firstUploadPending: false,
          removalRecoveryKit: result.recoveryKit,
          kitGeneration: 0,
          kitConfirmError: '',
          lastTransfer: 'This device joined the synced vault.',
        })
        notifyVaultApplied()
        await refresh()
      } catch (error) {
        await refresh()
        fail(error)
      }
    },
    openPairing() {
      store.patch({ pairingOpen: true, error: '', olderKeyRefused: false, pairingDone: '', pairingPhase: 'password', pairingCode: '' })
    },
    askPairingPassword() {
      store.patch({ pairingPhase: 'password', pairingCode: '', pairingDone: '', error: '' })
    },
    async startPairing(masterPassword: string) {
      store.patch({ error: '', olderKeyRefused: false, pairingDone: '', pairingPhase: 'starting', pairingCode: '' })
      let shown: { code: string; expiresInSeconds: number }
      try {
        shown = await invoke<{ code: string; expiresInSeconds: number }>('sync_pairing_code', { masterPassword })
      } catch (error) {
        store.patch({ pairingPhase: 'password', pairingCode: '', error: syncErrorText(error, 'Sesame could not start pairing.') })
        return
      }
      try {
        const deadline = Date.now() + shown.expiresInSeconds * 1000
        store.patch({
          pairingCode: shown.code,
          pairingPhase: 'waiting',
          pairingSecondsLeft: shown.expiresInSeconds,
        })
        stopCountdown()
        countdown = setInterval(() => {
          store.patch({ pairingSecondsLeft: Math.max(0, Math.round((deadline - Date.now()) / 1000)) })
        }, 1000)
        const approved = await invoke<{ label: string }>('sync_approve_with_code', { allowClassical: store.value().allowOlderKeys })
        stopCountdown()
        store.patch({ pairingPhase: 'done', pairingDone: approved.label, pairingCode: '' })
        await refresh()
      } catch (error) {
        stopCountdown()
        const message = syncErrorText(error, 'Sesame could not add that device.')
        store.patch({
          pairingPhase: 'idle',
          pairingCode: '',
          error: message,
          olderKeyRefused: message.includes('older key exchange'),
        })
      }
    },
    setAllowOlderKeys(allowOlderKeys: boolean) {
      store.patch({ allowOlderKeys })
    },
    async closePairing() {
      stopCountdown()
      await invoke('sync_cancel_pairing').catch(() => undefined)
      store.patch({ pairingOpen: false, pairingPhase: 'idle', pairingCode: '', error: '', allowOlderKeys: false, olderKeyRefused: false })
    },
    async takeNewKey(masterPassword: string) {
      store.patch({ working: true, error: '' })
      try {
        const result = await invoke<{ recoveryKit: string; kitGeneration: number; keptOtherVersion: boolean }>('sync_take_new_key', {
          masterPassword,
        })
        store.patch({
          working: false,
          removalRecoveryKit: result.recoveryKit,
          kitGeneration: result.kitGeneration,
          kitConfirmError: '',
          lastTransfer: result.keptOtherVersion
            ? "This device has the new vault key. The other device's version is in Recovery copies."
            : 'This device has the new vault key.',
        })
        await refresh()
      } catch (error) {
        fail(error)
      }
    },
    async checkForkAgain(masterPassword: string) {
      store.patch({ working: true, error: '' })
      try {
        await invoke('sync_check_fork_again', { masterPassword })
      } catch (error) {
        fail(error)
        return false
      }
      try {
        store.patch({ alarm: '' })
        const status = await invoke<SyncCoordinatorView>('sync_now', { recheck: true })
        store.patch(noteRun(status))
        noteCoordinator(status)
        await refresh()
      } catch (error) {
        fail(error)
      }
      return true
    },
    async leave(masterPassword: string, force: boolean) {
      store.patch({ working: true, loadError: '' })
      try {
        await invoke('sync_disable', { masterPassword, force })
        store.patch({ working: false, firstUploadPending: false, lastTransfer: 'This device left Sync. Your local vault is untouched.' })
        await refresh()
      } catch (error) {
        store.patch({
          working: false,
          loadError: syncErrorText(error, 'Sesame could not turn Sync off.'),
        })
      }
    },
    async prepareKeyChange(masterPassword: string) {
      const request = ++keyChangeRequest
      store.patch({ working: true, loadError: '' })
      try {
        const result = await invoke<{ recoveryKit: string }>('sync_prepare_key_change', {
          masterPassword,
        })
        if (request !== keyChangeRequest) {
          store.patch({ working: false })
          await invoke('sync_cancel_key_change').catch(() => undefined)
          return
        }
        store.patch({ working: false, preparedRecoveryKit: result.recoveryKit })
      } catch (error) {
        if (request !== keyChangeRequest) {
          store.patch({ working: false })
          return
        }
        store.patch({
          working: false,
          preparedRecoveryKit: '',
          loadError: syncErrorText(error, 'Sesame could not prepare the new recovery kit.'),
        })
      }
    },
    async cancelKeyChange() {
      keyChangeRequest += 1
      store.patch({ preparedRecoveryKit: '' })
      await invoke('sync_cancel_key_change').catch(() => undefined)
    },
    async removeDevice(deviceId: string, masterPassword: string) {
      store.patch({ working: true, loadError: '' })
      try {
        await invoke('sync_remove_device', { deviceId, masterPassword, recoveryKit: store.value().preparedRecoveryKit })
        store.patch({
          working: false,
          preparedRecoveryKit: '',
          lastTransfer: 'Device removed. Your vault now uses a new key.',
        })
        await refresh()
      } catch (error) {
        store.patch({
          working: false,
          preparedRecoveryKit: kitAfterFailure(error),
          loadError: syncErrorText(error, 'Sesame could not remove that device.'),
        })
      }
    },
    async upgradeDeviceKey() {
      store.patch({ working: true, loadError: '' })
      try {
        await invoke('sync_upgrade_device_key')
        store.patch({ working: false, lastTransfer: 'This device now has the newer key.' })
        await refresh()
      } catch (error) {
        store.patch({
          working: false,
          loadError: syncErrorText(error, 'Sesame could not upgrade the key on this device.'),
        })
      }
    },
    async rotateVaultKey(masterPassword: string) {
      store.patch({ working: true, loadError: '' })
      try {
        await invoke('sync_rotate_vault_key', { masterPassword, recoveryKit: store.value().preparedRecoveryKit })
        store.patch({
          working: false,
          preparedRecoveryKit: '',
          lastTransfer: 'Your vault now uses a new key.',
        })
        await refresh()
      } catch (error) {
        store.patch({
          working: false,
          preparedRecoveryKit: kitAfterFailure(error),
          loadError: syncErrorText(error, 'Sesame could not change the vault key.'),
        })
      }
    },
    /// Clears the recovery kit from memory once it has been written down.
    async dismissRecoveryKit() {
      const generation = store.value().kitGeneration
      if (generation > 0) {
        try {
          await invoke('sync_confirm_new_kit', { generation })
        } catch {
          if (store.value().kitGeneration === generation) {
            store.patch({ kitConfirmError: 'Sesame could not save that. Try again.' })
          }
          return
        }
        if (store.value().kitGeneration !== generation) return
      }
      store.patch({ removalRecoveryKit: '', kitGeneration: 0, kitConfirmError: '' })
    },
    loadLocal,
    async autoSync() {
      const runGeneration = generation
      const current = store.value()
      const sizeMayHaveChanged = vaultChangedSinceRun && current.coordinator.halt === 'too_large'
      const stoppedHere = current.coordinator.phase === 'halted' && !RECHECKABLE_HALTS.has(current.coordinator.halt)
      const recheckDue = current.coordinator.phase === 'halted' && !stoppedHere && Date.now() - lastAutoAttemptAt >= RECHECK_MS
      const recheck = (recheckOnStart && !stoppedHere) || recheckDue
      const halted = current.coordinator.phase === 'halted' && !sizeMayHaveChanged && !recheck
      if (current.activity === 'syncing') {
        rerun = true
        return
      }
      if (current.working || current.state !== 'approved' || current.needsNewKey || halted || current.alarm) {
        return
      }
      if (Date.now() < busyUntil) return
      const wait = current.coordinator.phase === 'busy' ? 0 : autoSyncBackoffMs(current.coordinator.consecutiveFailures)
      if (wait > 0 && Date.now() - lastAutoAttemptAt < wait) return
      lastAutoAttemptAt = Date.now()
      vaultChangedSinceRun = false
      recheckOnStart = false
      store.patch({ activity: 'syncing' })
      try {
        const status = recheck
          ? await invoke<SyncCoordinatorView>('sync_now', { recheck: true })
          : await invoke<SyncCoordinatorView>('sync_now')
        store.patch({ ...noteRun(status), lastSyncedAt: status.phase === 'idle' ? Date.now() : store.value().lastSyncedAt })
        noteCoordinator(status)
        scheduleAfterBusy(status, runGeneration)
        if (status.halt === 'needs_new_key') store.patch({ needsNewKey: true })
        if (status.halt === 'conflict') {
          store.patch({
            conflictOpen: true,
            conflictDetailsLoaded: false,
            conflictDetailsError: '',
            conflictOtherDevice: {
              ...emptySide,
              deviceLabel: 'Another device',
              revision: status.conflictRevision,
            },
          })
          void loadConflictDetails()
        }
      } catch {
        store.patch({ working: false, activity: 'offline' })
      } finally {
        if (rerun) {
          rerun = false
          if (runGeneration === generation) void api.autoSync()
        }
      }
    },
    startBackground() {
      const backgroundGeneration = ++generation
      recheckOnStart = true
      void loadLocal().then(() => {
        if (backgroundGeneration === generation) void api.autoSync()
      })
      const timer = setInterval(() => void api.autoSync(), BACKGROUND_INTERVAL_MS)
      const onFocus = () => void api.autoSync()
      const onOnline = () => {
        lastAutoAttemptAt = 0
        void api.autoSync()
      }
      window.addEventListener('focus', onFocus)
      window.addEventListener('online', onOnline)
      return () => {
        generation += 1
        clearInterval(timer)
        window.removeEventListener('focus', onFocus)
        window.removeEventListener('online', onOnline)
        if (changeTimer !== undefined) clearTimeout(changeTimer)
        changeTimer = undefined
        if (busyTimer !== undefined) clearTimeout(busyTimer)
        busyTimer = undefined
      }
    },
    vaultChanged() {
      if (store.value().state !== 'approved') return
      void loadLocal()
      if (changeTimer !== undefined) clearTimeout(changeTimer)
      const changeGeneration = generation
      changeTimer = setTimeout(() => {
        changeTimer = undefined
        void loadLocal().then((unsynced) => {
          if (changeGeneration !== generation) return
          if (unsynced === false && store.value().coordinator.halt !== 'too_large') return
          vaultChangedSinceRun = true
          void api.autoSync()
        })
      }, CHANGE_DELAY_MS)
    },
    async syncNow() {
      const runGeneration = generation
      store.patch({ working: true, error: '' })
      try {
        const status = await invoke<SyncCoordinatorView>('sync_now', { manual: true })
        store.patch({ working: false, ...noteRun(status) })
        noteCoordinator(status)
        scheduleAfterBusy(status, runGeneration)
        if (status.halt === 'conflict') {
          store.patch({
            conflictOpen: true,
            conflictDetailsLoaded: false,
            conflictDetailsError: '',
            conflictOtherDevice: {
              ...emptySide,
              deviceLabel: 'Another device',
              revision: status.conflictRevision,
            },
          })
          void loadConflictDetails()
          return
        }
        await refresh()
      } catch (error) {
        fail(error)
      }
    },
    async loadBackups() {
      try {
        const backups = await invoke<SyncBackupView[]>('sync_list_conflict_backups')
        store.patch({ backups })
      } catch {
        store.patch({ backups: [] })
      }
    },
    attachPresence(next: PresenceController) {
      presence = next
    },
    async restoreBackup(name: string) {
      await restoreBackup(name, false)
    },
    async resetVault(masterPassword: string) {
      store.patch({ working: true, loadError: '' })
      try {
        await invoke('sync_reset_vault', { masterPassword })
        store.patch({ working: false, firstUploadPending: false, lastTransfer: 'Sync was reset for this account. Set it up again here, then add your other devices with a code.' })
        await refresh()
      } catch (error) {
        store.patch({
          working: false,
          loadError:
            syncErrorText(error, 'Sesame could not reset Sesame Sync.'),
        })
      }
    },
    closeConflict() {
      store.patch({ conflictOpen: false, error: '', conflictDetailsError: '' })
    },
    async resolveConflict(choice: 'this' | 'other') {
      await resolveConflict(choice, false)
    },
    async push() {
      await upload(false)
    },
    /// Replaces the local vault after Rust verifies the envelope against the sending device's key.
    async pull() {
      store.patch({ working: true, error: '', loadError: '' })
      try {
        const result = await invoke<SyncTransferResult>('sync_download_vault')
        store.patch({ working: false, lastTransfer: describe('Updated from Sync', result) })
        notifyVaultApplied()
        await refresh()
      } catch (error) {
        fail(error)
      }
    },
  }
  return api
}
