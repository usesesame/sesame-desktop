/* @vitest-environment jsdom */
import { tick } from 'svelte'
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

it('keeps generation first, with history below it and no duplicate generate action', async () => {
  const stores = createAppStores()
  render(ToolsView, {
    props: { onCopy: vi.fn(), onUseInLogin: vi.fn() },
    context: new Map([[APP_STORES, stores]]),
  } as never)
  expect(screen.queryByRole('button', { name: 'Copy generated password' })).toBeNull()
  expect(screen.queryByRole('button', { name: 'Generate another password' })).toBeNull()
  stores.recentGenerations.push({ value: 'sample', kind: 'password' })
  const history = await screen.findByText('Recently generated')
  expect(screen.getByRole('tabpanel').compareDocumentPosition(history) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  expect(history.closest('details')?.open).toBe(false)
})

it('keeps a labelled slider and matching stepper across generator tabs', async () => {
  const stores = createAppStores()
  render(ToolsView, {
    props: { onCopy: vi.fn(), onUseInLogin: vi.fn() },
    context: new Map([[APP_STORES, stores]]),
  } as never)
  const length = screen.getByRole('slider', { name: 'Password length' }) as HTMLInputElement
  await fireEvent.input(length, { target: { value: '64' } })
  expect(screen.getByRole('button', { name: 'Lengthen password' }).hasAttribute('disabled')).toBe(true)
  await fireEvent.click(screen.getByRole('tab', { name: 'Passphrase' }))
  const words = screen.getByRole('slider', { name: 'Word count' }) as HTMLInputElement
  await fireEvent.input(words, { target: { value: '4' } })
  expect(screen.getByRole('button', { name: 'Fewer words' }).hasAttribute('disabled')).toBe(true)
  expect(screen.getByRole('button', { name: 'Hyphen' }).getAttribute('aria-pressed')).toBe('true')
})

it.each(['password', 'passphrase'] as const)('announces each new %s without reading it aloud', async (kind) => {
  const stores = createAppStores()
  const { container } = render(ToolsView, {
    props: { tab: kind, onCopy: vi.fn(), onUseInLogin: vi.fn() },
    context: new Map([[APP_STORES, stores]]),
  } as never)
  const status = container.querySelector('.password-output [aria-live="polite"]')!
  let previous = status.textContent
  for (const name of [`Generate ${kind}`, 'Generate again', 'Generate again']) {
    await fireEvent.click(screen.getByRole('button', { name }))
    const output = container.querySelector('.output-value code')!
    expect(output.closest('[aria-live], [role="status"]')).toBeNull()
    expect(status.textContent).not.toBe(previous)
    expect(status.textContent).toContain(kind)
    expect(status.textContent?.includes(output.textContent!)).toBe(false)
    previous = status.textContent
  }
  if (kind === 'password') stores.generator.clear()
  else stores.passphrase.clear()
  await tick()
  expect(status.textContent).toBe('')
})
