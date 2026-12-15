export function slidingSelection(node: HTMLElement) {
  const marker = document.createElement('span')
  marker.className = 'segment-marker'
  marker.setAttribute('aria-hidden', 'true')
  node.prepend(marker)

  let selected: HTMLElement | null = null

  function place() {
    const active = node.querySelector<HTMLElement>('button.active, button[aria-pressed="true"], button[aria-current="page"]')
    if (!active || !active.offsetWidth) {
      selected = null
      marker.removeAttribute('data-moving')
      delete marker.dataset.placed
      return
    }
    const width = `${active.offsetWidth}px`
    const height = `${active.offsetHeight}px`
    const transform = `translate(${active.offsetLeft}px, ${active.offsetTop}px)`
    if (selected === active && marker.style.width === width && marker.style.height === height && marker.style.transform === transform) return
    marker.toggleAttribute('data-moving', selected !== null && selected !== active)
    selected = active
    marker.style.width = width
    marker.style.height = height
    marker.style.transform = transform
    marker.dataset.placed = 'true'
  }

  const resize = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(place)
  function measureButtons() {
    resize?.disconnect()
    resize?.observe(node)
    for (const button of node.querySelectorAll('button')) resize?.observe(button)
    place()
  }
  measureButtons()
  const selection = new MutationObserver((changes) => {
    if (changes.some((change) => change.type === 'childList')) measureButtons()
    else place()
  })
  selection.observe(node, { childList: true, attributes: true, attributeFilter: ['class', 'hidden', 'aria-pressed', 'aria-current'], subtree: true })
  return {
    destroy() {
      selection.disconnect()
      resize?.disconnect()
      marker.remove()
    },
  }
}
