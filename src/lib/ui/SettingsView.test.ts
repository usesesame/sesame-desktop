/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { channelForVersion } from '../app-meta'
import { platformCapabilities } from '../platform'
import type { DesktopUpdateProgress, DesktopUpdateStatus, PlatformCapabilities } from '../types'
import { SETTINGS_TABS } from '../settings-tabs'
import SettingsView from './SettingsView.svelte'
import { summarizeUpdates } from '../update-freshness-text'

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}

vi.stubGlobal('ResizeObserver', ResizeObserverStub)

const linux = (overrides: Partial<PlatformCapabilities> = {}): PlatformCapabilities => ({
  os: 'linux',
  pinUnlock: false,
  biometricUnlock: false,
  autoType: false,
  browserIntegration: false,
  sessionAutoLock: false,
  systemIdle: false,
  screenLockMonitoring: false,
  quickAccessShortcut: false,
  accountLinking: false,
  desktopUpdates: false,
  windowControls: false,
  ...overrides,
})

beforeEach(() => {
  platformCapabilities.set(linux())
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

function renderSettings(overrides: Record<string, unknown> = {}) {
  const props = {
    onSetClipboardClearSeconds: vi.fn(),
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
    onSetUpdateChecks: vi.fn(),
    onOpenAccountPage: vi.fn(),
    ...overrides,
  }
  render(SettingsView, { props } as never)
  return props
}

function summary(status: DesktopUpdateStatus | null, selfUpdates: boolean, enabled = true) {
  return summarizeUpdates({ status, enabled, selfUpdates, installed: '0.7.0' })
}

test('a platform without self-updates can check and says how to update', async () => {
  const props = renderSettings({ tab: 'about', updateSummary: summary(null, false) })

  expect(screen.getByText(/Sesame does not update itself on this system/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Install and restart' })).toBeNull()
  await fireEvent.click(screen.getByRole('button', { name: 'Check now' }))
  expect(props.onCheckForUpdate).toHaveBeenCalledTimes(1)
})

test('a newer version on a platform without self-updates names it and offers no install', () => {
  renderSettings({ tab: 'about', updateSummary: summary({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' } }, false) })

  expect(screen.getByText('Sesame 0.7.1 is available')).toBeTruthy()
  expect(screen.getByText(/Update it the way you installed Sesame/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Install and restart' })).toBeNull()
})

test('a platform with self-updates can check the signed feed', async () => {
  platformCapabilities.set(linux({ desktopUpdates: true }))
  const props = renderSettings({ tab: 'about', updateSummary: summary({ available: false, reached: true, supported: true, freshness: { state: 'confirmed', at: 1_800_000_000 } }, true) })

  expect(screen.getByText('Sesame 0.7.0 is up to date')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Install and restart' })).toBeNull()
  await fireEvent.click(screen.getByRole('button', { name: 'Check now' }))
  expect(props.onCheckForUpdate).toHaveBeenCalledTimes(1)
})

test('an available update names the version and installs on request', async () => {
  platformCapabilities.set(linux({ desktopUpdates: true }))
  const props = renderSettings({ tab: 'about', updateSummary: summary({ available: true, reached: true, supported: true, version: '0.7.1' }, true) })

  expect(screen.getByText('Sesame 0.7.1 is ready to install')).toBeTruthy()
  await fireEvent.click(screen.getByRole('button', { name: 'Install and restart' }))
  expect(props.onInstallUpdate).toHaveBeenCalledTimes(1)
})

test('an update in progress blocks a second request and reports the download', () => {
  platformCapabilities.set(linux({ desktopUpdates: true }))
  const progress: DesktopUpdateProgress = { downloadedBytes: 50, totalBytes: 100 }
  renderSettings({ tab: 'about', updateSummary: summary({ available: true, reached: true, supported: true, version: '0.7.1' }, true), updateWorking: true, updateProgress: progress })

  expect(screen.getByText(/Downloading the verified update, 50% complete/)).toBeTruthy()
  const installing = screen.getByRole('button', { name: 'Installing…' }) as HTMLButtonElement
  expect(installing.disabled).toBe(true)
})

test('the automatic check switch shows its state and flips it', async () => {
  const props = renderSettings({ tab: 'about', updateChecksEnabled: false, updateSummary: summary(null, false, false) })

  const toggle = screen.getByRole('switch', { name: 'Check for updates automatically' })
  expect(toggle.getAttribute('aria-checked')).toBe('false')
  await fireEvent.click(toggle)
  expect(props.onSetUpdateChecks).toHaveBeenCalledWith(true)
})

test('About Sesame carries a dot only when asked to', () => {
  renderSettings({ attention: ['about'] })
  expect(screen.getByRole('tab', { name: 'About Sesame, needs attention' })).toBeTruthy()
  cleanup()

  renderSettings()
  expect(screen.queryByText(/needs attention/)).toBeNull()
})

test('a Linux desktop that reports no screen lock source says the vault will not follow the screen lock', () => {
  renderSettings({ tab: 'security' })

  expect(screen.getByText(/Lock the vault yourself before stepping away on this desktop/)).toBeTruthy()
})

test('a Linux desktop that reports a screen lock source shows no screen lock warning', () => {
  platformCapabilities.set(linux({ screenLockMonitoring: true }))
  renderSettings({ tab: 'security' })

  expect(screen.queryByText(/Lock the vault yourself before stepping away on this desktop/)).toBeNull()
})

test('Windows shows no screen lock warning', () => {
  platformCapabilities.set(linux({ os: 'windows', screenLockMonitoring: true }))
  renderSettings({ tab: 'security' })

  expect(screen.queryByText(/Lock the vault yourself before stepping away on this desktop/)).toBeNull()
})

const registered = { supported: true, hostAvailable: true, manifestReady: true, chromeRegistered: true, edgeRegistered: true, firefoxRegistered: true, ready: true, servedElsewhere: false, code: 'ready' as const }

function groupHeadings(): string[] {
  return screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent ?? '')
}

test.each([
  ['general', ['Appearance', 'This app', 'Shortcuts']],
  ['security', ['This device', 'Your vault key']],
  ['account', ['Sesame account', 'Your own server']],
  ['sync', ['Set up Sync', 'Sesame Sync']],
  ['browser', ['Extension', 'Saving']],
  ['extras', ['Email aliases', 'Command line']],
  ['data', ['Your vault', 'Diagnostics']],
  ['about', ['Version', `Sesame v${__SESAME_APP_VERSION__} · ${channelForVersion(__SESAME_APP_VERSION__)}`]],
])('the %s tab shows its own groups and no other tab\'s', (tab, headings) => {
  renderSettings({ tab })

  expect(groupHeadings()).toEqual(headings)
})

test('every tab in the list renders a panel with at least one group', () => {
  for (const item of SETTINGS_TABS) {
    renderSettings({ tab: item.id })
    const panel = screen.getByRole('tabpanel')
    expect(panel.getAttribute('aria-labelledby')).toBe(`settings-tab-${item.id}`)
    expect(within(panel).getAllByRole('heading', { level: 3 }).length).toBeGreaterThan(0)
    cleanup()
  }
})

test('each setting sits on its own tab', () => {
  renderSettings({ tab: 'general' })
  expect(screen.getByText('Theme')).toBeTruthy()
  expect(screen.getByText('Keyboard shortcuts')).toBeTruthy()
  expect(screen.queryByText('Sites Sesame never saves')).toBeNull()
  expect(screen.queryByText('Browser autofill setup')).toBeNull()
  cleanup()

  renderSettings({ tab: 'browser' })
  expect(screen.getByText('Browser autofill setup')).toBeTruthy()
  expect(screen.getByText('Sites Sesame never saves')).toBeTruthy()
  expect(screen.queryByRole('heading', { name: 'Sesame Sync' })).toBeNull()
  expect(screen.queryByText('Pairing link or server address')).toBeNull()
  cleanup()

  renderSettings({ tab: 'sync' })
  expect(screen.getAllByText('Pairing link or server address')).toHaveLength(1)
  expect(screen.queryByText('Sites Sesame never saves')).toBeNull()
  expect(screen.queryByText('Browser autofill setup')).toBeNull()
  expect(screen.queryByText('Theme')).toBeNull()
  expect(screen.queryByRole('switch', { name: 'Email aliases' })).toBeNull()
  cleanup()

  renderSettings({ tab: 'extras' })
  expect(screen.getAllByRole('switch', { name: 'Email aliases' })).toHaveLength(1)
  expect(screen.queryByText('Sites Sesame never saves')).toBeNull()
  expect(screen.queryByText('Pairing link or server address')).toBeNull()
  cleanup()

  renderSettings({ tab: 'account' })
  expect(screen.getAllByText('Pairing link or server address')).toHaveLength(1)
  expect(screen.queryByRole('heading', { name: 'Sesame Sync' })).toBeNull()
  expect(screen.queryByText('Check for updates automatically')).toBeNull()
  cleanup()

  renderSettings({ tab: 'about' })
  expect(screen.getAllByText('Check for updates automatically')).toHaveLength(1)
  expect(screen.queryByText('Theme')).toBeNull()
  expect(screen.queryByText('Pairing link or server address')).toBeNull()
})

test('updates leave General for About Sesame', () => {
  platformCapabilities.set(linux({ desktopUpdates: true }))
  renderSettings({ tab: 'general' })

  expect(screen.queryByText('Check for updates automatically')).toBeNull()
  expect(screen.queryByRole('button', { name: 'Check now' })).toBeNull()
})

test('the keyboard shortcut list names each key once', () => {
  renderSettings({ tab: 'general' })

  const keys = [...document.querySelectorAll('.shortcut-list dd')].map((item) => item.textContent)
  expect(keys.filter((key) => key === '/')).toHaveLength(1)
})

test('the quick access shortcut joins the Shortcuts group where the platform has one', () => {
  platformCapabilities.set(linux({ quickAccessShortcut: true }))
  renderSettings({ tab: 'general' })

  const shortcuts = screen.getByRole('heading', { name: 'Shortcuts' }).closest('section') as HTMLElement
  expect(within(shortcuts).getByText('Quick access shortcut')).toBeTruthy()
  expect(within(shortcuts).getByText('Keyboard shortcuts')).toBeTruthy()
})

test('the Account section shows the server connection group once', () => {
  renderSettings({ tab: 'account' })

  expect(screen.getAllByRole('heading', { name: 'Your own server' })).toHaveLength(1)
  expect(screen.getAllByText('Pairing link or server address')).toHaveLength(1)
})

test('a paired server of your own hides the Sesame account group', () => {
  renderSettings({ tab: 'account', serviceConnection: { state: 'connected', connected: true, online: true, syncAvailable: true, browserHelperAvailable: false, serverAddress: 'https://sync.example.test', serverName: 'Example server' } })

  expect(screen.queryByRole('heading', { name: 'Sesame account' })).toBeNull()
  expect(screen.getByRole('heading', { name: 'Your own server' })).toBeTruthy()
})

test('a working browser connection hides the Extension group and keeps Saving', () => {
  renderSettings({ tab: 'browser', browserIntegration: registered })

  expect(groupHeadings()).toEqual(['Browser pairing', 'Saving'])
})

test('a browser connection that another Sesame holds keeps the Extension group visible', () => {
  renderSettings({ tab: 'browser', browserIntegration: { ...registered, servedElsewhere: true } })

  expect(screen.getByRole('heading', { name: 'Extension' })).toBeTruthy()
  expect(screen.getByText('Used by another Sesame')).toBeTruthy()
})

test('the Sync tab opened by name is selected and labels its panel', () => {
  renderSettings({ tab: 'sync' })

  const syncTab = screen.getByRole('tab', { name: 'Sync' })
  expect(syncTab.getAttribute('aria-selected')).toBe('true')
  expect(syncTab.tabIndex).toBe(0)
  expect(screen.getByRole('tabpanel').getAttribute('aria-labelledby')).toBe(syncTab.id)
  expect(screen.getByRole('heading', { name: 'Sesame Sync' })).toBeTruthy()
})

test('arrow keys, Home and End move between sections and focus the new one', async () => {
  renderSettings()
  const names = SETTINGS_TABS.map((item) => item.label)
  const selected = () => screen.getAllByRole('tab').filter((tab) => tab.getAttribute('aria-selected') === 'true').map((tab) => tab.textContent?.trim())

  expect(names).toEqual(['General', 'Security', 'Account', 'Sync', 'Browser', 'Extras', 'Data', 'About Sesame'])
  expect(screen.getAllByRole('tab').map((tab) => tab.textContent?.trim())).toEqual(names)
  expect(screen.getByRole('tablist').getAttribute('aria-orientation')).toBe('vertical')
  const marker = screen.getByRole('tablist').querySelector('.segment-marker')
  expect(marker?.getAttribute('aria-hidden')).toBe('true')
  expect(selected()).toEqual(['General'])

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'General' }), { key: 'ArrowDown' })
  expect(selected()).toEqual(['Security'])
  expect(document.activeElement).toBe(screen.getByRole('tab', { name: 'Security' }))
  expect(screen.getByRole('heading', { name: 'This device' })).toBeTruthy()

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'Security' }), { key: 'ArrowDown' })
  expect(selected()).toEqual(['Account'])
  expect(screen.getByRole('heading', { name: 'Your own server' })).toBeTruthy()

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'Account' }), { key: 'ArrowUp' })
  expect(selected()).toEqual(['Security'])

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'Security' }), { key: 'ArrowRight' })
  expect(selected()).toEqual(['Account'])

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'Account' }), { key: 'End' })
  expect(selected()).toEqual(['About Sesame'])
  expect(screen.getByRole('tablist').querySelector('.segment-marker')).toBe(marker)
  expect(document.activeElement).toBe(screen.getByRole('tab', { name: 'About Sesame' }))
  expect(screen.getByRole('heading', { name: 'Version' })).toBeTruthy()

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'About Sesame' }), { key: 'ArrowUp' })
  expect(selected()).toEqual(['Data'])

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'Data' }), { key: 'ArrowDown' })
  await fireEvent.keyDown(screen.getByRole('tab', { name: 'About Sesame' }), { key: 'ArrowDown' })
  expect(selected()).toEqual(['General'])

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'General' }), { key: 'ArrowUp' })
  expect(selected()).toEqual(['About Sesame'])

  await fireEvent.keyDown(screen.getByRole('tab', { name: 'About Sesame' }), { key: 'Home' })
  expect(selected()).toEqual(['General'])
  expect(document.activeElement).toBe(screen.getByRole('tab', { name: 'General' }))
})

test('clicking a tab shows its panel', async () => {
  renderSettings()

  await fireEvent.click(screen.getByRole('tab', { name: 'Sync' }))

  expect(screen.getByRole('tab', { name: 'Sync' }).getAttribute('aria-selected')).toBe('true')
  expect(screen.getByRole('heading', { name: 'Sesame Sync' })).toBeTruthy()
  expect(screen.queryByRole('heading', { name: 'Appearance' })).toBeNull()
})

const hosted = { state: 'connected' as const, connected: true, online: true, syncAvailable: true, browserHelperAvailable: false, deviceName: 'Alex laptop' }

test('a linked account shows its email and its plan', () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  renderSettings({ tab: 'account', serviceConnection: hosted, serviceAccount: { billing: true, email: 'alex@example.test', plan: { state: 'active', interval: 'yearly', renewsAt: 1_827_828_000 } } })

  expect(screen.getByText('alex@example.test')).toBeTruthy()
  expect(screen.getByText('This desktop is linked as Alex laptop.')).toBeTruthy()
  expect(groupHeadings()).toEqual(['Sesame account', 'Plan', 'Your own server'])
  expect(screen.getByText('Sesame Sync, yearly')).toBeTruthy()
  expect(screen.getByRole('button', { name: 'Manage plan' })).toBeTruthy()
})

test('a linked username account shows its username in place of its email', () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  renderSettings({ tab: 'account', serviceConnection: hosted, serviceAccount: { billing: true, username: 'alex', email: 'alex@example.test', plan: { state: 'none' } } })

  expect(screen.getByText('alex')).toBeTruthy()
  expect(screen.queryByText('alex@example.test')).toBeNull()
})

test('a linked username account with no email still shows its username', () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  renderSettings({ tab: 'account', serviceConnection: hosted, serviceAccount: { billing: true, username: 'alex', plan: { state: 'none' } } })

  expect(screen.getByText('alex')).toBeTruthy()
  expect(screen.queryByText('Linked')).toBeNull()
})

test('a failed payment shows the chip and one primary action that opens the payment page', async () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  const props = renderSettings({ tab: 'account', serviceConnection: hosted, serviceAccount: { billing: true, email: 'alex@example.test', plan: { state: 'payment_due', interval: 'monthly', graceEndsAt: Math.floor(Date.now() / 1000) + 86_400 } } })

  expect(screen.getByText('Payment due')).toBeTruthy()
  const pay = screen.getByRole('button', { name: 'Update payment' })
  expect(pay.className).toContain('primary-button')
  expect(document.querySelectorAll('.settings-panel .primary-button')).toHaveLength(1)
  await fireEvent.click(pay)
  expect(props.onOpenAccountPage).toHaveBeenCalledWith('billing')
})

test('no plan button shows while billing is off', () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  renderSettings({ tab: 'account', serviceConnection: hosted, serviceAccount: { billing: false, email: 'alex@example.test', plan: { state: 'none' } } })

  expect(screen.getByText('No Sync plan')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'See Sync plans' })).toBeNull()
})

test('a link to your own server shows no plan and no account email', () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  renderSettings({ tab: 'account', serviceConnection: { ...hosted, serverAddress: 'https://sync.example.test', serverName: 'Example server' }, serviceAccount: { billing: true, email: 'alex@example.test', plan: { state: 'active' } } })

  expect(screen.queryByRole('heading', { name: 'Plan' })).toBeNull()
  expect(screen.queryByText('alex@example.test')).toBeNull()
})

test('an account that is not linked shows no plan, and an old email never shows', () => {
  platformCapabilities.set(linux({ accountLinking: true }))
  renderSettings({ tab: 'account', serviceAccount: { billing: true, email: 'alex@example.test', plan: { state: 'active' } } })

  expect(screen.queryByRole('heading', { name: 'Plan' })).toBeNull()
  expect(screen.queryByText('alex@example.test')).toBeNull()
  expect(screen.getByText('Not linked')).toBeTruthy()
  expect(screen.getAllByText('Sesame account')).toHaveLength(1)
})

test('Account carries a dot when asked to', () => {
  renderSettings({ attention: ['account'] })
  expect(screen.getByRole('tab', { name: 'Account, needs attention' })).toBeTruthy()
  expect(screen.getByRole('tab', { name: 'About Sesame' })).toBeTruthy()
})

test('About Sesame links to the releases page when it cannot install the waiting update, and to the source', async () => {
  const props = renderSettings({ tab: 'about', updateSummary: summary({ available: false, reached: true, supported: true, freshness: { state: 'newer_exists', version: '0.7.1' } }, false) })

  expect(screen.queryByRole('button', { name: /What’s new/ })).toBeNull()
  await fireEvent.click(screen.getByRole('button', { name: /Releases/ }))
  expect(props.onOpenAccountPage).toHaveBeenCalledWith('releases')
  await fireEvent.click(screen.getByRole('button', { name: /Source/ }))
  expect(props.onOpenAccountPage).toHaveBeenCalledWith('source')
  cleanup()

  renderSettings({ tab: 'about', updateSummary: summary({ available: false, reached: true, supported: true, freshness: { state: 'confirmed', at: 1_800_000_000 } }, false) })
  expect(screen.queryByRole('button', { name: /What’s new|Releases/ })).toBeNull()
  expect(screen.getByText(/^The newest release was confirmed on /)).toBeTruthy()
})

test('What’s new beside an installable update opens the changelog, not the release page', async () => {
  const props = renderSettings({ tab: 'about', updateSummary: summary({ available: true, reached: true, supported: true, version: '0.7.1' }, true) })

  expect(screen.queryByRole('button', { name: /Releases/ })).toBeNull()
  await fireEvent.click(screen.getByRole('button', { name: /What’s new/ }))
  expect(props.onOpenAccountPage).toHaveBeenCalledWith('changelog')
  expect(props.onOpenAccountPage).toHaveBeenCalledTimes(1)
})

test('compact settings keep attention labels and switch sections with the picker', async () => {
  const original = window.matchMedia
  window.matchMedia = vi.fn().mockReturnValue({ matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn() })
  try {
    renderSettings({ tab: 'general', attention: ['about'] })
    const trigger = await screen.findByRole('button', { name: 'Settings section: General' })
    await fireEvent.click(trigger)
    await fireEvent.click(screen.getByRole('option', { name: 'About Sesame, needs attention' }))
    expect(screen.getByRole('heading', { name: 'Version' })).toBeTruthy()
    expect(document.activeElement).toBe(trigger)
  } finally {
    window.matchMedia = original
  }
})

test('resizing transfers keyboard focus between section controls without taking it from the panel', async () => {
  const original = window.matchMedia
  let resize: () => Promise<void> = vi.fn()
  const query = { matches: false, addEventListener: (_: string, handler: () => Promise<void>) => { resize = handler }, removeEventListener: vi.fn() }
  window.matchMedia = vi.fn().mockReturnValue(query)
  try {
    renderSettings({ tab: 'about' })
    screen.getByRole('tab', { name: 'About Sesame' }).focus()
    query.matches = true
    await resize()
    const trigger = await screen.findByRole('button', { name: 'Settings section: About Sesame' })
    expect(document.activeElement).toBe(trigger)
    await fireEvent.click(trigger)
    screen.getByRole('option', { name: 'General' }).focus()
    query.matches = false
    await resize()
    expect(await screen.findByRole('tab', { name: 'About Sesame' })).toBe(document.activeElement)
    const control = screen.getByRole('tabpanel').querySelector('button')!
    control.focus()
    query.matches = true
    await resize()
    await screen.findByRole('button', { name: 'Settings section: About Sesame' })
    expect(document.activeElement).toBe(control)
  } finally {
    window.matchMedia = original
  }
})

test('the theme picker shows each icon and follows keyboard focus', async () => {
  const { onSetTheme } = renderSettings({ tab: 'general', theme: 'auto' })
  const group = within(screen.getByRole('group', { name: 'Theme' }))
  const light = group.getByRole('button', { name: 'Light', pressed: false })
  const system = group.getByRole('button', { name: 'System', pressed: true })
  const dark = group.getByRole('button', { name: 'Dark', pressed: false })
  expect(light.querySelector('svg circle')).toBeTruthy()
  expect(system.querySelector('svg rect')).toBeTruthy()
  expect(dark.querySelector('svg path')).toBeTruthy()
  for (const button of [light, system, dark]) expect(button.querySelector('svg')?.getAttribute('width')).toBe('18')
  system.focus()
  await fireEvent.keyDown(system, { key: 'ArrowLeft', ctrlKey: true })
  expect(onSetTheme).not.toHaveBeenCalled()
  for (const [key, button, theme] of [
    ['ArrowRight', dark, 'dark'], ['ArrowRight', light, 'light'], ['ArrowLeft', dark, 'dark'],
    ['Home', light, 'light'], ['End', dark, 'dark'], ['ArrowLeft', system, 'auto'],
  ] as const) {
    await fireEvent.keyDown(document.activeElement!, { key })
    expect(document.activeElement).toBe(button)
    expect(onSetTheme).toHaveBeenLastCalledWith(theme)
  }
})
