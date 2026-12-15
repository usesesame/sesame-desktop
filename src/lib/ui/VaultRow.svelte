<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from '../Icon.svelte'
  import { getLoginSummary } from '../vault'
  import { itemKindIcon, itemKindLabel, type VaultItem } from '../vault-items'
  import { vaultText } from '../vault-text'
  import WebsiteIcon from './WebsiteIcon.svelte'

  export let item: VaultItem
  export let revision: number | undefined
  export let current: boolean
  export let multiSelect: boolean
  export let checked: boolean
  export let siteIconsEnabled: boolean
  export let onActivate: (item: VaultItem) => void
  export let onKeydown: (event: KeyboardEvent, item: VaultItem) => void
  export let onOpenContextMenu: (position: { x: number; y: number }, id: string) => void
  export let onToggleMultiSelect: (id: string, selected: boolean) => void
  export let onToggleFavourite: (id: string, favourite: boolean) => void

  let row: HTMLDivElement
  let visible = false
  let username = ''
  let request = 0

  onMount(() => {
    if (!('IntersectionObserver' in window)) return
    const observer = new IntersectionObserver((entries) => {
      visible = entries.at(-1)?.isIntersecting ?? false
    })
    observer.observe(row)
    return () => {
      request += 1
      observer.disconnect()
    }
  })

  $: loginId = item.kind === 'login' && visible && revision !== undefined ? item.id : ''
  $: updatedAt = item.updatedAt
  $: void readUsername(loginId, revision, updatedAt)

  async function readUsername(id: string, version: number | undefined, modified: number) {
    const token = ++request
    username = ''
    if (!id) return
    const summary = await getLoginSummary(id).catch(() => null)
    if (token === request && version === revision && modified === item.updatedAt && summary?.id === id && typeof summary.username === 'string') {
      username = vaultText(summary.username)
    }
  }

  $: title = vaultText(item.title)
  $: subtitle = username || vaultText(item.subtitle) || itemKindLabel(item.kind)
  $: label = item.kind === 'login' ? `${title}, ${subtitle}` : title
</script>

<div bind:this={row} class="entry-row" class:selected={current && !multiSelect} class:multi-selected={checked} role="listitem"
  on:contextmenu|preventDefault={(event) => !multiSelect && onOpenContextMenu({ x: event.clientX, y: event.clientY }, item.id)}>
  <input class="entry-select-box" type="checkbox" {checked} disabled={!multiSelect} aria-label={`Select ${label}`} on:change={(event) => onToggleMultiSelect(item.id, event.currentTarget.checked)} />
  <button type="button" class="entry-row-main" aria-current={!multiSelect && current ? 'true' : undefined}
    aria-pressed={multiSelect ? checked : undefined} on:click={() => onActivate(item)} on:keydown={(event) => onKeydown(event, item)}>
    <span class="entry-avatar" aria-hidden="true">
      {#if item.kind === 'login'}<WebsiteIcon site={item.subtitle} initials={item.initials} enabled={siteIconsEnabled} />{:else}<Icon name={itemKindIcon(item.kind)} size={16} />{/if}
    </span>
    <span class="entry-title">
      <span class="entry-heading">
        <strong><bdi>{title}</bdi></strong>
        {#if item.securityLevel === 'needs-work'}<span class="entry-warning-label" aria-hidden="true">Needs attention</span>{/if}
      </span>
      <small>
        <span class="entry-subtitle" title={subtitle}><bdi>{subtitle}</bdi></span>
        {#if item.folder}<span class="entry-folder"><bdi>{vaultText(item.folder)}</bdi></span>{/if}
      </small>
    </span>
    {#if item.securityLevel === 'needs-work'}<span class="entry-warning" role="img" aria-label="Needs attention"></span>{/if}
  </button>
  <button type="button" class="entry-favourite" class:active={item.favourite}
    aria-label={item.favourite ? `Remove ${label} from favourites` : `Add ${label} to favourites`}
    title={item.favourite ? 'Remove from favourites' : 'Add to favourites'} aria-pressed={item.favourite}
    on:click={() => onToggleFavourite(item.id, !item.favourite)}>
    <Icon name={item.favourite ? 'star-filled' : 'star'} size={20} />
  </button>
</div>
