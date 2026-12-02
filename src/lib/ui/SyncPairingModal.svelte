<script lang="ts">
  import ModalShell from './ModalShell.svelte'

  export let open = false
  export let code = ''
  export let phase: 'idle' | 'password' | 'starting' | 'waiting' | 'done' = 'idle'
  export let secondsLeft = 0
  export let doneLabel = ''
  export let error = ''
  export let olderKeyRefused = false
  export let allowOlderKeys = false
  export let onClose: () => void
  export let onRetry: () => void
  export let onStart: (masterPassword: string) => void

  let password = ''

  $: if (!open || phase !== 'password') password = ''

  function start() {
    if (!password) return
    const entered = password
    password = ''
    onStart(entered)
  }

  $: minutes = Math.floor(secondsLeft / 60)
  $: seconds = String(secondsLeft % 60).padStart(2, '0')
  let codeShown = false
  $: if (phase === 'waiting') codeShown = true
  $: if (phase === 'starting' || !open) codeShown = false
  $: grouped = code.length === 10 ? `${code.slice(0, 5)} ${code.slice(5)}` : code
</script>

{#if open}
  <ModalShell {open} {onClose} labelledby="sync-pairing-title" describedby="sync-pairing-body" ariaBusy={phase === 'waiting' || phase === 'starting'}>
    <h2 id="sync-pairing-title">Add a device</h2>
    <div id="sync-pairing-body">
      {#if phase === 'done'}
        <p class="modal-lede" role="status">{doneLabel} was added to this vault.</p>
      {:else if phase === 'waiting'}
        <p class="modal-lede">
          Type this code on the other computer to add it to this vault. Keep this window open until
          it finishes.
        </p>
        <p class="pairing-code" aria-label="Pairing code">{grouped}</p>
        <p class="pairing-note" role="status">
          The code works once and expires in {minutes}:{seconds}. It is never sent to the server.
        </p>
        <p class="pairing-steps-intro" id="pairing-steps-title">On the other computer</p>
        <ol class="pairing-steps" aria-labelledby="pairing-steps-title">
          <li>Install Sesame and set it up.</li>
          <li>In Settings, under Sync, link it to the same Sesame account or server as this computer.</li>
          <li>Choose Join with a code and type this code.</li>
        </ol>
        <p class="pairing-note">If the code runs out first, choose Show a new code here.</p>
      {:else if phase === 'password'}
        <p class="modal-lede">
          Enter your master password to show a pairing code. The new device gets this vault's key,
          so Sesame also asks you to confirm it by name before it is added.
        </p>
        <label class="sync-field">
          <span>Master password</span>
          <input name="sync-pairing-master-password" type="password" bind:value={password} autocomplete="current-password" on:keydown={(event) => { if (event.key === 'Enter') start() }} />
        </label>
      {:else if phase === 'starting'}
        <p class="modal-lede" role="status">Getting a code…</p>
      {:else}
        <p class="modal-lede">{codeShown ? 'Sesame could not confirm that a device was added with that code. Close this window and check the devices list before you show a new code.' : 'Sesame could not start pairing.'}</p>
      {/if}
      {#if error}<p class="form-error" role="alert">{error}</p>{/if}
      {#if olderKeyRefused && phase === 'idle'}
        <label class="pairing-allow"><input name="allow-older-key-exchange" type="checkbox" bind:checked={allowOlderKeys} /><span>Allow a device that only supports the older key exchange.</span></label>
      {/if}
    </div>
    <div class="modal-actions">
      {#if phase === 'done'}
        <button type="button" class="primary-button" on:click={onClose}>Done</button>
      {:else}
        <button type="button" class="secondary-button" on:click={onClose}>Cancel</button>
        {#if phase === 'idle'}
          <button type="button" class="primary-button" on:click={onRetry}>Show a new code</button>
        {:else if phase === 'password'}
          <button type="button" class="primary-button" disabled={!password} on:click={start}>Show code</button>
        {/if}
      {/if}
    </div>
  </ModalShell>
{/if}

<style>
  .form-error {
    margin-bottom: 0;
  }
  .sync-field {
    display: grid;
    gap: var(--space-2);
    margin-top: var(--space-4);
    color: var(--text);
    font-size: var(--type-2);
  }
  .sync-field input {
    width: min(100%, 20rem);
    padding: 10px var(--space-3);
    border: 1px solid var(--field-border);
    border-radius: var(--radius-md);
    color: var(--text);
    background: var(--field-bg);
    font-size: var(--type-3);
  }
  .pairing-code {
    margin: var(--space-4) 0;
    color: var(--text-heading);
    font-family: var(--font-code);
    font-size: var(--type-5, 1.6rem);
    letter-spacing: 0.14em;
  }
  .pairing-allow {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin-top: var(--space-3);
    color: var(--text);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .pairing-steps-intro {
    margin: var(--space-4) 0 0;
    color: var(--text-heading);
    font-size: var(--type-2);
    font-weight: var(--weight-medium);
  }
  .pairing-steps {
    margin: var(--space-2) 0 var(--space-3);
    padding: 0;
    list-style: none;
    counter-reset: pairing-step;
    color: var(--text);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .pairing-steps li {
    display: grid;
    grid-template-columns: 1.25rem minmax(0, 1fr);
    counter-increment: pairing-step;
  }
  .pairing-steps li::before {
    content: counter(pairing-step) ".";
    color: var(--text-muted);
  }
  .pairing-steps li + li {
    margin-top: var(--space-1);
  }
  .pairing-note {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--type-2);
    line-height: 1.5;
  }
</style>
