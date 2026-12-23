// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { startCarryingPreferences } from './carry-preferences'
import { readTheme, storeAutoLock, storeClipboardClearSeconds, storeTheme, type CarriedPreferences } from './preferences'

let stop: () => void = () => undefined

beforeEach(() => localStorage.clear())
afterEach(() => {
  stop()
  localStorage.clear()
})

function recorder(outcome: (call: number) => Promise<void> = () => Promise.resolve()) {
  const saved: CarriedPreferences[] = []
  const save = vi.fn((preferences: CarriedPreferences) => {
    saved.push(preferences)
    return outcome(saved.length)
  })
  return { save, saved }
}

describe('carrying preferences to the profile', () => {
  it('writes the stored choices when the app starts', async () => {
    localStorage.setItem('sesame-theme', 'dark')
    localStorage.setItem('sesame-auto-lock', '15')
    localStorage.setItem('sesame-clipboard-clear', '60')
    localStorage.setItem('sesame-beta-onboarding-v1', 'dismissed')
    localStorage.setItem('sesame-sync-notice-v1', 'seen')
    localStorage.setItem('sesame-recovery-verified-v1', 'verified')
    localStorage.setItem('sesame-keep-in-tray', 'disabled')
    localStorage.setItem('sesame-panel-widths', '{"list":420}')
    localStorage.setItem('sesame-sort-mode', 'weakest')
    localStorage.setItem('sesame-quick-access-shortcut', 'Ctrl+Shift+Space')
    localStorage.setItem('sesame-update-checks', 'disabled')
    localStorage.setItem('sesame-site-icons', 'enabled')
    const { save, saved } = recorder()
    stop = startCarryingPreferences(save)
    await vi.waitFor(() => expect(saved).toHaveLength(1))
    expect(saved[0]).toEqual({
      theme: 'dark',
      autoLockMinutes: 15,
      clipboardClearSeconds: 60,
      keepInTray: false,
      updateChecks: false,
      siteIcons: true,
      sortMode: 'weakest',
      quickAccessShortcut: 'Ctrl+Shift+Space',
      listWidth: 420,
      syncNoticeSeen: true,
      onboardingDismissed: true,
      recoveryVerified: true,
    })
  })

  it('writes the newest choices after changes made while a save is running', async () => {
    let finish: () => void = () => undefined
    const { save, saved } = recorder((call) => call === 1
      ? new Promise<void>((resolve) => { finish = resolve })
      : Promise.resolve())
    stop = startCarryingPreferences(save)
    await vi.waitFor(() => expect(saved).toHaveLength(1))
    storeAutoLock(1)
    storeClipboardClearSeconds(10)
    await Promise.resolve()
    expect(saved).toHaveLength(1)
    finish()
    await vi.waitFor(() => expect(saved).toHaveLength(2))
    expect(saved[1]).toMatchObject({ autoLockMinutes: 1, clipboardClearSeconds: 10 })
  })

  it('keeps the choice in the app when the profile cannot be written', async () => {
    const { save, saved } = recorder(() => Promise.reject(new Error('fictional full disk')))
    stop = startCarryingPreferences(save)
    await vi.waitFor(() => expect(saved).toHaveLength(1))
    storeTheme('light')
    await vi.waitFor(() => expect(saved).toHaveLength(2))
    expect(readTheme()).toBe('light')
    storeTheme('dark')
    await vi.waitFor(() => expect(saved).toHaveLength(3))
  })
})
