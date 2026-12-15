<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import { derived } from 'svelte/store'
  import { autoLockOptions, clipboardClearOptions } from './lib/preferences'
  import { isSortMode } from './lib/vault-collections'
  import { vaultItems } from './lib/vault-items'
  import { createAppStores, provideAppStores } from './lib/stores/app-stores'
  import { exportRecoveryKit, getPendingBrowserUnlock, onIdleWarning, onIdleWarningCleared, onQuickAccessOpenItem, previewBrowserUnlockHostname, previewMode, recordDiagnostic, subscribeBrowserUnlock } from './lib/vault'
  import { clearEmailAliases, refreshEmailAliases } from './lib/email-aliases'
  import { clearReleaseRecord, onReleaseRecordChanged, setReleaseRecordRetention } from './lib/release-record-api'
  import { startActivityReports } from './lib/activity'
  import { loadPlatformCapabilities, platformCapabilities } from './lib/platform'
  import { nextWebEngineNotice, WEB_ENGINE_NOTICE_TITLE, webEngineMessage, type WebEngineNoticeStage } from './lib/web-engine-notice'
  import { appVersion } from './lib/app-meta'
  import { summarizeUpdates } from './lib/update-freshness-text'
  import { settingsAttention } from './lib/settings-attention'
  import type { ImportSource, NavigationGroup, ReleaseRecordStatus, View } from './lib/types'
  import { storeSortMode } from './lib/preferences'
  import { createFeedbackController } from './lib/controllers/feedback-controller'
  import { createLoginController } from './lib/controllers/login-controller'
  import { createImportController } from './lib/controllers/import-controller'
  import { createBrowserFillController } from './lib/controllers/browser-fill-controller'
  import { createTerminalApprovalController } from './lib/controllers/terminal-approval-controller'
  import { createIdentityFillController } from './lib/controllers/identity-fill-controller'
  import { createCardFillController } from './lib/controllers/card-fill-controller'
  import { createTotpFillController } from './lib/controllers/totp-fill-controller'
  import { createBrowserSaveController } from './lib/controllers/browser-save-controller'
  import { createBrowserChangeController, createBrowserCreateController } from './lib/controllers/browser-change-controller'
  import { createPendingChangesController } from './lib/controllers/pending-changes-controller'
  import { createSettingsController } from './lib/controllers/settings-controller'
  import { recoveryRequestPending } from './lib/recovery-replacement'
  import { createBackupController } from './lib/controllers/backup-controller'
  import { createCleanupController } from './lib/controllers/cleanup-controller'
  import { createUnlockController } from './lib/controllers/unlock-controller'
  import { createRollbackController } from './lib/controllers/rollback-controller'
  import RollbackNoticeModal from './lib/ui/RollbackNoticeModal.svelte'
  import { createIdentityController } from './lib/controllers/identity-controller'
  import { createSecureNoteController } from './lib/controllers/secure-note-controller'
  import { createCardController } from './lib/controllers/card-controller'
  import { createWifiNetworkController } from './lib/controllers/wifi-network-controller'
  import { createSshKeyController } from './lib/controllers/ssh-key-controller'
  import { createSoftwareLicenseController } from './lib/controllers/software-license-controller'
  import { createDocumentController } from './lib/controllers/document-controller'
  import { createCustomRecordController } from './lib/controllers/custom-record-controller'
  import { createItemController } from './lib/controllers/item-controller'
  import { createPresenceController } from './lib/controllers/presence-controller'
  import { createTrashController } from './lib/controllers/trash-controller'
  import { createHistoryController } from './lib/controllers/history-controller'
  import { createModalController } from './lib/controllers/modal-controller'
  import { createApprovalGate, type ApprovalKind } from './lib/controllers/approval-gate'
  import { createOnboardingController } from './lib/controllers/onboarding-controller'
  import AppChrome from './lib/ui/AppChrome.svelte'
  import ModalHost from './lib/ui/ModalHost.svelte'
  import PasswordPresenceModal from './lib/ui/PasswordPresenceModal.svelte'
  import WorkspaceShell from './lib/ui/WorkspaceShell.svelte'
  import ReleaseRecordView from './lib/ui/ReleaseRecordView.svelte'
  import { activityItemFilter } from './lib/release-record'
  import Toast from './lib/ui/Toast.svelte'
  import UnlockScreen from './lib/ui/UnlockScreen.svelte'
  import WelcomeScreen from './lib/ui/WelcomeScreen.svelte'
  import RecoveryKitScreen from './lib/ui/RecoveryKitScreen.svelte'
  import ImportModal from './lib/ui/ImportModal.svelte'
  import LoginEditor from './lib/ui/LoginEditor.svelte'
  import IdentityEditor from './lib/ui/IdentityEditor.svelte'
  import RestoreModal from './lib/ui/RestoreModal.svelte'
  import BackupDrillModal from './lib/ui/BackupDrillModal.svelte'
  import DataControlsModal from './lib/ui/DataControlsModal.svelte'
  import DeleteVaultModal from './lib/ui/DeleteVaultModal.svelte'
  import ConfirmDeleteModal from './lib/ui/ConfirmDeleteModal.svelte'
  import SecureNoteEditor from './lib/ui/SecureNoteEditor.svelte'
  import CardEditor from './lib/ui/CardEditor.svelte'
  import ConfirmDeleteRecordModal from './lib/ui/ConfirmDeleteRecordModal.svelte'
  import WifiNetworkEditor from './lib/ui/WifiNetworkEditor.svelte'
  import SshKeyEditor from './lib/ui/SshKeyEditor.svelte'
  import SoftwareLicenseEditor from './lib/ui/SoftwareLicenseEditor.svelte'
  import DocumentEditor from './lib/ui/DocumentEditor.svelte'
  import CustomRecordEditor from './lib/ui/CustomRecordEditor.svelte'
  import ConfirmMergeModal from './lib/ui/ConfirmMergeModal.svelte'
  import VaultView from './lib/ui/VaultView.svelte'
  import CheckupView from './lib/ui/CheckupView.svelte'
  import ToolsView from './lib/ui/ToolsView.svelte'
  import AuthenticatorView from './lib/ui/AuthenticatorView.svelte'
  import BackupsView from './lib/ui/BackupsView.svelte'
  import TrashView from './lib/ui/TrashView.svelte'
  import ConfirmPurgeTrashModal from './lib/ui/ConfirmPurgeTrashModal.svelte'
  import HistoryView from './lib/ui/HistoryView.svelte'
  import SettingsView from './lib/ui/SettingsView.svelte'
  import BetaOnboarding from './lib/ui/BetaOnboarding.svelte'
  import SyncNotice from './lib/ui/SyncNotice.svelte'
  import { syncController } from './lib/sync'
  import { describeSyncForChrome } from './lib/controllers/sync-controller'
  import ApprovalHost from './lib/ui/ApprovalHost.svelte'
  import PinSetupModal from './lib/ui/PinSetupModal.svelte'
  import RemovePinModal from './lib/ui/RemovePinModal.svelte'
  import ChangeMasterPasswordModal from './lib/ui/ChangeMasterPasswordModal.svelte'
  import EntryContextMenu from './lib/ui/EntryContextMenu.svelte'
  import FolderManagerModal from './lib/ui/FolderManagerModal.svelte'
  import FolderNameModal from './lib/ui/FolderNameModal.svelte'

  const appStores = provideAppStores(createAppStores())
  // eslint-disable-next-line @typescript-eslint/no-unused-vars -- the import flow reads the store through the controller.
  const { browserFill, browserIdentityFill, browserCardFill, browserTotpFill, browserSave, browserChange, browserCreate, terminalApproval, pendingChanges, generator, imports, passphrase, recentGenerations, selection, settings, totp, vault } = appStores
  vault.patch({ status: { exists: false, unlocked: false, preview: previewMode, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false, revision: 0 } })

  const feedbackController = createFeedbackController()
  const feedbackState = feedbackController.state
  let refreshDiagnostics = async () => {}
  let requestDelete = (_entry: Parameters<ReturnType<typeof createCleanupController>['requestDelete']>[0]) => {}
  let requestBulkDelete = (_entries: Parameters<ReturnType<typeof createCleanupController>['requestBulkDelete']>[0]) => {}
  let deleteConfirmed = async (_entry: Parameters<ReturnType<typeof createCleanupController>['deleteConfirmed']>[0]) => {}
  let onVaultDeleted = (_message: string) => {}
  let onRestored = (_message: string) => {}
  let onNativeVaultLocked = () => {}
  let onPinSetupFinished = () => {}

  let webEngineNoticeStage: WebEngineNoticeStage = 'waiting'
  $: {
    const next = nextWebEngineNotice(webEngineNoticeStage, { unlocked: $vault.status.unlocked, noticeTitle: $feedbackState.notice?.title ?? null, engine: $platformCapabilities.webEngine })
    webEngineNoticeStage = next.stage
    if (next.show && $platformCapabilities.webEngine) feedbackController.showRefusal(WEB_ENGINE_NOTICE_TITLE, webEngineMessage($platformCapabilities.webEngine))
  }
  const presenceController = createPresenceController()
  syncController.attachPresence(presenceController)
  const presenceState = presenceController.state
  let approvalHeld = (_kind: ApprovalKind) => true

  const modalController = createModalController({
    stores: appStores,
    feedback: feedbackController,
  })
  const modalState = modalController.state

  const loginController = createLoginController({
    presence: presenceController,
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    refreshDiagnostics: () => refreshDiagnostics(),
    requestDelete: (entry) => requestDelete(entry),
    requestBulkDelete: (entries) => requestBulkDelete(entries),
    deleteConfirmed: (entry) => deleteConfirmed(entry),
  })
  const loginState = loginController.state
  const folderOptions = loginController.folderOptions
  const contextEntry = loginController.contextEntry
  $: contextItem = $loginState.entryMenu
    ? vaultItems($vault.snapshot).find((item) => item.id === $loginState.entryMenu?.id) ?? null
    : null

  function openContextMenu(position: { x: number; y: number }, id: string) {
    const item = vaultItems($vault.snapshot).find((candidate) => candidate.id === id)
    if (item && item.kind !== 'login') void itemController.select(item.id, item.kind)
    loginController.openEntryMenu(position, id)
  }

  const settingsController = createSettingsController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
    onPinSetupFinished: () => onPinSetupFinished(),
  })
  const settingsState = settingsController.state
  refreshDiagnostics = settingsController.refreshDiagnosticStatus

  const onboardingController = createOnboardingController({
    stores: appStores,
    onOpenPinSetup: () => settingsController.openPinSetup(),
    onRecoveryVerified: () => settingsController.markRecoveryVerified(),
  })
  const onboardingState = onboardingController.state
  let setupWelcomeSeen = false
  let authenticatorReloadToken = 0
  onPinSetupFinished = () => {
    if (onboardingState.value().step === 'pin-choice') onboardingController.advance()
  }

  const importController = createImportController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
    refreshDiagnostics: settingsController.refreshDiagnosticStatus,
    selectEntry: loginController.selectEntry,
  })

  const cleanupController = createCleanupController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
    selectEntry: loginController.selectEntry,
    editEntry: async (entry) => {
      await loginController.selectEntry(entry.id)
      loginController.openEditor()
    },
    clearLoginSelection: loginController.clearSelection,
    refreshDiagnostics: settingsController.refreshDiagnosticStatus,
    onVaultDeleted: (message) => onVaultDeleted(message),
  })
  const cleanupState = cleanupController.state
  requestDelete = cleanupController.requestDelete
  requestBulkDelete = cleanupController.requestBulkDelete
  deleteConfirmed = cleanupController.deleteConfirmed

  const browserFillController = createBrowserFillController({
    stores: appStores,
    feedback: feedbackController,
    onVaultLocked: () => onNativeVaultLocked(),
    modal: modalController,
    held: () => approvalHeld('browserFill'),
  })

  const identityFillController = createIdentityFillController({
    stores: appStores,
    feedback: feedbackController,
    onVaultLocked: () => onNativeVaultLocked(),
    modal: modalController,
    held: () => approvalHeld('browserIdentityFill'),
  })

  const cardFillController = createCardFillController({
    stores: appStores,
    feedback: feedbackController,
    onVaultLocked: () => onNativeVaultLocked(),
    modal: modalController,
    held: () => approvalHeld('browserCardFill'),
  })

  const totpFillController = createTotpFillController({
    stores: appStores,
    feedback: feedbackController,
    onVaultLocked: () => onNativeVaultLocked(),
    modal: modalController,
    held: () => approvalHeld('browserTotpFill'),
  })

  const browserSaveController = createBrowserSaveController({
    stores: appStores,
    feedback: feedbackController,
    onVaultLocked: () => onNativeVaultLocked(),
    modal: modalController,
    held: () => approvalHeld('browserSave'),
  })

  const browserChangeController = createBrowserChangeController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    held: () => approvalHeld('browserChange'),
  })

  const browserCreateController = createBrowserCreateController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    held: () => approvalHeld('browserCreate'),
  })

  function syncNoticeShows(onboarding: { step: string }, preferences: { betaOnboardingDismissed: boolean; preferenceLoaded: boolean; syncNoticeSeen: boolean }): boolean {
    return onboarding.step === 'none' && preferences.betaOnboardingDismissed && preferences.preferenceLoaded && !preferences.syncNoticeSeen
  }

  function firstRunOpen(onboarding: { step: string }, preferences: { betaOnboardingDismissed: boolean; preferenceLoaded: boolean; syncNoticeSeen: boolean }): boolean {
    return onboarding.step !== 'none' || syncNoticeShows(onboarding, preferences)
  }

  const terminalApprovalController = createTerminalApprovalController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presenceOpen: () => presenceState.value().open,
    overlayOpen: () => approvalHeld('terminalApproval'),
  })

  const pendingChangesController = createPendingChangesController({
    stores: appStores,
    feedback: feedbackController,
    editLogin: (id) => void loginController.editContext(id),
    copyPassword: (id) => loginController.copyContextField(id, 'password'),
    openHistory: (id) => {
      historyOpenItemId = id
      selection.patch({ activeView: 'history' })
    },
  })

  const backupController = createBackupController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    onRestored: (message) => onRestored(message),
  })
  const backupState = backupController.state

  const identityController = createIdentityController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const identityState = identityController.state

  const secureNoteController = createSecureNoteController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const secureNoteState = secureNoteController.state

  const cardController = createCardController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const cardState = cardController.state

  const wifiNetworkController = createWifiNetworkController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const wifiNetworkState = wifiNetworkController.state

  const sshKeyController = createSshKeyController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const sshKeyState = sshKeyController.state

  const softwareLicenseController = createSoftwareLicenseController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const softwareLicenseState = softwareLicenseController.state

  const documentController = createDocumentController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const documentState = documentController.state
  const documentAttachmentState = documentController.attachmentState

  const customRecordController = createCustomRecordController({
    stores: appStores,
    feedback: feedbackController,
    modal: modalController,
    presence: presenceController,
  })
  const customRecordState = customRecordController.state

  const trashController = createTrashController({
    stores: appStores,
    feedback: feedbackController,
    modals: modalController,
    presence: presenceController,
  })

  const historyController = createHistoryController({
    stores: appStores,
    feedback: feedbackController,
  })
  const trashState = trashController.state
  const historyState = historyController.state

  const itemController = createItemController({
    stores: appStores,
    feedback: feedbackController,
    login: loginController,
    presence: presenceController,
    editors: {
      identity: identityController,
      secure_note: secureNoteController,
      card: cardController,
      wifi_network: wifiNetworkController,
      ssh_key: sshKeyController,
      software_license: softwareLicenseController,
      document: documentController,
      custom_record: customRecordController,
    },
  })
  const itemState = itemController.state
  const visibleItems = itemController.visibleItems
  const allItems = itemController.allItems
  const recentItems = itemController.recentItems
  let vaultView: VaultView | undefined
  let focusSearchToken = 0
  let historyOpenItemId: string | null = null
  let focusResultsToken = 0
  $: if (!$vault.status.unlocked || $selection.activeView !== 'vault') focusSearchToken = 0

  // Universal search means every item, so it clears the filters first.
  function openUniversalSearch() {
    selection.patch({ activeView: 'vault', categoryFilter: null, collectionFilter: null, securityFilter: null })
    focusSearchToken += 1
  }

  function focusSearchResults() {
    focusResultsToken += 1
  }

  function copySelectedTotp() {
    const card = $vault.loginCard
    if (card?.totpCode) void loginController.copyTotp(card.id)
  }

  function openSelectedSite() {
    const url = $vault.loginCard?.url
    if (url) void loginController.openCurrentWebsite(url)
  }

  function historyItemTitle(_kind: string, itemId: string): string | null {
    return vaultItems($vault.snapshot).find((item) => item.id === itemId)?.title ?? null
  }

  async function clearActivity(done: () => void): Promise<void> {
    const since = presenceController.session()
    try {
      await clearReleaseRecord()
    } catch (error) {
      if (presenceController.required(error)) presenceController.ask('clear-activity', () => clearActivity(done), since)
      else feedbackController.setError(error)
      return
    }
    done()
    feedbackController.showNotice('Activity cleared', 'Sesame kept one entry that says the record was cleared.')
  }

  async function setActivityRetention(days: number, done: (status: ReleaseRecordStatus) => void): Promise<void> {
    const since = presenceController.session()
    try {
      done(await setReleaseRecordRetention(days))
    } catch (error) {
      if (!presenceController.required(error)) throw error
      presenceController.ask('shorten-activity', () => setActivityRetention(days, done).catch((retryError: unknown) => feedbackController.setError(retryError)), since)
    }
  }

  function showItemActivity(itemId: string, itemKind: string) {
    activityItemFilter.set({ itemId, itemKind })
    selection.patch({ activeView: 'activity' })
  }

  function openActivityItem(itemId: string) {
    const item = vaultItems($vault.snapshot).find((candidate) => candidate.id === itemId)
    if (!item) return
    selection.patch({ activeView: 'vault' })
    void itemController.select(item.id, item.kind)
  }

  function clearSessionState() {
    clearEmailAliases()
    loginController.clearSecrets()
    importController.clearSecrets()
    cleanupController.clearSecrets()
    backupController.clearSecrets()
    settingsController.clearSecrets()
    browserFillController.clearSecrets()
    identityFillController.clearSecrets()
    cardFillController.clearSecrets()
    totpFillController.clearSecrets()
    browserSaveController.clearSecrets()
    browserChangeController.clearSecrets()
    browserCreateController.clearSecrets()
    terminalApprovalController.clearSecrets()
    pendingChangesController.clearSecrets()
    identityController.clearSecrets()
    secureNoteController.clearSecrets()
    cardController.clearSecrets()
    wifiNetworkController.clearSecrets()
    sshKeyController.clearSecrets()
    softwareLicenseController.clearSecrets()
    documentController.clearSecrets()
    customRecordController.clearSecrets()
    trashController.clearSecrets()
    historyController.clearSecrets()
    itemController.clearSecrets()
    presenceController.clearSecrets()
    generator.clear()
    passphrase.clear()
    recentGenerations.clear()
  }

  async function refreshActiveView() {
    await refreshEmailAliases()
    if (selection.value().activeView === 'security') {
      if (cleanupState.value().duplicateReviewOpen) await cleanupController.loadDuplicateGroups()
      await cleanupController.refreshBreachScan()
    }
    if (selection.value().activeView === 'settings') {
      await Promise.all([
        settingsController.refreshDiagnosticStatus(),
        settingsController.refreshServiceConnection(),
        settingsController.refreshBrowserIntegration(),
        settingsController.refreshWebsiteIconCache(),
        settingsController.refreshRequirePasswordForSecrets(),
      ])
    }
    if (selection.value().activeView === 'authenticator') {
      authenticatorReloadToken += 1
    }
    if (selection.value().activeView === 'backups') {
      await backupController.refreshHealth()
    }
  }

  const unlockController = createUnlockController({
    stores: appStores,
    feedback: feedbackController,
    selectItem: itemController.select,
    clearSelection: itemController.clearSelection,
    clearSessionState,
    rejectBrowserFill: async () => {
      if (browserFill.value().request) await browserFillController.resolve(null)
      if (browserIdentityFill.value().request) await identityFillController.resolve(null)
      if (browserCardFill.value().request) await cardFillController.resolve(null)
      if (browserTotpFill.value().request) await totpFillController.resolve(null)
      if (browserSave.value().request) await browserSaveController.resolve(false)
      if (browserChange.value().request) await browserChangeController.resolve(null)
      if (browserCreate.value().request) await browserCreateController.resolve(false)
    },
    refreshActiveView,
    openPinSetup: settingsController.openPinSetup,
    onboarding: onboardingController,
    modal: modalController,
  })
  let browserWaiting: string | null = previewBrowserUnlockHostname()
  const unlockState = unlockController.state
  const rollbackController = createRollbackController()
  const rollbackState = rollbackController.state
  const answering = derived(
    [modalState, presenceState, onboardingState, settingsState, rollbackState, loginState, feedbackState],
    ([modal, presence, onboarding, preferences, rollback, login, feedback]) => modal.active !== null
      || presence.open
      || firstRunOpen(onboarding, preferences)
      || rollback.notice !== null
      || login.entryMenu !== null
      || Boolean(feedback.notice?.action),
  )
  const approvalGate = createApprovalGate(appStores, answering)
  approvalHeld = approvalGate.held
  $: vaultUnlocked = $vault.snapshot !== null
  $: if (vaultUnlocked) void rollbackController.refresh()
  $: if (!vaultUnlocked) rollbackController.clear()
  onVaultDeleted = (message) => {
    settingsController.resetOnboarding()
    unlockController.markVaultDeleted(message)
  }
  onRestored = unlockController.markRestored
  onNativeVaultLocked = () => unlockController.applyLockedUi('Vault locked.')

  let recoveryStatusLoadedForUnlock = false
  $: if ($vault.status.unlocked !== recoveryStatusLoadedForUnlock) {
    recoveryStatusLoadedForUnlock = $vault.status.unlocked
    if (recoveryStatusLoadedForUnlock) void settingsController.loadRecoveryReplacement()
  }

  $: if ($vault.status.unlocked && $settingsState.preferenceLoaded) {
    onboardingController.startIfNeeded($settingsState.betaOnboardingDismissed, $vault.status.onboardingRequired ?? false)
  }
  $: syncNoticeOpen = syncNoticeShows($onboardingState, $settingsState)

  const navigation: NavigationGroup[] = [
    { label: 'Workspace', items: [
      { id: 'vault', label: 'Vault', icon: 'vault' },
      { id: 'authenticator', label: 'Authenticator', icon: 'shield' },
      { id: 'security', label: 'Security', icon: 'shield-alert' },
    ] },
    { label: 'Manage', items: [
      { id: 'tools', label: 'Tools', icon: 'key' },
      { id: 'backups', label: 'Backups', icon: 'archive' },
      { id: 'activity', label: 'Activity', icon: 'eye' },
      { id: 'history', label: 'History', icon: 'refresh' },
      { id: 'trash', label: 'Trash', icon: 'trash' },
    ] },
    { label: '', items: [
      { id: 'settings', label: 'Settings', icon: 'settings' },
    ] },
  ]
  const importSources: Array<{ value: ImportSource; label: string }> = [
    { value: 'bitwarden-json', label: 'Bitwarden JSON (recommended)' },
    { value: 'bitwarden-csv', label: 'Bitwarden CSV' },
    { value: 'dashlane-csv', label: 'Dashlane CSV' },
    { value: 'lastpass-csv', label: 'LastPass CSV' },
    { value: 'onepassword-csv', label: '1Password CSV' },
    { value: 'keepass-csv', label: 'KeePass CSV' },
    { value: 'chrome-csv', label: 'Google Chrome CSV' },
    { value: 'edge-csv', label: 'Microsoft Edge CSV' },
    { value: 'brave-csv', label: 'Brave CSV' },
    { value: 'google-csv', label: 'Google Password Manager CSV' },
    { value: 'apple-csv', label: 'Apple Passwords CSV' },
    { value: 'firefox-csv', label: 'Firefox CSV' },
    { value: 'proton-pass-csv', label: 'Proton Pass CSV' },
    { value: 'keeper-csv', label: 'Keeper CSV' },
    { value: 'nordpass-csv', label: 'NordPass CSV' },
    { value: 'otpauth-txt', label: 'Authenticator app (otpauth links)' },
    { value: 'aegis-json', label: 'Aegis JSON' },
    { value: '2fas-json', label: '2FAS JSON' },
  ]

  $: syncChrome = $vault.status.unlocked ? describeSyncForChrome($syncController) : undefined
  let stopSyncBackground: (() => void) | undefined
  $: if ($vault.status.unlocked) {
    stopSyncBackground ??= syncController.startBackground()
  } else if (stopSyncBackground) {
    stopSyncBackground()
    stopSyncBackground = undefined
  }
  $: if ($vault.status.unlocked) {
    void $allItems
    syncController.vaultChanged()
  }
  const stopShowingSyncedChanges = syncController.onVaultApplied(() => void unlockController.reloadAfterSync())
  onDestroy(() => {
    stopSyncBackground?.()
    stopShowingSyncedChanges()
  })

  onMount(() => {
    let stopQuickAccessOpen = () => {}
    let stopReleaseRecord = () => {}
    let releaseRecordDisposed = false
    let unwrittenShown = 0
    void onReleaseRecordChanged((status) => {
      if (status.unwritten > unwrittenShown) {
        feedbackController.showNotice('Activity is incomplete', 'Sesame could not write to the activity record. It will keep trying, and the Activity view shows what is missing.', { label: 'Open Activity', run: () => selection.patch({ activeView: 'activity' }) })
      }
      unwrittenShown = status.unwritten
    })
      .then((stop) => { if (releaseRecordDisposed) stop(); else stopReleaseRecord = stop })
      .catch(() => void recordDiagnostic('renderer', 'release_record_listener_failed'))
    let quickAccessListenerDisposed = false
    void onQuickAccessOpenItem((id) => {
      if (quickAccessListenerDisposed) return
      const item = vaultItems(appStores.vault.value().snapshot).find((candidate) => candidate.id === id)
      if (!item) return
      selection.patch({ activeView: 'vault' })
      void itemController.select(item.id, item.kind)
    })
      .then((stop) => { if (quickAccessListenerDisposed) stop(); else stopQuickAccessOpen = stop })
      .catch(() => void recordDiagnostic('renderer', 'quick_access_listener_failed'))
    const stopSettings = settingsController.start()
    const stopCleanup = cleanupController.start()
    const stopBrowserFill = browserFillController.start()
    const stopIdentityFill = identityFillController.start()
    const stopCardFill = cardFillController.start()
    const stopTotpFill = totpFillController.start()
    const stopBrowserSave = browserSaveController.start()
    const stopBrowserChange = browserChangeController.start()
    const stopBrowserCreate = browserCreateController.start()
    const stopTerminalApproval = terminalApprovalController.start()
    const stopApprovalWake = approvalGate.whenClear(() => {
      for (const controller of [browserFillController, identityFillController, cardFillController, totpFillController, browserSaveController, browserChangeController, browserCreateController, terminalApprovalController]) void controller.syncPending()
    })
    const stopPendingChanges = pendingChangesController.start()
    const stopActivityReports = startActivityReports()
    void loadPlatformCapabilities().catch(() => void recordDiagnostic('renderer', 'platform_capabilities_failed'))
    void unlockController.loadStatus()
    const onRendererError = () => { void recordDiagnostic('renderer', 'unhandled_exception'); void settingsController.refreshDiagnosticStatus() }
    const onUnhandledRejection = () => { void recordDiagnostic('renderer', 'unhandled_rejection'); void settingsController.refreshDiagnosticStatus() }
    window.addEventListener('error', onRendererError)
    window.addEventListener('unhandledrejection', onUnhandledRejection)
    // Failing to subscribe costs the warning, never the lock: Rust decides.
    let stopBrowserUnlock = () => {}
    let browserUnlockDisposed = false
    let browserUnlockEventReceived = false
    void subscribeBrowserUnlock((hostname) => {
      if (browserUnlockDisposed) return
      browserUnlockEventReceived = true
      browserWaiting = hostname
    })
      .then((stop) => { if (browserUnlockDisposed) stop(); else stopBrowserUnlock = stop })
      .catch(() => {})
    void getPendingBrowserUnlock()
      .then((hostname) => {
        if (!browserUnlockDisposed && !browserUnlockEventReceived) browserWaiting = hostname
      })
      .catch(() => {})
    let stopIdleWarning = () => {}
    let stopIdleCleared = () => {}
    let idleListenersDisposed = false
    void onIdleWarning((secondsLeft) => { if (!idleListenersDisposed) unlockController.showIdleWarning(secondsLeft) })
      .then((stop) => { if (idleListenersDisposed) stop(); else stopIdleWarning = stop })
      .catch(() => void recordDiagnostic('renderer', 'idle_warning_listener_failed'))
    void onIdleWarningCleared(() => { if (!idleListenersDisposed) unlockController.clearIdleWarning() })
      .then((stop) => { if (idleListenersDisposed) stop(); else stopIdleCleared = stop })
      .catch(() => void recordDiagnostic('renderer', 'idle_warning_listener_failed'))
    return () => {
      stopSettings()
      stopCleanup()
      stopBrowserFill()
      stopIdentityFill()
      stopCardFill()
      stopTotpFill()
      stopBrowserSave()
      stopBrowserChange()
      stopBrowserCreate()
      stopTerminalApproval()
      stopApprovalWake()
      stopPendingChanges()
      browserUnlockDisposed = true
      stopBrowserUnlock()
      idleListenersDisposed = true
      quickAccessListenerDisposed = true
      stopQuickAccessOpen()
      releaseRecordDisposed = true
      stopReleaseRecord()
      stopIdleWarning()
      stopIdleCleared()
      stopActivityReports()
      window.removeEventListener('error', onRendererError)
      window.removeEventListener('unhandledrejection', onUnhandledRejection)
      clearSessionState()
      unlockController.clearSecrets()
      feedbackController.destroy()
      totp.stop()
    }
  })

  $: updateSummary = summarizeUpdates({
    status: $settingsState.updateStatus,
    enabled: $settingsState.updateChecksEnabled,
    selfUpdates: $platformCapabilities.desktopUpdates,
    installed: $appVersion,
  })

  $: settingsSectionsNeedingAttention = settingsAttention($settingsState.serviceConnection, $settingsState.serviceAccount, updateSummary)

  function openAboutSesame() {
    settingsController.state.patch({ settingsTab: 'about' })
    navigate('settings')
  }

  function navigate(view: View) {
    selection.patch({ activeView: view })
    cleanupController.setDuplicateReviewOpen(false)
    if (view === 'settings') {
      void Promise.all([
        settingsController.refreshServiceConnection(),
        settingsController.refreshBrowserIntegration(),
        settingsController.refreshWebsiteIconCache(),
        settingsController.refreshRequirePasswordForSecrets(),
      ])
    }
  }
</script>

<svelte:head>
  <title>Sesame</title>
  <meta name="description" content="Local-first password and recovery vault." />
</svelte:head>

<AppChrome syncStatusLabel={syncChrome?.label} syncTone={syncChrome?.tone ?? 'ok'} syncAction={syncChrome?.action ?? false} onOpenSync={() => { settingsController.openSyncSettings(); navigate('settings') }} keepInTray={$settings.keepInTray} idleWarningSeconds={$unlockState.idleWarningSeconds} onStayUnlocked={unlockController.clearIdleWarning} preview={$vault.status.preview} recoveryRequestPending={$vault.status.unlocked && recoveryRequestPending($settingsState.recoveryReplacement)} onReviewRecoveryRequest={() => { settingsController.openRecoveryKitSettings(); navigate('settings') }} />

{#if $unlockState.isWorking && !$vault.status.unlocked}
  <main class="loading-screen state-panel" aria-live="polite">
    <svg class="loading-mark" viewBox="0 0 64 84" fill="none" aria-hidden="true" focusable="false">
      <path d="M32 4a25 25 0 0 1 12 47l9 24q2 5-4 5H15q-6 0-4-5l9-24A25 25 0 0 1 32 4Z" fill="currentColor" />
      <path class="trace" d="M32 4a25 25 0 0 1 12 47l9 24q2 5-4 5H15q-6 0-4-5l9-24A25 25 0 0 1 32 4Z" pathLength="100" stroke="var(--gold)" stroke-width="3" stroke-linecap="round" stroke-dasharray="30 70" />
      <path fill="var(--vault-backdrop)" d="M28 80c18-14-23-20 1-30 20-8-12-10 5-19-9 10 23 10-1 22-18 9 23 12 5 27Z" />
      <circle cx="32" cy="23" r="6" fill="var(--gold)" />
    </svg>
    <p>Opening Sesame…</p>
  </main>
{:else if $vault.status.unlocked && ($onboardingState.step === 'recovery-display' || $onboardingState.step === 'recovery-verify')}
  {#key $onboardingState.step}
    <RecoveryKitScreen
      recoveryKit={$unlockState.recoveryKit}
      bind:recoveryConfirmed={$unlockState.recoveryConfirmed}
      verifyMode={$onboardingState.step === 'recovery-verify'}
      onContinue={$onboardingState.step === 'recovery-verify' ? unlockController.finishRecoveryKit : unlockController.continueRecoveryKitSetup}
      onViewKit={$onboardingState.step === 'recovery-verify' ? () => onboardingController.skipTo('recovery-display') : undefined}
      onSaveToFile={$onboardingState.step === 'recovery-verify' ? undefined : (kit) => exportRecoveryKit(kit)}
    />
  {/key}
{:else if !$vault.status.unlocked && !$vault.status.exists && !setupWelcomeSeen && !$unlockState.restoreMessage}
  <WelcomeScreen
    onStart={() => (setupWelcomeSeen = true)}
    onRestoreBackup={() => void backupController.beginRestore()}
    errorMessage={$feedbackState.errorMessage}
  />
{:else if !$vault.status.unlocked}
  <UnlockScreen
    status={$vault.status}
    updateLine={updateSummary.unlockLine}
    bind:recoveryUnlockOpen={$unlockState.recoveryUnlockOpen}
    bind:masterPassword={$unlockState.masterPassword}
    bind:unlockPin={$unlockState.unlockPin}
    bind:confirmPassword={$unlockState.confirmPassword}
    bind:errorMessage={$feedbackState.errorMessage}
    isWorking={$unlockState.isWorking}
    restoreMessage={$unlockState.restoreMessage}
    terminalWaiting={$terminalApproval.unlock}
    {browserWaiting}
    onUnlockWithPin={unlockController.unlockUsingPin}
    onUnlockWithHello={unlockController.unlockUsingHello}
    onSubmitMasterPassword={unlockController.submitMasterPassword}
  />
  <Toast notice={$feedbackState.notice} errorMessage="" onDismissNotice={feedbackController.dismissNotice} onDismissError={feedbackController.clearError} onHold={feedbackController.holdNotice} onResume={feedbackController.resumeNotice} />
{:else}
  <WorkspaceShell
    canUseItemShortcut={(target) => vaultView?.canUseItemShortcut(target) ?? false}
    {navigation}
    preview={$vault.status.preview}
    vaultLabel={syncChrome ? 'Synced vault' : 'Local vault'}
    duplicateReviewOpen={$cleanupState.duplicateReviewOpen}
    notice={$feedbackState.notice}
    errorMessage={$feedbackState.errorMessage}
    onNavigate={navigate}
    onLock={() => unlockController.lock()}
    updateFooter={updateSummary.footer}
    updateAttention={updateSummary.attention}
    onOpenAbout={openAboutSesame}
    attentionViews={settingsSectionsNeedingAttention.length ? ['settings'] : []}
    onDismissNotice={feedbackController.dismissNotice}
    onHoldNotice={feedbackController.holdNotice}
    onResumeNotice={feedbackController.resumeNotice}
    onDismissError={feedbackController.clearError}
    onNewLogin={() => loginController.openNew()}
    onCopyPassword={() => void loginController.copySelectedField('password')}
    onCopyUsername={() => void loginController.copySelectedField('username')}
    onEditSelected={() => void itemController.openEditor()}
    onCopySelectedItem={() => void itemController.copyPrimaryField()}
    onOpenSearch={openUniversalSearch}
    onFocusResults={focusSearchResults}
    onCopyTotp={copySelectedTotp}
    onOpenSelectedSite={openSelectedSite}
  >
    {#if $selection.activeView === 'vault'}
      <VaultView
        bind:this={vaultView}
        pendingChanges={$pendingChanges.changes}
        pendingWorking={$pendingChanges.working}
        onKeepPending={(change) => void pendingChangesController.keep(change)}
        onGoBackPending={(change) => void pendingChangesController.goBack(change)}
        onDiscardPending={(change) => void pendingChangesController.discard(change)}
        onCopyPending={(change) => void pendingChangesController.copy(change)}
        onEditPending={(change) => pendingChangesController.edit(change)}
        onOpenHistoryPending={(change) => pendingChangesController.openHistory(change)}
        allItems={$allItems}
        visibleItems={$visibleItems}
        searchStatus={$itemState.searchStatus}
        recentItems={$recentItems}
        itemDetail={$itemState.detail}
        itemLoading={$itemState.loading}
        addMenuOpen={$itemState.addMenuOpen}
        filterMenuOpen={$itemState.filterMenuOpen}
        {focusSearchToken}
        {focusResultsToken}
        bind:passwordVisible={$loginState.passwordVisible}
        revealedPassword={$loginState.revealedPassword}
        passwordPresenceRequired={$loginState.passwordPresenceRequired}
        bind:passwordPresenceSecret={$loginState.passwordPresenceSecret}
        passwordPresenceError={$loginState.passwordPresenceError}
        passwordPresenceIntent={$loginState.passwordPresenceIntent}
        onRevealPassword={() => loginController.togglePasswordReveal()}
        onCopyPassword={() => void loginController.copySelectedField('password')}
        onCopyBackupCodes={loginController.copyBackupCodes}
        loginFieldsRevealed={$loginState.revealedFields}
        onCopyLoginField={loginController.copyField}
        onRevealLoginField={(key) => void loginController.revealField(key)}
        onHideLoginField={loginController.hideField}
        onConfirmPasswordPresence={() => void loginController.confirmPasswordPresence()}
        onCancelPasswordPresence={loginController.cancelPasswordPresence}
        siteIconsEnabled={$settings.siteIconsEnabled}
        totpRemaining={$totp.remaining}
        totpProgress={$totp.progress}
        totpRefreshIssue={$totp.refreshIssue}
        multiSelect={$loginState.multiSelect}
        selectedIds={$loginState.selectedIds}
        bulkFolderId={$loginState.bulkFolderId}
        bulkTag={$loginState.bulkTag}
        onSelectItem={(id, kind) => void itemController.select(id, kind)}
        onAddItem={itemController.openNew}
        onToggleAddMenu={itemController.toggleAddMenu}
        onToggleFilterMenu={itemController.toggleFilterMenu}
        onOpenNewLogin={loginController.openNew}
        onImport={importController.open}
        onClearSearch={itemController.clearSearch}
        onSearch={(query) => void itemController.runSearch(query)}
        onSetSortMode={(mode) => { if (isSortMode(mode)) { selection.patch({ sortMode: mode }); storeSortMode(mode) } }}
        onClearSecurityFilter={cleanupController.clearSecurityFilter}
        onSetCategory={itemController.setCategory}
        onShowCollection={itemController.showCollection}
        onOrganizeFolders={loginController.openFolderManager}
        onOpenContextMenu={openContextMenu}
        onOpenLoginEditor={loginController.openEditor}
        onOpenItemEditor={() => void itemController.openEditor()}
        onDeleteItem={itemController.requestDelete}
        onMoveItem={(folderId) => $selection.activeItemId && void itemController.moveToFolder($selection.activeItemId, folderId)}
        onItemCopy={(value, label) => void itemController.copy(value, label)}
        itemRevealed={$itemState.revealed}
        onItemCopyField={(key, label) => void itemController.copyField(key, label)}
        onItemReveal={(key) => void itemController.revealField(key)}
        onSetNoteLock={(locked) => void itemController.setNoteLock(locked)}
        onShowItemActivity={showItemActivity}
        onItemHide={itemController.hideField}
        onOpenRecoveryNotApplicable={loginController.markRecoveryNotApplicable}
        recoveryActionWorking={$loginState.recoveryActionWorking}
        breachCheckOpen={$loginState.breachCheckOpen}
        breachCheckWorking={$loginState.breachCheckWorking}
        breachCheckResult={$loginState.breachCheckResult}
        breachCheckError={$loginState.breachCheckError}
        onToggleBreachCheck={loginController.toggleBreachCheck}
        onRunBreachCheck={() => void loginController.runBreachCheck()}
        autoTypeEntryId={$loginState.autoTypeEntryId}
        autoTypeCountdown={$loginState.autoTypeCountdown}
        onStartAutoType={loginController.startAutoType}
        onCancelAutoType={loginController.cancelAutoType}
        onCopy={loginController.copy}
        onCopyTotp={copySelectedTotp}
        onOpenWebsite={loginController.openCurrentWebsite}
        onGoSecurity={() => selection.patch({ activeView: 'security' })}
        onAddWebsite={loginController.openEditorWebsite}
        onOpenDuplicateReview={cleanupController.openDuplicateReview}
        onToggleFavourite={(id, favourite) => void itemController.toggleFavourite(id, favourite)}
        onStartMultiSelect={loginController.startMultiSelect}
        onToggleMultiSelect={loginController.toggleMultiSelect}
        onSelectVisible={loginController.selectVisible}
        onSetBulkFolderId={loginController.setBulkFolderId}
        onBulkMove={loginController.bulkMoveSelected}
        onBulkFavourite={() => void loginController.bulkFavouriteSelected()}
        onBulkDelete={loginController.bulkDeleteSelected}
        onSetBulkTag={loginController.setBulkTag}
        onBulkTag={() => void loginController.bulkTagSelected()}
        onCancelMultiSelect={loginController.clearMultiSelect}
      />
    {:else if $selection.activeView === 'security'}
      <CheckupView
        bind:duplicateReviewOpen={$cleanupState.duplicateReviewOpen}
        duplicateReviewLoading={$cleanupState.duplicateReviewLoading}
        duplicateGroups={$cleanupState.duplicateGroups}
        duplicateGroupId={$cleanupState.duplicateGroupId}
        duplicateSelectedIds={$cleanupState.duplicateSelectedIds}
        snapshot={$vault.snapshot}
        onSelectGroup={cleanupController.selectDuplicateGroup}
        onSelectEntry={cleanupController.selectDuplicateEntry}
        onEdit={cleanupController.editCleanupEntry}
        onMerge={cleanupController.requestMerge}
        onDelete={cleanupController.requestDelete}
        onOpenDuplicateReview={cleanupController.openDuplicateReview}
        onShowSecurityFilter={cleanupController.showSecurityFilter}
        onShowCards={cleanupController.showCards}
        breachScan={$cleanupState.breachScan}
        breachScanError={$cleanupState.breachScanError}
        onStartBreachScan={() => void cleanupController.startBreachScan()}
        onCancelBreachScan={() => void cleanupController.cancelBreachScan()}
        onOpenLogin={(id) => void cleanupController.openLogin(id)}
        siteIconsEnabled={$settings.siteIconsEnabled}
      />
    {:else if $selection.activeView === 'authenticator'}
      <AuthenticatorView siteIconsEnabled={$settings.siteIconsEnabled} onOpenImport={importController.open} reloadToken={authenticatorReloadToken} />
    {:else if $selection.activeView === 'tools'}
      <ToolsView onCopy={loginController.copy} onUseInLogin={(password) => loginController.openNew(password)} />
    {:else if $selection.activeView === 'trash'}
      <TrashView
        items={$vault.snapshot?.trash ?? []}
        restoringId={$trashState.restoringId}
        previewingId={$trashState.previewingId}
        previewId={$trashState.previewId}
        preview={$trashState.preview}
        onPreview={(id) => void trashController.preview(id)}
        onCancelPreview={trashController.cancelPreview}
        onRestore={(id) => void trashController.restore(id)}
        purging={$trashState.purging}
        onDeleteForever={trashController.openPurgeOne}
        onEmptyTrash={trashController.openPurgeAll}
      />
    {:else if $selection.activeView === 'activity'}
      <ReleaseRecordView titleFor={historyItemTitle} onOpenItem={openActivityItem} onClear={clearActivity} onSetRetention={setActivityRetention} />
    {:else if $selection.activeView === 'history'}
      <HistoryView
        items={$vault.snapshot?.history ?? []}
        restoringId={$historyState.restoringId}
        previewingId={$historyState.previewingId}
        previewId={$historyState.previewId}
        preview={$historyState.preview}
        onPreview={(id) => void historyController.preview(id)}
        onCancelPreview={historyController.cancelPreview}
        onRestore={(id) => void historyController.restore(id)}
        titleFor={historyItemTitle}
        openItemId={historyOpenItemId}
      />
    {:else if $selection.activeView === 'backups'}
      <BackupsView backupBusy={$backupState.backupBusy} health={$backupState.health} currentRevision={Math.max($vault.snapshot?.revision ?? 0, $vault.status.revision)} exportPresenceRequired={$backupState.exportPresenceRequired} bind:exportPresencePassword={$backupState.exportPresencePassword} errorMessage={$feedbackState.errorMessage} onExportBackup={backupController.exportEncryptedBackup} onConfirmPresence={backupController.confirmExportPresence} onBeginRestore={backupController.beginRestore} onMakeBackup={backupController.makeBackup} onOpenDrill={backupController.openDrill} />
    {:else}
      <SettingsView
        theme={$settings.theme}
        siteIconsEnabled={$settings.siteIconsEnabled}
        autoLockMinutes={$settings.autoLockMinutes}
        {autoLockOptions}
        clipboardClearSeconds={$settings.clipboardClearSeconds}
        {clipboardClearOptions}
        onSetClipboardClearSeconds={settingsController.setClipboardClearSeconds}
        pinUnlockAvailable={$vault.status.pinUnlockAvailable}
        pinWorking={$settingsState.pinWorking}
        onTogglePin={settingsController.togglePinUnlock}
        helloUnlockAvailable={$vault.status.helloUnlockAvailable}
        helloWorking={$settingsState.helloWorking}
        onToggleHello={settingsController.toggleHelloUnlock}
        onChangeMasterPassword={settingsController.openChangeMasterPassword}
        bind:tab={$settingsState.settingsTab}
        recoveryReplacement={$settingsState.recoveryReplacement}
        recoveryWorking={$settingsState.recoveryWorking}
        recoveryPresenceIntent={$settingsState.recoveryPresenceIntent}
        bind:recoveryPresencePassword={$settingsState.recoveryPresencePassword}
        bind:recoveryPruneBackups={$settingsState.recoveryPruneBackups}
        issuedRecoveryKit={$settingsState.issuedRecoveryKit}
        bind:issuedRecoveryConfirmed={$settingsState.issuedRecoveryConfirmed}
        issuedBackupsPruned={$settingsState.issuedBackupsPruned}
        issuedBackupsRemaining={$settingsState.issuedBackupsRemaining}
        issuedKeyChanged={$settingsState.issuedKeyChanged}
        onRequestRecoveryKit={settingsController.startRecoveryKitRequest}
        onIssueRecoveryKit={settingsController.startRecoveryKitIssue}
        onCancelRecoveryRequest={() => void settingsController.cancelRecoveryKitRequest()}
        onConfirmRecoveryPresence={() => void settingsController.confirmRecoveryPresence()}
        onCancelRecoveryPresence={settingsController.cancelRecoveryPresence}
        onFinishIssuedRecoveryKit={settingsController.finishIssuedRecoveryKit}
        keepInTray={$settings.keepInTray}
        trayWorking={$settingsState.trayWorking}
        onToggleTray={settingsController.toggleTray}
        autostartEnabled={$settingsState.autostartEnabled}
        autostartWorking={$settingsState.autostartWorking}
        onToggleAutostart={settingsController.toggleAutostart}
        screenCaptureAllowed={$settingsState.screenCaptureAllowed}
        screenCaptureKnown={$settingsState.screenCaptureKnown}
        screenCaptureWorking={$settingsState.screenCaptureWorking}
        onToggleScreenCapture={settingsController.toggleScreenCapture}
        requirePasswordForSecrets={$settingsState.requirePasswordForSecrets}
        requirePasswordForSecretsKnown={$settingsState.requirePasswordForSecretsKnown}
        requirePasswordForSecretsWorking={$settingsState.requirePasswordForSecretsWorking}
        onToggleRequirePasswordForSecrets={settingsController.toggleRequirePasswordForSecrets}
        quickAccessShortcut={$settings.quickAccessShortcut}
        quickAccessShortcutWorking={$settingsState.quickAccessShortcutWorking}
        onUpdateQuickAccessShortcut={settingsController.updateQuickAccessShortcut}
        onSetTheme={settingsController.setTheme}
        onSetSiteIconsEnabled={settingsController.setSiteIconsEnabled}
        siteIconsWorking={$settingsState.siteIconsWorking}
        siteIconsPresenceRequired={$settingsState.siteIconsPresenceRequired}
        bind:siteIconsPresencePassword={$settingsState.siteIconsPresencePassword}
        errorMessage={$feedbackState.errorMessage}
        onConfirmSiteIconsPresence={settingsController.confirmSiteIconsPresence}
        onCancelSiteIconsPresence={settingsController.cancelSiteIconsPresence}
        websiteIconCacheWorking={$settingsState.websiteIconCacheWorking}
        websiteIconCacheEntryCount={$settingsState.websiteIconCache.entryCount}
        websiteIconCacheIconCount={$settingsState.websiteIconCache.iconCount}
        websiteIconCacheSizeBytes={$settingsState.websiteIconCache.sizeBytes}
        onClearWebsiteIconCache={settingsController.clearWebsiteIcons}
        onSetAutoLockMinutes={settingsController.setAutoLockMinutes}
        onManageData={cleanupController.openDataControls}
        diagnosticStatus={$settingsState.diagnosticStatus}
        diagnosticEventCount={$settingsState.diagnosticStatus.eventCount}
        diagnosticErrorCount={$settingsState.diagnosticStatus.errorCount}
        diagnosticWorking={$settingsState.diagnosticWorking}
        onExportDiagnostics={settingsController.exportLocalDiagnostics}
        onClearDiagnostics={settingsController.clearLocalDiagnostics}
        serviceConnection={$settingsState.serviceConnection}
        serviceWorking={$settingsState.serviceWorking}
        serviceConnectionAvailable={!previewMode}
        updateWorking={$settingsState.updateWorking}
        updateProgress={$settingsState.updateProgress}
        onCheckForUpdate={() => settingsController.checkForUpdate(true)}
        onInstallUpdate={settingsController.installUpdate}
        updateChecksEnabled={$settingsState.updateChecksEnabled}
        onSetUpdateChecks={settingsController.setUpdateChecks}
        {updateSummary}
        attention={settingsSectionsNeedingAttention}
        serviceAccount={$settingsState.serviceAccount}
        onOpenAccountPage={settingsController.openAccountPage}
        onLinkService={settingsController.connectService}
        onInspectServer={settingsController.inspectServer}
        onConnectServer={settingsController.connectServer}
        onDisconnectService={settingsController.unlinkService}
        onRefreshService={settingsController.refreshServiceConnection}
        browserIntegration={$settingsState.browserIntegration}
        browserIntegrationWorking={$settingsState.browserIntegrationWorking}
        onRefreshBrowserIntegration={() => settingsController.refreshBrowserIntegration(true)}
        onRepairBrowserIntegration={settingsController.repairBrowserIntegration}
      />
    {/if}
  </WorkspaceShell>
{/if}

  {#if $loginState.entryMenu && contextItem}
    <EntryContextMenu
      siteIconsEnabled={$settings.siteIconsEnabled}
      kind={contextItem.kind}
      entry={contextItem.kind === 'login' && $contextEntry ? $contextEntry : { ...contextItem, site: '' }}
      x={$loginState.entryMenu.x}
      y={$loginState.entryMenu.y}
      folders={$folderOptions}
      working={$loginState.folderWorking}
      onClose={loginController.closeEntryMenu}
      onOpen={() => { if (contextItem) void loginController.openContextSite(contextItem.id) }}
      onCopyUsername={() => { if (contextItem) void loginController.copyContextField(contextItem.id, 'username') }}
      onCopyEmail={() => { if (contextItem) void loginController.copyContextField(contextItem.id, 'email') }}
      onCopyPassword={() => { if (contextItem) void loginController.copyContextField(contextItem.id, 'password') }}
      onEdit={() => { if (!contextItem) return; if (contextItem.kind === 'login') void loginController.editContext(contextItem.id); else void itemController.openEditorFor(contextItem.id, contextItem.kind) }}
      onDelete={() => { if (!contextItem) return; if (contextItem.kind === 'login') { if ($contextEntry) loginController.deleteContext($contextEntry) } else itemController.requestDeleteFor(contextItem.id, contextItem.kind, contextItem.title) }}
      onMove={(folder) => { if (!contextItem) return; if (contextItem.kind === 'login') void loginController.moveContext(folder); else void itemController.moveToFolder(contextItem.id, folder).then(() => loginController.closeEntryMenu()) }}
      onNewFolder={loginController.startNewFolderForContext}
      onToggleFavourite={() => { if (!contextItem) return; loginController.closeEntryMenu(); void itemController.toggleFavourite(contextItem.id, !contextItem.favourite) }}
    />
  {/if}

  <ApprovalHost fill={browserFillController} identity={identityFillController} card={cardFillController} totp={totpFillController} save={browserSaveController} change={browserChangeController} create={browserCreateController} terminal={terminalApprovalController} />

  {#if $presenceState.open}
    <PasswordPresenceModal intent={$presenceState.intent} bind:presenceSecret={$presenceState.secret} errorMessage={$presenceState.error} onConfirm={() => void presenceController.confirm()} onCancel={presenceController.cancel} />
  {/if}

  <ModalHost active={$modalState.active} let:active>
    {#if active?.kind === 'pin-setup'}
      <PinSetupModal
        bind:pin={$settingsState.pinSetupValue}
        bind:confirmPin={$settingsState.pinSetupConfirm}
        errorMessage={$feedbackState.errorMessage}
        working={$settingsState.pinWorking}
        setupStep={$onboardingState.step === 'pin-choice' ? 3 : 0}
        onEdit={feedbackController.clearError}
        onCancel={settingsController.closePinSetup}
        onSave={settingsController.savePin}
      />
    {:else if active?.kind === 'remove-pin'}
      <RemovePinModal
        bind:masterPassword={$settingsState.removePinPassword}
        bind:recoveryKit={$settingsState.removePinKit}
        errorMessage={$feedbackState.errorMessage}
        working={$settingsState.pinWorking}
        onCancel={settingsController.closePinRemoval}
        onConfirm={() => void settingsController.confirmPinRemoval()}
      />
    {:else if active?.kind === 'change-master-password'}
      <ChangeMasterPasswordModal
        step={$settingsState.changeMasterPasswordStep}
        bind:currentPassword={$settingsState.currentMasterPassword}
        bind:currentRecoveryKit={$settingsState.currentRecoveryKit}
        bind:newPassword={$settingsState.newMasterPassword}
        bind:confirmPassword={$settingsState.confirmNewMasterPassword}
        bind:recoveryKit={$settingsState.newRecoveryKit}
        backupsRemaining={$settingsState.newBackupsRemaining}
        keyChanged={$settingsState.newKeyChanged}
        bind:recoveryConfirmed={$settingsState.newRecoveryConfirmed}
        errorMessage={$feedbackState.errorMessage}
        working={$settingsState.changingMasterPassword}
        onCancel={settingsController.cancelChangeMasterPassword}
        onVerify={() => void settingsController.verifyCurrentMasterPassword()}
        onUseRecoveryKit={settingsController.useRecoveryKitForMasterPasswordChange}
        onBack={settingsController.backToMasterPasswordCheck}
        onRequestNewKit={() => { settingsController.requestNewRecoveryKitFromChange(); navigate('settings') }}
        onSave={() => void settingsController.saveChangedMasterPassword()}
        onDone={settingsController.finishMasterPasswordChange}
        vaultKeyChangeOffered={$settingsState.vaultKeyChangeOffered}
        vaultKeyChangeBlocked={$settingsState.vaultKeyChangeBlocked}
        bind:alsoChangeVaultKey={$settingsState.alsoChangeVaultKey}
        stagedRecoveryKit={$settingsState.stagedRecoveryKit}
        bind:stagedRecoveryConfirmed={$settingsState.stagedRecoveryConfirmed}
        passwordChangedBeforeKey={$settingsState.passwordChangedBeforeKey}
        vaultKeyChange={$settingsState.vaultKeyChange}
        vaultKeyChangeError={$settingsState.vaultKeyChangeError}
        onConfirmStagedKit={() => void settingsController.confirmStagedRecoveryKit()}
        onRetryVaultKeyChange={() => void settingsController.retryVaultKeyChange()}
        onFinishBoth={settingsController.finishPasswordAndKeyChange}
      />
    {:else if active?.kind === 'data-controls'}
      <DataControlsModal
        dataActionWorking={$cleanupState.dataActionWorking}
        bind:readableExportConfirmed={$cleanupState.readableExportConfirmed}
        bind:completeExportConfirmed={$cleanupState.completeExportConfirmed}
        exportPresenceRequired={$cleanupState.exportPresenceRequired}
        bind:exportPresencePassword={$cleanupState.exportPresencePassword}
        errorMessage={$feedbackState.errorMessage}
        onClose={cleanupController.closeDataControls}
        onExportReadable={cleanupController.exportReadableVault}
        onExportComplete={cleanupController.exportCompleteVault}
        onConfirmPresence={cleanupController.confirmExportPresence}
        onOpenDeleteVault={cleanupController.openDeleteVault}
      />
    {:else if active?.kind === 'purge-trash'}
      <ConfirmPurgeTrashModal target={$trashState.purgeTarget} purging={$trashState.purging} onCancel={trashController.cancelPurge} onConfirm={() => void trashController.confirmPurge()} />
    {:else if active?.kind === 'delete-vault'}
      <DeleteVaultModal bind:deleteVaultPassword={$cleanupState.deleteVaultPassword} errorMessage={$feedbackState.errorMessage} dataActionWorking={$cleanupState.dataActionWorking} onCancel={cleanupController.closeDeleteVault} onConfirm={cleanupController.confirmDeleteVault} />
    {:else if active?.kind === 'delete-login'}
      <ConfirmDeleteModal deleteCandidate={$cleanupState.deleteCandidate} deleteBatch={$cleanupState.deleteBatch} cleanupWorking={$cleanupState.cleanupWorking} onCancel={cleanupController.cancelDelete} onConfirm={cleanupController.confirmDelete} />
    {:else if active?.kind === 'merge'}
      <ConfirmMergeModal
        mergeCandidate={$cleanupState.mergeCandidate}
        bind:mergeKeepId={$cleanupState.mergeKeepId}
        bind:mergeChoices={$cleanupState.mergeChoices}
        mergeComparison={$cleanupState.mergeComparison}
        cleanupWorking={$cleanupState.cleanupWorking}
        onCancel={cleanupController.cancelMerge}
        onConfirm={cleanupController.confirmMerge}
      />
    {:else if active?.kind === 'import'}
      <ImportModal {importSources} onClose={importController.close} onChooseSource={importController.chooseSource} onHandleImport={importController.chooseFile} onResetImport={importController.reset} onConfirmImport={importController.confirm} />
    {:else if active?.kind === 'restore'}
      <RestoreModal
        restoreSelection={$backupState.restoreSelection}
        bind:restoreConfirmed={$backupState.restoreConfirmed}
        olderBackup={$backupState.restoreOlder}
        bind:olderConfirmed={$backupState.restoreOlderConfirmed}
        bind:restoreSecret={$backupState.restoreSecret}
        restoringBackup={$backupState.restoringBackup}
        replacesVault={$vault.status.exists}
        presenceRequired={$backupState.restorePresenceRequired}
        bind:presencePassword={$backupState.restorePresencePassword}
        errorMessage={$feedbackState.errorMessage}
        onClose={backupController.closeRestore}
        onConfirm={backupController.confirmRestore}
        onConfirmPresence={backupController.confirmRestorePresence}
      />
    {:else if active?.kind === 'backup-drill'}
      <BackupDrillModal
        selection={$backupState.drillSelection}
        bind:secret={$backupState.drillSecret}
        verification={$backupState.drillVerification}
        working={$backupState.drillWorking}
        restoring={$backupState.drillRestoring}
        presenceRequired={$backupState.drillPresenceRequired}
        bind:presencePassword={$backupState.drillPresencePassword}
        error={$backupState.drillError}
        onChoose={backupController.chooseDrillBackup}
        onVerify={backupController.verifyDrillBackup}
        onRestore={backupController.restoreVerifiedBackup}
        onConfirmPresence={backupController.confirmDrillPresence}
        onClose={backupController.closeDrill}
      />
    {:else if active?.kind === 'login-editor'}
      <LoginEditor
        bind:loginDraft={$loginState.loginDraft}
        folderOptions={$folderOptions}
        editorTitle={$loginState.editorTitle}
        savingLogin={$loginState.savingLogin}
        focusUrl={$loginState.editorFocusUrl}
        hasTotp={$loginState.editorHasTotp}
        backupCodeCount={$loginState.editorBackupCodeCount}
        onSubmit={loginController.submit}
        onClose={loginController.closeEditor}
        onDelete={loginController.deleteCurrent}
      />
    {:else if active?.kind === 'identity-editor'}
      <IdentityEditor
        bind:identityDraft={$identityState.draft}
        editorTitle={$identityState.editorTitle}
        savingIdentity={$identityState.saving}
        loadingIdentity={$identityState.loading}
        legacyFields={$identityState.legacyFields}
        onSubmit={identityController.save}
        onClose={identityController.closeEditor}
      />
    {:else if active?.kind === 'delete-identity'}
      <ConfirmDeleteRecordModal
        recordKind="identity"
        noun="identity"
        description="This removes the name, email, phone, and address stored for this identity. It does not touch any saved login."
        deleteCandidate={$identityState.deleteCandidate}
        deleteWorking={$identityState.deleteWorking}
        onCancel={identityController.cancelDelete}
        onConfirm={identityController.confirmDelete}
      />
    {:else if active?.kind === 'secure-note-editor'}
      <SecureNoteEditor
        noteDraft={$secureNoteState.draft}
        editorTitle={$secureNoteState.editorTitle}
        savingNote={$secureNoteState.saving}
        loadingNote={$secureNoteState.loading}
        legacyFields={$secureNoteState.legacyFields}
        onDraftChange={secureNoteController.setDraft}
        onSubmit={secureNoteController.save}
        onClose={secureNoteController.closeEditor}
      />
    {:else if active?.kind === 'delete-secure-note'}
      <ConfirmDeleteRecordModal
        recordKind="secure-note"
        noun="note"
        description="This removes the note and its content from your vault. It does not touch any saved login or identity."
        deleteCandidate={$secureNoteState.deleteCandidate}
        deleteWorking={$secureNoteState.deleteWorking}
        onCancel={secureNoteController.cancelDelete}
        onConfirm={secureNoteController.confirmDelete}
      />
    {:else if active?.kind === 'card-editor'}
      <CardEditor
        bind:cardDraft={$cardState.draft}
        editorTitle={$cardState.editorTitle}
        savingCard={$cardState.saving}
        loadingCard={$cardState.loading}
        legacyFields={$cardState.legacyFields}
        onSubmit={cardController.save}
        onClose={cardController.closeEditor}
      />
    {:else if active?.kind === 'delete-card'}
      <ConfirmDeleteRecordModal
        recordKind="card"
        noun="card"
        description="This removes the card number, expiry, and security code stored for this card. It does not touch any saved login."
        deleteCandidate={$cardState.deleteCandidate}
        deleteWorking={$cardState.deleteWorking}
        onCancel={cardController.cancelDelete}
        onConfirm={cardController.confirmDelete}
      />
    {:else if active?.kind === 'wifi-network-editor'}
      <WifiNetworkEditor
        bind:networkDraft={$wifiNetworkState.draft}
        editorTitle={$wifiNetworkState.editorTitle}
        savingNetwork={$wifiNetworkState.saving}
        loadingNetwork={$wifiNetworkState.loading}
        onSubmit={wifiNetworkController.save}
        onClose={wifiNetworkController.closeEditor}
      />
    {:else if active?.kind === 'delete-wifi-network'}
      <ConfirmDeleteRecordModal
        recordKind="wifi-network"
        noun="network"
        description="This removes the network name and password stored for this network. It does not touch any saved login."
        deleteCandidate={$wifiNetworkState.deleteCandidate}
        deleteWorking={$wifiNetworkState.deleteWorking}
        onCancel={wifiNetworkController.cancelDelete}
        onConfirm={wifiNetworkController.confirmDelete}
      />
    {:else if active?.kind === 'ssh-key-editor'}
      <SshKeyEditor
        bind:keyDraft={$sshKeyState.draft}
        editorTitle={$sshKeyState.editorTitle}
        savingKey={$sshKeyState.saving}
        loadingKey={$sshKeyState.loading}
        onSubmit={sshKeyController.save}
        onClose={sshKeyController.closeEditor}
      />
    {:else if active?.kind === 'delete-ssh-key'}
      <ConfirmDeleteRecordModal
        recordKind="ssh-key"
        noun="key"
        description="This removes the private key, public key, and passphrase stored for this key. It does not touch any saved login."
        deleteCandidate={$sshKeyState.deleteCandidate}
        deleteWorking={$sshKeyState.deleteWorking}
        onCancel={sshKeyController.cancelDelete}
        onConfirm={sshKeyController.confirmDelete}
      />
    {:else if active?.kind === 'software-license-editor'}
      <SoftwareLicenseEditor
        bind:licenseDraft={$softwareLicenseState.draft}
        editorTitle={$softwareLicenseState.editorTitle}
        savingLicense={$softwareLicenseState.saving}
        loadingLicense={$softwareLicenseState.loading}
        onSubmit={softwareLicenseController.save}
        onClose={softwareLicenseController.closeEditor}
      />
    {:else if active?.kind === 'delete-software-license'}
      <ConfirmDeleteRecordModal
        recordKind="software-license"
        noun="licence"
        description="This removes the licence key stored for this licence. It does not touch any saved login."
        deleteCandidate={$softwareLicenseState.deleteCandidate}
        deleteWorking={$softwareLicenseState.deleteWorking}
        onCancel={softwareLicenseController.cancelDelete}
        onConfirm={softwareLicenseController.confirmDelete}
      />
    {:else if active?.kind === 'document-editor'}
      <DocumentEditor
        bind:documentDraft={$documentState.draft}
        editorTitle={$documentState.editorTitle}
        savingDocument={$documentState.saving}
        loadingDocument={$documentState.loading}
        attachments={$documentAttachmentState.documentAttachments}
        uploadingAttachment={$documentAttachmentState.uploadingAttachment}
        removingAttachmentId={$documentAttachmentState.removingAttachmentId}
        savingAttachmentId={$documentAttachmentState.savingAttachmentId}
        attachmentError={$documentAttachmentState.attachmentError}
        onSubmit={documentController.save}
        onClose={documentController.closeEditor}
        onAddAttachment={(file) => void documentController.addAttachment(file)}
        onSaveAttachment={(attachmentId) => void documentController.saveAttachment(attachmentId)}
        onRemoveAttachment={(attachmentId) => void documentController.removeAttachment(attachmentId)}
      />
    {:else if active?.kind === 'delete-document'}
      <ConfirmDeleteRecordModal
        recordKind="document"
        noun="document"
        description="This removes the document number and other details stored for this document. It does not touch any saved login."
        deleteCandidate={$documentState.deleteCandidate}
        deleteWorking={$documentState.deleteWorking}
        onCancel={documentController.cancelDelete}
        onConfirm={documentController.confirmDelete}
      />
    {:else if active?.kind === 'custom-record-editor'}
      <CustomRecordEditor
        bind:recordDraft={$customRecordState.draft}
        editorTitle={$customRecordState.editorTitle}
        savingRecord={$customRecordState.saving}
        loadingRecord={$customRecordState.loading}
        onSubmit={customRecordController.save}
        onClose={customRecordController.closeEditor}
      />
    {:else if active?.kind === 'delete-custom-record'}
      <ConfirmDeleteRecordModal
        recordKind="custom-record"
        noun="record"
        description="This removes every field stored in this record. It does not touch any saved login."
        deleteCandidate={$customRecordState.deleteCandidate}
        deleteWorking={$customRecordState.deleteWorking}
        onCancel={customRecordController.cancelDelete}
        onConfirm={customRecordController.confirmDelete}
      />
    {:else if active?.kind === 'folder-manager'}
      <FolderManagerModal folders={$folderOptions} entries={$vault.snapshot?.entries ?? []} working={$loginState.folderWorking} onClose={loginController.closeFolderManager} onRename={loginController.startRenameFolder} onUnfile={(folder) => void loginController.unfileFolder(folder)} />
    {:else if active?.kind === 'folder-name'}
      {#if $loginState.folderAction}
        <FolderNameModal
          bind:name={$loginState.folderAction.name}
          title={$loginState.folderAction.kind === 'rename' ? 'Rename folder' : 'New folder'}
          description={$loginState.folderAction.kind === 'rename' ? 'Every login in this folder will move with the new name.' : 'The selected login will move into this folder.'}
          working={$loginState.folderWorking}
          onClose={loginController.closeFolderAction}
          onSave={() => void loginController.confirmFolderAction()}
        />
      {/if}
    {/if}
  </ModalHost>

  {#if syncNoticeOpen}
    <SyncNotice
      onKeepOff={settingsController.dismissSyncNotice}
      onOpenSettings={() => {
        settingsController.openSyncSettings()
        navigate('settings')
      }}
    />
  {/if}

  {#if $onboardingState.step === 'beta-warning'}
    <BetaOnboarding
      onContinue={() => {
        settingsController.dismissOnboarding()
        onboardingController.dismiss()
      }}
      onImport={() => {
        settingsController.dismissOnboarding()
        onboardingController.dismiss()
        importController.open()
      }}
      onAddLogin={() => {
        settingsController.dismissOnboarding()
        onboardingController.dismiss()
        loginController.openNew()
      }}
      onOpenBackups={() => {
        settingsController.openBackupsFromOnboarding()
        onboardingController.dismiss()
      }}
    />
  {/if}

  <RollbackNoticeModal notice={$rollbackState.notice} working={$rollbackState.working} errorMessage={$rollbackState.error} onKeep={rollbackController.keep} onLock={rollbackController.lock} />
