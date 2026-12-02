<script lang="ts">
  import { onDestroy, onMount } from 'svelte'
  import ModalShell from './ModalShell.svelte'
  import { copyToClipboard, openWebsite } from '../vault'
  import {
    NO_SUPPORT_ADDRESS,
    QUOTE_THE_CODE,
    closeDiagnosticsReport,
    droppedText,
    keptText,
    linkageText,
    forgetLateResult,
    keepLateResult,
    prepareDiagnosticsReport,
    reportHolds,
    saveDiagnosticsReport,
    sendDiagnosticsReport,
    startSend,
    takeLateResult,
    tiedText,
    type DiagnosticsReportView,
    type SentReport,
  } from '../diagnostics-report'

  export let onClose: () => void

  let report: DiagnosticsReportView | null = null
  let sent: SentReport | null = null
  let loadError = ''
  let error = ''
  let savedAs = ''
  let copied = false
  let sendShown = false
  let working: 'send' | 'save' | '' = ''
  let closed = false

  $: ownServer = report?.linkage === 'ownServer'
  $: canSend = Boolean(report?.canSend)
  $: unknownLink = report?.linkage === 'unknown'
  $: saveIsPrimary = !canSend || ownServer || unknownLink

  onMount(async () => {
    try {
      const prepared = await prepareDiagnosticsReport()
      if (closed) {
        void closeDiagnosticsReport(prepared.reportId)
        return
      }
      report = prepared
      const late = takeLateResult(prepared.linkage, prepared.linkId)
      if (late?.sent) sent = late.sent
      else if (late?.error) error = late.error
    } catch (problem) {
      loadError = problem instanceof Error ? problem.message : String(problem)
    }
  })

  onDestroy(() => {
    closed = true
    if (report) void closeDiagnosticsReport(report.reportId)
  })

  async function send() {
    if (!report || working) return
    working = 'send'
    error = ''
    const send = startSend()
    const { reportId, linkId, linkage } = report
    try {
      const receipt = await sendDiagnosticsReport(reportId)
      if (closed) keepLateResult(send, { reportId, linkId, linkage, sent: receipt })
      else {
        forgetLateResult()
        sent = receipt
      }
    } catch (problem) {
      const message = problem instanceof Error ? problem.message : String(problem)
      if (closed) keepLateResult(send, { reportId, linkId, linkage, error: message })
      else {
        forgetLateResult()
        error = message
      }
    } finally {
      working = ''
    }
  }

  async function save() {
    if (!report || working) return
    working = 'save'
    error = ''
    try {
      const name = await saveDiagnosticsReport(report.reportId)
      if (name) savedAs = name
    } catch (problem) {
      error = problem instanceof Error ? problem.message : String(problem)
    } finally {
      working = ''
    }
  }

  async function copyCode() {
    if (!sent) return
    try {
      await copyToClipboard(sent.reportCode)
      copied = true
    } catch (problem) {
      error = problem instanceof Error ? problem.message : String(problem)
    }
  }

  async function openSupport() {
    if (!sent?.supportUrl) return
    try {
      await openWebsite(sent.supportUrl, 'support')
    } catch (problem) {
      error = problem instanceof Error ? problem.message : String(problem)
    }
  }

  function close() {
    if (working !== 'send') onClose()
  }
</script>

<ModalShell open={true} onClose={close} labelledby="diagnostics-report-title" describedby="diagnostics-report-body" modalClass="diagnostics-report-modal" ariaBusy={working !== ''}>
  {#if sent}
    <h2 id="diagnostics-report-title">Report sent</h2>
    <div id="diagnostics-report-body">
      <p class="modal-lede">{QUOTE_THE_CODE}</p>
      <p class="report-code"><code>{sent.reportCode}</code></p>
      {#if tiedText(sent.tied)}<p class="report-note">{tiedText(sent.tied)}</p>{/if}
      {#if keptText(sent)}<p class="report-note">{keptText(sent)}</p>{/if}
      {#if error}<p class="form-error" role="alert">{error}</p>{/if}
    </div>
    <div class="modal-actions report-actions">
      <button type="button" class="text-button" on:click={copyCode}>{copied ? 'Copied' : 'Copy code'}</button>
      {#if sent.supportUrl}<button type="button" class="secondary-button" on:click={openSupport}>Open the support page</button>{/if}
      <button type="button" class="primary-button" on:click={onClose}>Done</button>
    </div>
  {:else}
    <h2 id="diagnostics-report-title">Diagnostics report</h2>
    <div id="diagnostics-report-body">
      {#if loadError}
        <p class="form-error" role="alert">{loadError}</p>
      {:else if !report}
        <p class="report-note">Preparing the report.</p>
      {:else}
        <p class="modal-lede">{reportHolds(report.linkage)}</p>
        {#if !canSend}
          <p class="report-note">{NO_SUPPORT_ADDRESS}</p>
        {:else if !ownServer || sendShown}
          <p class="report-note">{linkageText(report.linkage)}</p>
        {/if}
        {#if report.droppedLines > 0}<p class="report-note">{droppedText(report.droppedLines)}</p>{/if}
        {#if error}<p class="form-error" role="alert">{error}</p>{/if}
        {#if savedAs}<p class="report-note" role="status">Saved as {savedAs}.</p>{/if}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <pre class="report-text" tabindex="0" aria-label="Report text">{report.text}</pre>
      {/if}
    </div>
    <div class="modal-actions report-actions">
      <button type="button" class="text-button" on:click={close} disabled={working === 'send'}>Close</button>
      {#if report}
        {#if saveIsPrimary}
          {#if canSend && ownServer && !sendShown}
            <button type="button" class="text-button" on:click={() => (sendShown = true)}>Send to Sesame support instead</button>
          {:else if canSend}
            <button type="button" class="secondary-button" on:click={send} disabled={working !== ''}>{working === 'send' ? 'Sending…' : 'Send to Sesame support'}</button>
          {/if}
          <button type="button" class="primary-button" on:click={save} disabled={working !== ''}>{working === 'save' ? 'Saving…' : 'Save to a file'}</button>
        {:else}
          <button type="button" class="secondary-button" on:click={save} disabled={working !== ''}>{working === 'save' ? 'Saving…' : 'Save to a file'}</button>
          <button type="button" class="primary-button" on:click={send} disabled={working !== ''}>{working === 'send' ? 'Sending…' : 'Send to Sesame support'}</button>
        {/if}
      {/if}
    </div>
  {/if}
</ModalShell>

<style>
  .report-note {
    margin: var(--space-3) 0 0;
    color: var(--text-2);
    font-size: var(--type-3);
    line-height: 1.5;
  }
  .report-text {
    max-height: min(45vh, 28rem);
    margin: var(--space-4) 0 0;
    padding: var(--space-3);
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    color: var(--text);
    background: var(--field-bg);
    font-family: var(--font-code);
    font-size: var(--type-2);
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .report-code {
    margin: var(--space-4) 0 0;
  }
  .report-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
  }
  @media (max-width: 520px) {
    .report-actions {
      flex-direction: column-reverse;
      align-items: stretch;
    }
  }
  .report-code code {
    color: var(--text-heading);
    font-family: var(--font-code);
    font-size: var(--type-6);
    user-select: all;
  }
</style>
