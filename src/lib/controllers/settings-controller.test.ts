/* @vitest-environment jsdom */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ServiceConnectionStatus } from '../types'
import { createAppStores } from '../stores/app-stores'
import { createFeedbackController } from './feedback-controller'
import { createModalController } from './modal-controller'
import { createPresenceController } from './presence-controller'
import { createSettingsController, linkedText } from './settings-controller'
import * as diagnostics from '../diagnostics-report'

const vaultApi = vi.hoisted(() => ({
  cancelRecoveryReplacement: vi.fn(),
  changeMasterPassword: vi.fn(),
  changeMasterPasswordBeforeKeyChange: vi.fn(),
  dropStagedVaultKeyChange: vi.fn(),
  runStagedVaultKeyChange: vi.fn(),
  stageVaultKeyChange: vi.fn(),
  vaultKeyChangeReadiness: vi.fn(),
  completeRecoveryReplacement: vi.fn(),
  getRecoveryReplacementStatus: vi.fn(),
  requestRecoveryReplacement: vi.fn(),
  checkDesktopUpdate: vi.fn(),
  clearDiagnostics: vi.fn(),
  clearWebsiteIconCache: vi.fn(),
  disableWindowsHello: vi.fn(),
  disconnectService: vi.fn(),
  downloadAndInstallDesktopUpdate: vi.fn(),
  enableWindowsHello: vi.fn(),
  exportDiagnostics: vi.fn(),
  getAutostartEnabled: vi.fn(),
  getBrowserIntegrationStatus: vi.fn(),
  getDiagnosticStatus: vi.fn(),
  getRequirePasswordForSecrets: vi.fn(),
  getScreenCaptureAllowed: vi.fn(),
  getServiceConnectionStatus: vi.fn(),
  getServiceAccount: vi.fn(),
  openSesamePage: vi.fn(),
  getVaultStatus: vi.fn(),
  getWebsiteIconCacheStatus: vi.fn(),
  getWebsiteIconsEnabled: vi.fn(),
  grantPresence: vi.fn(),
  inspectCustomServer: vi.fn(),
  linkCustomServer: vi.fn(),
  linkDesktopService: vi.fn(),
  onDesktopUpdateProgress: vi.fn(),
  recordDiagnostic: vi.fn(),
  removeUnlockPin: vi.fn(),
  repairBrowserIntegration: vi.fn(),
  setAutostartEnabled: vi.fn(),
  setClipboardClearSeconds: vi.fn(),
  setNativeAutoLockMinutes: vi.fn(),
  setQuickAccessShortcut: vi.fn(),
  setRequirePasswordForSecrets: vi.fn(),
  setScreenCaptureAllowed: vi.fn(),
  setTrayEnabled: vi.fn(),
  getPlatformCapabilities: vi.fn(),
  setUnlockPin: vi.fn(),
  setWebsiteIconsEnabled: vi.fn(),
}))

vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }))
vi.mock('../vault', () => ({
  previewMode: false,
  PRESENCE_REQUIRED: 'presenceRequired',
  ...vaultApi,
}))

const EMPTY_DIAGNOSTICS = { exists: false, eventCount: 0, errorCount: 0, sizeBytes: 0, localOnly: true, byOperation: [], byCode: [], recent: [] }
const EMPTY_CACHE = { entryCount: 0, iconCount: 0, sizeBytes: 0 }
const EMPTY_SERVICE = { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }

function harness() {
  const stores = createAppStores()
  const feedback = createFeedbackController()
  const modal = createModalController({ stores, feedback })
  const presence = createPresenceController()
  const controller = createSettingsController({ stores, feedback, modal, presence, onPinSetupFinished: vi.fn() })
  return { stores, feedback, controller, presence, modal }
}

beforeEach(() => {
  vi.clearAllMocks()
  vaultApi.vaultKeyChangeReadiness.mockResolvedValue({ syncOn: false, blocked: '' })
  vaultApi.dropStagedVaultKeyChange.mockResolvedValue(undefined)
  localStorage.clear()
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: vi.fn().mockReturnValue({ matches: false, addEventListener: vi.fn(), removeEventListener: vi.fn() }),
  })
  vaultApi.getDiagnosticStatus.mockResolvedValue(EMPTY_DIAGNOSTICS)
  vaultApi.getWebsiteIconCacheStatus.mockResolvedValue(EMPTY_CACHE)
  vaultApi.getServiceConnectionStatus.mockResolvedValue(EMPTY_SERVICE)
  vaultApi.getBrowserIntegrationStatus.mockResolvedValue({ ready: true })
  vaultApi.getAutostartEnabled.mockResolvedValue(false)
  vaultApi.getWebsiteIconsEnabled.mockResolvedValue(false)
  vaultApi.getScreenCaptureAllowed.mockResolvedValue(false)
  vaultApi.getRequirePasswordForSecrets.mockResolvedValue(false)
  vaultApi.onDesktopUpdateProgress.mockResolvedValue(() => {})
  vaultApi.recordDiagnostic.mockResolvedValue(undefined)
  vaultApi.setTrayEnabled.mockResolvedValue(undefined)
  vaultApi.setNativeAutoLockMinutes.mockResolvedValue(undefined)
  vaultApi.setQuickAccessShortcut.mockResolvedValue(undefined)
  vaultApi.checkDesktopUpdate.mockResolvedValue({ available: false, reached: true, supported: true, freshness: { state: 'confirmed', at: 1 } })
})

const PASSWORD = 'fictional master password'

async function typePassword(presence: ReturnType<typeof createPresenceController>) {
  expect(presence.state.value().open).toBe(true)
  presence.state.patch({ secret: PASSWORD })
  await presence.confirm()
}

describe('website icon opt-in presence', () => {
  it('asks for the master password when an enable is refused', async () => {
    const { stores, controller, feedback } = harness()
    vaultApi.setWebsiteIconsEnabled.mockRejectedValue(new Error('presenceRequired'))

    await controller.setSiteIconsEnabled(true)

    expect(vaultApi.setWebsiteIconsEnabled).toHaveBeenCalledWith(true)
    expect(controller.state.value().siteIconsPresenceRequired).toBe(true)
    expect(stores.settings.value().siteIconsEnabled).toBe(false)
    expect(feedback.state.value().errorMessage).toBe('Confirm your master password before Sesame turns on website icons.')
  })

  it('grants presence and retries the enable once', async () => {
    const { stores, controller } = harness()
    vaultApi.setWebsiteIconsEnabled
      .mockRejectedValueOnce(new Error('presenceRequired'))
      .mockResolvedValueOnce(undefined)
    await controller.setSiteIconsEnabled(true)

    controller.state.patch({ siteIconsPresencePassword: 'fictional master password' })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.confirmSiteIconsPresence()

    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password')
    expect(vaultApi.setWebsiteIconsEnabled).toHaveBeenCalledTimes(2)
    expect(vaultApi.setWebsiteIconsEnabled).toHaveBeenLastCalledWith(true)
    expect(stores.settings.value().siteIconsEnabled).toBe(true)
    expect(localStorage.getItem('sesame-site-icons')).toBe('enabled')
    expect(controller.state.value()).toMatchObject({ siteIconsPresenceRequired: false, siteIconsPresencePassword: '' })
  })

  it('keeps the prompt open and reports a wrong master password', async () => {
    const { controller, feedback } = harness()
    vaultApi.setWebsiteIconsEnabled.mockRejectedValue(new Error('presenceRequired'))
    await controller.setSiteIconsEnabled(true)
    controller.state.patch({ siteIconsPresencePassword: 'fictional wrong password' })
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password does not open this vault.'))

    await controller.confirmSiteIconsPresence()

    expect(feedback.state.value().errorMessage).toBe('That master password does not open this vault.')
    expect(controller.state.value().siteIconsPresenceRequired).toBe(true)
    expect(vaultApi.setWebsiteIconsEnabled).toHaveBeenCalledTimes(1)
  })

  it('disables without presence', async () => {
    const { stores, controller } = harness()
    stores.settings.patch({ siteIconsEnabled: true })
    vaultApi.setWebsiteIconsEnabled.mockResolvedValue(undefined)

    await controller.setSiteIconsEnabled(false)

    expect(vaultApi.setWebsiteIconsEnabled).toHaveBeenCalledWith(false)
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(stores.settings.value().siteIconsEnabled).toBe(false)
    expect(controller.state.value().siteIconsPresenceRequired).toBe(false)
  })
})

describe('website icon opt-in on startup', () => {
  it('turns a stale local preference off instead of enabling without presence', async () => {
    localStorage.setItem('sesame-site-icons', 'enabled')
    const { stores, controller, feedback } = harness()
    vaultApi.getWebsiteIconsEnabled.mockResolvedValue(null)

    controller.start()

    await vi.waitFor(() => expect(stores.settings.value().siteIconsEnabled).toBe(false))
    expect(vaultApi.setWebsiteIconsEnabled).not.toHaveBeenCalled()
    expect(localStorage.getItem('sesame-site-icons')).toBe('disabled')
    expect(feedback.state.value().notice?.title).toBe('Website icons are off')
  })

  it('adopts an already persisted native opt-in', async () => {
    const { stores, controller } = harness()
    vaultApi.getWebsiteIconsEnabled.mockResolvedValue(true)

    controller.start()

    await vi.waitFor(() => expect(stores.settings.value().siteIconsEnabled).toBe(true))
    expect(localStorage.getItem('sesame-site-icons')).toBe('enabled')
    expect(vaultApi.setWebsiteIconsEnabled).not.toHaveBeenCalled()
  })
})

describe('applying the tray and shortcut on startup', () => {
  it('shows close as quitting when turning the tray off fails, since the host already quits on close', async () => {
    const { controller, stores, feedback } = harness()
    stores.settings.patch({ keepInTray: true })
    vaultApi.setTrayEnabled.mockRejectedValue(new Error('Sesame could not change the tray.'))

    await controller.toggleTray()

    expect(stores.settings.value().keepInTray).toBe(false)
    expect(localStorage.getItem('sesame-keep-in-tray')).toBe('disabled')
    expect(feedback.state.value().errorMessage).toBe('Sesame could not change the tray.')
  })

  it('leaves close to tray off when turning the tray on fails', async () => {
    const { controller, stores } = harness()
    stores.settings.patch({ keepInTray: false })
    vaultApi.setTrayEnabled.mockRejectedValue(new Error('Sesame could not find its tray icon.'))

    await controller.toggleTray()

    expect(stores.settings.value().keepInTray).toBe(false)
    expect(localStorage.getItem('sesame-keep-in-tray')).toBeNull()
  })

  it('says closing quits when the tray icon cannot be shown and shows the tray switch off for this session', async () => {
    const { controller, stores, feedback } = harness()
    localStorage.setItem('sesame-keep-in-tray', 'enabled')
    vaultApi.setTrayEnabled.mockRejectedValue(new Error('Sesame could not find its tray icon.'))

    controller.start()

    await vi.waitFor(() => expect(feedback.state.value().errorMessage).toBe("The tray icon isn't available, so closing the window quits Sesame."))
    expect(stores.settings.value().keepInTray).toBe(false)
    expect(localStorage.getItem('sesame-keep-in-tray')).toBe('enabled')
  })

  it('reports a shortcut that failed where shortcuts work', async () => {
    const { controller, feedback } = harness()
    vaultApi.getPlatformCapabilities.mockResolvedValue({ quickAccessShortcut: true })
    vaultApi.setQuickAccessShortcut.mockRejectedValue(new Error('Sesame could not use that combination. Another program may already use it.'))

    controller.start()

    await vi.waitFor(() => expect(feedback.state.value().errorMessage).toBe("The quick access shortcut didn't work. Sesame could not use that combination. Another program may already use it."))
  })

  it('stays quiet where the session has no global shortcuts', async () => {
    const { controller, feedback } = harness()
    vaultApi.getPlatformCapabilities.mockResolvedValue({ quickAccessShortcut: false })
    vaultApi.setQuickAccessShortcut.mockRejectedValue(new Error('This desktop session does not support a global shortcut.'))

    controller.start()

    await vi.waitFor(() => expect(vaultApi.getPlatformCapabilities).toHaveBeenCalled())
    await Promise.resolve()
    expect(feedback.state.value().errorMessage).toBe('')
  })
})

describe('master password change', () => {
  const KIT = 'F9K4P-7XQ2M-T6V8C-H3R5W-J8L2N'

  function openChange() {
    const h = harness()
    h.controller.openChangeMasterPassword()
    return h
  }

  it('checks the current password before it asks for the recovery kit', async () => {
    const { controller, feedback } = openChange()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.state.patch({ currentMasterPassword: 'fictional current password' })

    await controller.verifyCurrentMasterPassword()

    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional current password')
    expect(controller.state.value().changeMasterPasswordStep).toBe('details')
    expect(feedback.state.value().errorMessage).toBe('')
  })

  it('stays on the first step when the current password is wrong', async () => {
    const { controller, feedback } = openChange()
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password is not correct.'))
    controller.state.patch({ currentMasterPassword: 'fictional wrong password' })

    await controller.verifyCurrentMasterPassword()

    expect(controller.state.value().changeMasterPasswordStep).toBe('verify')
    expect(feedback.state.value().errorMessage).toContain('not correct')
  })

  it('sends the current password and the recovery kit with the new password', async () => {
    const { controller } = openChange()
    vaultApi.changeMasterPassword.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 0 })
    vaultApi.getVaultStatus.mockResolvedValue({})
    controller.state.patch({ changeMasterPasswordStep: 'details', currentMasterPassword: 'fictional current password', currentRecoveryKit: ` ${KIT.toLowerCase()} `, newMasterPassword: 'fictional new password', confirmNewMasterPassword: 'fictional new password' })

    await controller.saveChangedMasterPassword()

    expect(vaultApi.changeMasterPassword).toHaveBeenCalledWith('fictional current password', KIT, 'fictional new password')
    expect(controller.state.value().currentRecoveryKit).toBe('')
    expect(controller.state.value().newRecoveryKit).toBe('FICTI-ONALN-EWKIT-AAAAA-BBBBB')
  })

  it('remembers when Sync kept the vault key through a password change', async () => {
    const { controller } = openChange()
    vaultApi.changeMasterPassword.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 0, keyChanged: false })
    vaultApi.getVaultStatus.mockResolvedValue({})
    controller.state.patch({ changeMasterPasswordStep: 'details', currentMasterPassword: 'fictional current password', currentRecoveryKit: KIT, newMasterPassword: 'fictional new password', confirmNewMasterPassword: 'fictional new password' })

    await controller.saveChangedMasterPassword()

    expect(controller.state.value().newKeyChanged).toBe(false)
  })

  describe('with the vault key change ticked', () => {
    const STAGED = 'FICTI-ONALS-TAGED-KITAA-BBBBB'
    const NEW = 'fictional new password'

    async function ticked() {
      vaultApi.vaultKeyChangeReadiness.mockResolvedValue({ syncOn: true, blocked: '' })
      const h = openChange()
      await Promise.resolve()
      await Promise.resolve()
      expect(h.controller.state.value().vaultKeyChangeOffered).toBe(true)
      vaultApi.stageVaultKeyChange.mockResolvedValue(STAGED)
      vaultApi.getVaultStatus.mockResolvedValue({})
      h.controller.state.patch({ changeMasterPasswordStep: 'details', alsoChangeVaultKey: true, currentMasterPassword: 'fictional current password', currentRecoveryKit: KIT, newMasterPassword: NEW, confirmNewMasterPassword: NEW })
      return h
    }

    it('shows the new kit first and changes nothing until it is confirmed', async () => {
      const { controller } = await ticked()

      await controller.saveChangedMasterPassword()

      expect(vaultApi.stageVaultKeyChange).toHaveBeenCalledWith('fictional current password')
      expect(controller.state.value().stagedRecoveryKit).toBe(STAGED)
      expect(vaultApi.changeMasterPassword).not.toHaveBeenCalled()
      expect(vaultApi.changeMasterPasswordBeforeKeyChange).not.toHaveBeenCalled()
      await controller.confirmStagedRecoveryKit()
      expect(vaultApi.changeMasterPasswordBeforeKeyChange).not.toHaveBeenCalled()
    })

    it('goes on to the vault key change when the status refresh fails after the password changed', async () => {
      const { controller } = await ticked()
      vaultApi.changeMasterPasswordBeforeKeyChange.mockResolvedValue({ recoveryKit: STAGED, backupsRemaining: 0, keyChanged: false })
      vaultApi.runStagedVaultKeyChange.mockResolvedValue(undefined)
      await controller.saveChangedMasterPassword()
      controller.state.patch({ stagedRecoveryConfirmed: true })
      vaultApi.getVaultStatus.mockRejectedValueOnce(new Error('Sesame could not read the vault status.'))

      await controller.confirmStagedRecoveryKit()

      expect(controller.state.value().passwordChangedBeforeKey).toBe(true)
      expect(controller.state.value().currentMasterPassword).toBe('')
      expect(vaultApi.runStagedVaultKeyChange).toHaveBeenCalledWith(NEW, STAGED)
      expect(controller.state.value().vaultKeyChange).toBe('changed')
      await controller.confirmStagedRecoveryKit()
      expect(vaultApi.changeMasterPasswordBeforeKeyChange).toHaveBeenCalledTimes(1)
    })

    it('changes the password with the staged kit and then the vault key with the new password', async () => {
      const { controller, feedback, modal } = await ticked()
      vaultApi.changeMasterPasswordBeforeKeyChange.mockResolvedValue({ recoveryKit: STAGED, backupsRemaining: 0, keyChanged: false })
      vaultApi.runStagedVaultKeyChange.mockResolvedValue(undefined)
      await controller.saveChangedMasterPassword()
      controller.state.patch({ stagedRecoveryConfirmed: true })

      await controller.confirmStagedRecoveryKit()

      expect(vaultApi.changeMasterPasswordBeforeKeyChange).toHaveBeenCalledWith('fictional current password', KIT, NEW, STAGED)
      expect(vaultApi.runStagedVaultKeyChange).toHaveBeenCalledWith(NEW, STAGED)
      expect(vaultApi.changeMasterPasswordBeforeKeyChange.mock.invocationCallOrder[0]).toBeLessThan(vaultApi.runStagedVaultKeyChange.mock.invocationCallOrder[0])
      expect(controller.state.value().vaultKeyChange).toBe('changed')
      expect(controller.state.value().newMasterPassword).toBe('')
      controller.finishPasswordAndKeyChange()
      expect(modal.state.value().active).toBeNull()
      expect(feedback.state.value().notice?.title).toBe('Master password and vault key changed')
      expect(vaultApi.dropStagedVaultKeyChange).not.toHaveBeenCalled()
    })

    it('keeps the new password for another try when the vault key change is refused', async () => {
      const { controller, feedback } = await ticked()
      vaultApi.changeMasterPasswordBeforeKeyChange.mockResolvedValue({ recoveryKit: STAGED, backupsRemaining: 0, keyChanged: false })
      vaultApi.runStagedVaultKeyChange.mockRejectedValueOnce(new Error('Every device must have the newer key before the vault key can be changed.'))
      await controller.saveChangedMasterPassword()
      controller.state.patch({ stagedRecoveryConfirmed: true })
      await controller.confirmStagedRecoveryKit()

      expect(controller.state.value().vaultKeyChange).toBe('failed')
      expect(controller.state.value().vaultKeyChangeError).toBe('Every device must have the newer key before the vault key can be changed.')
      controller.cancelChangeMasterPassword()
      expect(controller.state.value().passwordChangedBeforeKey).toBe(true)

      vaultApi.runStagedVaultKeyChange.mockResolvedValueOnce(undefined)
      await controller.retryVaultKeyChange()
      expect(vaultApi.runStagedVaultKeyChange).toHaveBeenLastCalledWith(NEW, STAGED)
      expect(vaultApi.changeMasterPasswordBeforeKeyChange).toHaveBeenCalledTimes(1)
      expect(controller.state.value().vaultKeyChange).toBe('changed')
      expect(feedback.state.value().errorMessage).toBe('')
    })

    it('drops the staged key change when the window closes after a failed key change', async () => {
      const { controller, feedback } = await ticked()
      vaultApi.changeMasterPasswordBeforeKeyChange.mockResolvedValue({ recoveryKit: STAGED, backupsRemaining: 0, keyChanged: false })
      vaultApi.runStagedVaultKeyChange.mockRejectedValue(new Error('Sesame could not reach the Sync server.'))
      await controller.saveChangedMasterPassword()
      controller.state.patch({ stagedRecoveryConfirmed: true })
      await controller.confirmStagedRecoveryKit()

      controller.finishPasswordAndKeyChange()

      expect(vaultApi.dropStagedVaultKeyChange).toHaveBeenCalledTimes(1)
      expect(feedback.state.value().notice?.title).toBe('Master password changed')
      expect(controller.state.value().newMasterPassword).toBe('')
    })

    it('drops the staged key change and changes nothing when the kit step is cancelled', async () => {
      const { controller } = await ticked()
      await controller.saveChangedMasterPassword()

      controller.cancelChangeMasterPassword()

      expect(vaultApi.dropStagedVaultKeyChange).toHaveBeenCalledTimes(1)
      expect(vaultApi.changeMasterPasswordBeforeKeyChange).not.toHaveBeenCalled()
      expect(controller.state.value().stagedRecoveryKit).toBe('')
    })

    it('leaves the vault key alone when the password change is refused', async () => {
      const { controller, feedback } = await ticked()
      vaultApi.changeMasterPasswordBeforeKeyChange.mockRejectedValue(new Error('That recovery kit is not correct.'))
      await controller.saveChangedMasterPassword()
      controller.state.patch({ stagedRecoveryConfirmed: true })

      await controller.confirmStagedRecoveryKit()

      expect(vaultApi.runStagedVaultKeyChange).not.toHaveBeenCalled()
      expect(controller.state.value().passwordChangedBeforeKey).toBe(false)
      expect(feedback.state.value().errorMessage).toBe('That recovery kit is not correct.')
    })

    it('changes only the password when the box is not ticked or the key change is blocked', async () => {
      const { controller } = await ticked()
      vaultApi.changeMasterPassword.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 0, keyChanged: false })
      controller.state.patch({ vaultKeyChangeBlocked: 'Sesame could not reach the Sync server, so it cannot change the vault key now.' })

      await controller.saveChangedMasterPassword()

      expect(vaultApi.stageVaultKeyChange).not.toHaveBeenCalled()
      expect(vaultApi.changeMasterPassword).toHaveBeenCalledWith('fictional current password', KIT, NEW)
    })
  })

  it('resets a forgotten password with the recovery kit alone', async () => {
    const { controller } = openChange()
    vaultApi.changeMasterPassword.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 0 })
    vaultApi.getVaultStatus.mockResolvedValue({})
    controller.useRecoveryKitForMasterPasswordChange()
    expect(controller.state.value().changeMasterPasswordStep).toBe('details')
    controller.state.patch({ currentRecoveryKit: KIT, newMasterPassword: 'fictional new password', confirmNewMasterPassword: 'fictional new password' })

    await controller.saveChangedMasterPassword()

    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.changeMasterPassword).toHaveBeenCalledWith(null, KIT, 'fictional new password')
  })

  it('does not send a change without the recovery kit', async () => {
    const { controller, feedback } = openChange()
    controller.state.patch({ changeMasterPasswordStep: 'details', currentMasterPassword: 'fictional current password', currentRecoveryKit: '   ', newMasterPassword: 'fictional new password', confirmNewMasterPassword: 'fictional new password' })

    await controller.saveChangedMasterPassword()

    expect(vaultApi.changeMasterPassword).not.toHaveBeenCalled()
    expect(feedback.state.value().errorMessage).toContain('recovery kit')
  })
})

describe('recovery kit replacement', () => {
  it('requests a new kit only after the master password is confirmed', async () => {
    const { controller } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.requestRecoveryReplacement.mockResolvedValue({ requestedAt: 1_700_000_000, availableAt: 1_700_259_200, ready: false, timeConfirmed: true })
    controller.startRecoveryKitRequest()
    controller.state.patch({ recoveryPresencePassword: 'fictional master password' })

    await controller.confirmRecoveryPresence()

    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password')
    expect(vaultApi.requestRecoveryReplacement).toHaveBeenCalledTimes(1)
    expect(controller.state.value().recoveryReplacement?.requestedAt).toBe(1_700_000_000)
    expect(controller.state.value().recoveryPresenceIntent).toBeNull()
    expect(controller.state.value().recoveryPresencePassword).toBe('')
  })

  it('does not request a kit when the master password is wrong', async () => {
    const { controller, feedback } = harness()
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password is not correct.'))
    controller.startRecoveryKitRequest()
    controller.state.patch({ recoveryPresencePassword: 'fictional wrong password' })

    await controller.confirmRecoveryPresence()

    expect(vaultApi.requestRecoveryReplacement).not.toHaveBeenCalled()
    expect(controller.state.value().recoveryPresenceIntent).toBe('request-kit')
    expect(feedback.state.value().errorMessage).toContain('not correct')
  })

  it('shows the issued kit and clears it only after it is saved', async () => {
    const { controller } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValue({ exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false })
    vaultApi.completeRecoveryReplacement.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB' })
    controller.startRecoveryKitIssue()
    controller.state.patch({ recoveryPresencePassword: 'fictional master password' })

    await controller.confirmRecoveryPresence()
    expect(controller.state.value().issuedRecoveryKit).toBe('FICTI-ONALN-EWKIT-AAAAA-BBBBB')

    controller.finishIssuedRecoveryKit()
    expect(controller.state.value().issuedRecoveryKit).toBe('FICTI-ONALN-EWKIT-AAAAA-BBBBB')
    controller.state.patch({ issuedRecoveryConfirmed: true })
    controller.finishIssuedRecoveryKit()
    expect(controller.state.value().issuedRecoveryKit).toBe('')
  })

  it('sends the master password with the issue request and keeps backups unless asked', async () => {
    const { controller } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValue({ exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false })
    vaultApi.completeRecoveryReplacement.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB' })
    controller.startRecoveryKitIssue()
    controller.state.patch({ recoveryPresencePassword: 'fictional master password' })

    await controller.confirmRecoveryPresence()

    expect(vaultApi.completeRecoveryReplacement).toHaveBeenCalledWith('fictional master password', false)
    expect(controller.state.value().issuedBackupsPruned).toBe(false)
    expect(controller.state.value().recoveryPresencePassword).toBe('')
  })

  it('remembers when Sync kept the vault key through a recovery kit replacement', async () => {
    const { controller } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValue({ exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false })
    vaultApi.completeRecoveryReplacement.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', keyChanged: false })
    controller.startRecoveryKitIssue()
    controller.state.patch({ recoveryPresencePassword: 'fictional master password' })

    await controller.confirmRecoveryPresence()

    expect(controller.state.value().issuedKeyChanged).toBe(false)
  })

  it('asks the core to delete local backups when the box is checked and reports what remains', async () => {
    const { controller } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValue({ exists: true, unlocked: true, preview: false, pinUnlockAvailable: false, helloUnlockAvailable: false, onboardingRequired: false })
    vaultApi.completeRecoveryReplacement.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB', backupsRemaining: 2 })
    controller.startRecoveryKitIssue()
    controller.state.patch({ recoveryPresencePassword: 'fictional master password', recoveryPruneBackups: true })

    await controller.confirmRecoveryPresence()

    expect(vaultApi.completeRecoveryReplacement).toHaveBeenCalledWith('fictional master password', true)
    expect(controller.state.value().issuedBackupsPruned).toBe(true)
    expect(controller.state.value().issuedBackupsRemaining).toBe(2)
    expect(controller.state.value().recoveryPruneBackups).toBe(false)
  })

  it('keeps the issued kit on screen when the status refresh fails afterwards', async () => {
    const { controller, feedback } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockRejectedValue(new Error('status unavailable'))
    vaultApi.completeRecoveryReplacement.mockResolvedValue({ recoveryKit: 'FICTI-ONALN-EWKIT-AAAAA-BBBBB' })
    controller.startRecoveryKitIssue()
    controller.state.patch({ recoveryPresencePassword: 'fictional master password' })

    await controller.confirmRecoveryPresence()

    expect(controller.state.value().issuedRecoveryKit).toBe('FICTI-ONALN-EWKIT-AAAAA-BBBBB')
    expect(feedback.state.value().errorMessage).toBe('')
  })

  it('shows no kit when the core refuses the master password', async () => {
    const { controller, feedback } = harness()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    vaultApi.completeRecoveryReplacement.mockRejectedValue(new Error('Your current master password is not correct.'))
    controller.startRecoveryKitIssue()
    controller.state.patch({ recoveryPresencePassword: 'fictional wrong password' })

    await controller.confirmRecoveryPresence()

    expect(controller.state.value().issuedRecoveryKit).toBe('')
    expect(controller.state.value().recoveryPresenceIntent).toBe('issue-kit')
    expect(feedback.state.value().errorMessage).toContain('not correct')
  })

  it('cancels a pending request without a password', async () => {
    const { controller } = harness()
    vaultApi.cancelRecoveryReplacement.mockResolvedValue(undefined)
    controller.state.patch({ recoveryReplacement: { requestedAt: 1_700_000_000, availableAt: 1_700_259_200, ready: false, timeConfirmed: true } })

    await controller.cancelRecoveryKitRequest()

    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(controller.state.value().recoveryReplacement?.requestedAt).toBeUndefined()
  })
})

describe('screen capture setting', () => {
  it('starts blocked and reads the stored choice from the desktop app', async () => {
    const { controller } = harness()
    expect(controller.state.value().screenCaptureAllowed).toBe(false)

    vaultApi.getScreenCaptureAllowed.mockResolvedValue(true)
    const stop = controller.start()
    await vi.waitFor(() => expect(controller.state.value().screenCaptureAllowed).toBe(true))
    stop()
  })

  it('stays blocked when the stored choice cannot be read', async () => {
    const { controller } = harness()
    vaultApi.getScreenCaptureAllowed.mockRejectedValue(new Error('unavailable'))

    const stop = controller.start()
    await vi.waitFor(() => expect(vaultApi.getScreenCaptureAllowed).toHaveBeenCalled())

    expect(controller.state.value()).toMatchObject({ screenCaptureAllowed: false, screenCaptureKnown: false })
    stop()
  })

  it('keeps the first read when a toggle made while it was pending is refused', async () => {
    const { controller } = harness()
    let finishRead: (value: boolean) => void = () => {}
    vaultApi.getScreenCaptureAllowed.mockReturnValue(new Promise<boolean>((resolve) => { finishRead = resolve }))
    vaultApi.setScreenCaptureAllowed.mockRejectedValue(new Error('Sesame could not save the desktop setting.'))

    const stop = controller.start()
    await vi.waitFor(() => expect(vaultApi.getScreenCaptureAllowed).toHaveBeenCalled())
    await controller.toggleScreenCapture()
    finishRead(true)

    await vi.waitFor(() => expect(controller.state.value()).toMatchObject({ screenCaptureAllowed: true, screenCaptureKnown: true }))
    stop()
  })

  it('keeps a toggle made while the first read is still pending', async () => {
    const { controller } = harness()
    let finishRead: (value: boolean) => void = () => {}
    vaultApi.getScreenCaptureAllowed.mockReturnValue(new Promise<boolean>((resolve) => { finishRead = resolve }))
    vaultApi.setScreenCaptureAllowed.mockResolvedValue(undefined)

    const stop = controller.start()
    await vi.waitFor(() => expect(vaultApi.getScreenCaptureAllowed).toHaveBeenCalled())
    await controller.toggleScreenCapture()
    finishRead(false)
    await Promise.resolve()
    await Promise.resolve()

    expect(controller.state.value().screenCaptureAllowed).toBe(true)
    stop()
  })

  it('allows capture only after the desktop app accepts the change', async () => {
    const { controller, feedback } = harness()
    vaultApi.setScreenCaptureAllowed.mockResolvedValue(undefined)

    await controller.toggleScreenCapture()

    expect(vaultApi.setScreenCaptureAllowed).toHaveBeenCalledWith(true)
    expect(controller.state.value()).toMatchObject({ screenCaptureAllowed: true, screenCaptureWorking: false })
    expect(feedback.state.value().notice?.title).toBe('Screen capture allowed')
  })

  it('blocks capture again on the next toggle', async () => {
    const { controller } = harness()
    vaultApi.setScreenCaptureAllowed.mockResolvedValue(undefined)
    await controller.toggleScreenCapture()

    await controller.toggleScreenCapture()

    expect(vaultApi.setScreenCaptureAllowed).toHaveBeenLastCalledWith(false)
    expect(controller.state.value().screenCaptureAllowed).toBe(false)
  })

  it('keeps capture blocked and shows the error when the desktop app refuses', async () => {
    const { controller, feedback } = harness()
    vaultApi.setScreenCaptureAllowed.mockRejectedValue(new Error('Sesame could not save the desktop setting.'))

    await controller.toggleScreenCapture()

    expect(controller.state.value()).toMatchObject({ screenCaptureAllowed: false, screenCaptureWorking: false })
    expect(feedback.state.value().errorMessage).toBe('Sesame could not save the desktop setting.')
  })

  it('ignores a second toggle while the first is still running', async () => {
    const { controller } = harness()
    let finish: () => void = () => {}
    vaultApi.setScreenCaptureAllowed.mockReturnValue(new Promise<void>((resolve) => { finish = resolve }))

    const first = controller.toggleScreenCapture()
    await controller.toggleScreenCapture()
    finish()
    await first

    expect(vaultApi.setScreenCaptureAllowed).toHaveBeenCalledTimes(1)
  })
})

describe('strict secret presence setting', () => {
  it('starts off and loads the stored setting on start', async () => {
    const { controller } = harness()
    expect(controller.state.value().requirePasswordForSecrets).toBe(false)

    vaultApi.getRequirePasswordForSecrets.mockResolvedValue(true)
    const stop = controller.start()
    await vi.waitFor(() => expect(controller.state.value()).toMatchObject({ requirePasswordForSecrets: true, requirePasswordForSecretsKnown: true }))
    stop()
  })

  it('stays unknown when the stored setting cannot be read', async () => {
    const { controller } = harness()
    vaultApi.getRequirePasswordForSecrets.mockRejectedValue(new Error('unavailable'))

    const stop = controller.start()
    await vi.waitFor(() => expect(vaultApi.getRequirePasswordForSecrets).toHaveBeenCalled())
    expect(controller.state.value()).toMatchObject({ requirePasswordForSecrets: false, requirePasswordForSecretsKnown: false })
    stop()
  })

  it('reads the stored setting again after a failed read', async () => {
    const { controller } = harness()
    vaultApi.getRequirePasswordForSecrets.mockRejectedValueOnce(new Error('unavailable'))

    const stop = controller.start()
    await vi.waitFor(() => expect(vaultApi.getRequirePasswordForSecrets).toHaveBeenCalledTimes(1))
    expect(controller.state.value().requirePasswordForSecretsKnown).toBe(false)

    vaultApi.getRequirePasswordForSecrets.mockResolvedValueOnce(true)
    await controller.refreshRequirePasswordForSecrets()
    expect(controller.state.value()).toMatchObject({ requirePasswordForSecrets: true, requirePasswordForSecretsKnown: true })
    stop()
  })

  it('ignores toggles before the stored setting is known', async () => {
    const { controller, presence } = harness()

    await controller.toggleRequirePasswordForSecrets()

    expect(vaultApi.setRequirePasswordForSecrets).not.toHaveBeenCalled()
    expect(presence.state.value().open).toBe(false)
  })

  it('ignores a slow initial read that settles after a user toggle starts', async () => {
    const { controller } = harness()
    let resolveRead!: (value: boolean) => void
    vaultApi.getRequirePasswordForSecrets.mockReturnValueOnce(new Promise((resolve) => { resolveRead = resolve }))
    let resolveToggle!: () => void
    vaultApi.setRequirePasswordForSecrets.mockReturnValueOnce(new Promise<void>((resolve) => { resolveToggle = resolve }))

    const stop = controller.start()
    controller.state.patch({ requirePasswordForSecretsKnown: true, requirePasswordForSecrets: false })
    const toggling = controller.toggleRequirePasswordForSecrets()
    resolveRead(false)
    await Promise.resolve()
    resolveToggle()
    await toggling

    expect(controller.state.value()).toMatchObject({ requirePasswordForSecrets: true, requirePasswordForSecretsKnown: true })
    stop()
  })

  it('turns strict mode on without asking for the master password', async () => {
    const { controller, presence, feedback } = harness()
    controller.state.patch({ requirePasswordForSecretsKnown: true })
    vaultApi.setRequirePasswordForSecrets.mockResolvedValue(undefined)

    await controller.toggleRequirePasswordForSecrets()

    expect(presence.state.value().open).toBe(false)
    expect(vaultApi.setRequirePasswordForSecrets).toHaveBeenCalledWith(true)
    expect(controller.state.value()).toMatchObject({ requirePasswordForSecrets: true, requirePasswordForSecretsWorking: false })
    expect(feedback.state.value().notice?.title).toBe('Extra password check enabled')
  })

  it('requires the master password to turn strict mode off and keeps it on when cancelled or wrong', async () => {
    const { controller, presence } = harness()
    controller.state.patch({ requirePasswordForSecretsKnown: true })
    vaultApi.setRequirePasswordForSecrets.mockResolvedValueOnce(undefined)
    await controller.toggleRequirePasswordForSecrets()
    expect(controller.state.value().requirePasswordForSecrets).toBe(true)

    await controller.toggleRequirePasswordForSecrets()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'turn-off-strict-presence' })
    expect(vaultApi.setRequirePasswordForSecrets).toHaveBeenCalledTimes(1)

    presence.cancel()
    expect(controller.state.value().requirePasswordForSecrets).toBe(true)

    await controller.toggleRequirePasswordForSecrets()
    vaultApi.setRequirePasswordForSecrets.mockRejectedValueOnce(new Error('That master password does not open this vault.'))
    await typePassword(presence)
    expect(controller.state.value().requirePasswordForSecrets).toBe(true)
    expect(presence.state.value().open).toBe(true)
    expect(presence.state.value().error).toBe('That master password does not open this vault.')

    vaultApi.setRequirePasswordForSecrets.mockResolvedValueOnce(undefined)
    await typePassword(presence)
    expect(vaultApi.setRequirePasswordForSecrets).toHaveBeenLastCalledWith(false, PASSWORD)
    expect(controller.state.value().requirePasswordForSecrets).toBe(false)
    expect(presence.state.value().open).toBe(false)
  })
})

describe('own server pairing', () => {
  const INSPECTION = { address: 'https://sesame.example.test', name: 'Home server', version: '1.0.0', fingerprint: 'a'.repeat(64), fingerprintInLink: true, codeInLink: true, plainHttp: false }
  const CONNECTED = { state: 'connected', connected: true, online: true, deviceName: 'Linux desktop', syncAvailable: false, browserHelperAvailable: false, serverAddress: 'https://sesame.example.test', serverFingerprint: 'a'.repeat(64) }

  it('returns the inspection without changing the stored connection', async () => {
    const { controller } = harness()
    vaultApi.inspectCustomServer.mockResolvedValue(INSPECTION)

    const inspection = await controller.inspectServer('https://sesame.example.test/pair#code=x')

    expect(inspection).toEqual(INSPECTION)
    expect(vaultApi.inspectCustomServer).toHaveBeenCalledWith('https://sesame.example.test/pair#code=x')
    expect(vaultApi.linkCustomServer).not.toHaveBeenCalled()
    expect(controller.state.value().serviceConnection).toEqual(EMPTY_SERVICE)
    expect(controller.state.value().serviceWorking).toBe(false)
  })

  it('reports a refused server and returns nothing to confirm', async () => {
    const { controller, feedback } = harness()
    vaultApi.inspectCustomServer.mockRejectedValue(new Error('The server\'s fingerprint does not match the pairing link. Do not pair with this server.'))

    expect(await controller.inspectServer('https://sesame.example.test')).toBeNull()

    expect(feedback.state.value().errorMessage).toContain('does not match the pairing link')
    expect(controller.state.value().serviceWorking).toBe(false)
  })

  it('sends the confirmed fingerprint with the pairing and stores the result', async () => {
    const { controller, feedback, presence } = harness()
    vaultApi.linkCustomServer.mockResolvedValue(CONNECTED)

    const pairing = controller.connectServer('https://sesame.example.test/pair#code=x', '', INSPECTION.fingerprint)
    expect(presence.state.value().intent).toBe('link-server')
    expect(vaultApi.linkCustomServer).not.toHaveBeenCalled()
    await typePassword(presence)

    expect(await pairing).toBe(true)
    expect(vaultApi.linkCustomServer).toHaveBeenCalledWith('https://sesame.example.test/pair#code=x', '', INSPECTION.fingerprint, PASSWORD)
    expect(controller.state.value().serviceConnection).toEqual(CONNECTED)
    expect(feedback.state.value().notice?.title).toBe('Server connected')
  })

  it('keeps the disconnected state and says why in the prompt when the pairing is refused', async () => {
    const { controller, feedback, presence } = harness()
    vaultApi.linkCustomServer.mockRejectedValue(new Error('That desktop code is invalid, expired, or has already been used.'))

    void controller.connectServer('https://sesame.example.test', 'x', INSPECTION.fingerprint)
    await typePassword(presence)

    expect(controller.state.value().serviceConnection).toEqual(EMPTY_SERVICE)
    expect(presence.state.value().open).toBe(true)
    expect(presence.state.value().error).toBe('That desktop code is invalid, expired, or has already been used.')
    expect(feedback.state.value().notice).toBeNull()
    expect(controller.state.value().serviceWorking).toBe(false)
  })

  it('clears an earlier error before it checks again', async () => {
    const { controller, feedback } = harness()
    feedback.setErrorMessage('An old error')
    vaultApi.inspectCustomServer.mockResolvedValue(INSPECTION)

    await controller.inspectServer('https://sesame.example.test')

    expect(feedback.state.value().errorMessage).toBe('')
  })
})

describe('a late diagnostics result when the link changes', () => {
  it('is dropped when this desktop links, pairs with a server or disconnects', async () => {
    const { controller, presence } = harness()
    const keep = () => diagnostics.keepLateResult(diagnostics.startSend(), { reportId: 'held-1', linkId: 'a1b2c3d4e5f60718', linkage: 'account', error: 'fictional failure' })
    keep()
    vaultApi.linkDesktopService.mockResolvedValue({ state: 'connected', connected: true, online: true, syncAvailable: false, browserHelperAvailable: false })
    controller.connectService('fictional-code')
    await typePassword(presence)
    expect(diagnostics.hasLateResult()).toBe(false)
    keep()
    vaultApi.disconnectService.mockResolvedValue({ revokedOnServer: true })
    controller.unlinkService()
    await typePassword(presence)
    expect(diagnostics.hasLateResult()).toBe(false)
  })
})

describe('disconnecting', () => {
  const CONNECTED: ServiceConnectionStatus = { state: 'connected', connected: true, online: true, deviceName: 'Linux desktop', syncAvailable: false, browserHelperAvailable: false }
  const OWN: ServiceConnectionStatus = { ...CONNECTED, serverAddress: 'https://sesame.example.test', serverFingerprint: 'a'.repeat(64) }

  it('says the device is gone from the server when the revocation was sent', async () => {
    const { controller, feedback, presence } = harness()
    controller.state.patch({ serviceConnection: OWN })
    vaultApi.disconnectService.mockResolvedValue({ revokedOnServer: true })

    controller.unlinkService()
    expect(presence.state.value().intent).toBe('disconnect-service')
    expect(vaultApi.disconnectService).not.toHaveBeenCalled()
    await typePassword(presence)

    expect(vaultApi.disconnectService).toHaveBeenCalledWith(PASSWORD)
    expect(controller.state.value().serviceConnection).toEqual(EMPTY_SERVICE)
    expect(feedback.state.value().notice?.title).toBe('Desktop disconnected')
    expect(feedback.state.value().notice?.message).not.toMatch(/still be linked/)
    expect(feedback.state.value().errorMessage).toBe('')
  })

  it('warns that an own server may still list the device when the revocation was not sent', async () => {
    const { controller, feedback, presence } = harness()
    controller.state.patch({ serviceConnection: OWN })
    vaultApi.disconnectService.mockResolvedValue({ revokedOnServer: false })

    controller.unlinkService()
    await typePassword(presence)

    expect(controller.state.value().serviceConnection).toEqual(EMPTY_SERVICE)
    expect(feedback.state.value().errorMessage).toMatch(/may still list this device/)
    expect(feedback.state.value().errorMessage).toMatch(/server console/)
  })

  it('points an account link at the account when the revocation was not sent', async () => {
    const { controller, feedback, presence } = harness()
    controller.state.patch({ serviceConnection: CONNECTED })
    vaultApi.disconnectService.mockResolvedValue({ revokedOnServer: false })

    controller.unlinkService()
    await typePassword(presence)

    expect(feedback.state.value().errorMessage).toMatch(/may still list this device/)
    expect(feedback.state.value().errorMessage).toMatch(/account/)
    expect(feedback.state.value().errorMessage).not.toMatch(/server console/)
  })

  it('keeps the connection on screen when the local removal fails', async () => {
    const { controller, presence } = harness()
    controller.state.patch({ serviceConnection: OWN })
    vaultApi.disconnectService.mockRejectedValue(new Error('Sesame could not remove the desktop account connection.'))

    controller.unlinkService()
    await typePassword(presence)

    expect(controller.state.value().serviceConnection).toEqual(OWN)
    expect(presence.state.value().error).toBe('Sesame could not remove the desktop account connection.')
  })
})

describe('the first run Sync notice', () => {
  it('stays hidden until the saved preference has been read, then shows for a device that never saw it', () => {
    const { controller } = harness()
    expect(controller.state.value().syncNoticeSeen).toBe(true)
    expect(localStorage.getItem('sesame-sync-notice-v1')).toBeNull()
  })

  it('remembers that it was seen so it is not shown twice', () => {
    const { controller } = harness()
    controller.state.patch({ syncNoticeSeen: false })
    controller.dismissSyncNotice()
    expect(controller.state.value().syncNoticeSeen).toBe(true)
    expect(localStorage.getItem('sesame-sync-notice-v1')).toBe('seen')
  })

  it('opens the Sync tab and counts as seen when the person asks for Sync settings', () => {
    const { controller } = harness()
    controller.state.patch({ syncNoticeSeen: false, settingsTab: 'general' })
    controller.openSyncSettings()
    expect(controller.state.value().settingsTab).toBe('sync')
    expect(controller.state.value().syncNoticeSeen).toBe(true)
    expect(localStorage.getItem('sesame-sync-notice-v1')).toBe('seen')
  })

  it('shows again after onboarding is reset', () => {
    const { controller } = harness()
    controller.dismissSyncNotice()
    controller.resetOnboarding()
    expect(controller.state.value().syncNoticeSeen).toBe(false)
    expect(localStorage.getItem('sesame-sync-notice-v1')).toBeNull()
  })
})

describe('the manual update check', () => {
  it('claims the latest version only when nothing contradicts it', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValue({ available: false, reached: true, supported: true, freshness: { state: 'confirmed', at: 1 } })
    await controller.checkForUpdate(true)
    expect(feedback.state.value().notice).toMatchObject({ title: 'No update available', message: 'You are running the latest version of Sesame.' })
  })

  it('never claims the latest version when the check reached nothing', async () => {
    for (const answer of [
      { available: false, reached: false, supported: true, freshness: { state: 'confirmed', at: 1 }, problem: 'Sesame could not reach the signed update information. Check your connection and try again.' },
      { available: false, reached: false, supported: true, problem: 'offline' },
      { available: false, reached: false, supported: true },
    ]) {
      const { controller, feedback } = harness()
      vaultApi.checkDesktopUpdate.mockResolvedValueOnce(answer)
      await controller.checkForUpdate(true)
      expect(feedback.state.value().notice?.message ?? '').not.toContain('latest version')
      expect(feedback.state.value().errorMessage).toBe(answer.problem ?? 'Sesame could not reach the update information.')
    }
  })

  it('reports a refused manifest even when the statement answered', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' }, problem: 'The update receipt did not verify.' })
    await controller.checkForUpdate(true)
    expect(feedback.state.value().errorMessage).toBe('The update receipt did not verify.')
    expect(controller.state.value().updateStatus?.freshness?.state).toBe('newer_exists')
  })

  it('says it could not reach the update information when the stored confirmation is stale', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValue({ available: false, reached: false, supported: true, freshness: { state: 'unconfirmed' }, problem: 'offline' })
    await controller.checkForUpdate(true)
    expect(feedback.state.value().errorMessage).toBe('offline')
    expect(feedback.state.value().notice?.message ?? '').not.toContain('latest version')
  })

  it('says a newer release exists when the update information is frozen', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValue({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.4.9' } })
    await controller.checkForUpdate(true)
    expect(feedback.state.value().notice).toBeNull()
    expect(controller.state.value().updateStatus?.freshness?.state).toBe('newer_exists')
  })
})

describe('the clipboard timeout for terminal copies', () => {
  it('confirms a new timeout only after Sesame applied it', async () => {
    const { controller, feedback } = harness()
    vi.spyOn(feedback, 'showNotice')
    let applied: () => void = () => {}
    vaultApi.setClipboardClearSeconds.mockReturnValueOnce(new Promise<void>((resolve) => { applied = resolve }))
    controller.setClipboardClearSeconds(10)
    await Promise.resolve()
    expect(feedback.showNotice).not.toHaveBeenCalled()
    applied()
    await vi.waitFor(() => expect(feedback.showNotice).toHaveBeenCalledWith('Clipboard timeout updated', 'Copied values clear after 10 seconds.'))
  })

  it('says when terminal copies kept the old timeout', async () => {
    const { controller, feedback } = harness()
    vi.spyOn(feedback, 'showNotice')
    vaultApi.setClipboardClearSeconds.mockRejectedValueOnce(new Error('fictional failure'))
    controller.setClipboardClearSeconds(10)
    await vi.waitFor(() => expect(feedback.state.value().errorMessage).toBe('Sesame could not apply the clipboard timeout to terminal copies. Choose it again to retry.'))
    expect(feedback.showNotice).not.toHaveBeenCalled()
  })
})

describe('unlock method changes ask for the master password', () => {
  const VALID_PIN = '135790'

  function withPinEntered(controller: ReturnType<typeof harness>['controller']) {
    controller.state.patch({ pinSetupValue: VALID_PIN, pinSetupConfirm: VALID_PIN })
  }

  it('asks for the master password before saving a PIN and keeps the PIN while it asks', () => {
    const { controller, presence, feedback } = harness()
    withPinEntered(controller)

    controller.savePin()

    expect(vaultApi.setUnlockPin).not.toHaveBeenCalled()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'set-pin' })
    expect(feedback.state.value().errorMessage).toBe('')
    expect(controller.state.value()).toMatchObject({ pinSetupValue: VALID_PIN, pinSetupConfirm: VALID_PIN })
  })

  it('saves the PIN with the typed master password and grants nothing', async () => {
    const { controller, presence, stores } = harness()
    vaultApi.setUnlockPin.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValue({ ...stores.vault.value().status, pinUnlockAvailable: true })
    withPinEntered(controller)
    controller.savePin()

    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.setUnlockPin).toHaveBeenCalledWith(VALID_PIN, 'fictional master password')
    expect(presence.state.value().open).toBe(false)
    expect(controller.state.value()).toMatchObject({ pinSetupValue: '', pinSetupConfirm: '', pinWorking: false })
    expect(stores.vault.value().status.pinUnlockAvailable).toBe(true)
  })

  it('keeps a saved PIN when the status refresh fails afterwards', async () => {
    const { controller, presence, stores, feedback } = harness()
    vaultApi.setUnlockPin.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockRejectedValue(new Error('status unavailable'))
    withPinEntered(controller)
    controller.savePin()

    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(vaultApi.setUnlockPin).toHaveBeenCalledTimes(1)
    expect(presence.state.value()).toMatchObject({ open: false, error: '' })
    expect(stores.vault.value().status.pinUnlockAvailable).toBe(true)
    expect(controller.state.value()).toMatchObject({ pinSetupValue: '', pinSetupConfirm: '', pinWorking: false })
    expect(feedback.state.value().notice).toMatchObject({ title: 'PIN saved' })
  })

  it('keeps the newest status when an older refresh answers last', async () => {
    const { controller, presence, stores } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true } })
    let answerOld: (status: unknown) => void = () => {}
    vaultApi.removeUnlockPin.mockResolvedValue({ keyChanged: true, backupsRemaining: 0 })
    vaultApi.getVaultStatus.mockImplementationOnce(() => new Promise((resolve) => { answerOld = resolve }))
    controller.togglePinUnlock()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: 'FICT-IONA-LKIT' })
    const removal = controller.confirmPinRemoval()
    await vi.waitFor(() => expect(vaultApi.getVaultStatus).toHaveBeenCalledTimes(1))

    vaultApi.setUnlockPin.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValueOnce({ ...stores.vault.value().status, pinUnlockAvailable: true })
    withPinEntered(controller)
    controller.savePin()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    answerOld({ ...stores.vault.value().status, pinUnlockAvailable: false })
    await removal

    expect(stores.vault.value().status.pinUnlockAvailable).toBe(true)
  })

  it('keeps the prompt open and shows a refusal from Rust', async () => {
    const { controller, presence } = harness()
    vaultApi.setUnlockPin.mockRejectedValue(new Error('Your current master password is not correct.'))
    withPinEntered(controller)
    controller.savePin()

    presence.state.patch({ secret: 'fictional wrong password' })
    await presence.confirm()

    expect(vaultApi.setUnlockPin).toHaveBeenCalledTimes(1)
    expect(presence.state.value()).toMatchObject({ open: true, secret: '', error: 'Your current master password is not correct.', working: false })
    expect(controller.state.value()).toMatchObject({ pinSetupValue: VALID_PIN, pinWorking: false })
  })

  it('does not ask for the password when the PIN itself is refused', () => {
    const { controller, presence, feedback } = harness()
    controller.state.patch({ pinSetupValue: '111111', pinSetupConfirm: '111111' })

    controller.savePin()

    expect(presence.state.value().open).toBe(false)
    expect(feedback.state.value().errorMessage).toBe('Choose a PIN that is not one digit repeated or a run of digits in order.')
  })

  it('opens the removal dialog instead of removing a PIN straight away', async () => {
    const { controller, stores, modal } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true } })

    controller.togglePinUnlock()

    expect(vaultApi.removeUnlockPin).not.toHaveBeenCalled()
    expect(modal.state.value().active).toEqual({ kind: 'remove-pin' })
  })

  it('removes the PIN with the master password and the recovery kit', async () => {
    const { controller, stores, feedback, modal } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true } })
    vaultApi.removeUnlockPin.mockResolvedValue({ keyChanged: true, backupsRemaining: 0 })
    vaultApi.getVaultStatus.mockResolvedValue({ ...stores.vault.value().status, pinUnlockAvailable: false, helloUnlockAvailable: false })
    controller.togglePinUnlock()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: 'FICT-IONA-LKIT' })

    await controller.confirmPinRemoval()

    expect(vaultApi.removeUnlockPin).toHaveBeenCalledWith('fictional master password', 'FICT-IONA-LKIT')
    expect(modal.state.value().active).toBeNull()
    expect(stores.vault.value().status.pinUnlockAvailable).toBe(false)
    expect(controller.state.value()).toMatchObject({ removePinPassword: '', removePinKit: '', pinWorking: false })
    expect(feedback.state.value().notice).toMatchObject({ title: 'PIN removed', message: 'The vault has a new encryption key. Your master password and recovery kit stay the same.' })
  })

  it.each([
    [{ keyChanged: false, backupsRemaining: null }, 'Sync is on, so the vault kept its encryption key. Copies of the vault saved while the PIN was on still open with it.'],
    [{ keyChanged: true, backupsRemaining: 2 }, 'The vault has a new encryption key. Sesame could not remove 2 backup copies in this vault folder, which still open with the old PIN.'],
    [{ keyChanged: true, backupsRemaining: null }, 'The vault has a new encryption key. Sesame could not check whether it removed its backup copies in this vault folder, and any that remain still open with the old PIN.'],
  ])('says what the removal did not reach for %o', async (result, message) => {
    const { controller, stores, feedback } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true } })
    vaultApi.removeUnlockPin.mockResolvedValue(result)
    vaultApi.getVaultStatus.mockResolvedValue({ ...stores.vault.value().status, pinUnlockAvailable: false })
    controller.togglePinUnlock()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: 'FICT-IONA-LKIT' })

    await controller.confirmPinRemoval()

    expect(feedback.state.value().notice?.message).toBe(message)
  })

  it('keeps the removal notice when the status refresh fails afterwards', async () => {
    const { controller, stores, feedback } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true, helloUnlockAvailable: true } })
    vaultApi.removeUnlockPin.mockResolvedValue({ keyChanged: true, backupsRemaining: 1 })
    vaultApi.getVaultStatus.mockRejectedValue(new Error('Sesame could not read the vault status.'))
    controller.togglePinUnlock()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: 'FICT-IONA-LKIT' })

    await controller.confirmPinRemoval()

    expect(feedback.state.value().notice?.message).toBe('The vault has a new encryption key. Sesame could not remove 1 backup copy in this vault folder, which still opens with the old PIN.')
    expect(stores.vault.value().status).toMatchObject({ pinUnlockAvailable: false, helloUnlockAvailable: false })
  })

  it('clears both removal secrets when the vault locks', () => {
    const { controller } = harness()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: 'FICT-IONA-LKIT' })

    controller.clearSecrets()

    expect(controller.state.value()).toMatchObject({ removePinPassword: '', removePinKit: '' })
  })

  it('keeps the dialog open, clears the password and shows a refusal', async () => {
    const { controller, stores, feedback, modal } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true } })
    vaultApi.removeUnlockPin.mockRejectedValue(new Error('That recovery kit is not correct.'))
    controller.togglePinUnlock()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: 'FICT-IONA-LKIT' })

    await controller.confirmPinRemoval()

    expect(modal.state.value().active).toEqual({ kind: 'remove-pin' })
    expect(controller.state.value()).toMatchObject({ removePinPassword: '', removePinKit: 'FICT-IONA-LKIT', pinWorking: false })
    expect(feedback.state.value().errorMessage).toBe('That recovery kit is not correct.')
  })

  it('does not call Rust without both secrets', async () => {
    const { controller, stores } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, pinUnlockAvailable: true } })
    controller.togglePinUnlock()
    controller.state.patch({ removePinPassword: 'fictional master password', removePinKit: '   ' })

    await controller.confirmPinRemoval()

    expect(vaultApi.removeUnlockPin).not.toHaveBeenCalled()
  })

  it('turns Windows Hello on or off with the typed master password', async () => {
    const { controller, presence, stores } = harness()
    vaultApi.enableWindowsHello.mockResolvedValue(undefined)
    vaultApi.disableWindowsHello.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockResolvedValue({ ...stores.vault.value().status, helloUnlockAvailable: true })

    controller.toggleHelloUnlock()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'turn-on-hello' })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.enableWindowsHello).toHaveBeenCalledWith('fictional master password')
    expect(stores.vault.value().status.helloUnlockAvailable).toBe(true)

    controller.toggleHelloUnlock()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'turn-off-hello' })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.disableWindowsHello).toHaveBeenCalledWith('fictional master password')
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(controller.state.value().helloWorking).toBe(false)
  })

  it('keeps a Windows Hello change when the status refresh fails afterwards', async () => {
    const { controller, presence, stores, feedback } = harness()
    vaultApi.enableWindowsHello.mockResolvedValue(undefined)
    vaultApi.getVaultStatus.mockRejectedValue(new Error('status unavailable'))

    controller.toggleHelloUnlock()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(vaultApi.enableWindowsHello).toHaveBeenCalledTimes(1)
    expect(presence.state.value()).toMatchObject({ open: false, error: '' })
    expect(stores.vault.value().status.helloUnlockAvailable).toBe(true)
    expect(controller.state.value().helloWorking).toBe(false)
    expect(feedback.state.value().notice).toMatchObject({ title: 'Windows Hello unlock enabled' })
  })
})

describe('linking an account', () => {
  const CONNECTED: ServiceConnectionStatus = { state: 'connected', connected: true, online: true, deviceName: 'Linux desktop', syncAvailable: false, browserHelperAvailable: false }

  it('asks for the master password before it sends the code', async () => {
    const { controller, feedback, presence } = harness()
    vaultApi.linkDesktopService.mockResolvedValue(CONNECTED)

    controller.connectService('fictional-code')
    expect(presence.state.value().intent).toBe('link-account')
    expect(vaultApi.linkDesktopService).not.toHaveBeenCalled()
    await typePassword(presence)

    expect(vaultApi.linkDesktopService).toHaveBeenCalledWith('fictional-code', PASSWORD)
    expect(controller.state.value().serviceConnection).toEqual(CONNECTED)
    expect(feedback.state.value().notice?.title).toBe('Desktop connected')
    expect(feedback.state.value().notice?.message).toBe("Linked to your Sesame account. Sync isn't available yet.")
    expect(controller.state.value().serviceWorking).toBe(false)
  })

  it('says where to go next when the account offers Sync', async () => {
    const { controller, feedback, presence } = harness()
    vaultApi.linkDesktopService.mockResolvedValue({ ...CONNECTED, syncAvailable: true })

    controller.connectService('fictional-code')
    await typePassword(presence)

    expect(feedback.state.value().notice?.message).toBe('Linked to your Sesame account.')
  })
})

describe('the notice after linking', () => {
  const base: ServiceConnectionStatus = { state: 'connected', connected: true, online: true, syncAvailable: false, browserHelperAvailable: false }

  it('never claims Sync is unavailable when the server offers it', () => {
    expect(linkedText({ ...base, syncAvailable: true }, true)).toBe('Paired with your server. You can set up Sync now.')
    expect(linkedText(base, true)).toBe('Paired with your server. Sync is off on this server.')
  })

  it('does not promise Sync to a hosted account whose plan may not include it', () => {
    expect(linkedText({ ...base, syncAvailable: true }, false)).toBe('Linked to your Sesame account.')
  })
})

describe('automatic update checks', () => {
  const DAY = 24 * 60 * 60 * 1000

  function deferred<T>() {
    let resolve!: (value: T) => void
    let reject!: (error: unknown) => void
    const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no })
    return { promise, resolve, reject }
  }

  afterEach(() => {
    vi.useRealTimers()
  })

  it('checks once at start and once a day after that', async () => {
    vi.useFakeTimers()
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    expect(controller.state.value().updateReachedAt).not.toBeNull()

    await vi.advanceTimersByTimeAsync(DAY - 1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    await vi.advanceTimersByTimeAsync(1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    stop()
    await vi.advanceTimersByTimeAsync(DAY)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
  })

  it('makes no request at start or later while the switch is off', async () => {
    vi.useFakeTimers()
    localStorage.setItem('sesame-update-checks', 'disabled')
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(3 * DAY)
    expect(controller.state.value().updateChecksEnabled).toBe(false)
    expect(vaultApi.checkDesktopUpdate).not.toHaveBeenCalled()
    const timersWhenOff = vi.getTimerCount()
    stop()

    localStorage.setItem('sesame-update-checks', 'enabled')
    const second = harness()
    const stopSecond = second.controller.start()
    await vi.advanceTimersByTimeAsync(0)
    expect(vi.getTimerCount()).toBe(timersWhenOff + 1)
    stopSecond()
  })

  it('turning the switch off stops the timer and turning it on checks right away', async () => {
    vi.useFakeTimers()
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)

    controller.setUpdateChecks(false)
    expect(localStorage.getItem('sesame-update-checks')).toBe('disabled')
    await vi.advanceTimersByTimeAsync(2 * DAY)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)

    controller.setUpdateChecks(true)
    await vi.advanceTimersByTimeAsync(0)
    expect(localStorage.getItem('sesame-update-checks')).toBe('enabled')
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    await vi.advanceTimersByTimeAsync(DAY)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(3)
    stop()
  })

  it('turning the switch off clears the timer and a stray tick does nothing', async () => {
    vi.useFakeTimers()
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    const timersWithChecks = vi.getTimerCount()
    controller.setUpdateChecks(false)
    expect(vi.getTimerCount()).toBe(timersWithChecks - 1)
    await controller.checkForUpdate()
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    stop()
  })

  it('retries a failed check within the hour', async () => {
    vi.useFakeTimers()
    vaultApi.checkDesktopUpdate.mockRejectedValueOnce(new Error('offline'))
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    expect(controller.state.value().updateReachedAt).toBeNull()
    await vi.advanceTimersByTimeAsync(60 * 60 * 1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    expect(controller.state.value().updateReachedAt).not.toBeNull()
    await vi.advanceTimersByTimeAsync(5 * 60 * 60 * 1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    stop()
  })

  it('counts the day on the wall clock, so time asleep still counts', async () => {
    vi.useFakeTimers()
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    vi.setSystemTime(Date.now() + DAY + 1000)
    await vi.advanceTimersByTimeAsync(60 * 60 * 1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    stop()
  })

  it('checks again when the clock was set back after a check', async () => {
    vi.useFakeTimers()
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    vi.setSystemTime(Date.now() - 30 * DAY)
    await vi.advanceTimersByTimeAsync(60 * 60 * 1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    stop()
  })

  it('makes a check the person starts wait for a running background check', async () => {
    const { controller } = harness()
    const pending = deferred<{ available: boolean; reached: boolean; supported: boolean }>()
    vaultApi.checkDesktopUpdate.mockReturnValueOnce(pending.promise)
    const background = controller.checkForUpdate()
    const asked = controller.checkForUpdate(true)
    await Promise.resolve()
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    expect(controller.state.value().updateWorking).toBe(true)
    pending.resolve({ available: false, reached: true, supported: true })
    await background
    await asked
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
    expect(controller.state.value().updateWorking).toBe(false)
  })

  it('drops a background result that arrives after the switch was turned off', async () => {
    const { controller } = harness()
    const pending = deferred<{ available: boolean; reached: boolean; supported: boolean; freshness?: { state: string; at?: number } }>()
    vaultApi.checkDesktopUpdate.mockReturnValueOnce(pending.promise)
    const running = controller.checkForUpdate()
    controller.setUpdateChecks(false)
    pending.resolve({ available: false, reached: true, supported: true, freshness: { state: 'confirmed', at: 1 } })
    await running
    expect(controller.state.value().updateReachedAt).toBeNull()
  })

  it('never starts a second background check while one is running', async () => {
    const { controller } = harness()
    const pending = deferred<{ available: boolean; reached: boolean; supported: boolean }>()
    vaultApi.checkDesktopUpdate.mockReturnValueOnce(pending.promise)
    const first = controller.checkForUpdate()
    await controller.checkForUpdate()
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1)
    pending.resolve({ available: false, reached: true, supported: true })
    await first
    await controller.checkForUpdate()
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(2)
  })

  it('leaves an install alone', async () => {
    const { controller } = harness()
    controller.state.patch({ updateWorking: true, updateProgress: { downloadedBytes: 10, totalBytes: 100 } })
    await controller.checkForUpdate()
    expect(vaultApi.checkDesktopUpdate).not.toHaveBeenCalled()

    controller.state.patch({ updateWorking: false, updateProgress: null })
    const pending = deferred<{ available: boolean; reached: boolean; supported: boolean; version?: string }>()
    vaultApi.checkDesktopUpdate.mockReturnValueOnce(pending.promise)
    const running = controller.checkForUpdate()
    controller.state.patch({ updateWorking: true, updateProgress: { downloadedBytes: 10, totalBytes: 100 }, updateStatus: { available: true, reached: true, supported: true, version: '0.7.1' } })
    pending.resolve({ available: false, reached: true, supported: true })
    await running
    expect(controller.state.value()).toMatchObject({ updateWorking: true, updateProgress: { downloadedBytes: 10, totalBytes: 100 }, updateStatus: { available: true, reached: true, supported: true, version: '0.7.1' } })
  })

  it('keeps the last result and shows nothing when a background check fails', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' } })
    await controller.checkForUpdate()
    const checkedAt = controller.state.value().updateReachedAt
    vaultApi.checkDesktopUpdate.mockRejectedValueOnce(new Error('offline'))
    await controller.checkForUpdate()
    expect(controller.state.value().updateStatus).toEqual({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' } })
    expect(controller.state.value().updateReachedAt).toBe(checkedAt)
    expect(feedback.state.value().errorMessage).toBe('')
    expect(feedback.state.value().notice).toBeNull()
  })

  it('shows what the latest check says, because Rust remembers a newer version itself', async () => {
    const { controller } = harness()
    expect(controller.state.value().updateStatus).toBeNull()
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: true, supported: true, freshness: { state: 'confirmed', at: 1 } })
    await controller.checkForUpdate()
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: false, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' }, problem: 'offline' })
    await controller.checkForUpdate()
    expect(controller.state.value().updateStatus?.freshness?.state).toBe('newer_exists')
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: false, supported: true, freshness: { state: 'confirmed', at: 1 }, problem: 'offline' })
    await controller.checkForUpdate()
    expect(controller.state.value().updateStatus?.reached).toBe(false)
  })

  it('says nothing about the latest version when a check the person starts finds a newer one', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' } })
    await controller.checkForUpdate(true)
    expect(feedback.state.value().notice).toBeNull()
    expect(feedback.state.value().errorMessage).toBe('')
  })

  it('shows what is stored when no check has reached anything yet', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockResolvedValueOnce({ available: false, reached: false, supported: true, freshness: { state: 'unconfirmed' }, problem: 'offline' })
    await controller.checkForUpdate()
    expect(controller.state.value().updateStatus?.freshness?.state).toBe('unconfirmed')
    expect(controller.state.value().updateReachedAt).toBeNull()
    expect(feedback.state.value().errorMessage).toBe('')
  })

  it('asks at most once an hour while every check fails', async () => {
    vi.useFakeTimers()
    vaultApi.checkDesktopUpdate.mockResolvedValue({ available: false, reached: false, supported: true, freshness: { state: 'unconfirmed' }, problem: 'offline' })
    const { controller } = harness()
    const stop = controller.start()
    await vi.advanceTimersByTimeAsync(0)
    await vi.advanceTimersByTimeAsync(5 * 60 * 60 * 1000)
    expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(6)
    stop()
  })

  it('checks again in the background when an install finds no update on offer', async () => {
    const { controller, feedback } = harness()
    vaultApi.downloadAndInstallDesktopUpdate.mockRejectedValueOnce(new Error('The update is no longer offered. Check again in a moment.'))
    await controller.installUpdate()
    await vi.waitFor(() => expect(vaultApi.checkDesktopUpdate).toHaveBeenCalledTimes(1))
    expect(feedback.state.value().errorMessage).toBe('The update is no longer offered. Check again in a moment.')
    expect(controller.state.value().updateWorking).toBe(false)
  })

  it('still reports a failed check the person started', async () => {
    const { controller, feedback } = harness()
    vaultApi.checkDesktopUpdate.mockRejectedValueOnce(new Error('This Sesame build cannot check for new versions.'))
    await controller.checkForUpdate(true)
    expect(feedback.state.value().errorMessage).toBe('This Sesame build cannot check for new versions.')
    expect(controller.state.value().updateWorking).toBe(false)
  })
})

describe('the linked account and its plan', () => {
  const HOSTED = { state: 'connected', connected: true, online: true, syncAvailable: true, browserHelperAvailable: false, deviceName: 'Alex laptop' }
  const OWN = { ...HOSTED, serverAddress: 'https://sync.example.test', serverName: 'Example server' }
  const PAID = { billing: true, email: 'alex@example.test', plan: { state: 'active', interval: 'monthly' } }

  it('asks for the account only when linked to the Sesame account', async () => {
    const { controller } = harness()
    vaultApi.getServiceAccount.mockResolvedValue(PAID)
    vaultApi.getServiceConnectionStatus.mockResolvedValueOnce(EMPTY_SERVICE)
    await controller.refreshServiceConnection()
    await Promise.resolve()
    expect(vaultApi.getServiceAccount).not.toHaveBeenCalled()

    vaultApi.getServiceConnectionStatus.mockResolvedValueOnce(OWN)
    await controller.refreshServiceConnection()
    await Promise.resolve()
    expect(vaultApi.getServiceAccount).not.toHaveBeenCalled()
    expect(controller.state.value().serviceAccount).toBeNull()

    vaultApi.getServiceConnectionStatus.mockResolvedValueOnce(HOSTED)
    await controller.refreshServiceConnection()
    await vi.waitFor(() => expect(controller.state.value().serviceAccount).toEqual(PAID))
  })

  it('shows the plan as unavailable when the account read fails', async () => {
    const { controller, feedback } = harness()
    vaultApi.getServiceAccount.mockRejectedValue(new Error('offline'))
    vaultApi.getServiceConnectionStatus.mockResolvedValueOnce(HOSTED)
    await controller.refreshServiceConnection()
    await vi.waitFor(() => expect(controller.state.value().serviceAccount).toEqual({ billing: false, plan: { state: 'unavailable' } }))
    expect(feedback.state.value().errorMessage).toBe('')
  })

  it('does not bring an old account back after a disconnect', async () => {
    const { controller, presence } = harness()
    let answer!: (value: unknown) => void
    vaultApi.getServiceAccount.mockReturnValueOnce(new Promise((resolve) => { answer = resolve }))
    vaultApi.getServiceConnectionStatus.mockResolvedValueOnce(HOSTED)
    await controller.refreshServiceConnection()
    vaultApi.disconnectService.mockResolvedValue({ revokedOnServer: true })
    controller.unlinkService()
    await typePassword(presence)
    answer(PAID)
    await Promise.resolve()
    await Promise.resolve()
    expect(controller.state.value().serviceAccount).toBeNull()
  })

  it('keeps the account and its plan when the disconnect fails', async () => {
    const { controller, presence } = harness()
    vaultApi.getServiceAccount.mockResolvedValue(PAID)
    vaultApi.getServiceConnectionStatus.mockResolvedValueOnce(HOSTED)
    await controller.refreshServiceConnection()
    await vi.waitFor(() => expect(controller.state.value().serviceAccount).toEqual(PAID))
    vaultApi.disconnectService.mockRejectedValueOnce(new Error('The wallet is locked.'))
    controller.unlinkService()
    await typePassword(presence)
    expect(vaultApi.disconnectService).toHaveBeenCalledWith(PASSWORD)
    expect(controller.state.value().serviceAccount).toEqual(PAID)
  })

  it('opens only the named account pages and reports a failure', async () => {
    const { controller, feedback } = harness()
    vaultApi.openSesamePage.mockResolvedValueOnce(undefined)
    controller.openAccountPage('billing')
    expect(vaultApi.openSesamePage).toHaveBeenCalledWith('billing')
    vaultApi.openSesamePage.mockRejectedValueOnce(new Error('The Sesame website is not configured for this build.'))
    controller.openAccountPage('account')
    await vi.waitFor(() => expect(feedback.state.value().errorMessage).toBe('The Sesame website is not configured for this build.'))
  })
})
