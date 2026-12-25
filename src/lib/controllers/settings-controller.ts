import {
  nextTheme,
  readAutoLock,
  readBetaOnboardingDismissed,
  readSyncNoticeSeen,
  readClipboardClearSeconds,
  readRecoveryVerified,
  readSortMode,
  readKeepInTray,
  readQuickAccessShortcut,
  readUpdateChecks,
  storeUpdateChecks,
  readSiteIcons,
  readTheme,
  resetOnboardingPreferences,
  storeAutoLock,
  storeBetaOnboardingDismissed,
  storeSyncNoticeSeen,
  storeClipboardClearSeconds,
  storeRecoveryVerified,
  storeKeepInTray,
  storeQuickAccessShortcut,
  storeSiteIcons,
  storeTheme,
} from '../preferences'
import type { AppStores } from '../stores/app-stores'
import type { BrowserIntegrationStatus, DesktopUpdateProgress, RemoveUnlockPinResult, DesktopUpdateStatus, DiagnosticStatus, RecoveryReplacementStatus, ServerInspection, ServiceAccount, ServiceConnectionStatus, Theme, WebsiteIconCacheStatus } from '../types'
import {
  cancelRecoveryReplacement,
  changeMasterPassword,
  changeMasterPasswordBeforeKeyChange,
  dropStagedVaultKeyChange,
  runStagedVaultKeyChange,
  stageVaultKeyChange,
  vaultKeyChangeReadiness,
  completeRecoveryReplacement,
  getRecoveryReplacementStatus,
  requestRecoveryReplacement,
	checkDesktopUpdate,
  clearDiagnostics,
  disableWindowsHello,
  disconnectService,
	downloadAndInstallDesktopUpdate,
  enableWindowsHello,
  exportDiagnostics,
  getAutostartEnabled,
  getBrowserIntegrationStatus,
	getDiagnosticStatus,
  getPlatformCapabilities,
  getRequirePasswordForSecrets,
  getScreenCaptureAllowed,
  getServiceConnectionStatus,
  getVaultStatus,
  getWebsiteIconCacheStatus,
  getWebsiteIconsEnabled,
  grantPresence,
  PRESENCE_REQUIRED,
	inspectCustomServer,
	linkCustomServer,
	linkDesktopService,
	getServiceAccount,
	openSesamePage,
	onDesktopUpdateProgress,
  previewMode,
  recordDiagnostic,
  removeUnlockPin,
  repairBrowserIntegration as repairBrowserConnection,
  setAutostartEnabled,
  setClipboardClearSeconds as setVaultClipboardClearSeconds,
  setNativeAutoLockMinutes,
  setQuickAccessShortcut,
  setRequirePasswordForSecrets,
  setScreenCaptureAllowed,
  setTrayEnabled,
  setUnlockPin,
  setWebsiteIconsEnabled,
} from '../vault'
import { controllerStore } from './controller-store'
import { messageFor } from './feedback-controller'
import { forgetLateResult } from '../diagnostics-report'
import type { FeedbackController } from './feedback-controller'
import type { ModalController } from './modal-controller'
import type { PresenceController } from './presence-controller'
import { clearCachedWebsiteIcons } from '../website-icons'
import { isTrivialPin, isValidPinLength, MAX_PIN_DIGITS, MIN_PIN_DIGITS } from '../pin-rules'
import type { SettingsTabId } from '../settings-tabs'

interface SettingsControllerOptions {
  stores: AppStores
  feedback: FeedbackController
  modal: ModalController
  presence: PresenceController
  onPinSetupFinished: () => void
}

const emptyDiagnostics: DiagnosticStatus = { exists: false, eventCount: 0, errorCount: 0, sizeBytes: 0, localOnly: true, byOperation: [], byCode: [], recent: [] }
const emptyService: ServiceConnectionStatus = { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }
const emptyWebsiteIconCache: WebsiteIconCacheStatus = { entryCount: 0, iconCount: 0, sizeBytes: 0 }

const UNAVAILABLE_ACCOUNT: ServiceAccount = { billing: false, plan: { state: 'unavailable' } }

export const UPDATE_CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000
export const UPDATE_CHECK_TICK_MS = 60 * 60 * 1000

export function createSettingsController({ stores, feedback, modal, presence, onPinSetupFinished }: SettingsControllerOptions) {
  const { selection, settings, vault } = stores
  const state = controllerStore({
    betaOnboardingOpen: false,
    betaOnboardingDismissed: false,
    syncNoticeSeen: true,
    recoveryVerified: false,
    preferenceLoaded: false,
    diagnosticStatus: emptyDiagnostics,
    diagnosticWorking: false,
    serviceConnection: emptyService,
    serviceAccount: null as ServiceAccount | null,
    serviceWorking: false,
	updateStatus: null as DesktopUpdateStatus | null,
    updateReachedAt: null as number | null,
    updateChecksEnabled: true,
	updateWorking: false,
	updateProgress: null as DesktopUpdateProgress | null,
    browserIntegration: null as BrowserIntegrationStatus | null,
    browserIntegrationWorking: false,
    pinSetupOpen: false,
    pinSetupValue: '',
    pinSetupConfirm: '',
    pinWorking: false,
    removePinPassword: '',
    removePinKit: '',
    helloWorking: false,
    trayWorking: false,
    quickAccessShortcutWorking: false,
    autostartEnabled: false,
    autostartWorking: false,
    screenCaptureAllowed: false,
    screenCaptureKnown: false,
    screenCaptureWorking: false,
    requirePasswordForSecrets: false,
    requirePasswordForSecretsKnown: false,
    requirePasswordForSecretsWorking: false,
    siteIconsWorking: false,
    siteIconsPresenceRequired: false,
    siteIconsPresencePassword: '',
    websiteIconCacheWorking: false,
    websiteIconCache: emptyWebsiteIconCache,
    changeMasterPasswordOpen: false,
    settingsTab: 'general' as SettingsTabId,
    recoveryReplacement: null as RecoveryReplacementStatus | null,
    recoveryPresenceIntent: null as 'request-kit' | 'issue-kit' | null,
    recoveryPresencePassword: '',
    recoveryPruneBackups: false,
    recoveryWorking: false,
    issuedRecoveryKit: '',
    issuedBackupsPruned: false,
    issuedBackupsRemaining: null as number | null,
    issuedKeyChanged: true,
    issuedRecoveryConfirmed: false,
    changeMasterPasswordStep: 'verify' as 'verify' | 'details',
    currentMasterPassword: '',
    currentRecoveryKit: '',
    newMasterPassword: '',
    confirmNewMasterPassword: '',
    newRecoveryKit: '',
    newBackupsRemaining: null as number | null,
    newKeyChanged: true,
    newRecoveryConfirmed: false,
    changingMasterPassword: false,
    vaultKeyChangeOffered: false,
    vaultKeyChangeBlocked: '',
    alsoChangeVaultKey: false,
    stagedRecoveryKit: '',
    stagedRecoveryConfirmed: false,
    passwordChangedBeforeKey: false,
    vaultKeyChange: '' as '' | 'changed' | 'failed',
    vaultKeyChangeError: '',
  })
  let systemDark: MediaQueryList | undefined
  let backgroundCheck: Promise<void> | null = null
  let accountGeneration = 0
  let updateTimer: ReturnType<typeof setInterval> | undefined

  function applyTheme(value: Theme) {
    document.documentElement.dataset.theme = value === 'auto' ? (systemDark?.matches ? 'dark' : 'light') : value
  }

  async function refreshDiagnosticStatus() {
    try { state.patch({ diagnosticStatus: await getDiagnosticStatus() }) } catch { /* never block vault use */ }
  }

  async function refreshWebsiteIconCache() {
    try { state.patch({ websiteIconCache: await getWebsiteIconCacheStatus() }) } catch { /* non-critical */ }
  }

  async function applyStoredWebsiteIconsSetting() {
    const stored = await getWebsiteIconsEnabled().catch(() => undefined)
    if (stored === undefined) return
    if (stored === null) {
      if (settings.value().siteIconsEnabled) {
        settings.patch({ siteIconsEnabled: false })
        storeSiteIcons(false)
        feedback.showNotice('Website icons are off', 'Turn them on again in Settings to confirm the change on this device.')
      }
      return
    }
    if (stored !== settings.value().siteIconsEnabled) {
      settings.patch({ siteIconsEnabled: stored })
      storeSiteIcons(stored)
    }
  }

  async function runWebsiteIconsUpdate(enabled: boolean) {
    try {
      await setWebsiteIconsEnabled(enabled)
    } catch (error) {
      if (error instanceof Error && error.message === PRESENCE_REQUIRED) {
        state.patch({ siteIconsPresenceRequired: true, siteIconsPresencePassword: '' })
        feedback.setErrorMessage('Confirm your master password before Sesame turns on website icons.')
        return
      }
      feedback.setError(error)
      return
    }
    state.patch({ siteIconsPresenceRequired: false, siteIconsPresencePassword: '' })
    settings.patch({ siteIconsEnabled: enabled })
    storeSiteIcons(enabled)
    feedback.showNotice(enabled ? 'Website icons enabled' : 'Website icons disabled', enabled ? 'Sesame will reuse each downloaded icon for up to 30 days.' : 'Saved logins will use their initials instead.')
  }

  async function refreshAutostartStatus() {
    try { state.patch({ autostartEnabled: await getAutostartEnabled() }) } catch { /* leave the last known state on screen */ }
  }

  let screenCaptureToggles = 0

  async function refreshScreenCaptureSetting() {
    const startedAfterToggles = screenCaptureToggles
    try {
      const stored = await getScreenCaptureAllowed()
      if (screenCaptureToggles === startedAfterToggles) state.patch({ screenCaptureAllowed: stored, screenCaptureKnown: true })
    } catch { /* the window keeps hiding from capture and the switch stays off until a read succeeds */ }
  }

  let strictPresenceToggles = 0

  async function refreshRequirePasswordForSecrets() {
    const startedAfterToggles = strictPresenceToggles
    try {
      const stored = await getRequirePasswordForSecrets()
      if (strictPresenceToggles === startedAfterToggles) state.patch({ requirePasswordForSecrets: stored, requirePasswordForSecretsKnown: true })
    } catch {
      return
    }
  }

  async function refreshServiceAccount(connection: ServiceConnectionStatus) {
    const asked = ++accountGeneration
    if (!connection.connected || connection.serverAddress) {
      state.patch({ serviceAccount: null })
      return
    }
    let account: ServiceAccount | null = UNAVAILABLE_ACCOUNT
    try { account = await getServiceAccount() } catch { /* the account line says the plan is unavailable */ }
    if (asked === accountGeneration) state.patch({ serviceAccount: account })
  }

  function applyServiceConnection(connection: ServiceConnectionStatus) {
    state.patch({ serviceConnection: connection })
    void refreshServiceAccount(connection)
  }

  async function refreshServiceConnection() {
    state.patch({ serviceWorking: true })
    try { applyServiceConnection(await getServiceConnectionStatus()) } catch { /* local vault stays available */ }
    finally { state.patch({ serviceWorking: false }) }
  }

  async function runUpdateCheck(userInitiated: boolean) {
    try {
      const updateStatus = await checkDesktopUpdate()
      const current = state.value()
      if (!userInitiated && (current.updateWorking || !current.updateChecksEnabled)) return
      state.patch({ updateStatus })
      if (updateStatus.reached) state.patch({ updateReachedAt: Date.now() })
      if (!userInitiated) return
      if (updateStatus.problem || !updateStatus.reached) feedback.setErrorMessage(updateStatus.problem ?? 'Sesame could not reach the update information.')
      else if (!updateStatus.available && !updateStatus.version && updateStatus.freshness?.state === 'confirmed') feedback.showNotice('No update available', 'You are running the latest version of Sesame.')
    }
    catch (error) { if (userInitiated) feedback.setError(error) }
  }

  async function checkForUpdate(userInitiated = false) {
    if (!userInitiated) {
      const current = state.value()
      if (backgroundCheck || current.updateWorking || !current.updateChecksEnabled) return
      backgroundCheck = runUpdateCheck(false).finally(() => { backgroundCheck = null })
      return backgroundCheck
    }
    state.patch({ updateWorking: true })
    try {
      if (backgroundCheck) await backgroundCheck
      await runUpdateCheck(true)
    }
    finally { state.patch({ updateWorking: false }) }
  }

  function updateCheckDue() {
    const last = state.value().updateReachedAt
    const elapsed = last === null ? Infinity : Date.now() - last
    return elapsed < 0 || elapsed >= UPDATE_CHECK_INTERVAL_MS
  }

  function startUpdateTimer() {
    stopUpdateTimer()
    updateTimer = setInterval(() => { if (updateCheckDue()) void checkForUpdate() }, UPDATE_CHECK_TICK_MS)
  }

  function stopUpdateTimer() {
    if (updateTimer !== undefined) clearInterval(updateTimer)
    updateTimer = undefined
  }

  function setUpdateChecks(enabled: boolean) {
    storeUpdateChecks(enabled)
    state.patch({ updateChecksEnabled: enabled })
    if (enabled) {
      startUpdateTimer()
      void checkForUpdate()
    } else {
      stopUpdateTimer()
    }
  }

  async function installUpdate() {
	state.patch({ updateWorking: true, updateProgress: { downloadedBytes: 0 } })
    try { await downloadAndInstallDesktopUpdate() }
    catch (error) {
      feedback.setError(error)
      state.patch({ updateWorking: false })
      void checkForUpdate()
    }
  }

  async function refreshBrowserIntegration(reportFailure = false) {
    state.patch({ browserIntegrationWorking: true })
    try {
      state.patch({ browserIntegration: await getBrowserIntegrationStatus() })
    } catch (error) {
      state.patch({ browserIntegration: null })
      void recordDiagnostic('browser_host', 'registration_status_failed')
      if (reportFailure) feedback.setError(error)
    } finally {
      state.patch({ browserIntegrationWorking: false })
    }
  }

  function browserIntegrationMessage(result: BrowserIntegrationStatus) {
    if (result.code === 'hostMissing') return 'This Sesame installation is missing its browser connection component. Reinstall or repair the desktop app.'
    if (result.code === 'manifestMissing') return 'Sesame could not create the browser connection files.'
    if (result.code === 'registrationMissing') return 'Sesame could not register the browser connection.'
    return 'Browser connection is not supported on this device.'
  }

  function clearMasterPasswordState() {
    state.patch({
      changeMasterPasswordOpen: false, changeMasterPasswordStep: 'verify', currentMasterPassword: '', currentRecoveryKit: '', newMasterPassword: '',
      confirmNewMasterPassword: '', newRecoveryKit: '', newBackupsRemaining: null, newKeyChanged: true, newRecoveryConfirmed: false, changingMasterPassword: false,
      vaultKeyChangeOffered: false, vaultKeyChangeBlocked: '', alsoChangeVaultKey: false, stagedRecoveryKit: '', stagedRecoveryConfirmed: false,
      passwordChangedBeforeKey: false, vaultKeyChange: '', vaultKeyChangeError: '',
    })
  }

  async function runVaultKeyChange() {
    const current = state.value()
    if (current.changingMasterPassword || !current.passwordChangedBeforeKey || !current.newMasterPassword) return
    state.patch({ changingMasterPassword: true, vaultKeyChangeError: '' })
    try {
      await runStagedVaultKeyChange(current.newMasterPassword, current.stagedRecoveryKit)
      state.patch({ vaultKeyChange: 'changed', newMasterPassword: '', confirmNewMasterPassword: '' })
    } catch (error) {
      state.patch({ vaultKeyChange: 'failed', vaultKeyChangeError: messageFor(error) })
    } finally {
      state.patch({ changingMasterPassword: false })
    }
  }

  function dismissOnboarding() {
    state.patch({ betaOnboardingOpen: false, betaOnboardingDismissed: true })
    storeBetaOnboardingDismissed()
  }

  function dismissSyncNotice() {
    state.patch({ syncNoticeSeen: true })
    storeSyncNoticeSeen()
  }

  function markRecoveryVerified() {
    state.patch({ recoveryVerified: true })
    storeRecoveryVerified()
  }

  function setTheme(value: Theme) {
    settings.patch({ theme: value })
    storeTheme(value)
    applyTheme(value)
  }

  function openPinSetup() {
    state.patch({ pinSetupValue: '', pinSetupConfirm: '' })
    feedback.clearError()
    modal.open({ kind: 'pin-setup' })
  }

  function savePin() {
    const current = state.value()
    if (current.pinWorking) return
    if (!isValidPinLength(current.pinSetupValue)) return feedback.setErrorMessage(`Use a PIN of ${MIN_PIN_DIGITS} to ${MAX_PIN_DIGITS} digits.`)
    if (isTrivialPin(current.pinSetupValue)) return feedback.setErrorMessage('Choose a PIN that is not one digit repeated or a run of digits in order.')
    if (current.pinSetupValue !== current.pinSetupConfirm) return feedback.setErrorMessage('Those PINs do not match.')
    feedback.clearError()
    presence.askForPassword('set-pin', submitPin)
  }

  let statusRefresh = 0

  async function refreshVaultStatus() {
    const refresh = ++statusRefresh
    try {
      const status = await getVaultStatus()
      if (refresh === statusRefresh) vault.patch({ status })
    } catch {
      return
    }
  }

  async function submitPin(masterPassword: string) {
    state.patch({ pinWorking: true })
    try {
      await setUnlockPin(state.value().pinSetupValue, masterPassword)
      vault.patch({ status: { ...vault.value().status, pinUnlockAvailable: true } })
      modal.close('pin-setup')
      state.patch({ pinSetupValue: '', pinSetupConfirm: '' })
      feedback.showNotice('PIN saved', 'Use it the next time you unlock.')
      onPinSetupFinished()
    } finally {
      state.patch({ pinWorking: false })
    }
    await refreshVaultStatus()
  }

  function pinRemovalMessage(result: RemoveUnlockPinResult): string {
    if (!result.keyChanged) return 'Sync is on, so the vault kept its encryption key. Copies of the vault saved while the PIN was on still open with it.'
    if (result.backupsRemaining === null) return 'The vault has a new encryption key. Sesame could not check whether it removed its backup copies in this vault folder, and any that remain still open with the old PIN.'
    if (result.backupsRemaining > 0) return `The vault has a new encryption key. Sesame could not remove ${result.backupsRemaining} backup ${result.backupsRemaining === 1 ? 'copy' : 'copies'} in this vault folder, which still ${result.backupsRemaining === 1 ? 'opens' : 'open'} with the old PIN.`
    return 'The vault has a new encryption key. Your master password and recovery kit stay the same.'
  }

  function togglePinUnlock() {
    if (state.value().pinWorking) return
    if (!vault.value().status.pinUnlockAvailable) return openPinSetup()
    feedback.clearError()
    state.patch({ removePinPassword: '', removePinKit: '' })
    modal.open({ kind: 'remove-pin' })
  }

  function closePinRemoval() {
    if (state.value().pinWorking) return
    modal.close('remove-pin')
    state.patch({ removePinPassword: '', removePinKit: '' })
    feedback.clearError()
  }

  async function confirmPinRemoval() {
    const { pinWorking, removePinPassword, removePinKit } = state.value()
    if (pinWorking || !removePinPassword || !removePinKit.trim()) return
    state.patch({ pinWorking: true })
    feedback.clearError()
    try {
      const result = await removeUnlockPin(removePinPassword, removePinKit)
      state.patch({ removePinPassword: '', removePinKit: '' })
      modal.close('remove-pin')
      vault.patch({ status: { ...vault.value().status, pinUnlockAvailable: false, helloUnlockAvailable: result.keyChanged ? false : vault.value().status.helloUnlockAvailable } })
      feedback.showNotice('PIN removed', pinRemovalMessage(result))
    } catch (error) {
      state.patch({ removePinPassword: '' })
      feedback.setError(error)
      return
    } finally {
      state.patch({ pinWorking: false })
    }
    await refreshVaultStatus()
  }

  function toggleHelloUnlock() {
    if (state.value().helloWorking) return
    const turningOff = vault.value().status.helloUnlockAvailable
    feedback.clearError()
    presence.askForPassword(turningOff ? 'turn-off-hello' : 'turn-on-hello', async (masterPassword) => {
      state.patch({ helloWorking: true })
      try {
        if (turningOff) await disableWindowsHello(masterPassword)
        else await enableWindowsHello(masterPassword)
        vault.patch({ status: { ...vault.value().status, helloUnlockAvailable: !turningOff } })
        feedback.showNotice(turningOff ? 'Windows Hello unlock removed' : 'Windows Hello unlock enabled', turningOff ? 'Your master password or recovery kit is required next time.' : 'Use it the next time you unlock.')
      } finally {
        state.patch({ helloWorking: false })
      }
      await refreshVaultStatus()
    })
  }

  return {
    state,
    refreshDiagnosticStatus,
    refreshServiceConnection,
    openAccountPage: (page: 'account' | 'billing' | 'releases' | 'changelog' | 'source') => { void openSesamePage(page).catch((error) => feedback.setError(error)) },
    checkForUpdate,
    setUpdateChecks,
    installUpdate,
    refreshBrowserIntegration,
    refreshWebsiteIconCache,
    start() {
      settings.patch({
        theme: readTheme() ?? 'auto', siteIconsEnabled: readSiteIcons(),
        autoLockMinutes: readAutoLock(), clipboardClearSeconds: readClipboardClearSeconds(),
        keepInTray: readKeepInTray(),
        quickAccessShortcut: readQuickAccessShortcut(),
      })
      void Promise.resolve(setVaultClipboardClearSeconds(settings.value().clipboardClearSeconds)).catch(() => feedback.setErrorMessage('Sesame could not apply the clipboard timeout to terminal copies. Choose it again to retry.'))
      selection.patch({ sortMode: readSortMode() })
      state.patch({
        betaOnboardingDismissed: readBetaOnboardingDismissed(),
        syncNoticeSeen: readSyncNoticeSeen(),
        recoveryVerified: readRecoveryVerified(),
        updateChecksEnabled: readUpdateChecks(),
        preferenceLoaded: true,
      })
      systemDark = window.matchMedia('(prefers-color-scheme: dark)')
      const onScheme = () => { if (settings.value().theme === 'auto') applyTheme('auto') }
      systemDark.addEventListener('change', onScheme)
      applyTheme(settings.value().theme)
      if (!previewMode) {
        void setTrayEnabled(settings.value().keepInTray).catch(() => {
          if (!settings.value().keepInTray) return
          settings.patch({ keepInTray: false })
          feedback.setErrorMessage("The tray icon isn't available, so closing the window quits Sesame.")
        })
        void setNativeAutoLockMinutes(settings.value().autoLockMinutes).catch(() => feedback.setErrorMessage('Sesame could not apply the automatic lock setting.'))
        void setQuickAccessShortcut(settings.value().quickAccessShortcut).catch(async (error) => {
          const capabilities = await getPlatformCapabilities().catch(() => null)
          if (capabilities?.quickAccessShortcut) feedback.setErrorMessage(`The quick access shortcut didn't work. ${messageFor(error)}`)
        })
      }
      void refreshDiagnosticStatus()
      void refreshWebsiteIconCache()
      void applyStoredWebsiteIconsSetting()
      void refreshServiceConnection()
      void refreshBrowserIntegration()
      void refreshAutostartStatus()
      void refreshScreenCaptureSetting()
      void refreshRequirePasswordForSecrets()
      if (state.value().updateChecksEnabled) {
        startUpdateTimer()
        void checkForUpdate()
      }
      let listenersDisposed = false
      let stopUpdateProgress = () => {}
      void onDesktopUpdateProgress((progress) => state.patch({ updateProgress: progress }))
        .then((stop) => {
          if (listenersDisposed) stop()
          else stopUpdateProgress = stop
        })
        .catch(() => {
          void recordDiagnostic('vault_save', 'failed')
        })
      return () => {
        listenersDisposed = true
        systemDark?.removeEventListener('change', onScheme)
        stopUpdateProgress()
        stopUpdateTimer()
      }
    },
    showOnboardingIfNeeded() {
      const current = state.value()
      if (
        current.preferenceLoaded
        && vault.value().status.unlocked
        && !current.betaOnboardingDismissed
        && !current.betaOnboardingOpen
        && !current.pinSetupOpen
        && !current.changeMasterPasswordOpen
      ) {
        state.patch({ betaOnboardingOpen: true })
      }
    },
    dismissOnboarding,
    dismissSyncNotice,
    openSyncSettings() {
      dismissSyncNotice()
      state.patch({ settingsTab: 'sync' })
    },
    markRecoveryVerified,
    resetOnboarding() {
      resetOnboardingPreferences()
      state.patch({ betaOnboardingOpen: false, betaOnboardingDismissed: false, syncNoticeSeen: false, recoveryVerified: false })
    },
    openBackupsFromOnboarding() {
      dismissOnboarding()
      selection.patch({ activeView: 'backups' })
    },
    setTheme,
    cycleTheme() {
      setTheme(nextTheme(settings.value().theme))
    },
    async setSiteIconsEnabled(enabled: boolean) {
      if (state.value().siteIconsWorking) return
      state.patch({ siteIconsWorking: true })
      feedback.clearError()
      try {
        await runWebsiteIconsUpdate(enabled)
      } finally {
        state.patch({ siteIconsWorking: false })
      }
    },
    async confirmSiteIconsPresence() {
      const secret = state.value().siteIconsPresencePassword
      if (!secret || state.value().siteIconsWorking) return
      state.patch({ siteIconsWorking: true })
      feedback.clearError()
      try {
        await grantPresence(secret)
        state.patch({ siteIconsPresencePassword: '' })
        await runWebsiteIconsUpdate(true)
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ siteIconsWorking: false })
      }
    },
    cancelSiteIconsPresence() {
      state.patch({ siteIconsPresenceRequired: false, siteIconsPresencePassword: '', siteIconsWorking: false })
      feedback.clearError()
    },
    async clearWebsiteIcons() {
      if (state.value().websiteIconCacheWorking) return
      state.patch({ websiteIconCacheWorking: true })
      feedback.clearError()
      try {
        await clearCachedWebsiteIcons()
        state.patch({ websiteIconCache: emptyWebsiteIconCache })
        feedback.showNotice('Website icon cache cleared', 'Icons will be downloaded again only when the feature is enabled and the vault view needs them.')
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ websiteIconCacheWorking: false })
      }
    },
    setAutoLockMinutes(minutes: number) {
      settings.patch({ autoLockMinutes: minutes })
      storeAutoLock(minutes)
      void setNativeAutoLockMinutes(minutes).catch(() => feedback.setErrorMessage('Sesame could not apply the automatic lock setting.'))
      feedback.showNotice('Automatic lock updated', `Locks after ${minutes} ${minutes === 1 ? 'minute' : 'minutes'} of inactivity.`)
    },
    setClipboardClearSeconds(seconds: number) {
      settings.patch({ clipboardClearSeconds: seconds })
      storeClipboardClearSeconds(seconds)
      void Promise.resolve(setVaultClipboardClearSeconds(seconds))
        .then(() => feedback.showNotice('Clipboard timeout updated', `Copied values clear after ${seconds} seconds.`))
        .catch(() => feedback.setErrorMessage('Sesame could not apply the clipboard timeout to terminal copies. Choose it again to retry.'))
    },
    openPinSetup,
    closePinSetup() {
      if (state.value().pinWorking) return
      modal.close('pin-setup')
      state.patch({ pinSetupValue: '', pinSetupConfirm: '' })
      feedback.clearError()
      onPinSetupFinished()
    },
    savePin,
    togglePinUnlock,
    closePinRemoval,
    confirmPinRemoval,
    toggleHelloUnlock,
    async toggleTray() {
      if (state.value().trayWorking) return
      const next = !settings.value().keepInTray
      state.patch({ trayWorking: true })
      feedback.clearError()
      try {
        await setTrayEnabled(next)
        settings.patch({ keepInTray: next })
        storeKeepInTray(next)
        feedback.showNotice(next ? 'Tray enabled' : 'Tray disabled', next ? 'Closing the window keeps it in the tray.' : 'Closing the window quits the app.')
      } catch (error) {
        if (!next) {
          settings.patch({ keepInTray: false })
          storeKeepInTray(false)
        }
        feedback.setError(error)
      } finally {
        state.patch({ trayWorking: false })
      }
    },
    async updateQuickAccessShortcut(accelerator: string) {
      if (state.value().quickAccessShortcutWorking) return
      state.patch({ quickAccessShortcutWorking: true })
      feedback.clearError()
      try {
        await setQuickAccessShortcut(accelerator)
        settings.patch({ quickAccessShortcut: accelerator })
        storeQuickAccessShortcut(accelerator)
        feedback.showNotice('Shortcut updated', `Quick access now opens with ${accelerator}.`)
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ quickAccessShortcutWorking: false })
      }
    },
    refreshAutostartStatus,
    refreshRequirePasswordForSecrets,
    async toggleScreenCapture() {
      if (state.value().screenCaptureWorking) return
      const next = !state.value().screenCaptureAllowed
      state.patch({ screenCaptureWorking: true })
      feedback.clearError()
      try {
        await setScreenCaptureAllowed(next)
        screenCaptureToggles += 1
        state.patch({ screenCaptureAllowed: next, screenCaptureKnown: true })
        feedback.showNotice(next ? 'Screen capture allowed' : 'Screen capture blocked', next ? 'Screenshots, screen sharing and Windows Recall can now show Sesame. Turn this off after your support session.' : 'Windows will keep Sesame out of screenshots, screen sharing and Recall.')
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ screenCaptureWorking: false })
      }
    },
    async toggleRequirePasswordForSecrets() {
      const current = state.value()
      if (!current.requirePasswordForSecretsKnown || current.requirePasswordForSecretsWorking) return
      const turningOff = current.requirePasswordForSecrets
      feedback.clearError()
      if (!turningOff) {
        strictPresenceToggles += 1
        state.patch({ requirePasswordForSecretsWorking: true })
        try {
          await setRequirePasswordForSecrets(true)
          state.patch({ requirePasswordForSecrets: true, requirePasswordForSecretsKnown: true })
          feedback.showNotice('Extra password check enabled', 'Showing, copying or auto-typing a password or hidden field now needs your master password from the last two minutes.')
        } catch (error) {
          feedback.setError(error)
        } finally {
          state.patch({ requirePasswordForSecretsWorking: false })
        }
        return
      }
      strictPresenceToggles += 1
      presence.askForPassword('turn-off-strict-presence', async (masterPassword) => {
        strictPresenceToggles += 1
        state.patch({ requirePasswordForSecretsWorking: true })
        try {
          await setRequirePasswordForSecrets(false, masterPassword)
          state.patch({ requirePasswordForSecrets: false, requirePasswordForSecretsKnown: true })
          feedback.showNotice('Extra password check turned off', 'Sesame asks again after many reads in a short time.')
        } finally {
          state.patch({ requirePasswordForSecretsWorking: false })
        }
      })
    },
    async toggleAutostart() {
      if (state.value().autostartWorking) return
      const next = !state.value().autostartEnabled
      state.patch({ autostartWorking: true })
      feedback.clearError()
      try {
        await setAutostartEnabled(next)
        state.patch({ autostartEnabled: next })
        feedback.showNotice(next ? 'Starts with Windows' : 'Startup entry removed', next ? 'Sesame opens in the tray next time Windows starts, and stays locked until you unlock it.' : 'Sesame no longer opens automatically.')
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ autostartWorking: false })
      }
    },
    openChangeMasterPassword() {
      clearMasterPasswordState()
      modal.open({ kind: 'change-master-password' })
      feedback.clearError()
      void vaultKeyChangeReadiness()
        .then((ready) => state.patch({ vaultKeyChangeOffered: ready.syncOn, vaultKeyChangeBlocked: ready.blocked }))
        .catch(() => undefined)
    },
    cancelChangeMasterPassword() {
      const current = state.value()
      if (current.changingMasterPassword) return
      // The kit on screen is the only one that still opens this vault; cancel must not discard it.
      if (current.newRecoveryKit || current.passwordChangedBeforeKey) return
      if (current.stagedRecoveryKit) void dropStagedVaultKeyChange()
      modal.close('change-master-password')
      clearMasterPasswordState()
      feedback.clearError()
    },
    async verifyCurrentMasterPassword() {
      const current = state.value()
      if (current.changingMasterPassword || !current.currentMasterPassword) return
      state.patch({ changingMasterPassword: true })
      feedback.clearError()
      try {
        await grantPresence(current.currentMasterPassword)
        state.patch({ changeMasterPasswordStep: 'details' })
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ changingMasterPassword: false })
      }
    },
    useRecoveryKitForMasterPasswordChange() {
      if (state.value().changingMasterPassword) return
      feedback.clearError()
      state.patch({ currentMasterPassword: '', changeMasterPasswordStep: 'details' })
    },
    backToMasterPasswordCheck() {
      if (state.value().changingMasterPassword) return
      feedback.clearError()
      state.patch({ currentMasterPassword: '', currentRecoveryKit: '', changeMasterPasswordStep: 'verify' })
    },
    async saveChangedMasterPassword() {
      const current = state.value()
      if (current.changingMasterPassword) return
      if (!current.currentRecoveryKit.trim()) return feedback.setErrorMessage('Enter your recovery kit to change the master password.')
      if (current.newMasterPassword.length < 12) return feedback.setErrorMessage('Use a new master password with at least 12 characters.')
      if (current.newMasterPassword !== current.confirmNewMasterPassword) return feedback.setErrorMessage('Those new passwords do not match.')
      state.patch({ changingMasterPassword: true })
      feedback.clearError()
      if (current.alsoChangeVaultKey && current.vaultKeyChangeOffered && !current.vaultKeyChangeBlocked && current.currentMasterPassword) {
        try {
          state.patch({ stagedRecoveryKit: await stageVaultKeyChange(current.currentMasterPassword), stagedRecoveryConfirmed: false })
        } catch (error) {
          feedback.setError(error)
        } finally {
          state.patch({ changingMasterPassword: false })
        }
        return
      }
      try {
        const result = await changeMasterPassword(current.currentMasterPassword || null, current.currentRecoveryKit.trim().toUpperCase(), current.newMasterPassword)
        vault.patch({ status: await getVaultStatus() })
        state.patch({ currentMasterPassword: '', currentRecoveryKit: '', newMasterPassword: '', confirmNewMasterPassword: '', newRecoveryKit: result.recoveryKit, newBackupsRemaining: result.backupsRemaining ?? null, newKeyChanged: result.keyChanged !== false, recoveryReplacement: null })
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ changingMasterPassword: false })
      }
    },
    async loadRecoveryReplacement() {
      try {
        state.patch({ recoveryReplacement: await getRecoveryReplacementStatus() })
      } catch {
        state.patch({ recoveryReplacement: null })
      }
    },
    openRecoveryKitSettings() {
      state.patch({ settingsTab: 'security' })
    },
    requestNewRecoveryKitFromChange() {
      if (state.value().changingMasterPassword) return
      modal.close('change-master-password')
      clearMasterPasswordState()
      feedback.clearError()
      state.patch({ settingsTab: 'security', recoveryPresenceIntent: 'request-kit', recoveryPresencePassword: '' })
    },
    startRecoveryKitRequest() {
      feedback.clearError()
      state.patch({ recoveryPresenceIntent: 'request-kit', recoveryPresencePassword: '' })
    },
    startRecoveryKitIssue() {
      feedback.clearError()
      state.patch({ recoveryPresenceIntent: 'issue-kit', recoveryPresencePassword: '', recoveryPruneBackups: false })
    },
    cancelRecoveryPresence() {
      if (state.value().recoveryWorking) return
      feedback.clearError()
      state.patch({ recoveryPresenceIntent: null, recoveryPresencePassword: '', recoveryPruneBackups: false })
    },
    async confirmRecoveryPresence() {
      const current = state.value()
      if (current.recoveryWorking || !current.recoveryPresenceIntent || !current.recoveryPresencePassword) return
      state.patch({ recoveryWorking: true })
      feedback.clearError()
      try {
        await grantPresence(current.recoveryPresencePassword)
        if (current.recoveryPresenceIntent === 'request-kit') {
          const status = await requestRecoveryReplacement()
          state.patch({ recoveryReplacement: status, recoveryPresenceIntent: null, recoveryPresencePassword: '' })
          feedback.showNotice('New recovery kit requested', 'It will be ready in 72 hours. Sesame shows a warning until then.')
        } else {
          const result = await completeRecoveryReplacement(current.recoveryPresencePassword, current.recoveryPruneBackups)
          state.patch({
            issuedRecoveryKit: result.recoveryKit, issuedRecoveryConfirmed: false, issuedBackupsPruned: current.recoveryPruneBackups,
            issuedBackupsRemaining: result.backupsRemaining ?? null, issuedKeyChanged: result.keyChanged !== false, recoveryReplacement: { ready: false, timeConfirmed: true },
            recoveryPresenceIntent: null, recoveryPresencePassword: '', recoveryPruneBackups: false,
          })
          try {
            vault.patch({ status: await getVaultStatus() })
          } catch {
            vault.patch({ status: { ...vault.value().status, pinUnlockAvailable: false, helloUnlockAvailable: false } })
          }
        }
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ recoveryWorking: false })
      }
    },
    async cancelRecoveryKitRequest() {
      if (state.value().recoveryWorking) return
      state.patch({ recoveryWorking: true })
      feedback.clearError()
      try {
        await cancelRecoveryReplacement()
        state.patch({ recoveryReplacement: { ready: false, timeConfirmed: true } })
        feedback.showNotice('Recovery kit request cancelled', 'Your current recovery kit still works.')
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ recoveryWorking: false })
      }
    },
    finishIssuedRecoveryKit() {
      if (!state.value().issuedRecoveryConfirmed) return
      state.patch({ issuedRecoveryKit: '', issuedRecoveryConfirmed: false, issuedBackupsPruned: false, issuedBackupsRemaining: null })
      feedback.showNotice('New recovery kit saved', 'Your old recovery kit no longer opens this vault.')
    },
    async confirmStagedRecoveryKit() {
      const current = state.value()
      if (current.changingMasterPassword || !current.stagedRecoveryKit || !current.stagedRecoveryConfirmed || current.passwordChangedBeforeKey) return
      state.patch({ changingMasterPassword: true })
      feedback.clearError()
      try {
        const result = await changeMasterPasswordBeforeKeyChange(current.currentMasterPassword, current.currentRecoveryKit.trim().toUpperCase(), current.newMasterPassword, current.stagedRecoveryKit)
        state.patch({ currentMasterPassword: '', currentRecoveryKit: '', newBackupsRemaining: result.backupsRemaining ?? null, passwordChangedBeforeKey: true, recoveryReplacement: null })
      } catch (error) {
        feedback.setError(error)
        state.patch({ changingMasterPassword: false })
        return
      }
      try {
        vault.patch({ status: await getVaultStatus() })
      } catch {
        vault.patch({ status: { ...vault.value().status, pinUnlockAvailable: false, helloUnlockAvailable: false } })
      }
      state.patch({ changingMasterPassword: false })
      await runVaultKeyChange()
    },
    retryVaultKeyChange: runVaultKeyChange,
    finishPasswordAndKeyChange() {
      const current = state.value()
      if (current.changingMasterPassword || !current.passwordChangedBeforeKey || !current.vaultKeyChange) return
      const changed = current.vaultKeyChange === 'changed'
      if (!changed) void dropStagedVaultKeyChange()
      modal.close('change-master-password')
      clearMasterPasswordState()
      if (changed) feedback.showNotice('Master password and vault key changed', 'Your other devices get the new key the next time they sync. PIN and Windows Hello unlock can be enabled again in Settings.')
      else feedback.showNotice('Master password changed', 'The vault key did not change. You can change it in Sync, which makes a new recovery kit.')
    },
    finishMasterPasswordChange() {
      if (!state.value().newRecoveryConfirmed) return
      modal.close('change-master-password')
      clearMasterPasswordState()
      feedback.showNotice('Master password changed', 'Your vault has a new encryption key and recovery kit. PIN and Windows Hello unlock can be enabled again in Settings.')
    },
    async repairBrowserIntegration() {
      state.patch({ browserIntegrationWorking: true })
      feedback.clearError()
      try {
        const result = await repairBrowserConnection()
        state.patch({ browserIntegration: result })
        if (result.ready) feedback.showNotice('Desktop browser connection repaired', 'The native connection is registered. This does not confirm that the browser extension is installed.')
        else {
          feedback.setErrorMessage(browserIntegrationMessage(result))
          const code = result.code === 'hostMissing' ? 'registration_host_missing'
            : result.code === 'manifestMissing' ? 'registration_manifest_failed'
              : result.code === 'registrationMissing' ? 'registration_registry_failed' : 'registration_unsupported'
          void recordDiagnostic('browser_host', code)
        }
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ browserIntegrationWorking: false })
      }
    },
    connectService(code: string) {
      feedback.clearError()
      presence.askForPassword('link-account', async (masterPassword) => {
        state.patch({ serviceWorking: true })
        try {
          const connection = await linkDesktopService(code, masterPassword)
          applyServiceConnection(connection)
          forgetLateResult()
          feedback.showNotice('Desktop connected', linkedText(connection, false))
        } finally {
          state.patch({ serviceWorking: false })
        }
      })
    },
    async inspectServer(input: string): Promise<ServerInspection | null> {
      state.patch({ serviceWorking: true })
      feedback.clearError()
      try {
        return await inspectCustomServer(input)
      } catch (error) {
        feedback.setError(error)
        return null
      } finally {
        state.patch({ serviceWorking: false })
      }
    },
    connectServer(input: string, code: string, fingerprint: string): Promise<boolean> {
      feedback.clearError()
      return new Promise<boolean>((resolve) => {
        presence.askForPassword('link-server', async (masterPassword) => {
          state.patch({ serviceWorking: true })
          try {
            const connection = await linkCustomServer(input, code, fingerprint, masterPassword)
            applyServiceConnection(connection)
            forgetLateResult()
            feedback.showNotice('Server connected', linkedText(connection, true))
            resolve(true)
          } finally {
            state.patch({ serviceWorking: false })
          }
        })
      })
    },
    unlinkService() {
      feedback.clearError()
      presence.askForPassword('disconnect-service', async (masterPassword) => {
        state.patch({ serviceWorking: true })
        try {
          const ownServer = Boolean(state.value().serviceConnection.serverAddress)
          const outcome = await disconnectService(masterPassword)
          applyServiceConnection(emptyService)
          forgetLateResult()
          if (outcome?.revokedOnServer === false) {
            feedback.setErrorMessage(`This desktop is disconnected, but Sesame couldn't tell the server, so it may still list this device. ${ownServer ? 'Revoke it in the server console.' : 'Revoke it in your Sesame account.'}`)
          } else {
            feedback.showNotice('Desktop disconnected', 'The account connection was removed from this device. Your vault is unchanged.')
          }
        } finally {
          state.patch({ serviceWorking: false })
        }
      })
    },
    async exportLocalDiagnostics() {
      state.patch({ diagnosticWorking: true })
      try {
        const fileName = await exportDiagnostics()
        if (fileName) feedback.showNotice('Diagnostics exported', `${fileName} contains event categories only. Review it before sharing.`)
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ diagnosticWorking: false })
        void refreshDiagnosticStatus()
      }
    },
    async clearLocalDiagnostics() {
      state.patch({ diagnosticWorking: true })
      try {
        await clearDiagnostics()
        state.patch({ diagnosticStatus: emptyDiagnostics })
        feedback.showNotice('Diagnostics cleared', 'The diagnostic log was removed.')
      } catch (error) {
        feedback.setError(error)
      } finally {
        state.patch({ diagnosticWorking: false })
      }
    },
    clearSecrets() {
      modal.closeAll()
      state.patch({
        pinSetupValue: '', pinSetupConfirm: '', pinWorking: false, helloWorking: false,
        removePinPassword: '', removePinKit: '',
        siteIconsWorking: false, siteIconsPresenceRequired: false, siteIconsPresencePassword: '',
        changeMasterPasswordStep: 'verify', currentMasterPassword: '', currentRecoveryKit: '', newMasterPassword: '',
        confirmNewMasterPassword: '', newRecoveryKit: '', newRecoveryConfirmed: false,
        changingMasterPassword: false,
        recoveryPresenceIntent: null, recoveryPresencePassword: '', recoveryPruneBackups: false, recoveryWorking: false,
        issuedRecoveryKit: '', issuedRecoveryConfirmed: false, issuedBackupsPruned: false, issuedBackupsRemaining: null, recoveryReplacement: null,
      })
    },
  }
}

export function linkedText(connection: ServiceConnectionStatus, ownServer: boolean): string {
  if (ownServer) return connection.syncAvailable ? 'Paired with your server. You can set up Sync now.' : "Paired with your server. Sync is off on this server."
  return connection.syncAvailable ? 'Linked to your Sesame account.' : "Linked to your Sesame account. Sync isn't available yet."

}
