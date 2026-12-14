/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { APP_STORES, createAppStores } from '../stores/app-stores'
import ToolsView from './ToolsView.svelte'

class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}

vi.stubGlobal('ResizeObserver', ResizeObserverStub)

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

describe('ToolsView', () => {
  it('moves selection and focus across tabs with arrow, Home, and End keys', async () => {
    const stores = createAppStores()
    render(ToolsView, {
      props: { onCopy: vi.fn(), onUseInLogin: vi.fn() },
      context: new Map([[APP_STORES, stores]]),
    } as never)

    const passwordTab = screen.getByRole('tab', { name: 'Password' })
    const passphraseTab = screen.getByRole('tab', { name: 'Passphrase' })
    const strengthTab = screen.getByRole('tab', { name: 'Strength checker' })

    expect(passwordTab.getAttribute('aria-selected')).toBe('true')
    expect(passwordTab.getAttribute('tabindex')).toBe('0')
    expect(passphraseTab.getAttribute('tabindex')).toBe('-1')
    expect(screen.getByRole('tabpanel').getAttribute('aria-labelledby')).toBe('tools-tab-password')

    passwordTab.focus()
    await fireEvent.keyDown(passwordTab, { key: 'ArrowRight' })
    expect(passphraseTab.getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(passphraseTab)
    expect(screen.getByRole('tabpanel').getAttribute('aria-labelledby')).toBe('tools-tab-passphrase')

    await fireEvent.keyDown(passphraseTab, { key: 'End' })
    expect(strengthTab.getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(strengthTab)

    await fireEvent.keyDown(strengthTab, { key: 'ArrowRight' })
    expect(passwordTab.getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(passwordTab)

    await fireEvent.keyDown(passwordTab, { key: 'ArrowLeft' })
    expect(strengthTab.getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(strengthTab)

    await fireEvent.keyDown(strengthTab, { key: 'Home' })
    expect(passwordTab.getAttribute('aria-selected')).toBe('true')
    expect(document.activeElement).toBe(passwordTab)
  })
})
