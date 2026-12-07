<script lang="ts">
  import Icon from '../Icon.svelte'
  import ModalShell from './ModalShell.svelte'

  export let recoveryKit: string
  export let confirmed = false
  export let backupsPruned = false
  export let backupsRemaining: number | null = null
  export let keyChanged = true
  export let onDone: () => void

  function requestClose() {
    if (confirmed) onDone()
  }
</script>

<ModalShell
  open={true}
  onClose={requestClose}
  labelledby="issued-recovery-kit-heading"
  describedby="issued-recovery-kit-description"
  modalClass="change-master-password-modal"
>
  <span class="confirm-icon"><Icon name="file-key" size={20} /></span>
  <h2 id="issued-recovery-kit-heading">Save your new recovery kit</h2>
  {#if keyChanged}
    <p id="issued-recovery-kit-description">Your old kit no longer opens this vault, and PIN and Windows Hello are off. Store this kit outside Sesame.</p>
  {:else}
    <p id="issued-recovery-kit-description">Your old kit no longer opens this vault, and PIN and Windows Hello are off. Store this kit outside Sesame. Sync kept the vault key, so use Change vault key in Sync if an old copy may be exposed.</p>
  {/if}
  {#if !backupsPruned}
    <p class="backup-removal-warning" role="alert">Earlier backups still open with your old recovery kit. Delete them or keep them offline.</p>
  {:else if backupsRemaining === 0}
    <p class="backup-removal-note">Local backups in this vault folder were removed. Copies saved elsewhere still open with your old kit.</p>
  {:else if backupsRemaining === null}
    <p class="backup-removal-warning" role="alert">Sesame could not confirm local backup removal. Any remaining or external backups still open with your old kit.</p>
  {:else}
    <p class="backup-removal-warning" role="alert">Sesame could not remove {backupsRemaining} local backup {backupsRemaining === 1 ? 'copy' : 'copies'}. {backupsRemaining === 1 ? 'It' : 'They'} and external backups still open with your old kit.</p>
  {/if}
  <code class="recovery-code">{recoveryKit}</code>
  <label class="recovery-confirm"><input name="issued-recovery-kit-saved" type="checkbox" bind:checked={confirmed} /> <span>I saved this outside Sesame.</span></label>
  <div class="confirm-actions"><button type="button" class="primary-button" disabled={!confirmed} on:click={onDone}>Done</button></div>
</ModalShell>
