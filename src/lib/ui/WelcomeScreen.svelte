<script lang="ts">
  import { onMount } from 'svelte'
  import OpeningFrame from './OpeningFrame.svelte'
  import Icon from '../Icon.svelte'
  import { platformCapabilities } from '../platform'

  export let onStart: () => void
  export let onRestoreBackup: () => void
  export let errorMessage = ''

  let heading: HTMLHeadingElement

  onMount(() => heading?.focus({ preventScroll: true }))
</script>

<OpeningFrame animate={!errorMessage}>
  <section class="welcome-card" aria-labelledby="welcome-heading" aria-describedby="welcome-description">
    <h1 bind:this={heading} id="welcome-heading" tabindex="-1">Welcome to Sesame</h1>
    <p id="welcome-description" class="lede">
      Your passwords stay in an encrypted vault on this computer unless you turn on Sync.
    </p>

    <ul class="welcome-steps">
      <li><span class="step-icon"><Icon name="vault" size={17} /></span><span>Choose a master password.</span></li>
      <li><span class="step-icon"><Icon name="file-key" size={17} /></span><span>Save your recovery kit.</span></li>
      {#if $platformCapabilities.pinUnlock || $platformCapabilities.biometricUnlock}<li><span class="step-icon"><Icon name="key" size={17} /></span><span>Pick a {$platformCapabilities.biometricUnlock ? 'PIN or Windows Hello' : 'PIN'} for everyday unlock.</span></li>{/if}
    </ul>

    <button type="button" class="primary-button full" on:click={onStart}>Start setup</button>
    <button type="button" class="text-button restore-button" on:click={onRestoreBackup}>Restore from a backup</button>
    {#if errorMessage}<p class="form-error" role="alert">{errorMessage}</p>{/if}
    <p class="tiny-note">Already use Sync? Finish setup, then open Sync in Settings to replace this vault with your synced one.</p>
  </section>
</OpeningFrame>

<style>
  .welcome-card { min-width: 0; overflow-wrap: anywhere; }
  h1 {
    margin: 0 0 var(--space-3);
    color: var(--text-heading);
    font-family: var(--font-display);
    font-variation-settings: var(--font-display-settings);
    font-weight: var(--weight-regular);
    font-size: var(--type-6);
    line-height: 1.2;
  }
  .lede { margin: 0; color: var(--text-muted); font-size: var(--type-3); line-height: 1.55; }
  .welcome-steps { display: grid; gap: var(--space-3); margin: var(--space-5) 0 0; padding: 0; list-style: none; }
  .welcome-steps li {
    display: grid;
    grid-template-columns: var(--space-5) minmax(0, 1fr);
    gap: var(--space-2);
    color: var(--text);
    font-size: var(--type-3);
    line-height: 1.5;
  }
  .step-icon { display: grid; place-items: center; height: 1.5em; color: var(--accent-link); }
  .restore-button { width: 100%; min-height: var(--control-h-md); margin-top: var(--space-1); }
  .tiny-note { margin: var(--space-3) 0 0; border-top: 1px solid var(--border-soft); padding-top: var(--space-4); color: var(--text-muted); font-size: var(--type-2); line-height: 1.5; }
</style>
