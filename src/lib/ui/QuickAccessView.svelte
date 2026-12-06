<script lang="ts">
  import { vaultText } from '../vault-text'
  import { onDestroy, onMount, tick } from 'svelte'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import Icon from '../Icon.svelte'
  import { copyQuickAccessField, getQuickAccessStatus, openQuickAccessItem, PRESENCE_REQUIRED, previewMode, searchQuickAccessItems } from '../vault'
  import type { QuickAccessAction, QuickAccessItem } from '../types'
  import { itemKindIcon, itemKindLabel } from '../vault-items'

  type Stage = 'loading' | 'locked' | 'ready' | 'unavailable' | 'failed'

  let stage: Stage = 'loading'
  let items: QuickAccessItem[] = []
  let query = ''
  let selectedIndex = 0
  let workingId = ''
  let doneId = ''
  let doneLabel = ''
  let presenceItem: QuickAccessItem | null = null
  let failure = ''
  let searchInput: HTMLInputElement | undefined
  let resultList: HTMLUListElement | undefined
  let searchSequence = 0
  let retryButton: HTMLButtonElement | undefined

  $: if (selectedIndex >= items.length) selectedIndex = Math.max(0, items.length - 1)

  function closeWindow() {
    if (!previewMode) void getCurrentWindow().hide()
  }

  function resetTransientState() {
    query = ''
    selectedIndex = 0
    workingId = ''
    doneId = ''
    doneLabel = ''
    presenceItem = null
    failure = ''
  }

  async function updateSearch() {
    const sequence = ++searchSequence
    try {
      const next = await searchQuickAccessItems(query)
      if (sequence !== searchSequence) return
      items = next
      selectedIndex = 0
      presenceItem = null
    } catch {
      if (sequence !== searchSequence) return
      await settleStage()
      if (sequence === searchSequence && stage === 'ready') stage = 'failed'
      await focusRetry()
    }
  }

  async function settleStage(): Promise<boolean> {
    try {
      const status = await getQuickAccessStatus()
      stage = !status.exists ? 'unavailable' : !status.unlocked ? 'locked' : 'ready'
    } catch {
      stage = 'failed'
    }
    return stage === 'ready'
  }

  async function focusRetry() {
    if (stage !== 'failed') return
    await tick()
    retryButton?.focus()
  }

  async function refresh() {
    if (!(await settleStage())) {
      await focusRetry()
      return
    }
    await updateSearch()
    if (stage !== 'ready') return
    await tick()
    searchInput?.focus()
  }

  function retry() {
    stage = 'loading'
    void refresh()
  }

  async function runAction(item: QuickAccessItem, action: QuickAccessAction) {
    if (workingId) return
    if (action.field === 'open') {
      workingId = item.id
      failure = ''
      try {
        await openQuickAccessItem(item.id)
      } catch {
        workingId = ''
        failure = 'Sesame could not open that item.'
      }
      return
    }
    workingId = item.id
    presenceItem = null
    failure = ''
    try {
      await copyQuickAccessField(item.id, action.field)
      doneId = item.id
      doneLabel = action.label.replace(/^Copy /, '')
      window.setTimeout(closeWindow, 550)
    } catch (error) {
      workingId = ''
      if (error instanceof Error && error.message === PRESENCE_REQUIRED) presenceItem = item
      else failure = 'Sesame could not copy that. Try again.'
    }
  }

  async function openPresenceItem() {
    if (!presenceItem) return
    const { id } = presenceItem
    presenceItem = null
    try {
      await openQuickAccessItem(id)
    } catch {
      workingId = ''
      failure = 'Sesame could not open that item.'
    }
  }

  function primaryAction(item: QuickAccessItem): QuickAccessAction | undefined {
    return item.actions[0]
  }

  async function keepSelectionInView() {
    await tick()
    const row = resultList?.children[selectedIndex]
    if (row instanceof HTMLElement) row.scrollIntoView({ block: 'nearest' })
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault()
      if (presenceItem) {
        presenceItem = null
        return
      }
      closeWindow()
      return
    }
    if (stage !== 'ready') return
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      selectedIndex = Math.min(items.length - 1, selectedIndex + 1)
      void keepSelectionInView()
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      selectedIndex = Math.max(0, selectedIndex - 1)
      void keepSelectionInView()
    } else if (event.key === 'Enter') {
      event.preventDefault()
      const item = items[selectedIndex]
      if (!item) return
      const action = event.shiftKey ? item.actions[1] ?? primaryAction(item) : primaryAction(item)
      if (action) void runAction(item, action)
    }
  }

  let stopFocusListener: (() => void) | undefined
  let listenersDisposed = false
  onMount(() => {
    void refresh()
    if (!previewMode) {
      void getCurrentWindow()
        .onFocusChanged(({ payload: focused }) => {
          if (focused) {
            resetTransientState()
            void refresh()
          }
        })
        .then((stop) => {
          if (listenersDisposed) stop()
          else stopFocusListener = stop
        })
    }
  })
  onDestroy(() => {
    listenersDisposed = true
    stopFocusListener?.()
  })
</script>

<svelte:window on:keydown={onKeydown} />

<div class="quick-access">
  {#if stage === 'loading'}
    <div class="quick-access-status"><span class="inline-spinner" aria-hidden="true"></span><p>Checking the vault…</p></div>
  {:else if stage === 'unavailable'}
    <div class="quick-access-status"><Icon name="alert" size={18} /><p>Sesame is not set up on this device yet.</p></div>
  {:else if stage === 'failed'}
    <div class="quick-access-status" role="alert"><Icon name="alert" size={18} /><p>Couldn't read the vault.</p><button bind:this={retryButton} type="button" class="secondary-button" on:click={retry}>Try again</button></div>
  {:else if stage === 'locked'}
    <div class="quick-access-status"><Icon name="lock" size={18} /><p>Unlock your vault in the main Sesame window.</p></div>
  {:else}
    <label class="quick-access-search">
      <Icon name="search" size={16} />
      <input bind:this={searchInput} name="quick-access-search" bind:value={query} on:input={() => void updateSearch()} type="search" autocomplete="off" spellcheck="false" placeholder="Search Sesame…" aria-label="Search saved items" />
    </label>
    {#if items.length}
      <ul class="quick-access-results" bind:this={resultList}>
        {#each items as item, index (item.id)}
          <li class="quick-access-result-row" class:active={index === selectedIndex}>
            <button type="button" class:active={index === selectedIndex} on:mousemove={() => (selectedIndex = index)} on:click={() => { const action = primaryAction(item); if (action) void runAction(item, action) }} disabled={Boolean(workingId) && workingId !== item.id}>
              <span class="entry-avatar" aria-hidden="true">
                {#if item.kind === 'login'}{vaultText(item.initials)}{:else}<Icon name={itemKindIcon(item.kind)} size={15} />{/if}
              </span>
              <span class="quick-access-result-copy"><strong><bdi>{vaultText(item.title)}</bdi></strong><small><bdi>{vaultText(item.subtitle) || itemKindLabel(item.kind)}</bdi></small></span>
              <span class="quick-access-result-state" role={workingId === item.id || doneId === item.id ? 'status' : undefined}>{#if doneId === item.id}{doneLabel} copied{:else if workingId === item.id}Working…{:else}<Icon name="copy" size={13} />{primaryAction(item)?.label ?? 'No action'}{/if}</span>
            </button>
            <span class="quick-access-actions">
            {#each item.actions.slice(1) as action (action.field)}
              <button
                type="button"
                class="quick-access-action-button"
                aria-label={`${action.label} for ${vaultText(item.title)}`}
                title={action.label}
                disabled={Boolean(workingId) && workingId !== item.id}
                on:mousemove={() => (selectedIndex = index)}
                on:click|stopPropagation={() => void runAction(item, action)}
              >
                <Icon name="copy" size={14} />
                <span>{action.label.replace(/^Copy /, '')}</span>
              </button>
            {/each}
            </span>
          </li>
        {/each}
      </ul>
      {#if failure}
        <p class="quick-access-failure" role="alert">{failure}</p>
      {/if}
      {#if presenceItem}
        <p class="quick-access-presence" role="status">
          <span>Confirm your master password in Sesame to copy from <bdi>{vaultText(presenceItem.title)}</bdi>.</span>
          <button type="button" on:click={() => void openPresenceItem()}>Open Sesame</button>
        </p>
      {/if}
    {:else}
      <p class="quick-access-empty">{query.trim() ? 'No saved item matches.' : 'Nothing saved yet.'}</p>
    {/if}
  {/if}
</div>

<style>
  :global(body) { min-width: 0; background: transparent; }
  .quick-access { animation: view-enter var(--t-fast) var(--ease-out) both; display: flex; flex-direction: column; box-sizing: border-box; width: 100%; height: 100vh; padding: var(--space-3); border-radius: var(--radius-lg); background: var(--surface); box-shadow: var(--shadow-raise); overflow: hidden; }
  .quick-access-status { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: var(--space-3); flex: 1; color: var(--text-muted); font-size: var(--type-2); text-align: center; }
  .quick-access-search { display: flex; align-items: center; gap: var(--space-2); flex: none; border-radius: var(--radius-md); padding: 0 var(--space-3); color: var(--text-muted); background: var(--surface-inset); }
  .quick-access-search input { flex: 1; min-width: 0; border: 0; background: transparent; padding: 12px 0; color: var(--text); font-size: var(--type-3); }
  .quick-access-search:focus-within { box-shadow: var(--field-ring); }
  .quick-access-search input:focus { box-shadow: none; }
  .quick-access-results { display: flex; flex-direction: column; gap: 2px; margin: var(--space-2) 0 0; padding: 0 var(--space-1) 0 0; list-style: none; overflow-y: auto; scrollbar-gutter: stable; }
  .quick-access-result-row { display: grid; grid-template-columns: minmax(0, 1fr) auto; min-width: 0; align-items: center; gap: var(--space-1); }
  .quick-access-result-row > button:first-child { display: grid; grid-template-columns: 32px minmax(0, 1fr) auto; min-width: 0; align-items: center; gap: var(--space-2); border: 0; border-radius: var(--radius-sm); padding: var(--space-2); color: var(--text); background: transparent; text-align: left; cursor: pointer; }
  .quick-access-actions { display: flex; align-items: center; justify-content: flex-end; gap: var(--space-1); }
  .quick-access-result-row:not(.active) .quick-access-actions,
  .quick-access-result-row:not(.active) .quick-access-result-state { display: none; }
  .quick-access-result-row > button:first-child.active, .quick-access-result-row > button:first-child:hover:not(:disabled) { background: var(--tint); }
  .quick-access-result-row > button:first-child:disabled { cursor: default; opacity: .7; }
  .quick-access-action-button { display: inline-flex; min-height: 32px; flex: none; align-items: center; gap: 6px; border: 0; border-radius: var(--radius-sm); padding: 0 var(--space-2); color: var(--accent-link); background: var(--surface-inset); font-size: var(--type-2); font-weight: var(--weight-bold); white-space: nowrap; cursor: pointer; }
  .quick-access-action-button:hover:not(:disabled) { background: var(--tint); }
  .quick-access-action-button:disabled { cursor: default; opacity: .6; }
  .quick-access-result-copy { display: flex; flex-direction: column; min-width: 0; flex: 1; }
  .quick-access-result-copy strong { overflow: hidden; font-size: var(--type-3); text-overflow: ellipsis; white-space: nowrap; }
  .quick-access-result-copy small { overflow: hidden; color: var(--text-muted); font-size: var(--type-2); text-overflow: ellipsis; white-space: nowrap; }
  .quick-access-result-state { display: inline-flex; align-items: center; justify-self: end; gap: 5px; color: var(--text-faint); font-size: var(--type-2); font-weight: var(--weight-medium); white-space: nowrap; }
  .quick-access-empty { margin: var(--space-4) 0 0; color: var(--text-muted); font-size: var(--type-3); text-align: center; }
  .quick-access-presence { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); margin: var(--space-2) 0 0; padding: 0 var(--space-2); color: var(--text-muted); font-size: var(--type-2); }
  .quick-access-failure { margin: var(--space-2) 0 0; padding: 0 var(--space-2); color: var(--danger); font-size: var(--type-2); }
  .quick-access-presence span { min-width: 0; }
  .quick-access-presence button { flex: none; min-height: 32px; border: 0; border-radius: var(--radius-sm); padding: 0 var(--space-2); color: var(--accent-link); background: var(--surface-inset); font-size: var(--type-2); font-weight: var(--weight-bold); cursor: pointer; }
  .quick-access-presence button:hover { background: var(--tint); }
</style>
