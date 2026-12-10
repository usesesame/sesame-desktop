import { get } from 'svelte/store'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createAppStores } from '../stores/app-stores'
import type { CleanupEntry, DuplicateGroup } from '../types'
import { createCleanupController } from './cleanup-controller'
import { createFeedbackController } from './feedback-controller'
import { createModalController } from './modal-controller'
import { createPresenceController } from './presence-controller'

const vaultApi = vi.hoisted(() => ({
  cancelLoginBreachScan: vi.fn(),
  startLoginBreachScan: vi.fn(),
  getLoginBreachScanStatus: vi.fn(),
  onBreachScanProgress: vi.fn(),
  onBreachScanFinished: vi.fn(),
  deleteLogin: vi.fn(),
  exportVaultCsv: vi.fn(),
  exportVaultJson: vi.fn(),
  getDuplicateGroups: vi.fn(),
  grantPresence: vi.fn(),
  mergeDuplicateLogins: vi.fn(),
  recordDiagnostic: vi.fn(),
}))

vi.mock('../vault', () => ({ PRESENCE_REQUIRED: 'presenceRequired', ...vaultApi }))

function harness() {
  const stores = createAppStores()
  const feedback = createFeedbackController()
  const modal = createModalController({ stores, feedback })
  const presence = createPresenceController()
  const controller = createCleanupController({
    stores,
    feedback,
    modal,
    presence,
    selectEntry: vi.fn(),
    editEntry: vi.fn(),
    clearLoginSelection: vi.fn(),
    refreshDiagnostics: vi.fn(),
    onVaultDeleted: vi.fn(),
  })
  return { controller, feedback, modal, presence, stores }
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('the complete export', () => {
  it('does nothing until the person confirms that the file is not encrypted', async () => {
    const { controller } = harness()
    await controller.exportCompleteVault()
    expect(vaultApi.exportVaultJson).not.toHaveBeenCalled()
  })

  it('tells the person which file holds every item kind and that it is not encrypted', async () => {
    const { controller, feedback } = harness()
    vaultApi.exportVaultJson.mockResolvedValue('sesame-vault-export-2026-10-22.json')
    controller.setCompleteExportConfirmed(true)
    await controller.exportCompleteVault()
    expect(vaultApi.exportVaultJson).toHaveBeenCalledTimes(1)
    const notice = feedback.state.value().notice
    expect(notice?.title).toBe('Complete export created')
    expect(notice?.message).toContain('sesame-vault-export-2026-10-22.json')
    expect(notice?.message).toContain('not encrypted')
  })

  it('says nothing when the person cancels the file dialog', async () => {
    const { controller, feedback } = harness()
    vaultApi.exportVaultJson.mockResolvedValue(null)
    controller.setCompleteExportConfirmed(true)
    await controller.exportCompleteVault()
    expect(feedback.state.value().notice).toBeNull()
  })

  it('asks for the master password and then repeats the complete export, not the CSV one', async () => {
    const { controller } = harness()
    vaultApi.exportVaultJson.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce('sesame-vault-export.json')
    controller.setCompleteExportConfirmed(true)
    await controller.exportCompleteVault()
    expect(controller.state.value().exportPresenceRequired).toBe(true)

    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.state.patch({ exportPresencePassword: 'fictional master password 01' })
    await controller.confirmExportPresence()
    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password 01')
    expect(vaultApi.exportVaultJson).toHaveBeenCalledTimes(2)
    expect(vaultApi.exportVaultCsv).not.toHaveBeenCalled()
  })

  it('still repeats the CSV export after a presence prompt that started there', async () => {
    const { controller } = harness()
    vaultApi.exportVaultCsv.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce(['sesame-vault-export.csv'])
    controller.setReadableExportConfirmed(true)
    await controller.exportReadableVault()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.state.patch({ exportPresencePassword: 'fictional master password 01' })
    await controller.confirmExportPresence()
    expect(vaultApi.exportVaultCsv).toHaveBeenCalledTimes(2)
    expect(vaultApi.exportVaultJson).not.toHaveBeenCalled()
  })
})

describe('cancelling a breach check', () => {
  it('says so when the cancel did not go through, and keeps the scan running', async () => {
    const { controller } = harness()
    controller.state.patch({ breachScan: { phase: 'running', checked: 1, total: 4, results: [] } })
    vaultApi.cancelLoginBreachScan.mockRejectedValue(new Error('no'))
    await controller.cancelBreachScan()
    expect(controller.state.value().breachScanError).toBe('Sesame could not cancel the breach check. It is still running.')
    expect(controller.state.value().breachScan?.phase).toBe('running')
  })
})

describe('deleting a login the person already confirmed in the editor', () => {
  it('deletes it without opening the delete dialog and offers to undo', async () => {
    const { controller, feedback, stores } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, unlocked: true } })
    vaultApi.deleteLogin.mockResolvedValue({ deletedId: 'login-a', snapshot: { entries: [] } })
    await controller.deleteConfirmed({ id: 'login-a', title: 'Northwind', site: 'northwind.example.test', username: '', initials: 'N', reason: '' })
    expect(vaultApi.deleteLogin).toHaveBeenCalledWith('login-a')
    expect(get(controller.state).deleteCandidate).toBeNull()
    expect(get(feedback.state).notice).toMatchObject({ title: 'Login deleted', message: '\u2068Northwind\u2069 is in Trash for 30 days.', action: { label: 'Undo' } })
  })
})

describe('a batch delete that fails partway', () => {
  it('keeps only the logins that were not deleted, so a retry starts with them', async () => {
    const { controller, stores } = harness()
    stores.vault.patch({ status: { ...stores.vault.value().status, unlocked: true } })
    const entry = (id: string) => ({ id, title: id, site: '', username: '', initials: 'F', reason: '' })
    vaultApi.deleteLogin
      .mockResolvedValueOnce({ deletedId: 'login-a', snapshot: { entries: [] } })
      .mockRejectedValueOnce(new Error('Sesame could not save the vault.'))
    controller.requestBulkDelete([entry('login-a'), entry('login-b'), entry('login-c')])
    await controller.confirmDelete()
    expect(get(controller.state).deleteCandidate?.id).toBe('login-b')
    expect(get(controller.state).deleteBatch.map((target) => target.id)).toEqual(['login-b', 'login-c'])
  })
})

describe('asking for the master password before the vault breach check', () => {
  const report = { phase: 'running', checked: 0, total: 4, results: [] }

  it('opens the prompt when the vault refuses and starts the check once after a correct password', async () => {
    const { controller, presence } = harness()
    vaultApi.startLoginBreachScan.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce(report)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.startBreachScan()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'scan-passwords' })
    expect(controller.state.value()).toMatchObject({ breachScan: null, breachScanError: '' })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.startLoginBreachScan).toHaveBeenCalledTimes(2)
    expect(controller.state.value().breachScan).toEqual(report)
  })

  it('keeps the last finished report while the prompt is open', async () => {
    const { controller, presence } = harness()
    const finished = { phase: 'finished', checked: 4, total: 4, results: [] }
    controller.state.patch({ breachScan: finished as never })
    vaultApi.startLoginBreachScan.mockRejectedValue(new Error('presenceRequired'))
    await controller.startBreachScan()
    expect(presence.state.value().open).toBe(true)
    expect(controller.state.value().breachScan).toEqual(finished)
  })

  it('starts nothing after a wrong password', async () => {
    const { controller, presence } = harness()
    vaultApi.startLoginBreachScan.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockRejectedValue(new Error('That master password does not open this vault.'))
    await controller.startBreachScan()
    presence.state.patch({ secret: 'fictional wrong password' })
    await presence.confirm()
    expect(vaultApi.startLoginBreachScan).toHaveBeenCalledTimes(1)
  })

  it('starts nothing after the person cancels the prompt', async () => {
    const { controller, presence } = harness()
    vaultApi.startLoginBreachScan.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValue(report)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.startBreachScan()
    presence.cancel()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(vaultApi.startLoginBreachScan).toHaveBeenCalledTimes(1)
  })

  it('starts nothing when the vault locks while the prompt is open', async () => {
    const { controller, presence } = harness()
    vaultApi.startLoginBreachScan.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValue(report)
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.startBreachScan()
    controller.clearSecrets()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.startLoginBreachScan).toHaveBeenCalledTimes(1)
    expect(controller.state.value().breachScan).toBeNull()
  })

  it('drops a started report that arrives after the vault locked', async () => {
    const { controller } = harness()
    let answer: (value: unknown) => void = () => {}
    vaultApi.startLoginBreachScan.mockImplementation(() => new Promise((resolve) => { answer = resolve }))
    const pending = controller.startBreachScan()
    controller.clearSecrets()
    answer(report)
    await pending
    expect(controller.state.value().breachScan).toBeNull()
  })

  it('drops a status refresh that arrives after the vault locked', async () => {
    const { controller } = harness()
    const finished = { phase: 'finished', checked: 4, total: 4, results: [{ id: 'fictional-login', verdict: 'breached' }] }
    let answer: (value: unknown) => void = () => {}
    vaultApi.getLoginBreachScanStatus.mockImplementation(() => new Promise((resolve) => { answer = resolve }))
    vaultApi.onBreachScanProgress.mockResolvedValue(() => {})
    vaultApi.onBreachScanFinished.mockResolvedValue(() => {})
    const stop = controller.start()
    controller.clearSecrets()
    answer(finished)
    await new Promise((resolve) => setTimeout(resolve, 0))
    stop()
    expect(controller.state.value().breachScan).toBeNull()
  })

  it('replaces the shown report when the vault behind it was replaced', async () => {
    const { controller } = harness()
    const finished = { phase: 'finished', checked: 4, total: 4, results: [{ id: 'fictional-login', verdict: 'safe' }] }
    const idle = { phase: 'idle', checked: 0, total: 0, results: [] }
    let stopped: () => void = () => {}
    vaultApi.onBreachScanProgress.mockResolvedValue(() => {})
    vaultApi.onBreachScanFinished.mockImplementation(async (handler: () => void) => { stopped = handler; return () => {} })
    vaultApi.getLoginBreachScanStatus.mockResolvedValueOnce(finished).mockResolvedValueOnce(idle)
    const stop = controller.start()
    await new Promise((resolve) => setTimeout(resolve, 0))
    expect(controller.state.value().breachScan).toEqual(finished)
    stopped()
    await new Promise((resolve) => setTimeout(resolve, 0))
    stop()
    expect(controller.state.value().breachScan).toEqual(idle)
  })

  it('shows an error instead of asking again when the retry is refused too', async () => {
    const { controller, presence } = harness()
    vaultApi.startLoginBreachScan.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.startBreachScan()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.startLoginBreachScan).toHaveBeenCalledTimes(2)
    expect(presence.state.value().open).toBe(false)
    expect(controller.state.value().breachScanError).toBe('The vault changed before the check could start. Try again.')
  })

  it('keeps the last finished report when the retry is refused too', async () => {
    const { controller, presence } = harness()
    const finished = { phase: 'finished', checked: 4, total: 4, results: [] }
    controller.state.patch({ breachScan: finished as never })
    vaultApi.startLoginBreachScan.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.startBreachScan()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(controller.state.value().breachScan).toEqual(finished)
  })

  it('does not open the prompt when the vault locked before the refusal arrived', async () => {
    const { controller, presence } = harness()
    let refuse: (error: Error) => void = () => {}
    vaultApi.startLoginBreachScan.mockImplementation(() => new Promise((_, reject) => { refuse = reject }))
    const pending = controller.startBreachScan()
    controller.clearSecrets()
    refuse(new Error('presenceRequired'))
    await pending
    expect(presence.state.value().open).toBe(false)
    expect(controller.state.value()).toMatchObject({ breachScan: null, breachScanError: '' })
  })
})

describe('asking for the master password before merging duplicates', () => {
  const merged = { id: 'login-a', snapshot: {}, revisionBackupName: null }

  function readyToMerge(controller: ReturnType<typeof harness>['controller']) {
    const entries = [{ id: 'login-a' }, { id: 'login-b' }] as CleanupEntry[]
    controller.state.patch({ mergeCandidate: { group: { id: 'group-a' } as DuplicateGroup, entries }, mergeKeepId: 'login-a' })
  }

  it('opens the prompt when the vault refuses and merges once after a correct password', async () => {
    const { controller, feedback, presence } = harness()
    readyToMerge(controller)
    vaultApi.mergeDuplicateLogins.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce(merged)
    vaultApi.getDuplicateGroups.mockResolvedValue([])
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.confirmMerge()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'merge-duplicates' })
    expect(feedback.state.value().errorMessage).toBe('')
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenCalledTimes(2)
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenLastCalledWith('login-a', ['login-b'], {})
    expect(feedback.state.value().notice?.title).toBe('Duplicates merged')
    expect(controller.state.value().mergeCandidate).toBeNull()
  })

  it('closes the merge dialog so the prompt is not hidden behind it, and merges the same choice after the password', async () => {
    const { controller, modal, presence } = harness()
    readyToMerge(controller)
    modal.open({ kind: 'merge' })
    vaultApi.mergeDuplicateLogins.mockRejectedValueOnce(new Error('presenceRequired')).mockResolvedValueOnce(merged)
    vaultApi.getDuplicateGroups.mockResolvedValue([])
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.confirmMerge()
    expect(modal.state.value().active).toBeNull()
    expect(presence.state.value().open).toBe(true)
    controller.state.patch({ mergeKeepId: 'login-b' })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenLastCalledWith('login-a', ['login-b'], {})
  })

  it('merges nothing when the person cancels the prompt', async () => {
    const { controller, presence } = harness()
    readyToMerge(controller)
    vaultApi.mergeDuplicateLogins.mockRejectedValueOnce(new Error('presenceRequired'))
    await controller.confirmMerge()
    presence.cancel()
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenCalledTimes(1)
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(controller.state.value().mergeKeepId).toBe('login-a')
  })

  it('merges nothing after a wrong password', async () => {
    const { controller, presence } = harness()
    readyToMerge(controller)
    vaultApi.mergeDuplicateLogins.mockRejectedValueOnce(new Error('presenceRequired'))
    vaultApi.grantPresence.mockRejectedValueOnce(new Error('That master password is not right.'))
    await controller.confirmMerge()
    presence.state.patch({ secret: 'fictional wrong password' })
    await presence.confirm()
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenCalledTimes(1)
    expect(presence.state.value().open).toBe(true)
  })

  it('shows an error instead of a second prompt when the retry is refused too', async () => {
    const { controller, feedback, presence } = harness()
    readyToMerge(controller)
    vaultApi.mergeDuplicateLogins.mockRejectedValue(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.confirmMerge()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenCalledTimes(2)
    expect(presence.state.value().open).toBe(false)
    expect(feedback.state.value().errorMessage).toBe('The vault changed before Sesame could merge. Try again.')
    expect(vaultApi.recordDiagnostic).not.toHaveBeenCalled()
  })

  it('does not merge after the vault locked while the prompt was open', async () => {
    const { controller, presence } = harness()
    readyToMerge(controller)
    vaultApi.mergeDuplicateLogins.mockRejectedValueOnce(new Error('presenceRequired'))
    vaultApi.grantPresence.mockResolvedValue(undefined)
    await controller.confirmMerge()
    controller.clearSecrets()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenCalledTimes(1)
  })

  it('sends one merge when confirm is pressed twice', async () => {
    const { controller } = harness()
    readyToMerge(controller)
    vaultApi.mergeDuplicateLogins.mockResolvedValue(merged)
    vaultApi.getDuplicateGroups.mockResolvedValue([])
    await Promise.all([controller.confirmMerge(), controller.confirmMerge()])
    expect(vaultApi.mergeDuplicateLogins).toHaveBeenCalledTimes(1)
  })
})
