import { grantPresence, PRESENCE_REQUIRED } from '../vault'
import { controllerStore } from './controller-store'
import { messageFor } from './feedback-controller'

export type PresenceIntent = 'reveal-field' | 'copy-field' | 'check-password' | 'unlock-note' | 'clear-activity' | 'shorten-activity' | 'set-pin' | 'turn-on-hello' | 'turn-off-hello' | 'turn-off-strict-presence' | 'link-account' | 'link-server' | 'disconnect-service' | 'scan-passwords' | 'delete-for-good' | 'merge-duplicates' | 'remove-attachment' | 'restore-recovery-copy' | 'resolve-conflict' | 'save-kit' | 'save-secret' | 'commit-import'

export const BUSY_AFTER_CHECK = 'Sesame was busy with something else. Try again.'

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
  let prompt = 0
  let sessions = 0

  function close() {
    prompt += 1
    retry = null
    submit = null
    state.set({ open: false, intent: 'reveal-field', secret: '', error: '', working: false })
  }

  return {
    state,
    required(error: unknown): boolean {
      return error instanceof Error && error.message === PRESENCE_REQUIRED
    },
    session(): number {
      return sessions
    },
    ask(intent: PresenceIntent, run: () => Promise<void> | void, since: number) {
      if (since !== sessions) return
      prompt += 1
      retry = run
      submit = null
      state.set({ open: true, intent, secret: '', error: '', working: false })
    },
    askForPassword(intent: PresenceIntent, run: (secret: string) => Promise<void>) {
      prompt += 1
      retry = null
      submit = run
      state.set({ open: true, intent, secret: '', error: '', working: false })
    },
    async confirm() {
      const { secret, working } = state.value()
      const asked = prompt
      if (submit && secret && !working) {
        const run = submit
        state.patch({ secret: '', working: true, error: '' })
        try {
          await run(secret)
        } catch (error) {
          if (prompt === asked) state.patch({ error: messageFor(error), working: false })
          return
        }
        if (prompt === asked) close()
        return
      }
      const run = retry
      if (!secret || !run || working) return
      state.patch({ secret: '', working: true, error: '' })
      try {
        await grantPresence(secret)
      } catch (error) {
        if (prompt === asked) state.patch({ error: messageFor(error), working: false })
        return
      }
      if (prompt !== asked) return
      close()
      await run()
    },
    cancel: close,
    clearSecrets() {
      sessions += 1
      close()
    },
  }
}

export type PresenceController = ReturnType<typeof createPresenceController>
