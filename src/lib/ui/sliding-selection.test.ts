/* @vitest-environment jsdom */
import { expect, test } from 'vitest'
import { slidingSelection } from './sliding-selection'

test('the marker slides between choices but snaps into place on mount, resize and reappearance', async () => {
  const group = document.createElement('nav')
  const buttons = [0, 1, 2].map((index) => {
    const button = document.createElement('button')
    Object.defineProperties(button, {
      offsetWidth: { get: () => button.hidden ? 0 : 80 },
      offsetHeight: { value: 32 },
      offsetTop: { get: () => index * group.clientHeight },
    })
    group.append(button)
    return button
  })
  let rowHeight = 32
  Object.defineProperty(group, 'clientHeight', { get: () => rowHeight })
  buttons[1].setAttribute('aria-current', 'page')
  const action = slidingSelection(group)
  const marker = group.querySelector<HTMLElement>('.segment-marker')!
  expect(marker.style.transform).toBe('translate(0px, 32px)')
  expect(marker.hasAttribute('data-moving')).toBe(false)
  buttons[1].removeAttribute('aria-current')
  buttons[2].setAttribute('aria-current', 'page')
  await Promise.resolve()
  expect(marker.hasAttribute('data-moving')).toBe(true)
  expect(marker.style.transform).toBe('translate(0px, 64px)')
  rowHeight = 40
  group.className = 'large'
  await Promise.resolve()
  expect(marker.style.transform).toBe('translate(0px, 80px)')
  expect(marker.hasAttribute('data-moving')).toBe(false)
  buttons[2].hidden = true
  await Promise.resolve()
  expect(marker.hasAttribute('data-placed')).toBe(false)
  buttons[2].hidden = false
  await Promise.resolve()
  expect(marker.hasAttribute('data-placed')).toBe(true)
  expect(marker.hasAttribute('data-moving')).toBe(false)
  action.destroy()
  expect(group.querySelector('.segment-marker')).toBeNull()
})
