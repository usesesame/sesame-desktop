/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { platformCapabilities } from '../platform'
import SettingsView from './SettingsView.svelte'

vi.mock('../vault', () => ({ getPlatformCapabilities: vi.fn() }))

const hostCapabilities = { pinUnlock: false, biometricUnlock: false, autoType: false, browserIntegration: false, sessionAutoLock: false, systemIdle: false, screenLockMonitoring: false, quickAccessShortcut: false, accountLinking: false, desktopUpdates: false, windowControls: false }

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
  platformCapabilities.set({ os: 'linux', ...hostCapabilities })
})

afterEach(() => {
  vi.unstubAllGlobals()
  cleanup()
  document.body.replaceChildren()
})

async function renderSecurityTab(props: Record<string, unknown> = {}) {
  const rendered = render(SettingsView, {
    props: {
      onTogglePin: vi.fn(),
      onToggleHello: vi.fn(),
      onChangeMasterPassword: vi.fn(),
      onToggleTray: vi.fn(),
      onToggleAutostart: vi.fn(),
      onUpdateQuickAccessShortcut: vi.fn(),
      onSetTheme: vi.fn(),
      onSetSiteIconsEnabled: vi.fn(),
      onConfirmSiteIconsPresence: vi.fn(),
      onCancelSiteIconsPresence: vi.fn(),
      onClearWebsiteIconCache: vi.fn(),
      onSetAutoLockMinutes: vi.fn(),
      onSetClipboardClearSeconds: vi.fn(),
      onManageData: vi.fn(),
      onExportDiagnostics: vi.fn(),
      onClearDiagnostics: vi.fn(),
      onLinkService: vi.fn(),
      onDisconnectService: vi.fn(),
      onRefreshService: vi.fn(),
      onCheckForUpdate: vi.fn(),
      onInstallUpdate: vi.fn(),
      onRefreshBrowserIntegration: vi.fn(),
      onRepairBrowserIntegration: vi.fn(),
      onOpenWebsite: vi.fn(),
      ...props,
    },
  } as never)
  await fireEvent.click(screen.getByRole('tab', { name: /Security/ }))
  return rendered
}

test('the strict re-prompt switch is off by default and toggles when pressed', async () => {
  const onToggleRequirePasswordForSecrets = vi.fn()
  await renderSecurityTab({ onToggleRequirePasswordForSecrets })

  const toggle = screen.getByRole('switch', { name: 'Ask for master password before showing or copying' })
  expect(toggle.getAttribute('aria-checked')).toBe('false')
  await fireEvent.click(toggle)
  expect(onToggleRequirePasswordForSecrets).toHaveBeenCalledTimes(1)
})

test('the strict re-prompt switch reflects the on state and disables while working', async () => {
  await renderSecurityTab({ requirePasswordForSecrets: true, requirePasswordForSecretsWorking: true })

  const toggle = screen.getByRole('switch', { name: 'Ask for master password before showing or copying' }) as HTMLButtonElement
  expect(toggle.getAttribute('aria-checked')).toBe('true')
  expect(toggle.disabled).toBe(true)
})

test('the strict re-prompt switch reports false and disables until the stored value is read', async () => {
  await renderSecurityTab({ requirePasswordForSecretsKnown: false })

  const toggle = screen.getByRole('switch', { name: 'Ask for master password before showing or copying' }) as HTMLButtonElement
  expect(toggle.getAttribute('aria-checked')).toBe('false')
  expect(toggle.disabled).toBe(true)
})
