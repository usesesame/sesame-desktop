import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { get, writable } from 'svelte/store'
import type { ChosenFile } from './types'
import type { DiagnosticsReportView } from './generated/DiagnosticsReportView'
import type { ReportLinkage } from './generated/ReportLinkage'
import type { SentReport } from './generated/SentReport'

export type { DiagnosticsReportView, ReportLinkage, SentReport }

const REPORT_CONTENTS =
  'It lists the diagnostic events of the last 30 days, each with its time to the minute, area, code, level and a session label, and a crash number for a crash. It also names the Sesame version, the platform and the Sync state. The times show when Sesame was used, for example when it filled or saved a login. It never holds vault contents, passwords, item names, website, server or email addresses, file paths or error text.'

export function reportHolds(linkage: ReportLinkage): string {
  const opening = linkage === 'account'
    ? "This is the exact text Sesame sends, together with this desktop's account link."
    : 'This is the exact text Sesame sends.'
  return `${opening} ${REPORT_CONTENTS}`
}

export function linkageText(linkage: ReportLinkage): string {
  if (linkage === 'account') return 'Support can tie it to your account.'
  if (linkage === 'unknown') return "Sesame could not read this desktop's link to an account or a server, so a sent report goes without any link and is not tied to an account."
  if (linkage === 'ownServer') return "This report goes to Sesame support and not to your own server. It is not tied to any account and does not name the server. Sending it shows Sesame this computer's internet address, as any request does."
  return 'This desktop is not linked to a Sesame account, so the report is not tied to any account.'
}

export function droppedText(droppedLines: number): string {
  if (droppedLines <= 0) return ''
  const lines = droppedLines === 1 ? '1 line' : `${droppedLines} lines`
  return `Sesame left out ${lines} of the local log because ${droppedLines === 1 ? 'it' : 'they'} did not pass its checks, ${droppedLines === 1 ? 'was' : 'were'} older than 30 days or did not fit in the report.`
}

export const NO_SUPPORT_ADDRESS =
  'This build of Sesame has no address for Sesame support, so you can save the report to a file but not send it.'

export function keptText(sent: SentReport): string {
  if (sent.expiresAt === null || sent.keptDays === null) return ''
  const until = new Date(sent.expiresAt * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' })
  const days = sent.keptDays === 1 ? '1 day' : `${sent.keptDays} days`
  return `Sesame keeps this report for ${days}, until ${until}, and then deletes it.`
}

export function tiedText(tied: string | null): string {
  if (tied === 'account') return 'Sesame support tied this report to your account.'
  if (tied === 'none') return 'Sesame support stored this report without tying it to an account.'
  return ''
}

export interface LateResult {
  reportId: string
  linkId: string
  linkage: ReportLinkage
  sent?: SentReport
  error?: string
}

export const lateResult = writable<LateResult | null>(null)
let newestSend = 0
let watchingLock = false

function watchLock(): void {
  if (watchingLock) return
  watchingLock = true
  void listen('vault-locked', () => {
    newestSend += 1
    lateResult.set(null)
  }).catch(() => {
    watchingLock = false
  })
}

export function startSend(): number {
  watchLock()
  newestSend += 1
  return newestSend
}

export function isNewestSend(send: number): boolean {
  return send === newestSend
}

export function keepLateResult(send: number, result: LateResult): void {
  if (!isNewestSend(send)) return
  lateResult.set(result)
  watchLock()
}

export function hasLateResult(): boolean {
  return get(lateResult) !== null
}

export function takeLateResult(linkage: ReportLinkage, linkId: string): LateResult | null {
  const kept = get(lateResult)
  lateResult.set(null)
  return kept && kept.linkage === linkage && kept.linkId === linkId ? kept : null
}

export function forgetLateResult(): void {
  lateResult.set(null)
}

export const QUOTE_THE_CODE =
  'Sesame support has the report. Quote this code in a support request so support can find it.'

function connected(): boolean {
  return typeof window !== 'undefined' && Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
}

function failure(error: unknown): Error {
  return error instanceof Error ? error : new Error(String(error))
}

const previewReport = `{
  "format": "sesame-diagnostics-v1",
  "appVersion": "0.6.0",
  "platform": "linux",
  "droppedLines": 0,
  "events": []
}
`

export async function prepareDiagnosticsReport(): Promise<DiagnosticsReportView> {
  if (!connected()) return { reportId: 'preview', linkId: '', text: previewReport, eventCount: 0, droppedLines: 0, linkage: 'anonymous', canSend: false }
  try {
    return await invoke<DiagnosticsReportView>('prepare_diagnostics_report')
  } catch (error) {
    throw failure(error)
  }
}

export async function sendDiagnosticsReport(reportId: string): Promise<SentReport> {
  try {
    return await invoke<SentReport>('send_diagnostics_report', { reportId })
  } catch (error) {
    throw failure(error)
  }
}

export async function saveDiagnosticsReport(reportId: string): Promise<string | null> {
  if (!connected()) return null
  try {
    const chosen = await invoke<ChosenFile | null>('choose_diagnostics_destination')
    if (!chosen) return null
    return await invoke<string>('save_diagnostics_report', { reportId, token: chosen.token })
  } catch (error) {
    throw failure(error)
  }
}

export async function closeDiagnosticsReport(reportId: string): Promise<void> {
  if (!connected()) return
  try {
    await invoke('close_diagnostics_report', { reportId })
  } catch {
    return
  }
}
