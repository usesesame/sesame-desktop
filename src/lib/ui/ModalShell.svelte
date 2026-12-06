<script module lang="ts">
  const HANDOVER_MS = 150
  let lastClosedAt = Number.NEGATIVE_INFINITY
</script>

<script lang="ts">
  import { onDestroy, tick } from 'svelte'
  import { get } from 'svelte/store'
  import { APPROVAL_SETTLE_MS, approvalOnScreen, claimApprovalSurface, claimPromptSurface } from '../controllers/approval-gate'

  export let open = true
  export let onClose: () => void
  export let labelledby = ''
  export let describedby = ''
  export let tone = ''
  export let modalClass = ''
  export let initialFocus: ((dialog: HTMLElement) => void) | null = null
  export let ariaBusy: boolean | undefined = undefined
  export let approval = false
  export let dismissible: boolean | undefined = undefined
  export let settleKey = ''

  const steady = typeof document !== 'undefined' && (document.querySelector('[data-modal-shell]') !== null || performance.now() - lastClosedAt < HANDOVER_MS)

  let dialog: HTMLDivElement
  let shell: HTMLDivElement
  let portaledShell: HTMLDivElement | null = null
  let placed = false
  let returnFocus: HTMLElement | null = null
  let focused = false
  let waiting = !approval && get(approvalOnScreen)
  let settled = !approval
  let settleTimer: ReturnType<typeof setTimeout> | undefined
  let stopWatching: () => void = () => {}
  const releaseSurface = approval ? claimApprovalSurface() : claimPromptSurface()

  let shownKey = settleKey

  $: if (waiting && !$approvalOnScreen) waiting = false
  $: if (approval && settleKey !== shownKey) {
    shownKey = settleKey
    unsettle()
  }
  $: shown = open && !waiting

  const focusableSelector = [
    'button:not([disabled])',
    'input:not([disabled]):not([type="hidden"])',
    'textarea:not([disabled])',
    'select:not([disabled])',
    'a[href]',
    '[contenteditable="true"]',
    '[tabindex]:not([tabindex="-1"])',
  ].join(',')

  function focusableElements() {
    if (!dialog) return []
    return [...dialog.querySelectorAll<HTMLElement>(focusableSelector)].filter((element) => {
      if (element.closest('[hidden], [inert], [aria-hidden="true"]')) return false
      return element.getClientRects().length > 0
    })
  }

  function isTopmostModal() {
    const shells = [...document.querySelectorAll<HTMLElement>('[data-modal-shell]')]
    return shells[shells.length - 1]?.contains(dialog) ?? false
  }

  async function focusModal() {
    await tick()
    if (!shown || !dialog) return
    if (initialFocus) {
      initialFocus(dialog)
      if (dialog.contains(document.activeElement)) return
    }
    const target = focusableElements()[0] ?? dialog
    target.focus({ preventScroll: true })
  }

  function restoreFocus() {
    const target = returnFocus
    returnFocus = null
    if (!target?.isConnected) return
    queueMicrotask(() => target.focus({ preventScroll: true }))
  }

  function unsettle() {
    settled = false
    if (settleTimer) clearTimeout(settleTimer)
    settleTimer = setTimeout(() => (settled = true), APPROVAL_SETTLE_MS)
  }

  function ignoreUntilSettled(event: Event) {
    if (settled) return
    event.preventDefault()
    event.stopPropagation()
  }

  function watchPlacement(node: HTMLElement, box: HTMLElement) {
    const events = ['click', 'dblclick', 'auxclick', 'mousedown', 'pointerdown']
    for (const name of events) node.addEventListener(name, ignoreUntilSettled, true)
    node.addEventListener('scroll', unsettle, true)
    window.addEventListener('resize', unsettle)
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(unsettle)
    observer?.observe(box)
    unsettle()
    return () => {
      for (const name of events) node.removeEventListener(name, ignoreUntilSettled, true)
      node.removeEventListener('scroll', unsettle, true)
      window.removeEventListener('resize', unsettle)
      observer?.disconnect()
    }
  }

  function closeOnBackdrop(event: MouseEvent) {
    if ((dismissible ?? !approval) && event.target === event.currentTarget && isTopmostModal()) onClose()
  }

  function handleKeydown(event: KeyboardEvent) {
    if (!shown || !dialog || !isTopmostModal()) return
    if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      if (settled && (dismissible ?? !approval)) onClose()
      return
    }
    if (event.key !== 'Tab') return
    const focusable = focusableElements()
    if (!focusable.length) {
      event.preventDefault()
      dialog.focus({ preventScroll: true })
      return
    }
    const first = focusable[0]
    const last = focusable[focusable.length - 1]
    const active = document.activeElement
    if (!dialog.contains(active)) {
      event.preventDefault()
      ;(event.shiftKey ? last : first).focus({ preventScroll: true })
    } else if (event.shiftKey && active === first) {
      event.preventDefault()
      last.focus({ preventScroll: true })
    } else if (!event.shiftKey && active === last) {
      event.preventDefault()
      first.focus({ preventScroll: true })
    }
  }

  // View containers can turn into containing blocks (entrance animations,
  // layout containment), which would pin the backdrop to a panel. Portal to
  // the app root instead of body: Svelte 5 registers delegated events on the
  // mount root, so a node under body would never receive clicks. The shell stays
  // hidden until it is there, so its entrance runs once from its final place.
  $: if (shell && !placed) {
    const portalTarget = document.getElementById('app')
    if (portalTarget && shell.parentElement !== portalTarget) {
      portalTarget.appendChild(shell)
      portaledShell = shell
    }
    placed = true
  } else if (!shell) {
    placed = false
  }

  $: if (shown && !focused) {
    focused = true
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    void focusModal()
  }

  $: if (approval && placed && shell && dialog) {
    stopWatching()
    stopWatching = watchPlacement(shell, dialog)
  }

  onDestroy(() => {
    stopWatching()
    if (settleTimer) clearTimeout(settleTimer)
    releaseSurface()
    lastClosedAt = performance.now()
    portaledShell?.remove()
    portaledShell = null
    restoreFocus()
  })
</script>

<svelte:window on:keydown={handleKeydown} />

{#if shown}
  <div bind:this={shell} class="modal-backdrop{tone ? ` ${tone}-backdrop` : ''}{steady ? ' modal-backdrop-steady' : ''}{placed ? '' : ' modal-backdrop-pending'}" data-modal-shell role="presentation" on:click={closeOnBackdrop}>
    <div bind:this={dialog} class="modal{modalClass ? ` ${modalClass}` : ''}" role="dialog" aria-modal="true" aria-labelledby={labelledby} aria-describedby={describedby || undefined} aria-busy={ariaBusy} tabindex="-1">
      <slot {settled} />
    </div>
  </div>
{/if}
