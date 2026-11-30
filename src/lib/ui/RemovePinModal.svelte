<script lang="ts">
  import Icon from '../Icon.svelte'
  import ModalShell from './ModalShell.svelte'

  export let masterPassword = ''
  export let recoveryKit = ''
  export let errorMessage = ''
  export let working = false
  export let onCancel: () => void
  export let onConfirm: () => void

  $: canRemove = masterPassword.length > 0 && recoveryKit.trim().length > 0
</script>

<ModalShell
  open={true}
  onClose={() => { if (!working) onCancel() }}
  labelledby="remove-pin-heading"
  describedby="remove-pin-description"
  modalClass="change-master-password-modal remove-pin-modal"
  ariaBusy={working}
>
  <span class="confirm-icon"><Icon name="key" size={20} /></span>
  <h2 id="remove-pin-heading">Remove the PIN</h2>
  <p id="remove-pin-description">Without Sync, Sesame gives the vault a new encryption key, so copies of the vault saved while the PIN was on no longer open what you save from now on. Windows Hello unlock turns off too, and Sesame tries to delete its backup copies in this vault folder and tells you if any remain. Your master password and recovery kit stay the same. If Sync is on, Sesame removes only the PIN and keeps the key and Windows Hello unlock, because your other devices use the key.</p>
  <form novalidate on:submit|preventDefault={() => { if (canRemove && !working) onConfirm() }}>
    <label>Master password<input id="remove-pin-password" name="remove-pin-password" type="password" bind:value={masterPassword} autocomplete="current-password" spellcheck="false" aria-invalid={Boolean(errorMessage)} aria-describedby={errorMessage ? 'remove-pin-error' : undefined} /></label>
    <label>Recovery kit<input name="remove-pin-recovery-kit" type="password" bind:value={recoveryKit} autocomplete="off" spellcheck="false" autocapitalize="characters" aria-invalid={Boolean(errorMessage)} aria-describedby={errorMessage ? 'remove-pin-error' : undefined} /></label>
    {#if errorMessage}<p id="remove-pin-error" class="form-error" role="alert">{errorMessage}</p>{/if}
    <div class="confirm-actions">
      <button type="button" class="secondary-button" disabled={working} on:click={onCancel}>Cancel</button>
      <button type="submit" class="primary-button" disabled={working || !canRemove}>{working ? 'Removing…' : 'Remove PIN'}</button>
    </div>
  </form>
</ModalShell>
