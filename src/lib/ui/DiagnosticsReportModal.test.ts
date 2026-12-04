/* @vitest-environment jsdom */
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import DiagnosticsReportModal from './DiagnosticsReportModal.svelte'
import * as copy from '../diagnostics-report'
import type { DiagnosticsReportView } from '../diagnostics-report'

const core = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => core)
const events = vi.hoisted(() => ({ handlers: new Map<string, () => void>(), listen: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: (name: string, handler: () => void) => {
    events.handlers.set(name, handler)
    return Promise.resolve(() => events.handlers.delete(name))
  },
}))

const TEXT = `{
  "format": "sesame-diagnostics-v1",
  "appVersion": "0.6.1",
  "platform": "linux",
  "droppedLines": 3,
  "events": [
    {
      "timestamp": 1795300000,
      "session": "session-0001",
      "operation": "vault_open",
      "code": "failed",
      "level": "error"
    }
  ]
}
`

const SENT = { reportCode: 'SD-7K2MQ-X9P4T', expiresAt: 1797892000, keptDays: 30, tied: null, supportUrl: null }

function answer(view: Partial<DiagnosticsReportView>, send: () => Promise<unknown> = async () => SENT) {
  core.invoke.mockImplementation(async (command: string, args?: unknown) => {
    if (command === 'prepare_diagnostics_report') return { reportId: 'held-1', linkId: 'a1b2c3d4e5f60718', text: TEXT, eventCount: 1, droppedLines: 0, linkage: 'account', canSend: true, ...view }
    if (command === 'send_diagnostics_report') {
      expect(args).toEqual({ reportId: 'held-1' })
      return send()
    }
    if (command === 'close_diagnostics_report') return null
    throw new Error(`unexpected ${command}`)
  })
}

beforeEach(() => {
  ;(window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {}
})

afterEach(() => {
  copy.forgetLateResult()
  cleanup()
  core.invoke.mockReset()
  delete (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__
})

function count(haystack: string, needle: string): number {
  return haystack.split(needle).length - 1
}

function primary(): HTMLButtonElement {
  const buttons = document.querySelectorAll<HTMLButtonElement>('.modal-actions .primary-button')
  expect(buttons).toHaveLength(1)
  return buttons[0]
}

test('the view shows the exact text, what it holds and that it is tied to the account', async () => {
  answer({})
  render(DiagnosticsReportModal, { onClose: () => {} })
  await screen.findByText(copy.reportHolds('account'))
  expect(document.querySelector('pre.report-text')?.textContent).toBe(TEXT)
  expect(screen.getByText('Support can tie it to your account.')).toBeTruthy()
  expect(count(document.body.textContent ?? '', 'account link')).toBe(1)
  expect(primary().textContent).toBe('Send to Sesame support')
  expect(screen.getByRole('button', { name: 'Save to a file' }).className).toContain('secondary-button')
  expect(screen.queryByText(/left out/)).toBeNull()
})

test('sending takes no arguments and shows the code, how long it is kept and how to quote it', async () => {
  answer({})
  render(DiagnosticsReportModal, { onClose: () => {} })
  await fireEvent.click(await screen.findByRole('button', { name: 'Send to Sesame support' }))
  await screen.findByText('SD-7K2MQ-X9P4T')
  expect(core.invoke).toHaveBeenCalledWith('send_diagnostics_report', { reportId: 'held-1' })
  expect(screen.getByText(copy.QUOTE_THE_CODE)).toBeTruthy()
  expect(screen.queryByText(/tied this report|without tying/)).toBeNull()
  expect(screen.getByText(/Sesame keeps this report for 30 days, until .+, and then deletes it\./)).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Open the support page' })).toBeNull()
  expect(primary().textContent).toBe('Done')
})

test('a support link is offered only when Rust built one', async () => {
  answer({}, async () => ({ ...SENT, supportUrl: 'https://site.example.test/support?diagnosticCode=SD-7K2MQ-X9P4T' }))
  render(DiagnosticsReportModal, { onClose: () => {} })
  await fireEvent.click(await screen.findByRole('button', { name: 'Send to Sesame support' }))
  expect(await screen.findByRole('button', { name: 'Open the support page' })).toBeTruthy()
})

test('the sent view says whether support tied the report only when the server said so', async () => {
  for (const [tied, words] of [['account', 'Sesame support tied this report to your account.'], ['none', 'Sesame support stored this report without tying it to an account.']]) {
    answer({}, async () => ({ ...SENT, tied }))
    render(DiagnosticsReportModal, { onClose: () => {} })
    await fireEvent.click(await screen.findByRole('button', { name: 'Send to Sesame support' }))
    expect(await screen.findByText(words)).toBeTruthy()
    cleanup()
  }
  expect(copy.tiedText('someone')).toBe('')
})

test('a desktop linked to its own server saves by default and sending is one step further', async () => {
  answer({ linkage: 'ownServer' })
  render(DiagnosticsReportModal, { onClose: () => {} })
  await screen.findByText(copy.reportHolds('ownServer'))
  expect(primary().textContent).toBe('Save to a file')
  expect(screen.queryByRole('button', { name: 'Send to Sesame support' })).toBeNull()
  expect(screen.queryByText(copy.linkageText('ownServer'))).toBeNull()
  const reveal = screen.getByRole('button', { name: 'Send to Sesame support instead' })
  expect(reveal.className).toContain('text-button')
  await fireEvent.click(reveal)
  expect(screen.getByText(copy.linkageText('ownServer'))).toBeTruthy()
  expect(copy.linkageText('ownServer')).toContain("Sending it shows Sesame this computer's internet address")
  expect(primary().textContent).toBe('Save to a file')
  expect(screen.getByRole('button', { name: 'Send to Sesame support' }).className).toContain('secondary-button')
})

test('closing the view releases the report Rust holds for it', async () => {
  answer({})
  render(DiagnosticsReportModal, { onClose: () => {} })
  await screen.findByText(copy.reportHolds('account'))
  cleanup()
  expect(core.invoke).toHaveBeenCalledWith('close_diagnostics_report', { reportId: 'held-1' })
})

test('an unlinked desktop says the report is not tied to any account', async () => {
  answer({ linkage: 'anonymous', droppedLines: 3 })
  render(DiagnosticsReportModal, { onClose: () => {} })
  await screen.findByText(copy.linkageText('anonymous'))
  expect(screen.getByText('Sesame left out 3 lines of the local log because they did not pass its checks, were older than 30 days or did not fit in the report.')).toBeTruthy()
})

test('a build with no support address offers only Save', async () => {
  answer({ canSend: false })
  render(DiagnosticsReportModal, { onClose: () => {} })
  await screen.findByText(copy.NO_SUPPORT_ADDRESS)
  expect(screen.queryByRole('button', { name: 'Send to Sesame support' })).toBeNull()
  expect(primary().textContent).toBe('Save to a file')
})

test('a failed send keeps the same text on screen with the reason and Save still available', async () => {
  const reason = 'Sesame support has had too many reports from this connection. Wait 20 minutes, then try again.'
  answer({}, async () => { throw reason })
  render(DiagnosticsReportModal, { onClose: () => {} })
  await fireEvent.click(await screen.findByRole('button', { name: 'Send to Sesame support' }))
  await screen.findByText(reason)
  expect(document.querySelector('pre.report-text')?.textContent).toBe(TEXT)
  await waitFor(() => expect((screen.getByRole('button', { name: 'Save to a file' }) as HTMLButtonElement).disabled).toBe(false))
  expect(screen.getByRole('button', { name: 'Send to Sesame support' })).toBeTruthy()
})

test('the words in the view are plain sentences with no dashes or brackets', () => {
  const texts = [
    copy.reportHolds('account'),
    copy.reportHolds('anonymous'),
    copy.linkageText('unknown'),
    copy.NO_SUPPORT_ADDRESS,
    copy.QUOTE_THE_CODE,
    copy.linkageText('account'),
    copy.linkageText('anonymous'),
    copy.linkageText('ownServer'),
    copy.droppedText(1),
    copy.droppedText(7),
    copy.keptText(SENT),
    copy.tiedText('account'),
    copy.tiedText('none'),
  ]
  for (const text of texts) {
    expect(text).toMatch(/\.$/)
    expect(text).not.toMatch(/[–—()]/)
  }
  expect(copy.droppedText(0)).toBe('')
  expect(copy.droppedText(1)).toBe('Sesame left out 1 line of the local log because it did not pass its checks, was older than 30 days or did not fit in the report.')
  for (const linkage of ['account', 'anonymous', 'ownServer', 'unknown'] as const) {
    const holds = copy.reportHolds(linkage)
    expect(holds).toContain('time to the minute')
    expect(holds).toContain('The times show when you used Sesame.')
    expect(holds).toContain('session label')
    expect(holds).toContain('level')
    expect(holds).toContain('crash number')
  }
  expect(copy.reportHolds('account')).toContain("together with this desktop's account link")
  expect(copy.reportHolds('anonymous')).not.toContain('account link')
  expect(copy.keptText({ ...SENT, expiresAt: null, keptDays: null })).toBe('')
  expect(copy.keptText({ ...SENT, expiresAt: 1795905000, keptDays: 7 })).toMatch(/^Sesame keeps this report for 7 days, until .+, and then deletes it\.$/)
})

test('a desktop whose link could not be read saves by default and sends without tying the report', async () => {
  answer({ linkage: 'unknown' })
  render(DiagnosticsReportModal, { onClose: () => {} })
  await screen.findByText(copy.linkageText('unknown'))
  expect(copy.linkageText('unknown')).toContain("could not read this desktop's link")
  expect(primary().textContent).toBe('Save to a file')
  const send = screen.getByRole('button', { name: 'Send to Sesame support' })
  expect(send.className).toContain('secondary-button')
  await fireEvent.click(send)
  expect(await screen.findByText('SD-7K2MQ-X9P4T')).toBeTruthy()
})

test('a receipt with no believable expiry shows no expiry sentence', async () => {
  answer({}, async () => ({ ...SENT, expiresAt: null, keptDays: null }))
  render(DiagnosticsReportModal, { onClose: () => {} })
  await fireEvent.click(await screen.findByRole('button', { name: 'Send to Sesame support' }))
  await screen.findByText('SD-7K2MQ-X9P4T')
  expect(screen.queryByText(/Sesame keeps this report/)).toBeNull()
})

function pending() {
  const queue: Array<(value: unknown) => void> = []
  const failures: Array<(reason: unknown) => void> = []
  const start = () => new Promise((resolve, reject) => { queue.push(resolve); failures.push(reject) })
  return { start, queue, failures }
}

async function sendThenClose() {
  render(DiagnosticsReportModal, { onClose: () => {} })
  await fireEvent.click(await screen.findByRole('button', { name: 'Send to Sesame support' }))
  cleanup()
}

async function settle() {
  await new Promise((resolve) => setTimeout(resolve, 0))
}

test('a send that finishes after the view closed shows its code when the view opens again', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  sends.queue[0](SENT)
  await settle()
  expect(copy.hasLateResult()).toBe(true)
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText('SD-7K2MQ-X9P4T')).toBeTruthy()
  expect(screen.getByText('Report sent')).toBeTruthy()
  cleanup()
  expect(copy.hasLateResult()).toBe(false)
  answer({})
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText(copy.reportHolds('account'))).toBeTruthy()
})

test('a late send that got no answer is kept and shown when the view opens again', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  const noAnswer = 'Sesame sent the report, but no answer came back from Sesame support, so the report may have been stored. Sending it again may store a second copy.'
  sends.failures[0](noAnswer)
  await settle()
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText(noAnswer)).toBeTruthy()
  expect(screen.queryByText('Report sent')).toBeNull()
})

test('a late result is dropped when the link changed before the view opened again', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  sends.queue[0](SENT)
  await settle()
  answer({ linkage: 'anonymous' })
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText(copy.reportHolds('anonymous'))).toBeTruthy()
  expect(screen.queryByText('SD-7K2MQ-X9P4T')).toBeNull()
  expect(copy.hasLateResult()).toBe(false)
})

test('a late result from one account never shows after a relink to another account', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  sends.queue[0](SENT)
  await settle()
  answer({ linkId: 'ffffffffffffffff' })
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText(copy.reportHolds('account'))).toBeTruthy()
  expect(screen.queryByText('SD-7K2MQ-X9P4T')).toBeNull()
  expect(copy.hasLateResult()).toBe(false)
})

test('a late result is dropped when the vault locks', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  sends.queue[0](SENT)
  await settle()
  expect(copy.hasLateResult()).toBe(true)
  events.handlers.get('vault-locked')?.()
  expect(copy.hasLateResult()).toBe(false)
  answer({})
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText(copy.reportHolds('account'))).toBeTruthy()
  expect(screen.queryByText('SD-7K2MQ-X9P4T')).toBeNull()
})

test('a send that answers after the vault locked is not kept', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  events.handlers.get('vault-locked')?.()
  sends.queue[0](SENT)
  await settle()
  expect(copy.hasLateResult()).toBe(false)
})

test('only the newest send is kept when an older one answers last', async () => {
  const sends = pending()
  answer({}, sends.start)
  await sendThenClose()
  await sendThenClose()
  sends.queue[1]({ ...SENT, reportCode: 'SD-NEWER-22222' })
  sends.queue[0]({ ...SENT, reportCode: 'SD-OLDER-11111' })
  await settle()
  render(DiagnosticsReportModal, { onClose: () => {} })
  expect(await screen.findByText('SD-NEWER-22222')).toBeTruthy()
  expect(screen.queryByText('SD-OLDER-11111')).toBeNull()
})

