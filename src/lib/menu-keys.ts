export function menuItemsIn(container: HTMLElement | undefined): HTMLButtonElement[] {
  return [...(container?.querySelectorAll<HTMLButtonElement>('[role="menuitem"], [role="menuitemradio"], [role="option"]') ?? [])]
}

export function handleMenuTriggerKeydown(event: KeyboardEvent, open: (index: number) => void): boolean {
  if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
    event.preventDefault()
    open(0)
    return true
  }
  if (event.key === 'ArrowUp') {
    event.preventDefault()
    open(-1)
    return true
  }
  return false
}

export function handleMenuItemKeydown(
  event: KeyboardEvent,
  container: HTMLElement | undefined,
  close: (returnFocus: boolean) => void,
): void {
  const items = menuItemsIn(container)
  const current = Math.max(0, items.indexOf(event.currentTarget as HTMLButtonElement))
  moveMenuFocus(event, items, current)
  if (event.key === 'Escape') {
    event.preventDefault()
    event.stopPropagation()
    close(true)
    return
  }
  if (event.key === 'Tab') close(false)
}

export function moveMenuFocus(event: KeyboardEvent, items: HTMLButtonElement[], current: number): void {
  if (!items.length) return
  let next: HTMLButtonElement | undefined
  if (event.key === 'ArrowDown') next = items[(current + 1) % items.length]
  else if (event.key === 'ArrowUp') next = items[(current - 1 + items.length) % items.length]
  else if (event.key === 'Home') next = items[0]
  else if (event.key === 'End') next = items.at(-1)
  else if (event.key.length === 1 && event.key !== ' ' && !event.ctrlKey && !event.metaKey && !event.altKey && !event.isComposing) {
    const initial = event.key.toLocaleLowerCase()
    const ordered = [...items.slice(current + 1), ...items.slice(0, current + 1)]
    next = ordered.find((item) => item.textContent?.trim().toLocaleLowerCase().startsWith(initial))
  }
  if (next) {
    event.preventDefault()
    next.focus()
  }
}
