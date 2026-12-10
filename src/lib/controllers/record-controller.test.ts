import { beforeEach, describe, expect, it, vi } from 'vitest'
import { get } from 'svelte/store'
import type { AppStores } from '../stores/app-stores'
import type { VaultSnapshot } from '../types'
import { createFeedbackController } from './feedback-controller'
import { createModalController } from './modal-controller'
import { createPresenceController } from './presence-controller'
import { createRecordController, type RecordConfig } from './record-controller'

const vaultApi = vi.hoisted(() => ({
  PRESENCE_REQUIRED: 'presenceRequired',
  grantPresence: vi.fn(),
  recordDiagnostic: vi.fn(),
}))
vi.mock('../vault', () => vaultApi)

beforeEach(() => {
  vi.clearAllMocks()
})

interface FakeItem {
  id: string
  legacyFields?: never
}

interface FakeInput {
  id?: string
  title: string
}

function fakeSnapshot(): VaultSnapshot {
  return {} as VaultSnapshot
}

function fakeStores(): AppStores {
  const noRequest = { subscribe: () => () => {}, set: () => {}, patch: () => {}, value: () => ({ request: null }) }
  let vaultState = { status: {}, snapshot: null, loginCard: null }
  return {
    vault: {
      subscribe: () => () => {},
      set: (next: typeof vaultState) => { vaultState = next },
      patch: (values: Partial<typeof vaultState>) => { vaultState = { ...vaultState, ...values } },
      value: () => vaultState,
    },
    browserFill: noRequest,
    browserIdentityFill: noRequest,
    browserCardFill: noRequest,
    browserTotpFill: noRequest,
    browserSave: noRequest,
    browserChange: noRequest,
    browserCreate: noRequest,
    terminalApproval: noRequest,
  } as unknown as AppStores
}

function harness(overrides: Partial<RecordConfig<FakeItem, FakeInput>['api']> = {}) {
  const stores = fakeStores()
  const feedback = createFeedbackController()
  const modal = createModalController({ stores, feedback })
  const saved: FakeItem[] = []
  const deleted: string[] = []
  const config: RecordConfig<FakeItem, FakeInput> = {
    editorModal: { kind: 'card-editor' },
    deleteModalKind: 'delete-card',
    deleteModal: (id) => ({ kind: 'delete-card', cardId: id }),
    emptyDraft: () => ({ title: '' }),
    draftFrom: (item) => ({ id: item.id, title: 'loaded' }),
    draftTitle: (draft) => draft.title,
    api: {
      get: async (id) => ({ id, secretFields: [] }),
      save: async (input) => {
        const id = input.id ?? 'new-id'
        saved.push({ id })
        return { id, snapshot: fakeSnapshot() }
      },
      delete: async (id) => {
        deleted.push(id)
        return { deletedId: id, snapshot: fakeSnapshot() }
      },
      ...overrides,
    },
    copy: {
      addTitle: 'Add a thing',
      editTitle: 'Edit thing',
      savedNotice: (isNew, title) => ({ title: isNew ? 'Thing saved' : 'Thing updated', body: `${title} stored` }),
      deletedNotice: (title) => ({ title: 'Thing deleted', body: `${title} removed` }),
    },
  }
  const presence = createPresenceController()
  const controller = createRecordController({ stores, feedback, modal, presence }, config)
  return { controller, feedback, presence, modal, saved, deleted }
}

describe('createRecordController', () => {
  it('opens a fresh draft for a new record', () => {
    const { controller } = harness()
    controller.openNew()
    const state = get(controller.state)
    expect(state.draft).toEqual({ title: '' })
    expect(state.editorTitle).toBe('Add a thing')
  })

  it('loads an existing record into the draft', async () => {
    const { controller } = harness()
    await controller.openEditor('item-1')
    const state = get(controller.state)
    expect(state.draft).toEqual({ id: 'item-1', title: 'loaded' })
    expect(state.editorTitle).toBe('Edit thing')
    expect(state.loading).toBe(false)
  })

  it('saves a new draft and shows the saved notice', async () => {
    const { controller, feedback, saved } = harness()
    controller.openNew()
    controller.setDraft({ title: 'Mine' })
    await controller.save()
    expect(saved).toEqual([{ id: 'new-id' }])
    expect(get(feedback.state).notice).toEqual({ title: 'Thing saved', message: '\u2068Mine\u2069 stored' })
    expect(get(controller.state).draft).toEqual({ title: '' })
  })

  it('asks for the master password when a save is refused and saves the same draft once', async () => {
    const attempts: FakeInput[] = []
    const { controller, presence, modal } = harness({
      save: async (input) => {
        attempts.push(input)
        if (attempts.length === 1) throw new Error('presenceRequired')
        return { id: 'new-id', snapshot: fakeSnapshot() }
      },
    })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openNew()
    controller.setDraft({ title: 'Fictional card' })
    await controller.save()
    expect(presence.state.value()).toMatchObject({ open: true, intent: 'save-secret' })
    expect(get(controller.state).draft).toEqual({ title: 'Fictional card' })
    expect(modal.state.value().active?.kind).toBe('card-editor')
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password')
    expect(attempts).toEqual([{ title: 'Fictional card' }, { title: 'Fictional card' }])
    expect(modal.state.value().active).toBeNull()
  })

  it('opens no prompt for a refusal that arrives after the vault locked', async () => {
    let refuse: () => void = () => {}
    const attempts: FakeInput[] = []
    const { controller, presence } = harness({
      save: (input) => {
        attempts.push(input)
        return new Promise((_, reject) => { refuse = () => reject(new Error('presenceRequired')) })
      },
    })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openNew()
    controller.setDraft({ title: 'Fictional card' })
    const saving = controller.save()
    presence.clearSecrets()
    controller.clearSecrets()
    refuse()
    await saving
    expect(presence.state.value().open).toBe(false)
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(attempts).toEqual([{ title: 'Fictional card' }])
  })

  it('saves nothing when the prompt is cancelled, the password is wrong or the vault locks', async () => {
    const attempts: FakeInput[] = []
    const { controller, presence } = harness({
      save: async (input) => {
        attempts.push(input)
        throw new Error('presenceRequired')
      },
    })
    controller.openNew()
    controller.setDraft({ title: 'Fictional card' })
    await controller.save()
    presence.cancel()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()

    vaultApi.grantPresence.mockRejectedValue(new Error('That master password does not open this vault.'))
    await controller.save()
    presence.state.patch({ secret: 'fictional wrong password' })
    await presence.confirm()
    expect(presence.state.value()).toMatchObject({ open: true, error: 'That master password does not open this vault.' })

    presence.clearSecrets()
    controller.clearSecrets()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(attempts).toHaveLength(2)
    expect(get(controller.state).draft).toEqual({ title: '' })
  })

  it('shows an error instead of asking again when the retry is refused too', async () => {
    const attempts: FakeInput[] = []
    const { controller, feedback, presence } = harness({
      save: async (input) => {
        attempts.push(input)
        throw new Error('presenceRequired')
      },
    })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openNew()
    controller.setDraft({ title: 'Fictional card' })
    await controller.save()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(attempts).toHaveLength(2)
    expect(presence.state.value().open).toBe(false)
    expect(get(feedback.state).errorMessage).toBe('The vault changed before Sesame could save. Try again.')
    expect(get(controller.state).draft).toEqual({ title: 'Fictional card' })
  })

  it('says so when another save is still running once the password is accepted', async () => {
    const attempts: FakeInput[] = []
    const { controller, feedback, presence } = harness({
      save: async (input) => {
        attempts.push(input)
        throw new Error('presenceRequired')
      },
    })
    vaultApi.grantPresence.mockResolvedValue(undefined)
    controller.openNew()
    controller.setDraft({ title: 'Fictional card' })
    await controller.save()
    controller.state.patch({ saving: true })
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()
    expect(attempts).toHaveLength(1)
    expect(get(feedback.state).errorMessage).toBe('Sesame was busy with something else. Try again.')
  })

  it('ignores a second save while one is in flight', async () => {
    let release: () => void = () => {}
    const attempts: FakeInput[] = []
    const { controller } = harness({
      save: (input) => {
        attempts.push(input)
        return new Promise((resolve) => { release = () => resolve({ id: 'new-id', snapshot: fakeSnapshot() }) })
      },
    })
    controller.openNew()
    controller.setDraft({ title: 'Fictional card' })
    const first = controller.save()
    await controller.save()
    release()
    await first
    expect(attempts).toHaveLength(1)
  })

  it('deletes a record and shows the deleted notice', async () => {
    const { controller, feedback, deleted } = harness()
    controller.requestDelete('item-1', 'Mine')
    expect(get(controller.state).deleteCandidate).toEqual({ id: 'item-1', title: 'Mine' })
    await controller.confirmDelete()
    expect(deleted).toEqual(['item-1'])
    expect(get(feedback.state).notice).toMatchObject({ title: 'Thing deleted', message: '\u2068Mine\u2069 removed', action: { label: 'Undo' } })
    expect(get(controller.state).deleteCandidate).toBeNull()
  })

  it('reports an error and keeps the candidate on delete failure', async () => {
    const { controller, feedback } = harness({
      delete: async () => { throw new Error('That saved item no longer exists.') },
    })
    controller.requestDelete('item-1', 'Mine')
    await controller.confirmDelete()
    expect(get(controller.state).deleteCandidate).toEqual({ id: 'item-1', title: 'Mine' })
    expect(get(feedback.state).errorMessage).toBe('That saved item no longer exists.')
  })
})
