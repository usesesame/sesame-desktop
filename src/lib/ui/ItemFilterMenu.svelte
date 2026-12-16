<script lang="ts">
  import { placeMenu } from '../place-menu'
  import { holdsApprovals } from '../controllers/approval-gate'
  import { vaultText } from '../vault-text'
  import { tick } from 'svelte'
  import Icon from '../Icon.svelte'
  import { handleMenuItemKeydown, handleMenuTriggerKeydown, menuItemsIn } from '../menu-keys'
  import type { Folder, ItemKind } from '../types'
  import { collectionLabel, filterOptions, sameCollection } from '../vault-collections'
  import { itemKindMeta, type VaultItem } from '../vault-items'

  export let open = false
  export let items: VaultItem[] = []
  export let folders: Folder[] = []
  export let categoryFilter: ItemKind | null = null
  export let collectionFilter: string | null = null
  export let onToggle: (open?: boolean) => void
  export let onSetCategory: (kind: ItemKind | null) => void
  export let onShowCollection: (filter: string | null) => void
  export let onOrganizeFolders: () => void

  let container: HTMLDivElement
  let trigger: HTMLButtonElement

  $: categoryLabel = categoryFilter ? itemKindMeta(categoryFilter).plural : null
  $: summary = [categoryLabel, collectionLabel(collectionFilter, folders)].filter(Boolean).join(' · ') || 'All items'
  $: options = open ? filterOptions(items, folders, categoryFilter) : null
  $: activeCount = Number(Boolean(categoryFilter)) + Number(collectionFilter !== null)

  function close(returnFocus: boolean) {
    onToggle(false)
    if (returnFocus) trigger?.focus()
  }

  async function openWithFocus(index: number) {
    onToggle(true)
    await tick()
    menuItemsIn(container).at(index)?.focus()
  }

  function choose(action: () => void) {
    action()
    close(true)
  }
</script>

<div class="filter-menu" bind:this={container}>
  <button
    bind:this={trigger}
    type="button"
    class="sort-select-trigger filter-trigger"
    class:filtered={activeCount > 0}
    aria-haspopup="menu"
    aria-expanded={open}
    aria-controls={open ? 'item-filter-options' : undefined}
    aria-label={`Filter items, currently ${vaultText(summary)}`}
    on:click={() => open ? close(false) : openWithFocus(0)}
    on:keydown={(event) => handleMenuTriggerKeydown(event, openWithFocus)}
  >
    <Icon name="custom" size={16} />
    <span>Filter{#if activeCount}<span class="filter-count"> · {activeCount}</span>{/if}</span>
    <svg class="menu-chevron" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 4.5 6 8l3.5-3.5" /></svg>
  </button>

  {#if options}
    <div use:holdsApprovals use:placeMenu={() => close(false)} id="item-filter-options" class="choice-menu filter-options" role="menu" aria-label="Filter items">
      <div class="filter-options-scroll" role="none">
        <div role="group" aria-label="Types">
          <p class="filter-group-label">Types</p>
          {#each options.types as kind (kind.id)}
            <button type="button" role="menuitemradio" aria-label={`${kind.plural} ${kind.count}`} aria-checked={categoryFilter === kind.id} tabindex="-1" on:click={() => choose(() => onSetCategory(kind.id))} on:keydown={(event) => handleMenuItemKeydown(event, container, close)}>
              <span>{kind.plural}</span><small>{kind.count}</small>
              <span class="menu-check"><Icon name="check" size={16} /></span>
            </button>
          {/each}
        </div>
        <div role="group" aria-label="Collection">
          {#each options.sections as section (section.title)}
            {#if section.options.length}
              <p class="filter-group-label">{section.title}</p>
              {#each section.options as option (option.id)}
                <button type="button" role="menuitemradio" aria-label={`${vaultText(option.label)} ${option.count}`} aria-checked={sameCollection(collectionFilter, option.id)} tabindex="-1" on:click={() => choose(() => onShowCollection(option.id))} on:keydown={(event) => handleMenuItemKeydown(event, container, close)}>
                  <bdi>{vaultText(option.label)}</bdi><small>{option.count}</small>
                  <span class="menu-check"><Icon name="check" size={16} /></span>
                </button>
              {/each}
            {/if}
          {/each}
        </div>
      </div>
      <div class="filter-menu-footer">
        <button type="button" role="menuitem" tabindex="-1" on:click={() => choose(onOrganizeFolders)} on:keydown={(event) => handleMenuItemKeydown(event, container, close)}>
          <Icon name="settings" size={14} /><span>Organize folders</span>
        </button>
      </div>
    </div>
  {/if}
</div>
