/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import PanelResizer from './PanelResizer.svelte'

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

describe('PanelResizer', () => {
  it('exposes separator semantics and resizes with keyboard bounds and reset', async () => {
    const onResize = vi.fn()
    const onCommit = vi.fn()
    render(PanelResizer, {
      props: {
        label: 'Resize item list',
        value: 300,
        min: 240,
        max: 420,
        fallback: 320,
        onResize,
        onCommit,
      },
    })

    const separator = screen.getByRole('separator', { name: 'Resize item list' })
    expect(separator.getAttribute('aria-orientation')).toBe('vertical')
    expect(separator.getAttribute('aria-valuenow')).toBe('300')
    expect(separator.getAttribute('aria-valuemin')).toBe('240')
    expect(separator.getAttribute('aria-valuemax')).toBe('420')
    expect(separator.getAttribute('tabindex')).toBe('0')

    await fireEvent.keyDown(separator, { key: 'ArrowRight' })
    expect(onResize).toHaveBeenLastCalledWith(316)

    await fireEvent.keyDown(separator, { key: 'ArrowLeft', shiftKey: true })
    expect(onResize).toHaveBeenLastCalledWith(240)

    await fireEvent.keyDown(separator, { key: 'End' })
    expect(onResize).toHaveBeenLastCalledWith(420)

    await fireEvent.keyDown(separator, { key: 'Home' })
    expect(onResize).toHaveBeenLastCalledWith(240)

    await fireEvent.keyDown(separator, { key: 'Enter' })
    expect(onResize).toHaveBeenLastCalledWith(320)

    await fireEvent.dblClick(separator)
    expect(onResize).toHaveBeenLastCalledWith(320)
    expect(onCommit).toHaveBeenCalledTimes(6)
  })
})
