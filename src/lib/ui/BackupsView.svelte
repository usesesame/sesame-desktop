<script lang="ts">
  import Icon from '../Icon.svelte'
  import ViewHeader from './ViewHeader.svelte'
  import type { RecoveryHealth } from '../types'

  export let health: RecoveryHealth | null = null
  export let currentRevision: number = 0
  export let exportPresenceRequired = false
  export let exportPresencePassword = ''
  export let errorMessage = ''
  export let backupBusy = false
  export let onExportBackup: () => void
  export let onConfirmPresence: () => void
  export let onBeginRestore: () => void
  export let onMakeBackup: () => void
  export let onOpenDrill: () => void

  function formatDate(iso: string | undefined): string {
    if (!iso) return 'never'
    const date = new Date(iso)
    return isNaN(date.getTime()) ? iso : date.toLocaleString()
  }

  $: exported = health?.lastExportedRevision === currentRevision
  $: verified = health?.lastVerifiedRevision === currentRevision
  $: status = verified ? 'good' : exported ? 'attention' : 'missing'
  $: statusMessage = verified
    ? 'Your backup is up to date and verified.'
    : exported
      ? 'Your backup is current, but the recovery drill has not been completed.'
      : 'No current backup has been recorded.'
</script>

<section class="backups-view">
  <ViewHeader title="Backups" description="Save an encrypted copy of your vault to another location.">
    <svelte:fragment slot="aside">
      {#if !exportPresenceRequired}
        <button type="button" class="primary-button" disabled={backupBusy} on:click={onExportBackup}>
          <Icon name="archive" size={17} />Export backup
        </button>
      {/if}
    </svelte:fragment>
  </ViewHeader>
  {#if exportPresenceRequired}
    <form class="presence-confirm" novalidate on:submit|preventDefault={onConfirmPresence}>
      <label for="backup-presence-password">Master password</label>
      <p class="backup-presence-note">Confirm your master password before exporting a vault backup.</p>
      <input
        id="backup-presence-password"
        name="backup-presence-password"
        type="password"
        bind:value={exportPresencePassword}
        autocomplete="current-password"
        spellcheck="false"
        aria-invalid={Boolean(errorMessage)}
        aria-describedby={errorMessage ? 'backup-presence-error' : undefined}
      />
      {#if errorMessage}<p id="backup-presence-error" class="form-error" role="alert">{errorMessage}</p>{/if}
      <button type="submit" class="primary-button" disabled={!exportPresencePassword}>Confirm and export</button>
    </form>
  {/if}
  {#if health}
    <div class="recovery-health recovery-health-{status}">
      <p class="recovery-health-head"><span class="recovery-health-dot" aria-hidden="true"></span><strong>Recovery health</strong><span class="recovery-health-meta">Last export: {formatDate(health.lastExportedAt)} · Last verified: {formatDate(health.lastVerifiedAt)}</span></p>
      <p class="recovery-health-message">{statusMessage}</p>
    </div>
  {/if}
  <div class="backup-list utility-list">
    <article>
      <Icon name="folder" size={21} />
      <div>
        <h3>Save a snapshot on this computer</h3>
        <p>A local copy is encrypted, but it does not protect against disk failure.</p>
      </div>
      <button type="button" class="secondary-button" disabled={backupBusy} on:click={onMakeBackup}>Save snapshot</button>
    </article>
    <article>
      <Icon name="shield" size={21} />
      <div>
        <h3>Run a recovery drill</h3>
        <p>Test opening a backup file without changing your active vault.</p>
      </div>
      <button type="button" class="secondary-button" on:click={onOpenDrill}>Test a backup</button>
    </article>
    <article>
      <Icon name="refresh" size={21} />
      <div>
        <h3>Restore from a backup</h3>
        <p>Sesame verifies the backup and keeps a local safety copy before replacing your vault.</p>
      </div>
      <button type="button" class="secondary-button" on:click={onBeginRestore}>Choose backup</button>
    </article>
  </div>
  <p class="backup-reminder"><strong>Before you rely on Sesame:</strong> Keep two copies in separate places and test one with a drill.</p>
</section>

<style>
  .presence-confirm { display: grid; gap: var(--space-2); max-width: 32rem; margin-top: var(--space-5); }
  .presence-confirm label { font-size: var(--type-3); font-weight: var(--weight-bold); }
  .presence-confirm button { justify-self: start; margin-top: var(--space-1); }
  .backup-presence-note { margin: 0; color: var(--text-muted); font-size: var(--type-2); }
  .presence-confirm input {
    width: 100%;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text);
  }
  .recovery-health {
    display: grid;
    gap: var(--space-1);
    margin-top: var(--space-5);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-xl);
    background: var(--surface);
    box-shadow: var(--shadow-raised);
  }
  .recovery-health-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
  }
  .recovery-health-dot {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 50%;
    background: var(--text-faint);
  }
  .recovery-health-good .recovery-health-dot { background: var(--ok-text); }
  .recovery-health-attention .recovery-health-dot { background: var(--warn-text); }
  .recovery-health-missing .recovery-health-dot { background: var(--danger); }
  .recovery-health-head strong { color: var(--text-heading); font-size: var(--type-3); }
  .recovery-health-meta { margin-left: auto; color: var(--text-muted); font-size: var(--type-2); }
  .recovery-health-message { margin: 0; color: var(--text-muted); font-size: var(--type-2); }
</style>
