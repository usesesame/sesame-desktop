<script lang="ts">
  import { moveMenuFocus } from '../menu-keys'
  import { holdsApprovals } from '../controllers/approval-gate'
  import { vaultText } from '../vault-text'
  import { onDestroy, onMount, tick } from 'svelte'
  import Icon from '../Icon.svelte'
  import WebsiteIcon from './WebsiteIcon.svelte'
  import type { Folder, ItemKind, VaultEntry } from '../types'
  import { itemKindIcon, itemKindLabel } from '../vault-items'

  export let entry: Pick<VaultEntry, 'id' | 'title' | 'site' | 'initials' | 'folderId' | 'folder' | 'favourite' | 'issueKinds'>
  export let kind: ItemKind = 'login'
  export let x = 0
  export let y = 0
  export let folders: Folder[] = []
  export let working = false
  export let siteIconsEnabled = false
  export let onClose: () => void
  export let onOpen: () => void
  export let onCopyUsername: () => void
  export let onCopyEmail: () => void
  export let onCopyPassword: () => void
  export let onEdit: () => void
  export let onDelete: () => void
  export let onMove: (folderId?: string) => void
  export let onNewFolder: () => void
  export let onToggleFavourite: () => void

  $: kindLabel = itemKindLabel(kind)
  $: folderName = folders.find((folder) => folder.id === entry.folderId)?.name
  $: favouriteLabel = entry.favourite ? 'Remove from favourites' : 'Add to favourites'

  let menu: HTMLDivElement
  let left = x
  let top = y
  let foldersOpen = false
  let returnFocus: HTMLElement | null = null
  let folderTrigger: HTMLButtonElement

  function menuItems() {
    return [...menu.querySelectorAll<HTMLButtonElement>('button[role^="menuitem"]:not(:disabled)')]
  }

  function positionMenu() {
    if (!menu) return
    left = Math.max(8, Math.min(x, window.innerWidth - menu.offsetWidth - 8))
    top = Math.max(8, Math.min(y, window.innerHeight - menu.offsetHeight - 8))
  }

  async function openFolderMenu() {
    foldersOpen = true
    await tick()
    positionMenu()
    menu.querySelector<HTMLButtonElement>('#entry-folder-submenu button:not(:disabled)')?.focus()
  }

  async function closeFolderMenu() {
    foldersOpen = false
    await tick()
    positionMenu()
    folderTrigger?.focus()
  }

  onMount(async () => {
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    await tick()
    if (!menu?.isConnected) return
    positionMenu()
    const initialFocus = menuItems()[0] ?? menu
    initialFocus.focus()
  })

  onDestroy(() => {
    const target = returnFocus
    if (target?.isConnected) queueMicrotask(() => target.focus({ preventScroll: true }))
  })

  function outside(event: MouseEvent) {
    if (menu && !menu.contains(event.target as Node)) onClose()
  }

  function keydown(event: KeyboardEvent) {
    if (!menu) return
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      if (foldersOpen) {
        void closeFolderMenu()
        return
      }
      onClose()
      return
    }
    if (event.key === 'Tab') {
      onClose()
      return
    }
    const copyGroup = active?.closest('.context-copy')
    if (copyGroup && (event.key === 'ArrowLeft' || event.key === 'ArrowRight')) {
      const choices = [...copyGroup.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')]
      const index = choices.findIndex((choice) => choice === active)
      const step = event.key === 'ArrowRight' ? 1 : -1
      event.preventDefault()
      choices.at((index + step) % choices.length)?.focus()
      return
    }
    if (event.key === 'ArrowLeft' && foldersOpen) {
      event.preventDefault()
      void closeFolderMenu()
      return
    }
    if (event.key === 'ArrowRight' && !foldersOpen && active === folderTrigger) {
      event.preventDefault()
      void openFolderMenu()
      return
    }
    const items = menuItems()
    const current = Math.max(0, items.indexOf(document.activeElement as HTMLButtonElement))
    moveMenuFocus(event, items, current)
  }
</script>

<svelte:window on:mousedown={outside} on:resize={positionMenu} />

<div bind:this={menu} tabindex="-1" on:keydown={keydown} use:holdsApprovals class="entry-context-menu choice-menu" role="menu" aria-label={`Actions for ${vaultText(entry.title)}`} style={`left:${left}px;top:${top}px`}>
  <div class="context-menu-heading">
    <span class="entry-avatar" aria-hidden="true">
      {#if kind === 'login'}<WebsiteIcon site={entry.site} initials={entry.initials} enabled={siteIconsEnabled} />{:else}<Icon name={itemKindIcon(kind)} />{/if}
    </span>
    <div>
      <strong><bdi>{vaultText(entry.title)}</bdi></strong>
      <small>
        <bdi>{kind === 'login' && entry.site ? vaultText(entry.site) : kindLabel}</bdi>
        {#if folderName}<span aria-hidden="true">·</span><bdi>{vaultText(folderName)}</bdi>{/if}
      </small>
    </div>
  </div>
  {#if !foldersOpen}
    {#if kind === 'login'}
      <div class="context-copy" role="group" aria-label="Copy">
        <span aria-hidden="true"><Icon name="copy" size={14} />Copy</span>
        <button type="button" role="menuitem" aria-label="Copy username" disabled={working} on:click={onCopyUsername}>Username</button>
        <button type="button" role="menuitem" aria-label="Copy password" disabled={working} on:click={onCopyPassword}>Password</button>
        <button type="button" role="menuitem" aria-label="Copy email" disabled={working} on:click={onCopyEmail}>Email</button>
      </div>
      <button type="button" role="menuitem" disabled={entry.issueKinds.includes('url') || working} on:click={onOpen}><Icon name="external" size={17} /><span>Open site</span></button>
    {/if}
    <button type="button" role="menuitem" disabled={working} on:click={onEdit}><Icon name="pencil" size={17} /><span>Edit {kindLabel}</span></button>
    <button type="button" role="menuitemcheckbox" class="context-favourite" aria-checked={entry.favourite} aria-label={favouriteLabel} title={favouriteLabel} disabled={working} on:click={onToggleFavourite}>
      <Icon name={entry.favourite ? 'star-filled' : 'star'} size={20} />
    </button>
  {/if}
  <button bind:this={folderTrigger} type="button" role="menuitem" class="folder-trigger" aria-label={foldersOpen ? 'Back to actions' : 'Move to folder'} aria-haspopup={foldersOpen ? undefined : 'menu'} aria-controls={foldersOpen ? 'entry-folder-submenu' : undefined} aria-expanded={foldersOpen} disabled={working} on:click={() => foldersOpen ? closeFolderMenu() : openFolderMenu()}>
    {#if foldersOpen}
      <Icon name="chevron-left" size={17} /><span>Move to folder</span>
    {:else}
      <Icon name="folder" size={17} /><span>Move to folder</span><Icon name="chevron-right" size={15} />
    {/if}
  </button>
  {#if foldersOpen}
    <div id="entry-folder-submenu" class="folder-menu-items" role="menu" aria-label="Folders">
      {#each folders as folder (folder.id)}
        <button type="button" role="menuitemradio" aria-checked={entry.folderId === folder.id} disabled={working} on:click={() => entry.folderId === folder.id ? onClose() : onMove(folder.id)}>
          <bdi>{vaultText(folder.name)}</bdi>{#if entry.folderId === folder.id}<Icon name="check" size={16} />{/if}
        </button>
      {/each}
      {#if entry.folderId}<button type="button" role="menuitem" disabled={working} on:click={() => onMove(undefined)}>Move to Unfiled</button>{/if}
      <div class="context-menu-separator" role="separator"></div>
      <button type="button" role="menuitem" disabled={working} on:click={onNewFolder}><Icon name="plus" size={17} /><span>New folder…</span></button>
    </div>
  {:else}
    <div class="context-menu-separator" role="separator"></div>
    <button type="button" role="menuitem" class="danger" disabled={working} on:click={onDelete}><Icon name="trash" size={17} /><span>Delete {kindLabel}</span></button>
  {/if}
</div>
