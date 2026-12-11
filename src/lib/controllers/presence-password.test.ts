import { beforeEach, describe, expect, it, vi } from 'vitest'

const vaultApi = vi.hoisted(() => ({ grantPresence: vi.fn() }))
vi.mock('../vault', () => ({ PRESENCE_REQUIRED: 'presenceRequired', ...vaultApi }))

import { createPresenceController } from './presence-controller'

beforeEach(() => vi.clearAllMocks())

describe('a prompt that hands the password to its action', () => {
  it('passes the typed password and closes on success without granting presence', async () => {
    const presence = createPresenceController()
    const run = vi.fn().mockResolvedValue(undefined)
    presence.askForPassword('set-pin', run)
    presence.state.patch({ secret: 'fictional master password' })

    await presence.confirm()

    expect(run).toHaveBeenCalledWith('fictional master password')
    expect(vaultApi.grantPresence).not.toHaveBeenCalled()
    expect(presence.state.value()).toMatchObject({ open: false, secret: '' })
  })

  it('stays open with the error and an empty field when the action fails', async () => {
    const presence = createPresenceController()
    presence.askForPassword('turn-on-hello', vi.fn().mockRejectedValue(new Error('Your current master password is not correct.')))
    presence.state.patch({ secret: 'fictional wrong password' })

    await presence.confirm()

    expect(presence.state.value()).toMatchObject({ open: true, secret: '', working: false, error: 'Your current master password is not correct.' })
  })

  it('does nothing without a password and forgets the action when cancelled', async () => {
    const presence = createPresenceController()
    const run = vi.fn()
    presence.askForPassword('set-pin', run)
    await presence.confirm()
    presence.cancel()
    presence.state.patch({ secret: 'fictional master password' })
    await presence.confirm()

    expect(run).not.toHaveBeenCalled()
  })

  it('still grants presence for the ordinary prompt', async () => {
    const presence = createPresenceController()
    const run = vi.fn()
    vaultApi.grantPresence.mockResolvedValue(undefined)
    presence.ask('reveal-field', run, presence.session())
    presence.state.patch({ secret: 'fictional master password' })

    await presence.confirm()

    expect(vaultApi.grantPresence).toHaveBeenCalledWith('fictional master password')
    expect(run).toHaveBeenCalled()
  })

  it('leaves a newer prompt alone when an older action settles', async () => {
    const presence = createPresenceController()
    let finishFirst: (() => void) = () => {}
    presence.askForPassword('set-pin', () => new Promise<void>((resolve) => { finishFirst = resolve }))
    presence.state.patch({ secret: 'fictional master password' })
    const first = presence.confirm()
    presence.clearSecrets()
    presence.askForPassword('turn-on-hello', vi.fn().mockResolvedValue(undefined))
    presence.state.patch({ secret: 'fictional typed again' })

    finishFirst()
    await first

    expect(presence.state.value()).toMatchObject({ open: true, intent: 'turn-on-hello', secret: 'fictional typed again' })
  })
})
