import { describe, expect, it } from 'vitest'
import { shouldShowSyncNotice } from './onboarding-controller'

describe('first-run Sync notice', () => {
  const pending = { betaOnboardingDismissed: true, preferenceLoaded: true, syncNoticeSeen: false }

  it('waits for the chosen setup action to close', () => {
    expect(shouldShowSyncNotice('none', pending, { kind: 'login-editor' })).toBe(false)
    expect(shouldShowSyncNotice('none', pending, { kind: 'import' })).toBe(false)
    expect(shouldShowSyncNotice('none', pending, { kind: 'pin-setup' })).toBe(false)
    expect(shouldShowSyncNotice('none', pending, null)).toBe(true)
  })

  it('stays closed during setup, while loading and after an answer', () => {
    expect(shouldShowSyncNotice('beta-warning', pending, null)).toBe(false)
    expect(shouldShowSyncNotice('none', { ...pending, betaOnboardingDismissed: false }, null)).toBe(false)
    expect(shouldShowSyncNotice('none', { ...pending, preferenceLoaded: false }, null)).toBe(false)
    expect(shouldShowSyncNotice('none', { ...pending, syncNoticeSeen: true }, null)).toBe(false)
  })
})
