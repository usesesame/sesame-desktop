/* @vitest-environment jsdom */
import { cleanup, render, screen } from '@testing-library/svelte'
import { afterEach, expect, test, vi } from 'vitest'
import DataSettings from './DataSettings.svelte'
import { forgetLateResult, keepLateResult, startSend } from '../diagnostics-report'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: () => Promise.resolve(() => undefined) }))

afterEach(() => {
  forgetLateResult()
  cleanup()
})

function show() {
  render(DataSettings, { props: { onManageData: vi.fn(), onExportDiagnostics: vi.fn(), onClearDiagnostics: vi.fn(), diagnosticEventCount: 0 } })
}

test('Review and send stays closed with an empty log and nothing waiting', () => {
  show()
  expect((screen.getByRole('button', { name: 'Review and send' }) as HTMLButtonElement).disabled).toBe(true)
})

test('a result that arrived after the view closed stays reachable after Clear empties the log', () => {
  keepLateResult(startSend(), { reportId: 'held-1', linkId: 'a1b2c3d4e5f60718', linkage: 'account', error: 'Sesame sent the report, but no answer came back from Sesame support, so the report may have been stored. Sending it again may store a second copy.' })
  show()
  expect((screen.getByRole('button', { name: 'Review and send' }) as HTMLButtonElement).disabled).toBe(false)
  expect((screen.getByRole('button', { name: 'Export' }) as HTMLButtonElement).disabled).toBe(true)
})
