<script lang="ts">
  import { slidingSelection } from './sliding-selection'
  import { onMount, tick } from 'svelte'
  import SelectMenu from './SelectMenu.svelte'
  import Icon from '../Icon.svelte'
  import { SETTINGS_TABS, type SettingsTabId } from '../settings-tabs'
  import { summarizeUpdates, type UpdateSummary } from '../update-freshness-text'
  import type { BrowserIntegrationStatus, DesktopUpdateProgress, DiagnosticStatus, RecoveryReplacementStatus, ServerInspection, ServiceAccount, ServiceConnectionStatus, Theme } from '../types'
  import GeneralSettings from './GeneralSettings.svelte'
  import SecuritySettings from './SecuritySettings.svelte'
  import BrowserSettings from './BrowserSettings.svelte'
  import SyncSettings from './SyncSettings.svelte'
  import AccountSettings from './AccountSettings.svelte'
  import AboutSettings from './AboutSettings.svelte'
  import ExtrasSettings from './ExtrasSettings.svelte'
  import DataSettings from './DataSettings.svelte'
  import PasswordPresenceModal from './PasswordPresenceModal.svelte'
  import IssuedRecoveryKitModal from './IssuedRecoveryKitModal.svelte'
  import ViewHeader from './ViewHeader.svelte'
  export let theme: Theme = 'auto'
  export let siteIconsEnabled = false
  export let autoLockMinutes = 5
  export let autoLockOptions: number[] = []
  export let clipboardClearSeconds = 30
  export let clipboardClearOptions: number[] = []
  export let onSetClipboardClearSeconds: (seconds: number) => void
  export let pinUnlockAvailable = false
  export let pinWorking = false
  export let onTogglePin: () => void
  export let helloUnlockAvailable = false
  export let helloWorking = false
  export let onToggleHello: () => void
  export let onChangeMasterPassword: () => void
  export let recoveryReplacement: RecoveryReplacementStatus | null = null
  export let recoveryWorking = false
  export let recoveryPresenceIntent: 'request-kit' | 'issue-kit' | null = null
  export let recoveryPresencePassword = ''
  export let recoveryPruneBackups = false
  export let issuedRecoveryKit = ''
  export let issuedRecoveryConfirmed = false
  export let issuedBackupsPruned = false
  export let issuedBackupsRemaining: number | null = null
  export let issuedKeyChanged = true
  export let onRequestRecoveryKit: () => void = () => {}
  export let onIssueRecoveryKit: () => void = () => {}
  export let onCancelRecoveryRequest: () => void = () => {}
  export let onConfirmRecoveryPresence: () => void = () => {}
  export let onCancelRecoveryPresence: () => void = () => {}
  export let onFinishIssuedRecoveryKit: () => void = () => {}
  export let keepInTray = true
  export let trayWorking = false
  export let onToggleTray: () => void
  export let autostartEnabled = false
  export let autostartWorking = false
  export let onToggleAutostart: () => void
  export let screenCaptureAllowed = false
  export let screenCaptureKnown = true
  export let screenCaptureWorking = false
  export let onToggleScreenCapture: () => void = () => {}
  export let requirePasswordForSecrets = false
  export let requirePasswordForSecretsKnown = true
  export let requirePasswordForSecretsWorking = false
  export let onToggleRequirePasswordForSecrets: () => void = () => {}
  export let quickAccessShortcut = 'Ctrl+Alt+S'
  export let quickAccessShortcutWorking = false
  export let onUpdateQuickAccessShortcut: (accelerator: string) => void
  export let onSetTheme: (value: Theme) => void
  export let onSetSiteIconsEnabled: (enabled: boolean) => void
  export let siteIconsWorking = false
  export let siteIconsPresenceRequired = false
  export let siteIconsPresencePassword = ''
  export let errorMessage = ''
  export let onConfirmSiteIconsPresence: () => void
  export let onCancelSiteIconsPresence: () => void
  export let websiteIconCacheWorking = false
  export let websiteIconCacheEntryCount = 0
  export let websiteIconCacheIconCount = 0
  export let websiteIconCacheSizeBytes = 0
  export let onClearWebsiteIconCache: () => void
  export let onSetAutoLockMinutes: (minutes: number) => void
  export let onManageData: () => void
  export let diagnosticEventCount = 0
  export let diagnosticErrorCount = 0
  export let diagnosticWorking = false
  export let diagnosticStatus: DiagnosticStatus = { exists: false, eventCount: 0, errorCount: 0, sizeBytes: 0, localOnly: true, byOperation: [], byCode: [], recent: [] }
  export let onExportDiagnostics: () => void
  export let onClearDiagnostics: () => void
  export let serviceConnection: ServiceConnectionStatus = { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }
  export let serviceWorking = false
  export let onLinkService: (code: string) => void
  export let onInspectServer: (input: string) => Promise<ServerInspection | null>
  export let onConnectServer: (input: string, code: string, fingerprint: string) => Promise<boolean>
  export let onDisconnectService: () => void
  export let onRefreshService: () => void
  export let serviceConnectionAvailable = true
  export let updateWorking = false
  export let updateProgress: DesktopUpdateProgress | null = null
  export let onCheckForUpdate: () => void
  export let onInstallUpdate: () => void
  export let updateChecksEnabled = true
  export let onSetUpdateChecks: (enabled: boolean) => void = () => {}
  export let updateSummary: UpdateSummary = summarizeUpdates({ status: null, enabled: true, selfUpdates: false, installed: '' })
  export let attention: SettingsTabId[] = []
  export let serviceAccount: ServiceAccount | null = null
  export let onOpenAccountPage: (page: 'account' | 'billing' | 'releases' | 'changelog' | 'source') => void = () => {}
  export let browserIntegration: BrowserIntegrationStatus | null = null
  export let browserIntegrationWorking = false
  export let onRefreshBrowserIntegration: () => void
  export let onRepairBrowserIntegration: () => void

  const tabs = SETTINGS_TABS
  export let tab: SettingsTabId = 'general'
  const tabButtons: HTMLButtonElement[] = []

  let compact = false
  let root: HTMLElement
  $: options = tabs.map(({ id, label }) => ({ value: id, label: attention.includes(id) ? `${label}, needs attention` : label }))

  onMount(() => {
    const query = window.matchMedia?.('(max-width: 860px)')
    if (!query) return
    const resize = async () => {
      if (compact === query.matches) return
      const focused = document.activeElement
      const switching = focused && root.contains(focused) && focused.closest('.settings-sections, .settings-layout > .sort-control')
      compact = query.matches
      if (!switching) return
      await tick()
      if (!root?.isConnected || document.activeElement !== document.body) return
      root.querySelector<HTMLElement>(compact ? '#settings-picker' : `#settings-tab-${tab}`)?.focus()
    }
    resize()
    query.addEventListener('change', resize)
    return () => query.removeEventListener('change', resize)
  })

  function selectSection(id: string) {
    const next = tabs.find((item) => item.id === id)
    if (!next || next.id === tab) return
    tab = next.id
    const workspace = root.closest('.workspace')
    if (workspace) workspace.scrollTop = 0
  }

  async function handleTabKeydown(event: KeyboardEvent, index: number) {
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') nextIndex = (index + 1) % tabs.length
    if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') nextIndex = (index - 1 + tabs.length) % tabs.length
    if (event.key === 'Home') nextIndex = 0
    if (event.key === 'End') nextIndex = tabs.length - 1
    if (nextIndex === null) return

    event.preventDefault()
    selectSection(tabs[nextIndex].id)
    await tick()
    tabButtons[nextIndex]?.focus()
  }
</script>

<section class="settings-view" bind:this={root}>
  <ViewHeader title="Settings" />
  <div class="settings-layout">
  {#if compact}
    <SelectMenu id="settings-picker" label="Settings section" value={tab} {options} onChange={selectSection} />
  {:else}
  <div class="settings-sections" role="tablist" aria-label="Settings sections" aria-orientation="vertical" use:slidingSelection>
    {#each tabs as item, index (item.id)}
      {#if item.id === 'about'}<hr aria-hidden="true" />{/if}
      <button
        bind:this={tabButtons[index]}
        id={`settings-tab-${item.id}`}
        role="tab"
        type="button"
        class:active={tab === item.id}
        aria-selected={tab === item.id}
        aria-controls={`settings-panel-${item.id}`}
        tabindex={tab === item.id ? 0 : -1}
        on:click={() => selectSection(item.id)}
        on:keydown={(event) => handleTabKeydown(event, index)}
      >
        <Icon name={item.icon} size={16} strokeWidth={1.9} />{item.label}{#if attention.includes(item.id)}<span class="settings-section-attention" aria-hidden="true"></span><span class="sr-only">, needs attention</span>{/if}
      </button>
    {/each}
  </div>

  {/if}
  <div id={`settings-panel-${tab}`} class="settings-panel" role={compact ? 'region' : 'tabpanel'}
    aria-label={compact ? tabs.find((item) => item.id === tab)?.label : undefined}
    aria-labelledby={compact ? undefined : `settings-tab-${tab}`}>
    {#key tab}
    {#if tab === 'general'}
      <GeneralSettings
        {theme}
        {onSetTheme}
        {siteIconsEnabled}
        {siteIconsWorking}
        {onSetSiteIconsEnabled}
        {websiteIconCacheWorking}
        {websiteIconCacheEntryCount}
        {websiteIconCacheIconCount}
        {websiteIconCacheSizeBytes}
        {onClearWebsiteIconCache}
        {keepInTray}
        {trayWorking}
        {onToggleTray}
        {autostartEnabled}
        {autostartWorking}
        {onToggleAutostart}
        {quickAccessShortcut}
        {quickAccessShortcutWorking}
        {onUpdateQuickAccessShortcut}
      />
    {:else if tab === 'security'}
      <SecuritySettings
        {autoLockMinutes}
        {autoLockOptions}
        {onSetAutoLockMinutes}
        {pinUnlockAvailable}
        {pinWorking}
        {onTogglePin}
        {helloUnlockAvailable}
        {helloWorking}
        {onToggleHello}
        {screenCaptureAllowed}
        {screenCaptureKnown}
        {screenCaptureWorking}
        {onToggleScreenCapture}
        {requirePasswordForSecrets}
        {requirePasswordForSecretsKnown}
        {requirePasswordForSecretsWorking}
        {onToggleRequirePasswordForSecrets}
        {clipboardClearSeconds}
        {clipboardClearOptions}
        {onSetClipboardClearSeconds}
        {onChangeMasterPassword}
        {recoveryReplacement}
        {recoveryWorking}
        {onRequestRecoveryKit}
        {onIssueRecoveryKit}
        {onCancelRecoveryRequest}
      />
    {:else if tab === 'browser'}
      <BrowserSettings
        {browserIntegration}
        {browserIntegrationWorking}
        {serviceConnectionAvailable}
        {onRefreshBrowserIntegration}
        {onRepairBrowserIntegration}
      />
    {:else if tab === 'account'}
      <AccountSettings
        {serviceAccount}
        {onOpenAccountPage}
        {serviceConnection}
        {serviceWorking}
        {serviceConnectionAvailable}
        {onLinkService}
        {onInspectServer}
        {onConnectServer}
        {onDisconnectService}
        {onRefreshService}
      />
    {:else if tab === 'sync'}
      <SyncSettings
        {serviceConnection}
        {serviceWorking}
        {serviceConnectionAvailable}
        {onLinkService}
        {onInspectServer}
        {onConnectServer}
        {onDisconnectService}
        {onRefreshService}
      />
    {:else if tab === 'extras'}
      <ExtrasSettings />
    {:else if tab === 'data'}
      <DataSettings
        {onManageData}
        {diagnosticEventCount}
        {diagnosticErrorCount}
        {diagnosticWorking}
        {diagnosticStatus}
        {onExportDiagnostics}
        {onClearDiagnostics}
      />
    {:else if tab === 'about'}
      <AboutSettings
        summary={updateSummary}
        {updateChecksEnabled}
        {updateWorking}
        {updateProgress}
        {onCheckForUpdate}
        {onInstallUpdate}
        {onSetUpdateChecks}
        onOpenPage={onOpenAccountPage}
      />
    {/if}
    {/key}
  </div>
  </div>
</section>

{#if recoveryPresenceIntent}
  <PasswordPresenceModal intent={recoveryPresenceIntent} bind:presenceSecret={recoveryPresencePassword} bind:pruneBackups={recoveryPruneBackups} errorMessage={errorMessage} onConfirm={onConfirmRecoveryPresence} onCancel={onCancelRecoveryPresence} />
{/if}
{#if issuedRecoveryKit}
  <IssuedRecoveryKitModal recoveryKit={issuedRecoveryKit} bind:confirmed={issuedRecoveryConfirmed} backupsPruned={issuedBackupsPruned} backupsRemaining={issuedBackupsRemaining} keyChanged={issuedKeyChanged} onDone={onFinishIssuedRecoveryKit} />
{/if}
{#if siteIconsPresenceRequired}
  <PasswordPresenceModal intent="enable-icons" bind:presenceSecret={siteIconsPresencePassword} errorMessage={errorMessage} onConfirm={onConfirmSiteIconsPresence} onCancel={onCancelSiteIconsPresence} />
{/if}
