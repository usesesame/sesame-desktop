<script lang="ts">
  import { vaultText } from '../vault-text'
  import Icon from '../Icon.svelte'
  import ModalShell from './ModalShell.svelte'
  import type { PurgeTarget } from '../controllers/trash-controller'

  export let target: PurgeTarget | null
  export let purging = false
  export let onCancel: () => void
  export let onConfirm: () => void

  function cancel() {
    if (!purging) onCancel()
  }
</script>

{#if target}
  <ModalShell
    open={true}
    onClose={cancel}
    labelledby="purge-trash-heading"
    describedby="purge-trash-description"
    tone="cleanup-confirm"
    modalClass="cleanup-confirm-modal"
    ariaBusy={purging}
  >
    <span class="confirm-icon danger"><Icon name="alert" size={20} /></span>
    {#if target.scope === 'one'}
      <h2 id="purge-trash-heading">{#if target.name}Delete <bdi>{vaultText(target.name)}</bdi> for good?{:else}Delete this item for good?{/if}</h2>
      <p id="purge-trash-description">You can't restore it after this. Older backups and synced copies may still have it.</p>
    {:else}
      <h2 id="purge-trash-heading">Empty the trash?</h2>
      {#if target.entries.length === 1}
        <p id="purge-trash-description">You can't restore it after this. Older backups and synced copies may still have it.</p>
      {:else}
        <p id="purge-trash-description">All {target.entries.length} items will be gone for good. Older backups and synced copies may still have them.</p>
      {/if}
    {/if}
    <div class="confirm-actions">
      <button type="button" class="secondary-button" disabled={purging} on:click={cancel}>Cancel</button>
      <button type="button" class="danger-button" disabled={purging} on:click={onConfirm}>{purging ? 'Deleting…' : target.scope === 'one' ? 'Delete for good' : 'Empty trash'}</button>
    </div>
  </ModalShell>
{/if}
