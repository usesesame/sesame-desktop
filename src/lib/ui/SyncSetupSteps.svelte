<script lang="ts">
  import { vaultText } from '../vault-text'
  import { syncOffText } from '../sync-offer'
  import type { ServiceConnectionStatus } from '../types'

  export let connection: ServiceConnectionStatus
  export let offer: boolean | null | undefined = undefined
  export let state = 'not_enrolled'
  export let working = false
  export let onStart: () => void
  export let onJoin: () => void
  export let onCheckAgain: () => void

  $: linked = connection.connected
  $: ownServer = Boolean(connection.serverAddress)
  $: linkedTo = ownServer
    ? `This desktop is paired with ${vaultText(connection.serverName) || connection.serverAddress}.`
    : 'This desktop is linked to your Sesame account.'
  $: vaultStep = !linked
    ? 'waiting'
    : state === 'joining'
      ? 'joining'
      : offer === false
        ? 'off'
        : offer === undefined
          ? 'checking'
          : state === 'no_vault'
            ? 'empty'
            : 'ready'
</script>

<section class="settings-group" aria-labelledby="settings-group-sync-setup">
  <h3 id="settings-group-sync-setup">Set up Sync</h3>
  <ol class="settings-list sync-steps">
    <li class="sync-step" class:current={!linked} aria-current={linked ? undefined : 'step'}>
      <span class="sync-step-number" aria-hidden="true">1</span>
      <div class="sync-step-body">
        <strong>Link this desktop</strong>
        {#if linked}
          <p><span class="sync-step-done">Done.</span> {linkedTo}</p>
        {:else}
          <p>Link it to your Sesame account, or pair it with your own server.</p>
          <div class="sync-step-controls"><slot /></div>
        {/if}
      </div>
    </li>
    <li class="sync-step" class:current={linked} aria-current={linked ? 'step' : undefined}>
      <span class="sync-step-number" aria-hidden="true">2</span>
      <div class="sync-step-body">
        <strong>Start or join a synced vault</strong>
        {#if vaultStep === 'waiting'}
          <p>You can do this once this desktop is linked.</p>
        {:else if vaultStep === 'checking'}
          <p role="status">Sesame is checking whether Sync is on for this server.</p>
        {:else if vaultStep === 'off'}
          <p>{syncOffText(ownServer)}</p>
          <div class="sync-step-actions">
            <button type="button" class="text-button" disabled={working} on:click={onCheckAgain}>Check again</button>
          </div>
        {:else if vaultStep === 'joining'}
          <p>Joining is paused on this device. Finish it with your master password.</p>
          <div class="sync-step-actions">
            <button type="button" class="primary-button settings-manage" disabled={working} on:click={onJoin}>
              Finish joining
            </button>
          </div>
        {:else if vaultStep === 'empty'}
          <p>
            The server has no synced vault for this account, either because none was set up yet or
            because it was reset. Start one here, and the vault on this device becomes the synced vault.
          </p>
          <div class="sync-step-actions">
            <button type="button" class="primary-button settings-manage" disabled={working} on:click={onStart}>
              Start a new synced vault
            </button>
          </div>
        {:else}
          <div class="sync-step-choices">
            <div class="sync-step-choice">
              <p>This is the first device you are syncing.</p>
              <button type="button" class="secondary-button settings-manage" disabled={working} on:click={onStart}>
                Start a new synced vault
              </button>
            </div>
            <div class="sync-step-choice">
              <p>Another device already syncs this vault.</p>
              <button type="button" class="secondary-button settings-manage" disabled={working} on:click={onJoin}>
                Join with a code
              </button>
            </div>
          </div>
          <p class="sync-step-note">
            To get a code for joining, use the device that already syncs. On that device, open Settings,
            choose Sync and then Add a device. Joining replaces the vault on this device with the synced
            vault. Sesame first saves a copy of this vault under Recovery copies. That copy opens with your
            master password and the recovery kit you have now, but Sesame cannot restore it over the synced
            vault. You keep your master password and get a new recovery kit.
          </p>
        {/if}
      </div>
    </li>
  </ol>
</section>

<style>
  .sync-steps {
    margin: 0;
    list-style: none;
  }
  .sync-step {
    display: grid;
    grid-template-columns: 1.25rem minmax(0, 1fr);
    gap: var(--space-3);
    padding: var(--space-4) 0;
    border-bottom: 1px solid var(--border-soft);
  }
  .sync-step:last-child {
    border-bottom: 0;
  }
  .sync-step-number {
    color: var(--text-faint, var(--text-muted));
    font-size: var(--type-3);
    font-variant-numeric: tabular-nums;
    line-height: 1.5;
  }
  .sync-step.current .sync-step-number {
    color: var(--text-heading);
    font-weight: var(--weight-bold);
  }
  .sync-step-body {
    min-width: 0;
  }
  .sync-step-body > strong {
    display: block;
    color: var(--text-heading);
    font-size: var(--type-3);
    font-weight: var(--weight-medium);
    line-height: 1.5;
  }
  .sync-step-body p {
    margin: var(--space-1) 0 0;
    color: var(--text-muted);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .sync-step-done {
    color: var(--ok-text);
    font-weight: var(--weight-medium);
  }
  .sync-step-controls {
    margin-top: var(--space-2);
  }
  .sync-step-actions {
    margin-top: var(--space-3);
  }
  .sync-step-choices {
    margin-top: var(--space-2);
  }
  .sync-step-choice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2) var(--space-4);
    padding: var(--space-3) 0;
    border-bottom: 1px solid var(--border-soft);
  }
  .sync-step-choice p {
    flex: 1 1 14rem;
    margin: 0;
    color: var(--text);
    font-size: var(--type-3);
  }
  .sync-step-choice button {
    flex: none;
  }
  .sync-step-body p.sync-step-note {
    margin-top: var(--space-3);
  }
</style>
