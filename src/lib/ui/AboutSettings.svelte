<script lang="ts">
  import { describeFreshness } from '../update-freshness-text'
  import { appVersion } from '../app-meta'
  import { platformCapabilities } from '../platform'
  import type { DesktopUpdateProgress, DesktopUpdateStatus } from '../types'

  export let desktopUpdate: DesktopUpdateStatus = { available: false }
  export let updateWorking = false
  export let updateProgress: DesktopUpdateProgress | null = null
  export let onCheckForUpdate: () => void
  export let onInstallUpdate: () => void

  $: freshnessNote = describeFreshness(desktopUpdate)
</script>

<div class="settings-groups">
  <section class="settings-group" aria-labelledby="settings-group-about-version">
    <h3 id="settings-group-about-version">Version</h3>
    <div class="settings-list">
      <article>
        {#if $platformCapabilities.desktopUpdates}
          <div class="setting-copy"><strong>Desktop updates</strong><p>{updateWorking && updateProgress ? `Downloading verified update${updateProgress.totalBytes ? `, ${Math.min(100, Math.round(updateProgress.downloadedBytes / updateProgress.totalBytes * 100))}% complete.` : '…'}` : desktopUpdate.available ? `Version ${desktopUpdate.version} is ready to install.${desktopUpdate.body ? ` ${desktopUpdate.body}` : ''}` : `Check the configured signed release feed. No Sesame account is required.${freshnessNote ? ` ${freshnessNote}` : ''}`}</p></div>
          {#if desktopUpdate.available}<button type="button" class="text-button" disabled={updateWorking} on:click={onInstallUpdate}>{updateWorking ? 'Installing…' : 'Install update'}</button>{:else}<button type="button" class="text-button" disabled={updateWorking} on:click={onCheckForUpdate}>{updateWorking ? 'Checking…' : 'Check now'}</button>{/if}
        {:else}
          <div class="setting-copy"><strong>Desktop updates</strong><p>Sesame does not update itself on this system. You are running {$appVersion ? `version ${$appVersion}` : 'this build'}. Update it the way you installed it to get security fixes.</p></div>
        {/if}
      </article>
    </div>
  </section>
</div>
