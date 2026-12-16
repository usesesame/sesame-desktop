<script lang="ts">
  import type { AppNotice } from '../controllers/feedback-controller'
  import { useAppStores } from '../stores/app-stores'
  import type { NavigationGroup, View } from '../types'
  import Sidebar from './Sidebar.svelte'
  import Toast from './Toast.svelte'

  export let navigation: NavigationGroup[]
  export let duplicateReviewOpen = false
  export let notice: AppNotice | null = null
  export let errorMessage = ''
  export let onNavigate: (view: View) => void
  export let onLock: () => void
  export let updateFooter = ''
  export let updateAttention = false
  export let onOpenAbout: () => void = () => {}
  export let attentionViews: View[] = []
  export let onDismissNotice: () => void
  export let onHoldNotice: () => void = () => {}
  export let onResumeNotice: () => void = () => {}
  export let onDismissError: () => void
  export let onNewLogin: () => void = () => {}
  export let canUseItemShortcut: (target: HTMLElement | null) => boolean
  export let onCopyPassword: () => void = () => {}
  export let onCopyUsername: () => void = () => {}
  export let onEditSelected: () => void = () => {}
  export let onOpenSearch: () => void = () => {}
  export let onFocusResults: () => void = () => {}
  export let onCopyTotp: () => void = () => {}
  export let onCopySelectedItem: () => void = () => {}
  export let onOpenSelectedSite: () => void = () => {}

  const { selection, settings, vault } = useAppStores()

  function otherItemSelected() {
    return Boolean($selection.activeItemId && $selection.activeItemKind && $selection.activeItemKind !== 'login')
  }

  function hasSelectedText() {
    return (window.getSelection()?.toString() ?? '') !== ''
  }

  function handleShortcut(event: KeyboardEvent) {
    const target = event.target instanceof HTMLElement ? event.target : null
    if (event.defaultPrevented || event.isComposing || target?.closest('[role="dialog"]')) return
    const typing = target?.matches('input, textarea, select, [contenteditable="true"]')
    // Without the activeView guard, Ctrl+C anywhere would overwrite the clipboard with the last open login.
    const key = event.key.toLowerCase()
    const chord = (event.ctrlKey || event.metaKey) && !event.altKey
    if (chord && key === 'l') {
      event.preventDefault()
      onLock()
      return
    }
    if (chord && key === 'j' && $selection.activeView === 'vault' && $vault.status.unlocked) {
      event.preventDefault()
      onFocusResults()
      return
    }
    if (!$vault.status.unlocked) return
    if (chord && key === 'k' && (!typing || target?.hasAttribute('data-vault-search'))) {
      event.preventDefault()
      onOpenSearch()
      return
    }
    if (typing) return
    if (!chord && !event.altKey && event.key === '/') {
      event.preventDefault()
      onOpenSearch()
      return
    }
    if (!chord) return
    if (key === 'n') {
      event.preventDefault()
      onNewLogin()
    } else if ($selection.activeView !== 'vault' || !canUseItemShortcut(target)) {
      return
    } else if (key === 'c' && $vault.loginCard && !hasSelectedText()) {
      event.preventDefault()
      if (event.shiftKey) onCopyUsername()
      else onCopyPassword()
    } else if (key === 'c' && !event.shiftKey && otherItemSelected() && !hasSelectedText()) {
      event.preventDefault()
      onCopySelectedItem()
    } else if (key === 't' && $vault.loginCard?.totpCode) {
      event.preventDefault()
      onCopyTotp()
    } else if (key === 'o' && $vault.loginCard?.url) {
      event.preventDefault()
      onOpenSelectedSite()
    } else if (key === 'e' && ($vault.loginCard || otherItemSelected())) {
      event.preventDefault()
      onEditSelected()
    }
  }
  let workspace: HTMLElement
  let previousView = $selection.activeView
  $: if (workspace && previousView !== $selection.activeView) {
    previousView = $selection.activeView
    workspace.scrollTop = 0
  }

  const viewTitles: Record<View, string> = {
    vault: 'Your vault',
    authenticator: 'Authenticator',
    security: 'Security',
    tools: 'Password tools',
    activity: 'Activity',
    trash: 'Trash',
    history: 'History',
    backups: 'Backups',
    settings: 'Settings',
  }
  $: title = $selection.activeView === 'security' && duplicateReviewOpen ? 'Duplicate review' : viewTitles[$selection.activeView]
</script>

<svelte:window on:keydown={handleShortcut} />

<main class="app-shell">
  <Sidebar {navigation} findings={$vault.snapshot?.security.needsAttention ?? 0} activeView={$selection.activeView} autoLockMinutes={$settings.autoLockMinutes} {onNavigate} {onLock} {updateFooter} {updateAttention} {onOpenAbout} {attentionViews} />

  <section bind:this={workspace} class="workspace" class:vault-workspace={$selection.activeView === 'vault'} class:utility-workspace={$selection.activeView !== 'vault'} class:cleanup-workspace={$selection.activeView === 'security' && duplicateReviewOpen} aria-labelledby="workspace-heading">
    <h1 id="workspace-heading" class="sr-only">{title}</h1>

    <p class="sr-only" role="status" aria-live="polite" aria-atomic="true">Current section: {title}</p>

    <Toast {notice} {errorMessage} {onDismissNotice} {onDismissError} onHold={onHoldNotice} onResume={onResumeNotice} />
    <slot />
  </section>
</main>
