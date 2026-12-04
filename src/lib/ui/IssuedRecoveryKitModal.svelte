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
    <p id="issued-recovery-kit-description">Your old kit no longer opens this vault, and the vault has a new key. PIN and Windows Hello are off for now. Store this kit outside Sesame.</p>
  {:else}
    <p id="issued-recovery-kit-description">Your old kit no longer opens this vault. Sync is on, so the vault kept its key, and someone with your old kit and an old copy of the vault could still read new changes. Use Change vault key in Sync to stop that. PIN and Windows Hello are off for now. Store this kit outside Sesame.</p>
  {/if}
  {#if !backupsPruned}
    <p class="backup-removal-warning" role="alert">Backups made before today still open with your old recovery kit. Delete them or keep them offline.</p>
  {:else if backupsRemaining === 0}
    <p class="backup-removal-note">Sesame removed its local backup copies in this vault folder. Backups you saved elsewhere still open with your old recovery kit. Delete them or keep them offline.</p>
  {:else if backupsRemaining === null}
    <p class="backup-removal-warning" role="alert">Sesame couldn't confirm it removed its local backups. Any left, and backups saved elsewhere, still open with your old kit.</p>
  {:else}
    <p class="backup-removal-warning" role="alert">Sesame could not remove {backupsRemaining} local backup {backupsRemaining === 1 ? 'copy' : 'copies'} in this vault folder. {backupsRemaining === 1 ? 'It still opens' : 'They still open'} with your old recovery kit. Backups you saved elsewhere also still open with it.</p>
  {/if}
  <code class="recovery-code">{recoveryKit}</code>
  <label class="recovery-confirm"><input name="issued-recovery-kit-saved" type="checkbox" bind:checked={confirmed} /> <span>I saved this outside Sesame.</span></label>
  <div class="confirm-actions"><button type="button" class="primary-button" disabled={!confirmed} on:click={onDone}>Done</button></div>
</ModalShell>
