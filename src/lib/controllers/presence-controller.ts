import { grantPresence, PRESENCE_REQUIRED } from '../vault'
import { controllerStore } from './controller-store'
import { messageFor } from './feedback-controller'

export type PresenceIntent = 'reveal-field' | 'copy-field' | 'check-password' | 'unlock-note' | 'clear-activity' | 'shorten-activity' | 'set-pin' | 'turn-on-hello' | 'turn-off-hello'

export function createPresenceController() {
  const state = controllerStore({
    open: false,
    intent: 'reveal-field' as PresenceIntent,
    secret: '',
    error: '',
    working: false,
  })
  let retry: (() => Promise<void> | void) | null = null
  let submit: ((secret: string) => Promise<void>) | null = null

  function close() {
    retry = null
    submit = null
    state.set({ open: false, intent: 'reveal-field', secret: '', error: '', working: false })
  }

  return {
    state,
    required(error: unknown): boolean {
      return error instanceof Error && error.message === PRESENCE_REQUIRED
    },
    ask(intent: PresenceIntent, run: () => Promise<void> | void) {
      retry = run
      submit = null
      state.set({ open: true, intent, secret: '', error: '', working: false })
    },
    askForPassword(intent: PresenceIntent, run: (secret: string) => Promise<void>) {
      retry = null
      submit = run
      state.set({ open: true, intent, secret: '', error: '', working: false })
    },
    async confirm() {
      const { secret, working } = state.value()
      if (submit && secret && !working) {
        const run = submit
        state.patch({ secret: '', working: true, error: '' })
        try {
          await run(secret)
        } catch (error) {
          if (submit === run) state.patch({ error: messageFor(error), working: false })
          return
        }
        if (submit === run) close()
        return
      }
      const run = retry
      if (!secret || !run || working) return
      state.patch({ secret: '', working: true, error: '' })
      try {
        await grantPresence(secret)
      } catch (error) {
        if (retry === run) state.patch({ error: messageFor(error), working: false })
        return
      }
      if (retry !== run) return
      close()
      await run()
    },
    cancel: close,
    clearSecrets: close,
  }
}

export type PresenceController = ReturnType<typeof createPresenceController>
