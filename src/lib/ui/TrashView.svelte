<script lang="ts">
  import { tick } from 'svelte'
  import { vaultText } from '../vault-text'
  import Icon from '../Icon.svelte'
  import ViewHeader from './ViewHeader.svelte'
  import type { ItemKind, ItemPreview, TrashSummary } from '../types'
  import { itemKindIcon } from '../vault-items'

  export let items: TrashSummary[] = []
  export let restoringId: string | null = null
  export let previewingId: string | null = null
  export let previewId: string | null = null
  export let preview: ItemPreview | null = null
  export let onPreview: (id: string) => void
  export let onCancelPreview: () => void
  export let onRestore: (id: string) => void
  export let purging = false
  export let onDeleteForever: (item: TrashSummary) => void
  export let onEmptyTrash: (entries: TrashSummary[]) => void

  const KIND_NOUNS: Record<string, string> = {
    login: 'login',
    card: 'card',
    secure_note: 'note',
    identity: 'identity',
    wifi_network: 'Wi-Fi network',
    ssh_key: 'SSH key',
    software_license: 'licence',
    document: 'document',
    custom_record: 'custom record',
  }

  function kindNoun(kind: string): string {
    return KIND_NOUNS[kind] ?? 'item'
  }

  let view: HTMLElement | undefined
  let wasPurging = false

  $: void settleFocusAfterPurge(purging)

  async function settleFocusAfterPurge(now: boolean) {
    const finished = wasPurging && !now
    wasPurging = now
    if (!finished) return
    await tick()
    if (document.querySelector('[data-modal-shell]')) return
    if (document.activeElement && document.activeElement !== document.body) return
    const next = view?.querySelector<HTMLElement>('.trash-list button:not([disabled])')
      ?? view?.querySelector<HTMLElement>('button:not([disabled])')
    ;(next ?? view)?.focus()
  }

  function daysLeft(deletedAt: number): number {
    const retentionSeconds = 30 * 24 * 60 * 60
    const elapsed = Math.floor(Date.now() / 1000) - deletedAt
    return Math.max(0, Math.ceil((retentionSeconds - elapsed) / 86_400))
  }
</script>

<section bind:this={view} class="trash-view" tabindex="-1" aria-label="Trash">
  <ViewHeader title="Trash" description={items.length ? 'Deleted items stay here for 30 days.' : ''}>
    <div slot="aside">
      {#if items.length}
        <button type="button" class="secondary-button" disabled={purging} on:click={() => onEmptyTrash(items)}>Empty trash</button>
      {/if}
    </div>
  </ViewHeader>
  {#if !items.length}
    <section class="item-empty-state">
      <Icon name="trash" size={32} />
      <h2>Trash is empty</h2>
      <p>A deleted login, identity, or other saved item stays here for 30 days before Sesame removes it for good.</p>
    </section>
  {:else}
    <ul class="trash-list utility-list">
      {#each items as item (`${item.id}:${item.deletedAt}`)}
        <li class="trash-row">
          <span class="item-symbol"><Icon name={itemKindIcon(item.kind as ItemKind)} size={20} /></span>
          {#if previewId === item.id && preview}
            <div class="trash-row-detail">
              <strong><bdi>{vaultText(preview.title)}</bdi></strong>
              <small>{#if preview.detail}<bdi>{vaultText(preview.detail)}</bdi> · {/if}{daysLeft(item.deletedAt)} {daysLeft(item.deletedAt) === 1 ? 'day' : 'days'} left</small>
            </div>
            <div class="trash-row-actions">
              <button type="button" class="secondary-button" on:click={onCancelPreview}>Cancel</button>
              <button type="button" class="secondary-button" disabled={purging} on:click={() => onDeleteForever(item)}>Delete for good</button>
              <button
                type="button"
                class="primary-button"
                disabled={restoringId === item.id}
                on:click={() => onRestore(item.id)}
              >
                {restoringId === item.id ? 'Restoring…' : 'Restore'}
              </button>
            </div>
          {:else}
            <div class="trash-row-detail">
              <strong>Deleted {kindNoun(item.kind)}</strong>
              <small>{daysLeft(item.deletedAt)} {daysLeft(item.deletedAt) === 1 ? 'day' : 'days'} left</small>
            </div>
            <div class="trash-row-actions">
              <button
                type="button"
                class="icon-button"
                aria-label={`Preview deleted ${kindNoun(item.kind)} before restoring`}
                title="Preview before restoring"
                disabled={previewingId === item.id}
                on:click={() => onPreview(item.id)}
              >
                <Icon name={previewingId === item.id ? 'refresh' : 'eye'} size={15} />
              </button>
              <button
                type="button"
                class="icon-button"
                aria-label={`Delete this ${kindNoun(item.kind)} for good`}
                title="Delete for good"
                disabled={purging}
                on:click={() => onDeleteForever(item)}
              >
                <Icon name="trash" size={15} />
              </button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>
