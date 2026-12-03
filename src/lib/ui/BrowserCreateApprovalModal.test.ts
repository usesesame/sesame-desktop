/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { BrowserCreateRequest } from '../types'
import BrowserCreateApprovalModal from './BrowserCreateApprovalModal.svelte'

vi.mock('../approval-wait', async () => {
  const { readable } = await import('svelte/store')
  return { approvalWait: readable({ ms: 0, windowFocused: true }), approvalFooterText: () => 'Expires in 30s' }
})

vi.mock('../controllers/approval-gate', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../controllers/approval-gate')>()
  return {
    ...actual,
    APPROVAL_SETTLE_MS: 0,
  }
})

function createRequest(suggestions: string[] = ['casey@example.test', 'casey.work@example.test']): BrowserCreateRequest {
  return {
    approvalId: 'create-1',
    origin: 'https://signup.example.test',
    hostname: 'signup.example.test',
    suggestions,
    expiresInSeconds: 30,
    expiresAtUnixMs: Date.now() + 30_000,
  }
}

let appRoot: HTMLDivElement

beforeEach(() => {
  appRoot = document.createElement('div')
  appRoot.id = 'app'
  document.body.appendChild(appRoot)
})

afterEach(() => {
  cleanup()
  document.body.replaceChildren()
})

test('pre-fills the first saved email and lets the user switch or clear to password only', async () => {
  const onConfirm = vi.fn()
  const onCancel = vi.fn()
  render(BrowserCreateApprovalModal, {
    target: appRoot,
    props: { request: createRequest(), working: false, onCancel, onConfirm },
  } as never)

  const confirm = screen.getByRole('button', { name: 'Create login' }) as HTMLButtonElement
  await vi.waitFor(() => { expect(confirm.disabled).toBe(false) })

  const input = screen.getByLabelText('Email or username') as HTMLInputElement
  expect(input.value).toBe('casey@example.test')

  await fireEvent.click(screen.getByRole('button', { name: 'casey.work@example.test' }))
  expect(input.value).toBe('casey.work@example.test')

  await fireEvent.click(screen.getByRole('button', { name: 'Password only' }))
  expect(input.value).toBe('')

  await fireEvent.input(input, { target: { value: ' custom@example.test ' } })
  await fireEvent.click(confirm)

  expect(onConfirm).toHaveBeenCalledWith('custom@example.test')
})

test('sanitizes direction overrides in saved email suggestions and shows inline errors on retry', async () => {
  const onConfirm = vi.fn().mockResolvedValueOnce('Remove hidden characters from the email or username.')
  render(BrowserCreateApprovalModal, {
    target: appRoot,
    props: {
      request: createRequest(['casey\u202E@evil.test']),
      working: false,
      onCancel: vi.fn(),
      onConfirm,
    },
  } as never)

  const pill = document.querySelector('.browser-create-suggestion bdi') as HTMLElement
  expect(pill.textContent).toBe('casey?@evil.test')

  const input = screen.getByLabelText('Email or username') as HTMLInputElement
  expect(input.value).toBe('casey@evil.test')

  const confirm = screen.getByRole('button', { name: 'Create login' }) as HTMLButtonElement
  await vi.waitFor(() => { expect(confirm.disabled).toBe(false) })

  await fireEvent.submit(input.closest('form')!)
  expect(onConfirm).toHaveBeenCalledWith('casey@evil.test')
  await vi.waitFor(() => {
    expect(screen.getByRole('alert').textContent).toBe('Remove hidden characters from the email or username.')
  })

  await fireEvent.input(input, { target: { value: 'clean@example.test' } })
  expect(screen.queryByRole('alert')).toBeNull()
})

test('hides the email field and submits empty username for legacy protocol clients', async () => {
  const onConfirm = vi.fn()
  render(BrowserCreateApprovalModal, {
    target: appRoot,
    props: {
      request: { ...createRequest(['casey@example.test']), allowUsername: false },
      working: false,
      onCancel: vi.fn(),
      onConfirm,
    },
  } as never)

  expect(screen.queryByLabelText('Email or username')).toBeNull()
  const confirm = screen.getByRole('button', { name: 'Create login' }) as HTMLButtonElement
  await vi.waitFor(() => { expect(confirm.disabled).toBe(false) })
  await fireEvent.click(confirm)
  expect(onConfirm).toHaveBeenCalledWith('')
})
