export function placeMenu(menu: HTMLElement, dismiss: () => void) {
  const anchor = menu.parentElement!
  const gap = 6

  function outside(event: MouseEvent) {
    if (event.target instanceof Node && !anchor.contains(event.target)) dismiss()
  }

  function leave(event: FocusEvent) {
    if (event.relatedTarget instanceof Node && !anchor.contains(event.relatedTarget)) dismiss()
  }

  function position() {
    const rect = anchor.getBoundingClientRect()
    let left = 0
    let top = 0
    let right = window.innerWidth
    let bottom = window.innerHeight
    for (let parent = anchor.parentElement; parent; parent = parent.parentElement) {
      const style = getComputedStyle(parent)
      if (style.overflowX === 'visible' && style.overflowY === 'visible') continue
      const bounds = parent.getBoundingClientRect()
      if (style.overflowX !== 'visible') {
        left = Math.max(left, bounds.left)
        right = Math.min(right, bounds.right)
      }
      if (style.overflowY !== 'visible') {
        top = Math.max(top, bounds.top)
        bottom = Math.min(bottom, bounds.bottom)
      }
    }
    const below = bottom - rect.bottom - gap
    const above = rect.top - top - gap
    menu.style.maxWidth = Math.max(0, right - left) + 'px'
    const width = menu.offsetWidth
    const alignRight = anchor.matches('.vault-list-tools .sort-control, .add-item-menu') ||
      (anchor.matches('.pane-list .filter-menu') && rect.right - width >= left)
    const preferred = alignRight ? rect.right - width : rect.left
    menu.style.left = Math.max(left, Math.min(preferred, right - width)) - rect.left + 'px'
    const upwards = above > below && below < menu.scrollHeight
    menu.classList.toggle('opens-up', upwards)
    menu.style.setProperty('--menu-room', Math.max(0, upwards ? above : below) + 'px')
  }

  position()
  window.addEventListener('resize', position)
  window.addEventListener('mousedown', outside)
  anchor.addEventListener('focusout', leave)
  return {
    destroy() {
      window.removeEventListener('resize', position)
      window.removeEventListener('mousedown', outside)
      anchor.removeEventListener('focusout', leave)
    },
  }
}
