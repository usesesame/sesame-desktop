<script lang="ts">
  import { appChannel, appVersion } from '../app-meta'
  import { platformCapabilities } from '../platform'
  import { vaultText } from '../vault-text'
  import Icon from '../Icon.svelte'
  import type { UpdateSummary } from '../update-freshness-text'
  import type { DesktopUpdateProgress } from '../types'

  export let summary: UpdateSummary
  export let updateChecksEnabled = true
  export let updateWorking = false
  export let updateProgress: DesktopUpdateProgress | null = null
  export let onCheckForUpdate: () => void
  export let onInstallUpdate: () => void
  export let onSetUpdateChecks: (enabled: boolean) => void
  export let onOpenPage: (page: 'releases' | 'changelog' | 'source') => void = () => {}

  $: build = $appVersion ? `Sesame v${$appVersion}${$appChannel ? ` · ${$appChannel}` : ''}` : 'Sesame'
  $: downloading = updateWorking && updateProgress
    ? `Downloading the verified update${updateProgress.totalBytes ? `, ${Math.min(100, Math.round(updateProgress.downloadedBytes / updateProgress.totalBytes * 100))}% complete.` : '…'}`
    : ''
  $: installable = summary.canInstall && $platformCapabilities.desktopUpdates
</script>

<div class="settings-groups">
  <section class="settings-group" aria-labelledby="settings-group-about-version">
    <h3 id="settings-group-about-version">Version</h3>
    <div class="settings-list">
      <article>
        <div class="setting-copy"><strong>{vaultText(summary.title)}</strong>{#if downloading || summary.detail}<p>{vaultText(downloading || summary.detail)}</p>{/if}</div>
        <div class="about-actions">
          {#if summary.releasesLink}<button type="button" class="text-button" on:click={() => onOpenPage(summary.canInstall ? 'changelog' : 'releases')}>{summary.canInstall ? 'What’s new' : 'Releases'} <Icon name="external" size={14} /></button>{/if}
          {#if installable}
            <button type="button" class="primary-button" disabled={updateWorking} on:click={onInstallUpdate}>{updateWorking ? 'Installing…' : 'Install and restart'}</button>
          {:else}
            <button type="button" class="text-button" disabled={updateWorking} on:click={onCheckForUpdate}>{updateWorking ? 'Checking…' : 'Check now'}</button>
          {/if}
        </div>
      </article>
      <article>
        <div class="setting-copy"><strong>Check for updates automatically</strong><p>Sesame checks when it starts and once a day, and every hour until a check gets through. The check goes to GitHub, needs no Sesame account and sends no account or vault details.</p></div>
        <button type="button" class="switch" class:active={updateChecksEnabled} role="switch" aria-checked={updateChecksEnabled} aria-label="Check for updates automatically" on:click={() => onSetUpdateChecks(!updateChecksEnabled)}><span></span></button>
      </article>
    </div>
  </section>
  <section class="settings-group" aria-labelledby="settings-group-about-sesame">
    <h3 id="settings-group-about-sesame">{build}</h3>
    <div class="settings-list">
      <article>
        <div class="setting-copy"><strong>Source code and licence</strong><p>Sesame is open source under the AGPL 3.0.</p></div>
        <button type="button" class="text-button" on:click={() => onOpenPage('source')}>Source <Icon name="external" size={14} /></button>
      </article>
    </div>
  </section>
</div>

<style>
  .about-actions { display: flex; flex: none; align-items: center; gap: var(--space-2); }
  .about-actions :global(.text-button), .settings-list :global(.text-button) { display: inline-flex; align-items: center; gap: 6px; }
</style>
