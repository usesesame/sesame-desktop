import { invoke as tauriInvoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import type { CarriedPreferences } from './preferences'
import { itemMatchesQuery, uniqueTags, vaultItems } from './vault-items'
import type { ApprovalAnswer, BackupInspection, BackupSelection, BackupVerification, BreachCheckResult, BreachScanProgress, BreachScanReport, BrowserApprovalCancelled, BrowserChangeRequest, BrowserCreateRequest, PendingChangeList, PendingChangeView, BrowserCardFillCancelled, BrowserCardFillRequest, BrowserFillCancelled, BrowserFillRequest, BrowserIdentityFillCancelled, BrowserIdentityFillRequest, BrowserIntegrationStatus, BrowserSaveAnswer, BrowserSaveCancelled, BrowserSaveRequest, BrowserTotpFillCancelled, BrowserTotpFillRequest, Card, CardInput, ChangeMasterPasswordResult, ChosenFile, RemoveUnlockPinResult, CustomRecord, CustomRecordInput, DeleteCardResult, DeleteCustomRecordResult, DeleteDocumentMetadataResult, DeleteIdentityResult, DeleteLoginResult, DeleteSecureNoteResult, DeleteSoftwareLicenseResult, DeleteSshKeyResult, DeleteWifiNetworkResult, DesktopUpdateProgress, DiagnosticStatus, DocumentMetadata, DocumentMetadataInput, DuplicateGroup, EmailAliasSettingsInput, EmailAliasStatus, Identity, IdentityInput, ImportAccounting, ImportPreviewResult, ImportResult, ImportSource, ItemPreview, LoginCard, LoginInput, LoginSummary, MasterPasswordRequest, MergeChoices, MergeComparison, MergeDuplicateLoginsResult, PasswordAnalysis, ItemKind, PlatformCapabilities, QuickAccessItem, QuickAccessStatus, RecoveryHealth, RecoveryReplacementResult, RecoveryReplacementStatus, RestoreBackupResult, RestoreHistoryVersionResult, RestoreTrashedItemResult, SaveCardResult, SecretView, SaveCustomRecordResult, SaveDocumentMetadataResult, SaveIdentityResult, SaveLoginResult, SaveSecureNoteResult, SaveSoftwareLicenseResult, SaveSshKeyResult, SaveWifiNetworkResult, SecureNote, SecureNoteInput, DisconnectOutcome, ServerInspection, ServiceConnectionStatus, SoftwareLicense, SoftwareLicenseInput, SshKey, SshKeyInput, TotpCodeEntry, TotpRefresh, VaultEntry, VaultItemSummary, VaultSetup, VaultSnapshot, VaultStatus, WebsiteIconCacheStatus, WifiNetwork, WifiNetworkInput } from './types'

const hasTauriInternals = typeof window !== 'undefined' && Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
export const previewMode = !hasTauriInternals

export const PRESENCE_REQUIRED = 'presenceRequired'

/// Wraps Rust's plain-string errors, which are hand-authored and never carry a path or secret.
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await tauriInvoke<T>(cmd, args)
  } catch (error) {
    throw error instanceof Error ? error : new Error(String(error))
  }
}

let previewUnlocked = false
let previewPinUnlockAvailable = false
let previewHelloUnlockAvailable = false
let clipboardEpoch = 0
let clipboardClearMs = 30_000

/// Applies from the next copy onward; does not reschedule a clear already in flight.
let terminalClipboardUpdate: Promise<unknown> = Promise.resolve()

export function setClipboardClearSeconds(seconds: number): Promise<void> {
  clipboardClearMs = Math.max(1, seconds) * 1_000
  if (previewMode) return Promise.resolve()
  const update = terminalClipboardUpdate.then(() => invoke<void>('set_terminal_clipboard_clear_seconds', { seconds }))
  terminalClipboardUpdate = update.catch(() => undefined)
  return update
}

export async function onVaultLocked(handler: () => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen('vault-locked', handler)
}

/// Idle lock about to fire; only real input dismisses the warning.
export async function onIdleWarning(handler: (secondsLeft: number) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<number>('vault-idle-warning', ({ payload }) => handler(payload))
}

export async function onIdleWarningCleared(handler: () => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen('vault-idle-warning-cleared', handler)
}

export async function onQuickAccessOpenItem(handler: (id: string) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<string>('quick-access-open-item', ({ payload }) => handler(payload))
}

export async function onDesktopUpdateProgress(handler: (progress: DesktopUpdateProgress) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<DesktopUpdateProgress>('desktop-update-progress', ({ payload }) => handler(payload))
}

export async function onBreachScanProgress(handler: (progress: BreachScanProgress) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BreachScanProgress>('breach-scan-progress', ({ payload }) => handler(payload))
}

export async function onBreachScanFinished(handler: () => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen('breach-scan-finished', handler)
}

async function onBrowserFillRequest(handler: (payload: BrowserFillRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserFillRequest>('browser-fill-request', ({ payload }) => handler(payload))
}

async function onBrowserFillCancelled(handler: (payload: BrowserFillCancelled) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserFillCancelled>('browser-fill-cancelled', ({ payload }) => handler(payload))
}

export async function subscribeBrowserFill(handlers: {
  request: (payload: BrowserFillRequest) => void
  cancelled: (payload: BrowserFillCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserFillRequest(handlers.request),
    onBrowserFillCancelled(handlers.cancelled),
  ])
  return () => {
    stopRequests()
    stopCancellations()
  }
}

async function onBrowserIdentityFillRequest(handler: (payload: BrowserIdentityFillRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserIdentityFillRequest>('browser-identity-request', ({ payload }) => handler(payload))
}

async function onBrowserIdentityFillCancelled(handler: (payload: BrowserIdentityFillCancelled) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserIdentityFillCancelled>('browser-identity-cancelled', ({ payload }) => handler(payload))
}

export async function subscribeBrowserIdentityFill(handlers: {
  request: (payload: BrowserIdentityFillRequest) => void
  cancelled: (payload: BrowserIdentityFillCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserIdentityFillRequest(handlers.request),
    onBrowserIdentityFillCancelled(handlers.cancelled),
  ])
  return () => {
    stopRequests()
    stopCancellations()
  }
}

async function onBrowserCardFillRequest(handler: (payload: BrowserCardFillRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserCardFillRequest>('browser-card-request', ({ payload }) => handler(payload))
}

async function onBrowserCardFillCancelled(handler: (payload: BrowserCardFillCancelled) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserCardFillCancelled>('browser-card-cancelled', ({ payload }) => handler(payload))
}

export async function subscribeBrowserCardFill(handlers: {
  request: (payload: BrowserCardFillRequest) => void
  cancelled: (payload: BrowserCardFillCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserCardFillRequest(handlers.request),
    onBrowserCardFillCancelled(handlers.cancelled),
  ])
  return () => { stopRequests(); stopCancellations() }
}

async function onBrowserTotpFillRequest(handler: (payload: BrowserTotpFillRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserTotpFillRequest>('browser-totp-request', ({ payload }) => handler(payload))
}

async function onBrowserTotpFillCancelled(handler: (payload: BrowserTotpFillCancelled) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserTotpFillCancelled>('browser-totp-cancelled', ({ payload }) => handler(payload))
}

export async function subscribeBrowserTotpFill(handlers: {
  request: (payload: BrowserTotpFillRequest) => void
  cancelled: (payload: BrowserTotpFillCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserTotpFillRequest(handlers.request),
    onBrowserTotpFillCancelled(handlers.cancelled),
  ])
  return () => { stopRequests(); stopCancellations() }
}

async function onBrowserSaveRequest(handler: (payload: BrowserSaveRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserSaveRequest>('browser-save-request', ({ payload }) => handler(payload))
}

async function onBrowserSaveCancelled(handler: (payload: BrowserSaveCancelled) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserSaveCancelled>('browser-save-cancelled', ({ payload }) => handler(payload))
}

export async function subscribeBrowserSave(handlers: {
  request: (payload: BrowserSaveRequest) => void
  cancelled: (payload: BrowserSaveCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserSaveRequest(handlers.request),
    onBrowserSaveCancelled(handlers.cancelled),
  ])
  return () => {
    stopRequests()
    stopCancellations()
  }
}

const previewSnapshot: VaultSnapshot = {
  vaultName: 'Preview vault',
  vaultId: 'preview-vault',
  revision: 1,
  folders: [{ id: 'personal', name: 'Personal' }, { id: 'work', name: 'Work' }],
  entries: [
    { id: 'gmail', title: 'Gmail', site: 'mail.google.com', initials: 'G', folderId: 'personal', folder: 'Personal', favourite: true, lastUsedAt: 1_784_025_600, passwordScore: 4, passwordIssues: [], securityLevel: 'good', issueKinds: [], tags: ['email'], updatedAt: 1_784_025_600 },
    { id: 'github', title: 'GitHub', site: 'github.com', initials: 'GH', folderId: 'work', folder: 'Work', favourite: false, passwordScore: 4, passwordIssues: [], securityLevel: 'needs-work', issueKinds: ['totp', 'recovery'], tags: ['dev'], updatedAt: 1_784_025_600 },
    { id: 'notion', title: 'Notion', site: 'notion.so', initials: 'N', folderId: 'work', folder: 'Work', favourite: false, passwordScore: 2, passwordIssues: [{ kind: 'weak-password', explanation: 'This password is short or has too little character variety.' }], securityLevel: 'needs-work', issueKinds: ['weak-password'], tags: [], updatedAt: 1_784_025_600 },
  ],
  items: [],
  trash: [],
  history: [],
  security: { good: 1, needsAttention: 3, duplicateCandidates: 0, weakOrReused: 1, weakPasswords: 1, commonPasswords: 0, reusedPasswords: 0, compromisedPatterns: 0, oldPasswords: 0, missingUrls: 0, noTotp: 2, missingRecovery: 1, expiredCards: 0, expiringCards: 0, twoFactorSites: 2, twoFactorLogins: [
    { id: 'gmail', title: 'Gmail', site: 'mail.google.com' },
    { id: 'github', title: 'GitHub', site: 'github.com' },
  ] },
}

function upsertPreviewItem(kind: ItemKind, id: string, title: string, subtitle: string, tags: string[]): void {
  const updatedAt = Math.floor(Date.now() / 1000)
  const existing = previewSnapshot.items.find((item) => item.id === id)
  if (existing) {
    Object.assign(existing, { title, subtitle, tags, updatedAt })
    return
  }
  const summary: VaultItemSummary = { id, kind, title, subtitle, initials: previewInitials(title), folder: '', favourite: false, updatedAt, tags }
  previewSnapshot.items.push(summary)
}

function removePreviewItem(id: string): void {
  const index = previewSnapshot.items.findIndex((item) => item.id === id)
  if (index >= 0) previewSnapshot.items.splice(index, 1)
}

const previewTrashRecords: Record<string, { kind: string; title: string; record: unknown }> = {}

function trashPreviewItem(kind: string, id: string, title: string, record: unknown) {
  previewTrashRecords[id] = { kind, title, record }
  previewSnapshot.trash.push({ id, kind, deletedAt: Math.floor(Date.now() / 1000) })
}

const previewHistoryRecords: Record<string, { kind: string; title: string; itemId: string; record: unknown }> = {}

function captureHistoryPreview(kind: string, itemId: string, title: string, record: unknown) {
  const historyId = `preview-history-${crypto.randomUUID()}`
  previewHistoryRecords[historyId] = { kind, title, itemId, record }
  previewSnapshot.history.push({ id: historyId, itemId, kind, capturedAt: Math.floor(Date.now() / 1000), operation: 'edit', changed: ['password'] })
}

const previewIdentities: Record<string, Identity> = {}
const previewSecureNotes: Record<string, SecureNote> = {}
const previewPaymentCards: Record<string, Card> = {}
const previewWifiNetworks: Record<string, WifiNetwork> = {}
const previewSshKeys: Record<string, SshKey> = {}
const previewSoftwareLicenses: Record<string, SoftwareLicense> = {}
const previewDocuments: Record<string, DocumentMetadata> = {}
const previewCustomRecords: Record<string, CustomRecord> = {}

type PreviewRecord = { title?: string; label?: string }

const previewRecordStores: Record<string, Record<string, PreviewRecord>> = {
  identity: previewIdentities,
  secure_note: previewSecureNotes,
  card: previewPaymentCards,
  wifi_network: previewWifiNetworks,
  ssh_key: previewSshKeys,
  software_license: previewSoftwareLicenses,
  document: previewDocuments,
  custom_record: previewCustomRecords,
}

const previewSecretKeys: Record<string, string[]> = {
  card: ['number', 'securityCode'],
  wifi_network: ['password'],
  ssh_key: ['privateKey', 'passphrase'],
  software_license: ['licenseKey'],
  document: ['documentNumber'],
}

type PreviewSecretSlot = { key: string; read(): string; write(value: string): void; blank(): void }

function previewSecretSlots(kind: string, record: Record<string, unknown>): PreviewSecretSlot[] {
  const slots: PreviewSecretSlot[] = (previewSecretKeys[kind] ?? []).map((key) => ({
    key,
    read: () => String(record[key] ?? ''),
    write: (value: string) => { record[key] = value },
    blank: () => { record[key] = '' },
  }))
  const collect = (list: unknown, prefix: string, isSecret: (entry: Record<string, unknown>) => boolean) => {
    if (!Array.isArray(list)) return
    list.forEach((entry, index) => {
      const row = entry as Record<string, unknown>
      if (isSecret(row)) slots.push({ key: `${prefix}:${index}`, read: () => String(row.value ?? ''), write: (value: string) => { row.value = value }, blank: () => { row.value = '' } })
    })
  }
  if (kind === 'secure_note' && record.locked === true) slots.push({ key: 'content', read: () => String(record.content ?? ''), write: (value: string) => { record.content = value }, blank: () => { record.content = '' } })
  if (kind === 'custom_record') collect(record.fields, 'field', (row) => row.kind === 'secret')
  if (kind === 'identity' || kind === 'secure_note' || kind === 'card') collect(record.legacyFields, 'legacy', (row) => row.secret === true)
  return slots
}

function previewRedacted<T>(kind: string, item: T): SecretView<T> {
  const copy = structuredClone(item) as Record<string, unknown>
  const secretFields: string[] = []
  for (const slot of previewSecretSlots(kind, copy)) {
    if (slot.read().trim()) secretFields.push(slot.key)
    slot.blank()
  }
  return { ...(copy as T), secretFields }
}

function keepPreviewSecrets(kind: string, record: unknown, existing: unknown, kept: string[]): void {
  const previous = previewSecretSlots(kind, structuredClone(existing) as Record<string, unknown>)
  for (const slot of previewSecretSlots(kind, record as Record<string, unknown>)) {
    if (slot.read() || !kept.includes(slot.key)) continue
    const before = previous.find((candidate) => candidate.key === slot.key)
    if (before) slot.write(before.read())
  }
}

function previewSecretValue(kind: string, id: string, field: string): string {
  if (kind === 'login') {
    if (field === 'password' && previewCards[id]?.hasPassword) return 'preview-only-not-a-real-password'
    if (field === 'backupCodes' && previewCards[id]?.backupCodeCount) return 'J8CJ-5TKJ\nKD8Q-3NZP\nHF9M-7QNR'
    const index = /^field:(\d+)$/.exec(field)?.[1]
    const value = index === undefined ? undefined : previewLoginFieldValues[id]?.[Number(index)]
    if (value) return value
    throw new Error('Nothing is saved in that field for this item.')
  }
  const record = previewRecordStores[kind]?.[id] as Record<string, unknown> | undefined
  if (!record) throw new Error('That saved item no longer exists.')
  const slot = previewSecretSlots(kind, structuredClone(record)).find((candidate) => candidate.key === field)
  const value = slot?.read() ?? ''
  if (!value) throw new Error('Nothing is saved in that field for this item.')
  return value
}

function previewRecordTitle(kind: string, id: string): string | null {
  const record: PreviewRecord | undefined = kind === 'login' ? previewCards[id] : previewRecordStores[kind]?.[id]
  if (!record) return null
  return record.label ?? record.title ?? ''
}

function adoptPreviewRecord(kind: string, id: string, record: unknown): void {
  switch (kind) {
    case 'identity': {
      const identity = record as Identity
      previewIdentities[id] = identity
      upsertPreviewItem('identity', id, identity.label, identity.fullName || identity.email, identity.tags ?? [])
      break
    }
    case 'secure_note': {
      const note = record as SecureNote
      previewSecureNotes[id] = note
      upsertPreviewItem('secure_note', id, note.title, '', note.tags ?? [])
      break
    }
    case 'card': {
      const card = record as Card
      previewPaymentCards[id] = card
      upsertPreviewItem('card', id, card.title, card.brand, card.tags ?? [])
      break
    }
    case 'wifi_network': {
      const network = record as WifiNetwork
      previewWifiNetworks[id] = network
      upsertPreviewItem('wifi_network', id, network.title, network.ssid, network.tags ?? [])
      break
    }
    case 'ssh_key': {
      const key = record as SshKey
      previewSshKeys[id] = key
      upsertPreviewItem('ssh_key', id, key.title, key.keyType, key.tags ?? [])
      break
    }
    case 'software_license': {
      const license = record as SoftwareLicense
      previewSoftwareLicenses[id] = license
      upsertPreviewItem('software_license', id, license.title, license.productName, license.tags ?? [])
      break
    }
    case 'document': {
      const document = record as DocumentMetadata
      previewDocuments[id] = document
      upsertPreviewItem('document', id, document.title, document.documentType, document.tags ?? [])
      break
    }
    case 'custom_record': {
      const customRecord = record as CustomRecord
      previewCustomRecords[id] = customRecord
      upsertPreviewItem('custom_record', id, customRecord.title, '', customRecord.tags ?? [])
      break
    }
  }
}

interface TaggedRecord {
  id: string
  tags: string[]
  favourite: boolean
  updatedAt: number
}

interface PreviewRecordApiConfig<TItem extends TaggedRecord, TInput extends { id?: string }> {
  kind: ItemKind
  idPrefix: string
  missingNoun: string
  store: Record<string, TItem>
  titleOf(item: TItem): string
  subtitleOf(item: TItem): string
  buildRecord(input: TInput, id: string, existing: TItem | undefined): TItem
}

/// One shape for every non-login item kind: preview reads/writes an in-memory
/// store and mirrors the summary list; the real path is a single Tauri call.
/// Login stays out, its preview save also rewrites `entries`, a different shape.
function createPreviewRecordApi<TItem extends TaggedRecord, TInput extends { id?: string }>(
  config: PreviewRecordApiConfig<TItem, TInput>,
) {
  return {
    async get(id: string): Promise<SecretView<TItem>> {
      if (previewMode) {
        const item = config.store[id]
        if (!item) throw new Error(`That saved ${config.missingNoun} no longer exists.`)
        return previewRedacted(config.kind, item)
      }
      return invoke<SecretView<TItem>>(`get_${config.kind}`, { id })
    },
    async save(input: TInput): Promise<{ id: string; snapshot: VaultSnapshot }> {
      if (previewMode) {
        const id = input.id || `${config.idPrefix}${crypto.randomUUID()}`
        const existing = config.store[id]
        const record = config.buildRecord(input, id, existing)
        if (existing) keepPreviewSecrets(config.kind, record, existing, (input as { keptSecrets?: string[] }).keptSecrets ?? [])
        if (input.id && existing) captureHistoryPreview(config.kind, id, config.titleOf(existing), existing)
        config.store[id] = record
        upsertPreviewItem(config.kind, id, config.titleOf(record), config.subtitleOf(record), record.tags)
        return { id, snapshot: previewSnapshot }
      }
      return invoke<{ id: string; snapshot: VaultSnapshot }>(`save_${config.kind}`, { input })
    },
    async delete(id: string): Promise<{ deletedId: string; snapshot: VaultSnapshot }> {
      if (previewMode) {
        const existing = config.store[id]
        if (!existing) throw new Error(`That saved ${config.missingNoun} no longer exists.`)
        removePreviewItem(id)
        trashPreviewItem(config.kind, id, config.titleOf(existing), existing)
        delete config.store[id]
        return { deletedId: id, snapshot: previewSnapshot }
      }
      return invoke<{ deletedId: string; snapshot: VaultSnapshot }>(`delete_${config.kind}`, { id })
    },
  }
}

const identityApi = createPreviewRecordApi<Identity, IdentityInput>({
  kind: 'identity',
  idPrefix: 'preview-identity-',
  missingNoun: 'identity',
  store: previewIdentities,
  titleOf: (item) => item.label,
  subtitleOf: (item) => item.fullName || item.email,
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    label: input.label.trim(),
    legacyFields: existing?.legacyFields ?? [],
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const secureNoteApi = createPreviewRecordApi<SecureNote, SecureNoteInput>({
  kind: 'secure_note',
  idPrefix: 'preview-note-',
  missingNoun: 'note',
  store: previewSecureNotes,
  titleOf: (item) => item.title,
  subtitleOf: () => '',
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    legacyFields: existing?.legacyFields ?? [],
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const cardApi = createPreviewRecordApi<Card, CardInput>({
  kind: 'card',
  idPrefix: 'preview-card-',
  missingNoun: 'card',
  store: previewPaymentCards,
  titleOf: (item) => item.title,
  subtitleOf: (item) => item.brand,
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    legacyFields: existing?.legacyFields ?? [],
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const wifiNetworkApi = createPreviewRecordApi<WifiNetwork, WifiNetworkInput>({
  kind: 'wifi_network',
  idPrefix: 'preview-wifi-',
  missingNoun: 'network',
  store: previewWifiNetworks,
  titleOf: (item) => item.title,
  subtitleOf: (item) => item.ssid,
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const sshKeyApi = createPreviewRecordApi<SshKey, SshKeyInput>({
  kind: 'ssh_key',
  idPrefix: 'preview-ssh-key-',
  missingNoun: 'key',
  store: previewSshKeys,
  titleOf: (item) => item.title,
  subtitleOf: (item) => item.keyType,
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const softwareLicenseApi = createPreviewRecordApi<SoftwareLicense, SoftwareLicenseInput>({
  kind: 'software_license',
  idPrefix: 'preview-license-',
  missingNoun: 'licence',
  store: previewSoftwareLicenses,
  titleOf: (item) => item.title,
  subtitleOf: (item) => item.productName,
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const documentApi = createPreviewRecordApi<DocumentMetadata, DocumentMetadataInput>({
  kind: 'document',
  idPrefix: 'preview-document-',
  missingNoun: 'document',
  store: previewDocuments,
  titleOf: (item) => item.title,
  subtitleOf: (item) => item.documentType,
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    attachments: existing?.attachments ?? [],
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const customRecordApi = createPreviewRecordApi<CustomRecord, CustomRecordInput>({
  kind: 'custom_record',
  idPrefix: 'preview-custom-record-',
  missingNoun: 'record',
  store: previewCustomRecords,
  titleOf: (item) => item.title,
  subtitleOf: () => '',
  buildRecord: (input, id, existing) => ({
    ...input,
    id,
    title: input.title.trim(),
    favourite: existing?.favourite ?? false,
    createdAt: existing?.createdAt ?? Math.floor(Date.now() / 1000),
    updatedAt: Math.floor(Date.now() / 1000),
    revision: (existing?.revision ?? 0) + 1,
  }),
})

const previewCards: Record<string, LoginCard> = {
  gmail: {
    id: 'gmail', title: 'Gmail', site: 'mail.google.com', initials: 'G', url: 'https://mail.google.com', urls: [], tags: ['email'], username: 'hello@example.test', email: '', hasPassword: true, folderId: 'personal', folder: 'Personal', favourite: true, lastUsedAt: 1_784_025_600, hasTotp: true, totpCode: '482 914', totpRemaining: 19, backupCodeCount: 3, recoveryEmail: 'recovery@example.test', recoveryPhone: '+370 •••• 1298', recoveryNotApplicable: false, notes: 'Personal email. Keep backup codes current.', customFields: [], secretFields: [], matchRule: 'site',
  },
  github: { id: 'github', title: 'GitHub', site: 'github.com', initials: 'GH', url: 'https://github.com', urls: [], tags: ['dev'], username: 'sesame-preview', email: '', hasPassword: true, folderId: 'work', folder: 'Work', favourite: false, hasTotp: false, backupCodeCount: 0, recoveryNotApplicable: false, notes: 'Add a TOTP code and recovery details.',
    customFields: [{ label: 'Account ID', value: 'preview-4471', kind: 'text' }, { label: 'Security answer', value: '', kind: 'secret' }, { label: 'Support PIN', value: '', kind: 'secret' }],
    secretFields: ['field:1', 'field:2'], matchRule: 'exact',
  },
  notion: { id: 'notion', title: 'Notion', site: 'notion.so', initials: 'N', url: 'https://notion.so', urls: [], tags: [], username: 'hello@example.test', email: 'hello@example.test', hasPassword: true, folderId: 'work', folder: 'Work', favourite: false, hasTotp: false, backupCodeCount: 0, recoveryNotApplicable: true, customFields: [], secretFields: [], matchRule: 'exact' },
}

const previewLoginFieldValues: Record<string, Record<number, string>> = {
  github: { 1: 'preview-only-blue-heron', 2: 'preview-only-6021' },
}

function savePreviewLoginFields(id: string, input: LoginInput): Pick<LoginCard, 'customFields' | 'secretFields'> {
  const previous = previewCards[id]
  if (!input.customFields) return { customFields: previous?.customFields ?? [], secretFields: previous?.secretFields ?? [] }
  const previousValues = previewLoginFieldValues[id] ?? {}
  const values: Record<number, string> = {}
  const customFields = input.customFields.map((field, index) => {
    const kind = field.kind === 'secret' ? 'secret' : 'text'
    const label = field.label.trim()
    const value = field.value.trim()
    if (kind === 'text') return { label, value, kind }
    const kept = (input.keptSecrets ?? []).map((key) => /^field:(\d+)<-(\d+)$/.exec(key)).find((match) => match && Number(match[1]) === index)
    const carried = kept && previous?.customFields?.[Number(kept[2])]?.kind === 'secret' ? previousValues[Number(kept[2])] : undefined
    if (value || carried) values[index] = value || carried || ''
    return { label, value: '', kind }
  })
  previewLoginFieldValues[id] = values
  return { customFields, secretFields: Object.keys(values).map((index) => `field:${index}`) }
}

let previewNeverSaveSites: string[] = ['https://forum.example.test', 'https://checkout.example.test:8443']

const previewCapabilities: PlatformCapabilities = { os: 'windows', pinUnlock: true, biometricUnlock: true, autoType: true, browserIntegration: true, sessionAutoLock: true, systemIdle: true, screenLockMonitoring: true, quickAccessShortcut: true, accountLinking: true, desktopUpdates: true, windowControls: true }

export async function getPlatformCapabilities(): Promise<PlatformCapabilities> {
  if (previewMode) {
    const engine = previewQuery('previewWebEngine')
    if (engine === 'old' || engine === 'old-bundled') return { ...previewCapabilities, os: 'linux', webEngine: { version: '2.54.3', floor: '2.54.4', current: false, bundled: engine === 'old-bundled' } }
    return previewCapabilities
  }
  return invoke<PlatformCapabilities>('get_platform_capabilities')
}

export async function getVaultStatus(): Promise<VaultStatus> {
  if (previewMode) return { exists: false, unlocked: previewUnlocked, preview: true, pinUnlockAvailable: previewPinUnlockAvailable, helloUnlockAvailable: previewHelloUnlockAvailable, onboardingRequired: false, revision: 1 }
  return invoke<VaultStatus>('get_vault_status')
}

export async function resumeRecoverySetup(): Promise<string> {
  if (previewMode) return 'F9K4P-7XQ2M-T6V8C-H3R5W-J8L2N'
  return invoke<string>('resume_recovery_setup')
}

export async function completeRecoverySetup(recoveryKit: string): Promise<void> {
  if (previewMode) return
  await invoke('complete_recovery_setup', { request: { recoveryKit } })
}

export async function createVault(request: MasterPasswordRequest): Promise<VaultSetup> {
  if (previewMode) {
    previewUnlocked = true
    return { snapshot: previewSnapshot, recoveryKit: 'F9K4P-7XQ2M-T6V8C-H3R5W-J8L2N' }
  }
  return invoke<VaultSetup>('create_vault', { request })
}

export async function unlockVault(request: MasterPasswordRequest, alreadyUnlocked = false): Promise<VaultSnapshot> {
  if (previewMode) {
    previewUnlocked = true
    return previewSnapshot
  }
  return invoke<VaultSnapshot>(alreadyUnlocked ? 'get_vault_snapshot' : 'unlock_vault', alreadyUnlocked ? undefined : { request })
}

export async function changeMasterPassword(currentPassword: string | null, recoveryKit: string, newPassword: string): Promise<ChangeMasterPasswordResult> {
  if (previewMode) return { recoveryKit: 'F9K4P-7XQ2M-T6V8C-H3R5W-J8L2N', keyChanged: true }
  return invoke<ChangeMasterPasswordResult>('change_master_password', { request: { currentPassword, recoveryKit, newPassword } })
}

export async function changeMasterPasswordBeforeKeyChange(currentPassword: string, recoveryKit: string, newPassword: string, stagedKit: string): Promise<ChangeMasterPasswordResult> {
  return invoke<ChangeMasterPasswordResult>('change_master_password', { request: { currentPassword, recoveryKit, newPassword }, stagedKit })
}

export interface VaultKeyChangeReadiness {
  syncOn: boolean
  blocked: string
}

export async function vaultKeyChangeReadiness(): Promise<VaultKeyChangeReadiness> {
  if (previewMode) return { syncOn: false, blocked: '' }
  const local = await invoke<{ state: string }>('sync_local_status')
  if (local.state !== 'approved') return { syncOn: false, blocked: '' }
  try {
    const status = await invoke<{ state: string; needsNewKey: boolean; devices: { state: string; newerKey: boolean }[] }>('sync_status')
    if (status.state !== 'approved') return { syncOn: true, blocked: 'Sync needs attention on this device first. Open Sync in Settings.' }
    if (status.needsNewKey) return { syncOn: true, blocked: 'This device has not finished an earlier vault key change. Finish it in Sync first.' }
    if (status.devices.some((device) => device.state === 'approved' && !device.newerKey)) return { syncOn: true, blocked: 'Every device must have the newer key before the vault key can change. Open Sesame on each device first.' }
    return { syncOn: true, blocked: '' }
  } catch {
    return { syncOn: true, blocked: 'Sesame could not reach the Sync server, so it cannot change the vault key now.' }
  }
}

export async function stageVaultKeyChange(masterPassword: string): Promise<string> {
  const staged = await invoke<{ recoveryKit: string }>('sync_prepare_key_change', { masterPassword })
  return staged.recoveryKit
}

export async function runStagedVaultKeyChange(masterPassword: string, stagedKit: string): Promise<void> {
  await invoke('sync_rotate_vault_key', { masterPassword, recoveryKit: stagedKit })
}

export async function dropStagedVaultKeyChange(): Promise<void> {
  await invoke('sync_cancel_key_change').catch(() => undefined)
}

export async function getRecoveryReplacementStatus(): Promise<RecoveryReplacementStatus> {
  if (previewMode) return { ready: false, timeConfirmed: true }
  return invoke<RecoveryReplacementStatus>('get_recovery_replacement_status')
}

export async function requestRecoveryReplacement(): Promise<RecoveryReplacementStatus> {
  if (previewMode) {
    const requestedAt = Math.floor(Date.now() / 1000)
    return { requestedAt, availableAt: requestedAt + 72 * 60 * 60, ready: false, timeConfirmed: true }
  }
  return invoke<RecoveryReplacementStatus>('request_recovery_replacement')
}

export async function cancelRecoveryReplacement(): Promise<void> {
  if (previewMode) return
  await invoke('cancel_recovery_replacement')
}

export async function completeRecoveryReplacement(masterPassword: string, pruneBackups: boolean): Promise<RecoveryReplacementResult> {
  if (previewMode) return { recoveryKit: 'F9K4P-7XQ2M-T6V8C-H3R5W-J8L2N', backupsRemaining: pruneBackups ? 0 : undefined, keyChanged: true }
  return invoke<RecoveryReplacementResult>('complete_recovery_replacement', { masterPassword, pruneBackups })
}

export async function setNativeAutoLockMinutes(minutes: number): Promise<void> {
  if (previewMode) return
  await invoke('set_auto_lock_minutes', { minutes })
}

export async function recordActivity(): Promise<void> {
  if (previewMode) return
  await invoke('record_activity')
}

export async function unlockWithRecovery(recoveryKit: string): Promise<VaultSnapshot> {
  if (previewMode) {
    previewUnlocked = true
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('unlock_recovery_vault', { request: { recoveryKit } })
}

export async function setUnlockPin(pin: string, masterPassword: string): Promise<void> {
  if (previewMode) {
    previewPinUnlockAvailable = true
    return
  }
  await invoke('set_unlock_pin', { request: { pin, masterPassword } })
}

export async function removeUnlockPin(masterPassword: string, recoveryKit: string): Promise<RemoveUnlockPinResult> {
  if (previewMode) {
    previewPinUnlockAvailable = false
    previewHelloUnlockAvailable = false
    return { keyChanged: true, backupsRemaining: 0 }
  }
  return invoke<RemoveUnlockPinResult>('remove_unlock_pin', { request: { masterPassword, recoveryKit } })
}

export async function unlockWithPin(pin: string): Promise<VaultSnapshot> {
  if (previewMode) {
    previewUnlocked = true
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('unlock_pin_vault', { request: { pin } })
}

export async function enableWindowsHello(masterPassword: string): Promise<void> {
  if (previewMode) {
    previewHelloUnlockAvailable = true
    return
  }
  await invoke('enable_windows_hello', { request: { masterPassword } })
}

export async function disableWindowsHello(masterPassword: string): Promise<void> {
  if (previewMode) {
    previewHelloUnlockAvailable = false
    return
  }
  await invoke('disable_windows_hello', { request: { masterPassword } })
}

export async function unlockWithWindowsHello(): Promise<VaultSnapshot> {
  if (previewMode) {
    previewUnlocked = true
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('unlock_with_windows_hello')
}

export async function setTrayEnabled(enabled: boolean): Promise<void> {
  if (previewMode) return
  await invoke('set_tray_enabled', { enabled })
}

export async function setQuickAccessShortcut(shortcut: string): Promise<void> {
  if (previewMode) return
  await invoke('set_quick_access_shortcut', { shortcut })
}

export async function getAutostartEnabled(): Promise<boolean> {
  if (previewMode) return false
  return invoke<boolean>('get_autostart_enabled')
}

export async function setAutostartEnabled(enabled: boolean): Promise<void> {
  if (previewMode) return
  await invoke('set_autostart_enabled', { enabled })
}

export async function lockVault(): Promise<void> {
  if (previewMode) {
    previewUnlocked = false
    return
  }
  await invoke('lock_vault')
}

function safeWebUrl(value: string): string {
  try {
    if (/\p{Cc}/u.test(value)) return ''
    const { protocol, username, password } = new URL(value)
    if (username || password) return ''
    return protocol === 'http:' || protocol === 'https:' ? value : ''
  } catch {
    return ''
  }
}

export function normaliseLoginCard(card: LoginCard): LoginCard {
  const url = safeWebUrl(card.url)
  const addresses = card.urls ?? []
  const additional = addresses[0] === card.url ? addresses.slice(1) : addresses
  return {
    ...card, url,
    urls: [url, ...additional.filter(value => safeWebUrl(value) !== '')],
    editorAddresses: card.editorAddresses ?? [card.url, ...additional],
  }
}

export async function getLoginCard(id: string): Promise<LoginCard> {
  if (previewMode) return previewCards[id]
  return normaliseLoginCard(await invoke<LoginCard>('get_login_card', { id }))
}

export async function getQuickAccessStatus(): Promise<QuickAccessStatus> {
  if (previewMode) return { exists: true, unlocked: true }
  return invoke<QuickAccessStatus>('get_quick_access_status')
}

export async function searchQuickAccessItems(query: string): Promise<QuickAccessItem[]> {
  if (previewMode) {
    const needle = query.trim().toLowerCase()
    return previewSnapshot.entries
      .filter((entry) => !needle || `${entry.title} ${entry.site}`.toLowerCase().includes(needle))
      .slice(0, 8)
      .map((entry) => ({
        id: entry.id,
        kind: 'login' as const,
        title: entry.title,
        subtitle: entry.site,
        initials: entry.initials,
        actions: [
          { field: 'password', label: 'Copy password', guarded: true },
          ...(previewCards[entry.id]?.totpCode ? [{ field: 'totp', label: 'Copy 2FA code', guarded: false }] : []),
        ],
      }))
  }
  return invoke<QuickAccessItem[]>('search_quick_access_items', { query })
}

export async function copyQuickAccessField(id: string, field: string): Promise<void> {
  if (previewMode) {
    const card = previewCards[id]
    const value = (field === 'totp' ? card?.totpCode : card?.hasPassword ? 'preview-only-not-a-real-password' : '') ?? ''
    if (!value) throw new Error('Nothing is saved in that field for this item.')
    await copyToClipboard(value)
    return
  }
  await invoke('copy_quick_access_field', { id, field, clearAfterMs: clipboardClearMs })
}

export async function openQuickAccessItem(id: string): Promise<void> {
  if (previewMode) return
  await invoke('open_quick_access_item', { id })
}

/// Matched in Rust; stored fields never ship into the webview for one filter.
export async function searchItems(query: string): Promise<string[]> {
  if (previewMode) {
    return vaultItems(previewSnapshot)
      .filter((item) => item.kind === 'login' && !itemMatchesQuery(item, query)
        && itemMatchesQuery({ ...item, subtitle: `${item.subtitle} ${previewCards[item.id]?.username ?? ''}` }, query))
      .map((item) => item.id)
  }
  return invoke<string[]>('search_items', { query })
}

/// Bounded disclosure: a short list crosses on focus, never every stored address.
export async function suggestFieldValues(field: 'username' | 'email', site?: string): Promise<string[]> {
  if (previewMode) {
    const values = Object.values(previewCards).map((card) => card[field])
      .concat(field === 'email' ? Object.values(previewIdentities).map((identity) => identity.email) : [])
    return [...new Set(values.map((value) => value.trim()).filter(Boolean))].slice(0, 8)
  }
  return invoke<string[]>('suggest_field_values', { field, site })
}

function previewPasswordAnalysis(password: string): PasswordAnalysis {
  if (!password) return { score: 0, issues: [{ kind: 'weak-password', explanation: 'This password is short or has too little character variety.' }] }
  const classes = [/[a-z]/, /[A-Z]/, /[0-9]/, /[^A-Za-z0-9]/].filter((pattern) => pattern.test(password)).length
  const length = password.length
  let score = length >= 16 ? 3 : length >= 12 ? 2 : length >= 8 ? 1 : 0
  if (length >= 12 && classes >= 3) score = Math.min(4, score + 1)
  const issues: PasswordAnalysis['issues'] = []
  if (score < 3) issues.push({ kind: 'weak-password', explanation: 'This password is short or has too little character variety.' })
  return { score, issues }
}

export async function checkPasswordStrength(password: string): Promise<PasswordAnalysis> {
  if (previewMode) return previewPasswordAnalysis(password)
  return invoke<PasswordAnalysis>('check_password_strength', { password })
}

// Sends only a 5-character hash prefix (k-anonymity); the full hash never leaves this function.
export async function checkLoginBreach(id: string): Promise<BreachCheckResult> {
  if (previewMode) return checkPasswordBreach(await revealLoginSecret(id))
  return invoke<BreachCheckResult>('check_login_breach', { id })
}

export async function checkPasswordBreach(password: string): Promise<BreachCheckResult> {
  if (previewMode) {
    const digest = await crypto.subtle.digest('SHA-1', new TextEncoder().encode(password))
    const hex = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0').toUpperCase()).join('')
    const prefix = hex.slice(0, 5)
    const suffix = hex.slice(5)
    const response = await fetch(`https://api.pwnedpasswords.com/range/${prefix}`, { headers: { 'Add-Padding': 'true' } })
    if (!response.ok) throw new Error('Sesame could not reach the breach-check service. Try again.')
    const body = await response.text()
    const match = body.split('\n').map((line) => line.trim().split(':')).find(([candidate]) => candidate === suffix)
    const count = match ? Number(match[1]) || 0 : 0
    return { breached: count > 0, count }
  }
  return invoke<BreachCheckResult>('check_password_breach', { password })
}

// The whole-vault scan runs in Rust. Browser preview cannot reach it.
export async function startLoginBreachScan(): Promise<BreachScanReport> {
  if (previewMode) throw new Error('The breach check runs in the installed Sesame app.')
  return invoke<BreachScanReport>('start_login_breach_scan')
}

export async function getLoginBreachScanStatus(): Promise<BreachScanReport> {
  if (previewMode) return { phase: 'idle', checked: 0, total: 0, results: [] }
  return invoke<BreachScanReport>('get_login_breach_scan_status')
}

export async function cancelLoginBreachScan(): Promise<void> {
  if (previewMode) return
  await invoke('cancel_login_breach_scan')
}

// Purely local keyboard synthesis, no network. Callers give the target window focus first.
export async function autoType(id: string): Promise<void> {
  if (previewMode) throw new Error('Auto-type is not available in the browser preview. Use the installed desktop app.')
  return invoke('auto_type', { id })
}

export async function getLoginSummary(id: string): Promise<LoginSummary> {
  if (previewMode) {
    const card = previewCards[id]
    const normalizedSite = card.site.trim().toLowerCase().replace(/^www\./, '')
    return { id: card.id, title: card.title, site: card.site, username: card.username, initials: card.initials, duplicateKey: `${normalizedSite}:${card.username.trim().toLowerCase()}` }
  }
  return invoke<LoginSummary>('get_login_summary', { id })
}

export async function getDuplicateGroups(): Promise<DuplicateGroup[]> {
  if (previewMode) return []
  return invoke<DuplicateGroup[]>('get_duplicate_groups')
}

// Browser preview has no Rust side, so the view has something to render.
function previewTotpCodes(): TotpCodeEntry[] {
  const second = new Date().getSeconds()
  const remaining = 30 - (second % 30)
  return [
    { id: 'preview-1', title: 'Gmail', site: 'mail.google.com', initials: 'G', code: '482914', remaining, period: 30 },
    { id: 'preview-2', title: 'GitHub', site: 'github.com', initials: 'GH', code: '205663', remaining, period: 30 },
  ]
}

export async function listTotpCodes(): Promise<TotpCodeEntry[]> {
  if (previewMode) return previewTotpCodes()
  return invoke<TotpCodeEntry[]>('list_totp_codes')
}

export async function copyTotpCode(id: string): Promise<void> {
  if (previewMode) {
    await copyToClipboard(previewCards[id]?.totpCode ?? previewTotpCodes().find((code) => code.id === id)?.code ?? '')
    return
  }
  await invoke<number>('copy_totp_code', { id, clearAfterMs: clipboardClearMs })
}

export async function refreshTotp(id: string): Promise<TotpRefresh> {
  if (previewMode) {
    const card = previewCards[id]
    return { totpCode: card.totpCode ?? null, totpRemaining: card.totpRemaining ?? null }
  }
  return invoke<TotpRefresh>('refresh_totp', { id })
}

export async function chooseImportFile(source: ImportSource): Promise<ChosenFile | null> {
  if (previewMode) return { token: 'preview-import-token', fileName: 'preview-export.csv' }
  return invoke<ChosenFile | null>('choose_import_file', { source })
}

const emptyFidelityCounts = { imported: 0, transformed: 0, legacy: 0, malformed: 0, intentionallyOmitted: 0 }

export async function previewImportFile(token: string, source: ImportSource): Promise<ImportPreviewResult> {
  if (previewMode) {
    const authenticator = source === 'otpauth-txt' || source === 'aegis-json' || source === '2fas-json'
    const accounting: ImportAccounting = authenticator
      ? { supplied: 6, accepted: 2, retained: 0, unsupported: 2, malformed: 2, reasons: [{ reason: 'counterBasedCode', count: 1 }, { reason: 'steamCode', count: 1 }, { reason: 'unknownAlgorithm', count: 1 }, { reason: 'unusableCode', count: 1 }] }
      : { supplied: 4, accepted: 3, retained: 0, unsupported: 1, malformed: 0, reasons: [{ reason: 'unsupportedItemType', count: 1 }] }
    return {
      importId: 'preview-import',
      preview: authenticator
        ? {
            totalEntries: 2, exactDuplicates: 0, accountConflicts: 0, duplicateEntries: 0, missingUrls: 2, invalidUrls: 0, noTotp: 0, invalidTotp: 0, preservedLegacyFields: 0, secureNotes: 0, cards: 0, identities: 0, sshKeys: 0, passkeysNotImported: 0, intentionallyOmittedItems: 2,
            accounting,
            fidelity: { logins: { ...emptyFidelityCounts, imported: 4 }, secureNotes: { ...emptyFidelityCounts }, cards: { ...emptyFidelityCounts }, identities: { ...emptyFidelityCounts }, sshKeys: { ...emptyFidelityCounts }, passkeys: { ...emptyFidelityCounts }, unsupportedItems: { ...emptyFidelityCounts, intentionallyOmitted: 2 } },
          }
        : {
            totalEntries: 3, exactDuplicates: 0, accountConflicts: 1, duplicateEntries: 0, missingUrls: 0, invalidUrls: 0, noTotp: 2, invalidTotp: 1, preservedLegacyFields: 0, secureNotes: 0, cards: 0, identities: 0, sshKeys: 1, passkeysNotImported: 2, intentionallyOmittedItems: 1,
            accounting,
            fidelity: { logins: { ...emptyFidelityCounts, imported: 3 }, secureNotes: { ...emptyFidelityCounts }, cards: { ...emptyFidelityCounts }, identities: { ...emptyFidelityCounts }, sshKeys: { ...emptyFidelityCounts, imported: 2 }, passkeys: { ...emptyFidelityCounts, intentionallyOmitted: 2 }, unsupportedItems: { ...emptyFidelityCounts, intentionallyOmitted: 1 } },
          },
    }
  }
  return invoke<ImportPreviewResult>('preview_import', { token, source })
}

export async function commitImport(importId: string, skipExactDuplicates: boolean): Promise<ImportResult> {
  if (previewMode) return { snapshot: previewSnapshot, importedEntries: 3, importedSecureNotes: 0, importedCards: 0, importedIdentities: 0, importedSshKeys: 1, skippedExactDuplicates: 0 }
  return invoke<ImportResult>('commit_import', { importId, skipExactDuplicates })
}

export async function cancelImport(): Promise<void> {
  if (previewMode) return
  await invoke('cancel_import')
}

export async function saveLogin(input: LoginInput): Promise<SaveLoginResult> {
  if (previewMode) {
    const id = input.id || `preview-${crypto.randomUUID()}`
    const title = input.title.trim()
    const site = previewSite(input.url)
    const initials = previewInitials(title)
    const card: LoginCard = {
      id,
      title,
      site,
      initials,
      url: previewUrl(input.url),
      urls: input.urls ?? [],
      tags: input.tags ?? [],
      username: input.username.trim(),
      email: input.email.trim(),
      hasPassword: Boolean(input.password),
      folderId: input.folderId,
      folder: input.folder.trim(),
      favourite: previewCards[id]?.favourite ?? false,
      hasTotp: Boolean(input.totp),
      backupCodeCount: input.backupCodes.filter(Boolean).length || (input.keepBackupCodes ? previewCards[id]?.backupCodeCount ?? 0 : 0),
      recoveryEmail: input.recoveryEmail.trim() || undefined,
      recoveryPhone: input.recoveryPhone.trim() || undefined,
      recoveryNotApplicable: input.recoveryNotApplicable,
      notes: input.notes.trim() || undefined,
      ...savePreviewLoginFields(id, input),
      matchRule: input.matchRule ?? previewCards[id]?.matchRule ?? 'exact',
    }
    if (input.id && previewCards[id]) captureHistoryPreview('login', id, previewCards[id].title, previewCards[id])
    previewCards[id] = card
    const entry: VaultEntry = { id, title, site, initials, folderId: card.folderId, folder: card.folder, favourite: card.favourite, passwordScore: 2, passwordIssues: [{ kind: 'weak-password', explanation: 'This password is short or has too little character variety.' }], securityLevel: 'needs-work', issueKinds: ['weak-password', 'totp', 'recovery'], tags: input.tags ?? [], updatedAt: Math.floor(Date.now() / 1000) }
    const existing = previewSnapshot.entries.findIndex((saved) => saved.id === id)
    if (existing >= 0) previewSnapshot.entries[existing] = entry
    else previewSnapshot.entries.push(entry)
    return { id, snapshot: previewSnapshot }
  }
  return invoke<SaveLoginResult>('save_login', { input })
}

export async function markLoginRecoveryNotApplicable(id: string): Promise<VaultSnapshot> {
  if (previewMode) {
    const card = previewCards[id]
    if (!card) throw new Error('That saved login no longer exists.')
    captureHistoryPreview('login', id, card.title, card)
    previewCards[id] = { ...card, backupCodeCount: 0, recoveryEmail: undefined, recoveryPhone: undefined, recoveryNotApplicable: true }
    const entry = previewSnapshot.entries.find((saved) => saved.id === id)
    if (entry) entry.issueKinds = entry.issueKinds.filter((kind) => kind !== 'recovery')
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('mark_login_recovery_not_applicable', { id })
}

export async function setLoginFolders(ids: string[], folder: string): Promise<VaultSnapshot> {
  const normalizedFolder = folder.trim()
  if (previewMode) {
    for (const id of ids) {
      const entry = previewSnapshot.entries.find((saved) => saved.id === id)
      const card = previewCards[id]
      if (entry) entry.folder = normalizedFolder
      if (card) card.folder = normalizedFolder
    }
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('set_login_folders', { ids, folder: normalizedFolder })
}

export async function bulkAssignFolder(ids: string[], folderId?: string): Promise<VaultSnapshot> {
  if (previewMode) {
    const folder = previewSnapshot.folders.find((candidate) => candidate.id === folderId)
    for (const id of ids) {
      const entry = previewSnapshot.entries.find((saved) => saved.id === id)
      const item = previewSnapshot.items.find((saved) => saved.id === id)
      const card = previewCards[id]
      if (entry) { entry.folderId = folder?.id; entry.folder = folder?.name ?? '' }
      if (item) { item.folderId = folder?.id; item.folder = folder?.name ?? '' }
      if (card) { card.folderId = folder?.id; card.folder = folder?.name ?? '' }
    }
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('bulk_assign_folder', { ids, folderId: folderId || null })
}

export async function addItemsTag(ids: string[], tag: string): Promise<VaultSnapshot> {
  const normalized = tag.trim()
  if (previewMode) {
    for (const id of ids) {
      const entry = previewSnapshot.entries.find((saved) => saved.id === id)
      const item = previewSnapshot.items.find((saved) => saved.id === id)
      const card = previewCards[id]
      if (entry) entry.tags = uniqueTags([...(entry.tags ?? []), normalized])
      if (item) item.tags = uniqueTags([...(item.tags ?? []), normalized])
      if (card) card.tags = uniqueTags([...(card.tags ?? []), normalized])
    }
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('add_items_tag', { ids, tag: normalized })
}

export async function createFolder(name: string): Promise<VaultSnapshot> {
  if (previewMode) {
    previewSnapshot.folders.push({ id: crypto.randomUUID(), name: name.trim() })
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('create_folder', { name })
}

export async function renameFolder(folderId: string, name: string): Promise<VaultSnapshot> {
  if (previewMode) {
    const folder = previewSnapshot.folders.find((candidate) => candidate.id === folderId)
    if (folder) folder.name = name.trim()
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('rename_folder', { folderId, name })
}

export async function deleteFolder(folderId: string): Promise<VaultSnapshot> {
  if (previewMode) {
    previewSnapshot.folders = previewSnapshot.folders.filter((folder) => folder.id !== folderId)
    return bulkAssignFolder(previewSnapshot.entries.filter((entry) => entry.folderId === folderId).map((entry) => entry.id))
  }
  return invoke<VaultSnapshot>('delete_folder', { folderId })
}

export async function setItemFavourite(id: string, favourite: boolean): Promise<VaultSnapshot> {
  if (previewMode) {
    const entry = previewSnapshot.entries.find((saved) => saved.id === id)
    if (entry) entry.favourite = favourite
    const item = previewSnapshot.items.find((saved) => saved.id === id)
    if (item) item.favourite = favourite
    if (previewCards[id]) previewCards[id].favourite = favourite
    return { ...previewSnapshot }
  }
  return invoke<VaultSnapshot>('set_item_favourite', { id, favourite })
}

export async function recordItemUse(id: string): Promise<VaultSnapshot> {
  if (previewMode) {
    const lastUsedAt = Math.floor(Date.now() / 1000)
    const entry = previewSnapshot.entries.find((saved) => saved.id === id)
    if (entry) entry.lastUsedAt = lastUsedAt
    const item = previewSnapshot.items.find((saved) => saved.id === id)
    if (item) item.lastUsedAt = lastUsedAt
    if (previewCards[id]) previewCards[id].lastUsedAt = lastUsedAt
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('record_item_use', { id })
}

export async function deleteLogin(id: string): Promise<DeleteLoginResult> {
  if (previewMode) {
    const entryIndex = previewSnapshot.entries.findIndex((entry) => entry.id === id)
    if (entryIndex < 0) throw new Error('That saved login no longer exists.')
    const [removed] = previewSnapshot.entries.splice(entryIndex, 1)
    trashPreviewItem('login', id, removed.title, previewCards[id] ?? removed)
    delete previewCards[id]
    return { deletedId: id, snapshot: previewSnapshot }
  }
  return invoke<DeleteLoginResult>('delete_login', { id })
}

export async function getIdentity(id: string): Promise<SecretView<Identity>> {
  return identityApi.get(id)
}


export async function saveIdentity(input: IdentityInput): Promise<SaveIdentityResult> {
  return identityApi.save(input)
}

export async function deleteIdentity(id: string): Promise<DeleteIdentityResult> {
  return identityApi.delete(id)
}

export async function getSecureNote(id: string): Promise<SecretView<SecureNote>> {
  return secureNoteApi.get(id)
}


export async function saveSecureNote(input: SecureNoteInput): Promise<SaveSecureNoteResult> {
  return secureNoteApi.save(input)
}

export async function deleteSecureNote(id: string): Promise<DeleteSecureNoteResult> {
  return secureNoteApi.delete(id)
}

export async function setSecureNoteLock(id: string, locked: boolean): Promise<SaveSecureNoteResult> {
  if (previewMode) {
    const note = previewSecureNotes[id]
    if (!note) throw new Error('That saved note no longer exists.')
    note.locked = locked
    upsertPreviewItem('secure_note', id, note.title, '', note.tags ?? [])
    return { id, snapshot: structuredClone(previewSnapshot) }
  }
  return invoke<SaveSecureNoteResult>('set_secure_note_lock', { id, locked })
}

export async function getCard(id: string): Promise<SecretView<Card>> {
  return cardApi.get(id)
}


export async function saveCard(input: CardInput): Promise<SaveCardResult> {
  return cardApi.save(input)
}

export async function deleteCard(id: string): Promise<DeleteCardResult> {
  return cardApi.delete(id)
}

export async function getWifiNetwork(id: string): Promise<SecretView<WifiNetwork>> {
  return wifiNetworkApi.get(id)
}


export async function saveWifiNetwork(input: WifiNetworkInput): Promise<SaveWifiNetworkResult> {
  return wifiNetworkApi.save(input)
}

export async function deleteWifiNetwork(id: string): Promise<DeleteWifiNetworkResult> {
  return wifiNetworkApi.delete(id)
}

export async function getSshKey(id: string): Promise<SecretView<SshKey>> {
  return sshKeyApi.get(id)
}


export async function saveSshKey(input: SshKeyInput): Promise<SaveSshKeyResult> {
  return sshKeyApi.save(input)
}

export async function deleteSshKey(id: string): Promise<DeleteSshKeyResult> {
  return sshKeyApi.delete(id)
}

export async function getSoftwareLicense(id: string): Promise<SecretView<SoftwareLicense>> {
  return softwareLicenseApi.get(id)
}


export async function saveSoftwareLicense(input: SoftwareLicenseInput): Promise<SaveSoftwareLicenseResult> {
  return softwareLicenseApi.save(input)
}

export async function deleteSoftwareLicense(id: string): Promise<DeleteSoftwareLicenseResult> {
  return softwareLicenseApi.delete(id)
}

export async function getDocument(id: string): Promise<SecretView<DocumentMetadata>> {
  return documentApi.get(id)
}


export async function saveDocument(input: DocumentMetadataInput): Promise<SaveDocumentMetadataResult> {
  return documentApi.save(input)
}

const MAX_ATTACHMENT_BYTES = 5 * 1024 * 1024
const MAX_ATTACHMENTS_PER_DOCUMENT = 5

export async function addDocumentAttachment(
  documentId: string,
  filename: string,
  contentType: string,
  data: string,
): Promise<SaveDocumentMetadataResult> {
  if (previewMode) {
    const document = previewDocuments[documentId]
    if (!document) throw new Error('That saved document no longer exists.')
    if (!filename.trim()) throw new Error('Name this attachment before adding it.')
    if (document.attachments.length >= MAX_ATTACHMENTS_PER_DOCUMENT) {
      throw new Error(`A document can hold up to ${MAX_ATTACHMENTS_PER_DOCUMENT} attachments.`)
    }
    const size = Math.floor((data.length * 3) / 4)
    if (size > MAX_ATTACHMENT_BYTES) {
      throw new Error(`Attachments are limited to ${MAX_ATTACHMENT_BYTES / (1024 * 1024)} MB.`)
    }
    document.attachments.push({ id: `preview-attachment-${crypto.randomUUID()}`, filename: filename.trim(), contentType, size, data })
    return { id: documentId, snapshot: previewSnapshot }
  }
  return invoke<SaveDocumentMetadataResult>('add_document_attachment', { documentId, filename, contentType, data })
}

export async function saveDocumentAttachment(documentId: string, attachmentId: string): Promise<string | null> {
  if (previewMode) {
    const attachment = previewDocuments[documentId]?.attachments.find((entry) => entry.id === attachmentId)
    if (!attachment) throw new Error('That attachment no longer exists.')
    return attachment.filename
  }
  return invoke<string | null>('save_document_attachment', { documentId, attachmentId })
}

export async function removeDocumentAttachment(documentId: string, attachmentId: string): Promise<SaveDocumentMetadataResult> {
  if (previewMode) {
    const document = previewDocuments[documentId]
    if (!document) throw new Error('That saved document no longer exists.')
    const before = document.attachments.length
    document.attachments = document.attachments.filter((attachment) => attachment.id !== attachmentId)
    if (document.attachments.length === before) throw new Error('That attachment no longer exists.')
    return { id: documentId, snapshot: previewSnapshot }
  }
  return invoke<SaveDocumentMetadataResult>('remove_document_attachment', { documentId, attachmentId })
}

export async function deleteDocument(id: string): Promise<DeleteDocumentMetadataResult> {
  return documentApi.delete(id)
}

export async function getCustomRecord(id: string): Promise<SecretView<CustomRecord>> {
  return customRecordApi.get(id)
}


export async function saveCustomRecord(input: CustomRecordInput): Promise<SaveCustomRecordResult> {
  return customRecordApi.save(input)
}

export async function deleteCustomRecord(id: string): Promise<DeleteCustomRecordResult> {
  return customRecordApi.delete(id)
}

export async function releaseItemField(kind: ItemKind, id: string, field: string): Promise<string> {
  if (previewMode) return previewSecretValue(kind, id, field)
  return invoke<string>('release_item_field', { id, kind, field })
}

export async function copyItemField(kind: ItemKind, id: string, field: string): Promise<void> {
  if (previewMode) {
    await copyToClipboard(previewSecretValue(kind, id, field))
    return
  }
  await invoke<number>('copy_item_field', { id, kind, field, clearAfterMs: clipboardClearMs })
}

export async function previewTrashedItem(id: string): Promise<ItemPreview> {
  if (previewMode) {
    const trashed = previewTrashRecords[id]
    if (!trashed) throw new Error('That deleted item is no longer in trash.')
    return { kind: trashed.kind, title: trashed.title }
  }
  return invoke<ItemPreview>('preview_trashed_item', { id })
}

export async function previewHistoryVersion(id: string): Promise<ItemPreview> {
  if (previewMode) {
    const version = previewHistoryRecords[id]
    if (!version) throw new Error('That version is no longer available.')
    return { kind: version.kind, title: version.title }
  }
  return invoke<ItemPreview>('preview_history_version', { id })
}

export async function restoreTrashedItem(id: string): Promise<RestoreTrashedItemResult> {
  if (previewMode) {
    const trashIndex = previewSnapshot.trash.findIndex((item) => item.id === id)
    const trashed = previewTrashRecords[id]
    if (trashIndex < 0 || !trashed) throw new Error('That deleted item is no longer in trash.')
    previewSnapshot.trash.splice(trashIndex, 1)
    delete previewTrashRecords[id]
    if (trashed.kind === 'login') {
      previewCards[id] = trashed.record as LoginCard
      previewSnapshot.entries.push(trashed.record as unknown as VaultEntry)
    } else {
      adoptPreviewRecord(trashed.kind, id, trashed.record)
    }
    return { restoredId: id, snapshot: previewSnapshot }
  }
  return invoke<RestoreTrashedItemResult>('restore_trashed_item', { id })
}

function forgetPreviewHistory(itemId: string, kind: string) {
  if (previewRecordTitle(kind, itemId) !== null || previewSnapshot.trash.some((item) => item.id === itemId)) return
  previewSnapshot.history = previewSnapshot.history.filter((version) => version.itemId !== itemId)
  for (const [historyId, version] of Object.entries(previewHistoryRecords)) {
    if (version.itemId === itemId) delete previewHistoryRecords[historyId]
  }
}

export async function deleteTrashedItem(id: string, deletedAt: number): Promise<VaultSnapshot> {
  if (previewMode) {
    const trashIndex = previewSnapshot.trash.findIndex((item) => item.id === id && item.deletedAt === deletedAt)
    if (trashIndex < 0) throw new Error('That deleted item is no longer in trash.')
    const [removed] = previewSnapshot.trash.splice(trashIndex, 1)
    delete previewTrashRecords[id]
    forgetPreviewHistory(id, removed.kind)
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('delete_trashed_item', { id, deletedAt })
}

export async function emptyTrash(entries: Array<{ id: string; deletedAt: number }>): Promise<VaultSnapshot> {
  if (previewMode) {
    const shown = (item: { id: string; deletedAt: number }) => entries.some((entry) => entry.id === item.id && entry.deletedAt === item.deletedAt)
    const removed = previewSnapshot.trash.filter(shown)
    previewSnapshot.trash = previewSnapshot.trash.filter((item) => !shown(item))
    for (const item of removed) {
      delete previewTrashRecords[item.id]
      forgetPreviewHistory(item.id, item.kind)
    }
    return previewSnapshot
  }
  return invoke<VaultSnapshot>('empty_trash', { entries: entries.map(({ id, deletedAt }) => ({ id, deletedAt })) })
}

export async function restoreHistoryVersion(id: string): Promise<RestoreHistoryVersionResult> {
  if (previewMode) {
    const version = previewHistoryRecords[id]
    if (!version) throw new Error('That version is no longer available.')
    const itemId = version.itemId
    const currentTitle = previewRecordTitle(version.kind, itemId)
    if (currentTitle === null) throw new Error('Restore the item from trash first, then choose a version to restore.')
    captureHistoryPreview(version.kind, itemId, currentTitle, version.kind === 'login' ? previewCards[itemId] : previewRecordStores[version.kind]?.[itemId])
    if (version.kind === 'login') {
      const restoredCard = version.record as LoginCard
      previewCards[itemId] = restoredCard
      const entryIndex = previewSnapshot.entries.findIndex((entry) => entry.id === itemId)
      if (entryIndex >= 0) previewSnapshot.entries[entryIndex] = { ...previewSnapshot.entries[entryIndex], title: restoredCard.title, site: restoredCard.site, initials: previewInitials(restoredCard.title) }
    } else {
      adoptPreviewRecord(version.kind, itemId, version.record)
    }
    return { restoredId: itemId, snapshot: previewSnapshot }
  }
  return invoke<RestoreHistoryVersionResult>('restore_history_version', { id })
}

export async function getMergeComparison(ids: string[]): Promise<MergeComparison> {
  if (previewMode) {
    return {
      entries: ids.map((id) => ({ id, title: previewCards[id]?.title ?? id, site: previewCards[id]?.site ?? '', username: previewCards[id]?.username ?? '', updatedAt: 0, revision: 1 })),
      fields: [],
    }
  }
  return invoke<MergeComparison>('get_merge_comparison', { ids })
}

export async function mergeDuplicateLogins(keepId: string, removeIds: string[], choices: MergeChoices = {}): Promise<MergeDuplicateLoginsResult> {
  if (previewMode) {
    previewSnapshot.entries = previewSnapshot.entries.filter((entry) => !removeIds.includes(entry.id))
    for (const id of removeIds) delete previewCards[id]
    return { id: keepId, snapshot: previewSnapshot }
  }
  return invoke<MergeDuplicateLoginsResult>('merge_duplicate_logins', { request: { keepId, removeIds, choices } })
}

export async function createBackup(): Promise<string> {
  if (previewMode) return 'preview-vault-2026-07-10.sesame'
  return invoke<string>('create_backup')
}

export async function exportBackup(): Promise<string | null> {
  if (previewMode) return 'sesame-backup-preview.sesame'
  const chosen = await invoke<ChosenFile | null>('choose_backup_export_destination')
  if (!chosen) return null
  return invoke<string>('export_backup', { token: chosen.token })
}

export async function exportVaultCsv(): Promise<string[] | null> {
  if (previewMode) return ['sesame-vault-export-preview.csv']
  const chosen = await invoke<ChosenFile | null>('choose_csv_export_destination')
  if (!chosen) return null
  return invoke<string[]>('export_vault_csv', { token: chosen.token })
}

export async function exportVaultJson(): Promise<string | null> {
  if (previewMode) return 'sesame-vault-export-preview.json'
  const chosen = await invoke<ChosenFile | null>('choose_json_export_destination')
  if (!chosen) return null
  return invoke<string>('export_vault_json', { token: chosen.token })
}

export async function deleteLocalVault(masterPassword: string): Promise<void> {
  if (previewMode) {
    previewUnlocked = false
    return
  }
  await invoke('delete_local_vault', { masterPassword })
}

export async function chooseBackupForRestore(): Promise<BackupSelection | null> {
  if (previewMode) {
    return { token: 'preview-backup-token', fileName: 'preview.sesame', formatVersion: 3, compatibility: 'upgrade', setupComplete: true }
  }
  const chosen = await invoke<ChosenFile | null>('choose_backup_for_restore')
  if (!chosen) return null
  const inspection = await invoke<BackupInspection>('inspect_backup', { token: chosen.token })
  return { token: chosen.token, ...inspection }
}

// The backup must open with its own secret before it can replace the active vault.
export async function restoreBackup(token: string, secret: string, confirmOlder = false): Promise<RestoreBackupResult> {
  if (previewMode) {
    const hadVault = previewUnlocked
    previewUnlocked = false
    return { safetyBackupName: hadVault ? 'sesame-before-restore-preview.sesame' : undefined, pinUnlockAvailable: false, helloUnlockAvailable: false, restoredRevision: previewSnapshot.revision, replacedRevision: hadVault ? previewSnapshot.revision : undefined }
  }
  return invoke<RestoreBackupResult>('restore_backup', { request: { token, secret, confirmOlder } })
}

export async function verifyBackup(token: string, secret: string): Promise<BackupVerification> {
  if (previewMode) return { fileName: 'preview.sesame', formatVersion: 3, compatibility: 'upgrade', vaultName: previewSnapshot.vaultName, entryCount: previewSnapshot.entries.length, vaultId: 'preview-vault', revision: 1 }
  return invoke<BackupVerification>('verify_backup', { request: { token, secret } })
}

export async function getRecoveryHealth(): Promise<RecoveryHealth> {
  if (previewMode) return { vaultId: 'preview-vault' }
  return invoke<RecoveryHealth>('get_recovery_health')
}

export async function recordDiagnostic(operation: string, code: string): Promise<void> {
  if (previewMode) return
  try {
    await invoke('record_diagnostic', { input: { operation, code } })
  } catch {
    // Diagnostics must never interrupt vault use or retry with additional data.
  }
}

export async function getDiagnosticStatus(): Promise<DiagnosticStatus> {
  if (previewMode) return { exists: false, eventCount: 0, errorCount: 0, sizeBytes: 0, localOnly: true, byOperation: [], byCode: [], recent: [] }
  return invoke<DiagnosticStatus>('get_diagnostic_status')
}

export async function grantPresence(secret: string): Promise<void> {
  if (previewMode) return
  await invoke('grant_presence', { secret })
}

export async function checkReleasePresence(): Promise<void> {
  if (previewMode) return
  await invoke('check_release_presence')
}

export async function revealLoginSecret(id: string): Promise<string> {
  if (previewMode) return 'fictional-preview-secret'
  return invoke<string>('reveal_login_secret', { id })
}

export async function exportRecoveryKit(kit: string, signal: AbortSignal): Promise<string | null> {
  if (previewMode) return 'sesame-recovery-kit-preview.txt'
  const chosen = await invoke<ChosenFile | null>('choose_recovery_kit_destination')
  if (!chosen || signal.aborted) return null
  return invoke<string>('export_recovery_kit', { token: chosen.token, kit })
}

export async function exportDiagnostics(): Promise<string | null> {
  if (previewMode) return null
  const chosen = await invoke<ChosenFile | null>('choose_diagnostics_destination')
  if (!chosen) return null
  return invoke<string>('export_diagnostics', { token: chosen.token })
}

export async function clearDiagnostics(): Promise<void> {
  if (previewMode) return
  await invoke('clear_diagnostics')
}

export async function getWebsiteIcon(site: string): Promise<string | null> {
  if (previewMode) return null
  return invoke<string | null>('get_website_icon', { site })
}

export async function getWebsiteIconsEnabled(): Promise<boolean | null> {
  if (previewMode) return null
  return invoke<boolean | null>('get_website_icons_enabled')
}

export async function setWebsiteIconsEnabled(enabled: boolean): Promise<void> {
  if (previewMode) return
  await invoke('set_website_icons_enabled', { enabled })
}

export async function getScreenCaptureAllowed(): Promise<boolean> {
  if (previewMode) return false
  return invoke<boolean>('get_screen_capture_allowed')
}

export async function saveDesktopPreferences(preferences: CarriedPreferences): Promise<void> {
  if (previewMode) return
  await invoke('save_desktop_preferences', { preferences })
}

export async function setScreenCaptureAllowed(allowed: boolean): Promise<void> {
  if (previewMode) return
  await invoke('set_screen_capture_allowed', { allowed })
}

let previewRequirePasswordForSecrets = false

export async function getRequirePasswordForSecrets(): Promise<boolean> {
  if (previewMode) return previewRequirePasswordForSecrets
  return invoke<boolean>('get_require_password_for_secrets')
}

export async function setRequirePasswordForSecrets(enabled: boolean, masterPassword?: string): Promise<void> {
  if (previewMode) {
    previewRequirePasswordForSecrets = enabled
    return
  }
  await invoke('set_require_password_for_secrets', { enabled, masterPassword: masterPassword ?? null })
}

export async function clearWebsiteIconCache(): Promise<void> {
  if (previewMode) return
  await invoke('clear_website_icon_cache')
}

export async function getWebsiteIconCacheStatus(): Promise<WebsiteIconCacheStatus> {
  if (previewMode) return { entryCount: 0, iconCount: 0, sizeBytes: 0 }
  return invoke<WebsiteIconCacheStatus>('get_website_icon_cache_status')
}

export async function getServiceAccount(): Promise<import('./types').ServiceAccount | null> {
  if (previewMode) return null
  return invoke('get_service_account')
}

export type SesamePage = 'account' | 'billing' | 'releases' | 'changelog' | 'source'

export async function openSesamePage(page: SesamePage): Promise<void> {
  if (previewMode) return
  await invoke('open_sesame_page', { page })
}

export async function getServiceConnectionStatus(): Promise<ServiceConnectionStatus> {
  if (previewMode) return { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }
  return invoke<ServiceConnectionStatus>('get_service_connection_status')
}

export async function linkDesktopService(code: string, masterPassword: string): Promise<ServiceConnectionStatus> {
  if (previewMode) throw new Error('Account linking is available in the installed desktop app, not preview mode.')
  return invoke<ServiceConnectionStatus>('link_desktop_service', { code, masterPassword })
}

export async function inspectCustomServer(input: string): Promise<ServerInspection> {
  if (previewMode) throw new Error('Pairing with your own server is available in the installed desktop app, not preview mode.')
  return invoke<ServerInspection>('inspect_custom_server', { input })
}

export async function linkCustomServer(input: string, code: string, confirmedFingerprint: string, masterPassword: string): Promise<ServiceConnectionStatus> {
  if (previewMode) throw new Error('Pairing with your own server is available in the installed desktop app, not preview mode.')
  return invoke<ServiceConnectionStatus>('link_custom_server', { input, code, confirmedFingerprint, masterPassword })
}

export async function disconnectService(masterPassword: string): Promise<DisconnectOutcome> {
  if (previewMode) return { revokedOnServer: true }
  return invoke<DisconnectOutcome>('disconnect_service', { masterPassword })
}

export async function checkDesktopUpdate(): Promise<import('./types').DesktopUpdateStatus> {
  if (previewMode) return { available: false, reached: false, supported: false }
  return invoke('check_desktop_update')
}

export async function downloadAndInstallDesktopUpdate(): Promise<void> {
  if (previewMode) return
  await invoke('download_and_install_desktop_update')
}

export async function getBrowserIntegrationStatus(): Promise<BrowserIntegrationStatus> {
  if (previewMode) {
    return {
      supported: false,
      hostAvailable: false,
      manifestReady: false,
      chromeRegistered: false,
      edgeRegistered: false,
      firefoxRegistered: false,
      ready: false,
      servedElsewhere: false,
      code: 'unsupported',
    }
  }
  return invoke<BrowserIntegrationStatus>('get_browser_integration_status')
}

export async function manageBrowserPairing(action: string): Promise<string> {
  if (previewMode) throw new Error('Pairing requires the installed desktop app.')
  return invoke<string>('manage_browser_pairing', { action })
}

export async function repairBrowserIntegration(): Promise<BrowserIntegrationStatus> {
  if (previewMode) throw new Error('Browser integration is available in the installed desktop app, not preview mode.')
  return invoke<BrowserIntegrationStatus>('repair_browser_integration')
}

export async function resolveBrowserFill(approvalId: string, loginId: string | null): Promise<ApprovalAnswer> {
  if (previewMode) return loginId ? 'sent' : 'declined'
  return invoke<ApprovalAnswer>('resolve_browser_fill', { approvalId, loginId })
}

export async function getBrowserApprovalWait(): Promise<number> {
  if (previewMode) return 0
  return invoke<number>('get_browser_approval_wait')
}

export async function getPendingBrowserFill(): Promise<BrowserFillRequest | null> {
  if (previewMode) return null
  return invoke<BrowserFillRequest | null>('get_pending_browser_fill')
}

export async function resolveBrowserIdentityFill(approvalId: string, identityId: string | null): Promise<ApprovalAnswer> {
  if (previewMode) return identityId ? 'sent' : 'declined'
  return invoke<ApprovalAnswer>('resolve_browser_identity_fill', { approvalId, identityId })
}

export async function getPendingBrowserIdentityFill(): Promise<BrowserIdentityFillRequest | null> {
  if (previewMode) return null
  return invoke<BrowserIdentityFillRequest | null>('get_pending_browser_identity_fill')
}

export async function resolveBrowserCardFill(approvalId: string, cardId: string | null): Promise<ApprovalAnswer> {
  if (previewMode) return cardId ? 'sent' : 'declined'
  return invoke<ApprovalAnswer>('resolve_browser_card_fill', { approvalId, cardId })
}

export async function getPendingBrowserCardFill(): Promise<BrowserCardFillRequest | null> {
  if (previewMode) return null
  return invoke<BrowserCardFillRequest | null>('get_pending_browser_card_fill')
}

export async function resolveBrowserTotpFill(approvalId: string, loginId: string | null): Promise<ApprovalAnswer> {
  if (previewMode) return loginId ? 'sent' : 'declined'
  return invoke<ApprovalAnswer>('resolve_browser_totp_fill', { approvalId, loginId })
}

export async function getPendingBrowserTotpFill(): Promise<BrowserTotpFillRequest | null> {
  if (previewMode) return null
  return invoke<BrowserTotpFillRequest | null>('get_pending_browser_totp_fill')
}

export async function resolveBrowserSave(
  approvalId: string,
  approved: boolean,
  selectedId?: string
): Promise<BrowserSaveAnswer> {
  if (previewMode) return { answer: 'declined' }
  return invoke<BrowserSaveAnswer>('resolve_browser_save', { approvalId, approved, selectedId })
}

export async function neverSaveBrowserSite(approvalId: string): Promise<string[]> {
  if (previewMode) return [...previewNeverSaveSites]
  return invoke<string[]>('never_save_browser_site', { approvalId })
}

export async function listNeverSaveSites(): Promise<string[]> {
  if (previewMode) return [...previewNeverSaveSites]
  return invoke<string[]>('list_never_save_sites')
}

export async function removeNeverSaveSite(origin: string): Promise<string[]> {
  if (previewMode) {
    previewNeverSaveSites = previewNeverSaveSites.filter((site) => site !== origin)
    return [...previewNeverSaveSites]
  }
  return invoke<string[]>('remove_never_save_site', { origin })
}

let previewEmailAliases: EmailAliasStatus = { nameSite: false }

function previewAliasDomain(input: string | undefined): string | undefined {
  const domain = (input ?? '').trim().replace(/\.+$/, '').toLowerCase()
  if (!domain) return undefined
  const labels = domain.split('.')
  const valid = domain.length <= 253
    && labels.length >= 2
    && labels.every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label))
    && /[a-z]/.test(labels[labels.length - 1])
  if (!valid) throw new Error('Enter the domain your aliases use, such as anonaddy.me.')
  return domain
}

export async function getEmailAliasSettings(): Promise<EmailAliasStatus> {
  if (previewMode) return { ...previewEmailAliases }
  return invoke<EmailAliasStatus>('get_email_alias_settings')
}

export async function saveEmailAliasSettings(settings: EmailAliasSettingsInput): Promise<EmailAliasStatus> {
  if (previewMode) {
    if (!settings.token?.trim() && previewEmailAliases.service !== settings.service) throw new Error('Paste the API token from your alias service.')
    previewEmailAliases = { service: settings.service, domain: settings.service === 'addy' ? previewAliasDomain(settings.domain) : undefined, nameSite: settings.nameSite }
    return { ...previewEmailAliases }
  }
  return invoke<EmailAliasStatus>('save_email_alias_settings', { settings })
}

export async function removeEmailAliasSettings(): Promise<EmailAliasStatus> {
  if (previewMode) {
    previewEmailAliases = { nameSite: false }
    return { ...previewEmailAliases }
  }
  return invoke<EmailAliasStatus>('remove_email_alias_settings')
}

export async function createEmailAlias(site?: string): Promise<string> {
  if (previewMode) {
    if (!previewEmailAliases.service) throw new Error('Turn on email aliases in Settings first.')
    return previewEmailAliases.service === 'addy' ? `quiet.harbor.42@${previewEmailAliases.domain ?? 'anonaddy.me'}` : 'quiet_harbor42@simplelogin.com'
  }
  return invoke<string>('create_email_alias', { site })
}

function previewQuery(name: string): string | null {
  return typeof window === 'undefined' ? null : new URLSearchParams(window.location.search).get(name)
}

const PREVIEW_CHANGE_APPROVAL_ID = 'preview-change-approval'
const PREVIEW_CREATE_APPROVAL_ID = 'preview-create-approval'

export function previewBrowserChangeRequest(): BrowserChangeRequest | null {
  if (!previewMode || previewQuery('previewApproval') !== 'change') return null
  return {
    approvalId: PREVIEW_CHANGE_APPROVAL_ID,
    origin: 'https://accounts.example.com',
    hostname: 'accounts.example.com',
    candidates: [
      { id: 'gmail', title: 'Gmail', username: 'hello@example.test', email: '', savedOrigin: 'https://accounts.example.com', matchKind: 'exact' },
      { id: 'github', title: 'GitHub', username: 'sesame-preview', email: '', savedOrigin: 'https://accounts.example.com', matchKind: 'exact' },
    ],
    unconfirmed: previewQuery('previewWaiting') === '1' ? ['gmail'] : [],
    expiresInSeconds: 600,
    expiresAtUnixMs: Date.now() + 600_000,
  }
}

export function previewBrowserCreateRequest(): BrowserCreateRequest | null {
  if (!previewMode || previewQuery('previewApproval') !== 'create') return null
  return {
    approvalId: PREVIEW_CREATE_APPROVAL_ID,
    origin: 'https://signup.example.com',
    hostname: 'signup.example.com',
    suggestions: ['alex@example.test', 'alex.work@example.test'],
    expiresInSeconds: 600,
    expiresAtUnixMs: Date.now() + 600_000,
  }
}

export function previewBrowserUnlockHostname(): string | null {
  if (!previewMode) return null
  const host = previewQuery('previewBrowserUnlock')
  return host && host.trim().length > 0 ? host.trim() : null
}

function previewPendingChanges(): PendingChangeView[] {
  const wanted = (previewQuery('previewPending') ?? '').split(',').filter(Boolean)
  const now = Math.floor(Date.now() / 1_000)
  const views: Record<string, PendingChangeView> = {
    change: { id: 'preview-change', itemId: 'gmail', kind: 'change', host: 'accounts.example.com', title: 'Gmail', username: 'hello@example.test', createdAt: now - 180, fill: 'filled', accepted: false, canGoBack: true, superseded: false, daysLeft: 30, urgent: false },
    superseded: { id: 'preview-superseded', itemId: 'gmail', kind: 'change', host: 'accounts.example.com', title: 'Gmail', username: 'hello@example.test', createdAt: now - 3_600, fill: 'filled', accepted: false, canGoBack: false, superseded: true, daysLeft: 30, urgent: false },
    new: { id: 'preview-new', itemId: 'notion', kind: 'new', host: 'signup.example.com', title: 'signup.example.com', username: 'alice@example.com', createdAt: now - 600, fill: 'filled', accepted: true, canGoBack: false, superseded: false, urgent: false },
    notFilled: { id: 'preview-not-filled', itemId: 'github', kind: 'change', host: 'github.com', title: 'GitHub', username: 'sesame-preview', createdAt: now - 60, fill: 'notFilled', accepted: false, canGoBack: true, superseded: false, daysLeft: 30, urgent: false },
    urgent: { id: 'preview-urgent', itemId: 'gmail', kind: 'change', host: 'accounts.example.com', title: 'Gmail', username: 'hello@example.test', createdAt: now - 24 * 86_400, fill: 'filled', accepted: false, canGoBack: true, superseded: false, daysLeft: 6, urgent: true },
  }
  return wanted.flatMap((key) => (views[key] ? [views[key]] : []))
}

let previewPendingList: PendingChangeView[] | null = null

function previewPending(): PendingChangeList {
  previewPendingList ??= previewPendingChanges()
  return { changes: previewPendingList, snapshot: previewSnapshot }
}

function previewResolve(id: string): PendingChangeList {
  previewPendingList = previewPending().changes.filter((change) => change.id !== id)
  return previewPending()
}

async function onBrowserChangeRequest(handler: (payload: BrowserChangeRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserChangeRequest>('browser-change-request', ({ payload }) => handler(payload))
}

async function onBrowserCreateRequest(handler: (payload: BrowserCreateRequest) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserCreateRequest>('browser-create-request', ({ payload }) => handler(payload))
}

async function onBrowserApprovalCancelled(event: string, handler: (payload: BrowserApprovalCancelled) => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<BrowserApprovalCancelled>(event, ({ payload }) => handler(payload))
}

export async function subscribeBrowserChange(handlers: {
  request: (payload: BrowserChangeRequest) => void
  cancelled: (payload: BrowserApprovalCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserChangeRequest(handlers.request),
    onBrowserApprovalCancelled('browser-change-cancelled', handlers.cancelled),
  ])
  return () => { stopRequests(); stopCancellations() }
}

export async function subscribeBrowserCreate(handlers: {
  request: (payload: BrowserCreateRequest) => void
  cancelled: (payload: BrowserApprovalCancelled) => void
}): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  const [stopRequests, stopCancellations] = await Promise.all([
    onBrowserCreateRequest(handlers.request),
    onBrowserApprovalCancelled('browser-create-cancelled', handlers.cancelled),
  ])
  return () => { stopRequests(); stopCancellations() }
}

export async function getPendingBrowserChange(): Promise<BrowserChangeRequest | null> {
  if (previewMode) return null
  return invoke<BrowserChangeRequest | null>('get_pending_browser_change')
}

export async function getPendingBrowserUnlock(): Promise<string | null> {
  if (previewMode) return previewBrowserUnlockHostname()
  return invoke<string | null>('get_pending_browser_unlock')
}

export async function subscribeBrowserUnlock(
  handler: (hostname: string | null) => void,
): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<{ hostname?: string | null }>('browser-unlock-request', ({ payload }) => {
    handler(typeof payload?.hostname === 'string' && payload.hostname.length > 0 ? payload.hostname : null)
  })
}

export async function getPendingBrowserCreate(): Promise<BrowserCreateRequest | null> {
  if (previewMode) return null
  return invoke<BrowserCreateRequest | null>('get_pending_browser_create')
}

export async function resolveBrowserChange(approvalId: string, loginId: string | null): Promise<ApprovalAnswer> {
  if (previewMode) return loginId ? 'sent' : 'declined'
  return invoke<ApprovalAnswer>('resolve_browser_change', { approvalId, loginId })
}

export async function resolveBrowserCreate(approvalId: string, approved: boolean, username?: string): Promise<ApprovalAnswer> {
  if (previewMode) return approved ? 'sent' : 'declined'
  return invoke<ApprovalAnswer>('resolve_browser_create', {
    approvalId,
    approved,
    username: approved && username && username.trim().length > 0 ? username.trim() : null,
  })
}

export async function listPendingChanges(): Promise<PendingChangeList> {
  if (previewMode) return previewPending()
  return invoke<PendingChangeList>('list_pending_changes')
}

export async function keepPendingChange(id: string): Promise<PendingChangeList> {
  if (previewMode) return previewResolve(id)
  return invoke<PendingChangeList>('keep_pending_change', { id })
}

export async function goBackPendingChange(id: string): Promise<PendingChangeList> {
  if (previewMode) return previewResolve(id)
  return invoke<PendingChangeList>('go_back_pending_change', { id })
}

export async function discardPendingLogin(id: string): Promise<PendingChangeList> {
  if (previewMode) return previewResolve(id)
  return invoke<PendingChangeList>('discard_pending_login', { id })
}

export async function onPendingChangesChanged(handler: () => void): Promise<UnlistenFn> {
  if (previewMode) return () => {}
  return listen<null>('pending-changes-changed', () => handler())
}

export async function getPendingBrowserSave(): Promise<BrowserSaveRequest | null> {
  if (previewMode) return null
  return invoke<BrowserSaveRequest | null>('get_pending_browser_save')
}

export async function copyToClipboard(value: string): Promise<void> {
  if (previewMode) {
    await navigator.clipboard.writeText(value)
    const copyEpoch = ++clipboardEpoch
    window.setTimeout(() => {
      void clearPreviewClipboardIfUnchanged(value, copyEpoch)
    }, clipboardClearMs)
    return
  }
  // The copy runs in Rust so the value crosses once and carries the secret hint
  // that keeps clipboard managers from filing it in their history.
  await invoke<number>('copy_secret', { value, clearAfterMs: clipboardClearMs })
}

export async function openWebsite(url: string, purpose: 'savedLogin' | 'support' = 'savedLogin'): Promise<void> {
  if (previewMode) {
    window.open(url, '_blank', 'noopener,noreferrer')
  } else {
    await invoke('open_external_url', { url, purpose })
  }
}

export async function controlWindow(action: 'minimize' | 'toggle-maximize' | 'close'): Promise<void> {
  if (previewMode) return
  const appWindow = getCurrentWindow()
  if (action === 'minimize') await appWindow.minimize()
  if (action === 'toggle-maximize') await appWindow.toggleMaximize()
  if (action === 'close') await appWindow.close()
}

async function clearPreviewClipboardIfUnchanged(value: string, copyEpoch: number) {
  if (copyEpoch !== clipboardEpoch) return
  try {
    const current = await navigator.clipboard.readText()
    if (current === value) await navigator.clipboard.writeText('')
  } catch {
    // Clipboard access can be denied by the operating system. Never retry or log its contents.
  }
}

function previewUrl(value: string) {
  const trimmed = value.trim()
  if (!trimmed) return ''
  return /^https?:\/\//.test(trimmed) ? trimmed : `https://${trimmed}`
}

function previewSite(value: string) {
  return previewUrl(value).replace(/^https?:\/\//, '').replace(/^www\./, '').split('/')[0] || 'No website saved'
}

function previewInitials(value: string) {
  return value.split(/\s+/).filter(Boolean).map((word) => word[0]).join('').slice(0, 2).toUpperCase() || '?'
}

export interface RollbackNotice {
  recordedRevision: number
  foundRevision: number
}

export async function getRollbackNotice(): Promise<RollbackNotice | null> {
  if (previewMode) return null
  return invoke<RollbackNotice | null>('get_rollback_notice')
}

export async function acceptRollback(): Promise<void> {
  if (previewMode) return
  await invoke('accept_rollback')
}
