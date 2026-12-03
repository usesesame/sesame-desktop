<script lang="ts">
  import { settleKeyFor } from '../controllers/approval-gate'
  import { vaultText } from '../vault-text'
  import { onDestroy } from 'svelte'
  import { approvalFooterText, approvalWait } from '../approval-wait'
  import Icon from '../Icon.svelte'
  import type { BrowserCreateRequest } from '../types'
  import ModalShell from './ModalShell.svelte'

  export let request: BrowserCreateRequest
  export let working = false
  export let onCancel: () => void
  export let onConfirm: (username?: string) => void | Promise<string | null | void>

  function stripHiddenChars(value: string): string {
    return value.replace(/[\p{Cc}\p{Cf}\p{Cs}]/gu, '').trim()
  }

  let lastApprovalId = request.approvalId
  $: allowUsername = request.allowUsername !== false
  let username = request.allowUsername === false ? '' : stripHiddenChars(request.suggestions?.[0] ?? '')
  let errorMessage = ''
  $: if (request.approvalId !== lastApprovalId) {
    lastApprovalId = request.approvalId
    username = request.allowUsername === false ? '' : stripHiddenChars(request.suggestions?.[0] ?? '')
    errorMessage = ''
  }

  const remainingSeconds = () => Math.max(0, Math.ceil((request.expiresAtUnixMs - Date.now()) / 1_000))
  let remaining = remainingSeconds()
  let expired = false
  const timer = window.setInterval(() => {
    remaining = remainingSeconds()
    if (remaining === 0 && !expired) {
      expired = true
      onCancel()
    }
  }, 1_000)

  onDestroy(() => window.clearInterval(timer))

  function cancel() {
    if (!working) onCancel()
  }

  async function confirm(settled: boolean) {
    if (working || remaining === 0 || $approvalWait.ms > 0 || !settled) return
    errorMessage = ''
    const result = await onConfirm(allowUsername ? username.trim() : '')
    if (typeof result === 'string' && result.length > 0) {
      errorMessage = result
    }
  }

  $: trimmedUsername = allowUsername ? username.trim() : ''
</script>

<ModalShell
  approval
  let:settled
  settleKey={settleKeyFor(request)}
  open={true}
  onClose={cancel}
  labelledby="browser-create-heading"
  describedby="browser-create-description"
  tone="browser-fill"
  modalClass="browser-fill-modal"
  ariaBusy={working}
>
  <span class="confirm-icon browser"><Icon name="browser" size={20} /></span>
  <h2 id="browser-create-heading">Create a login for {request.hostname}?</h2>
  <p id="browser-create-description">
    {trimmedUsername
      ? 'Sesame makes a password, fills this email or username and the password, and saves the new login now.'
      : 'Sesame makes a password, fills it in and saves a new login now.'}
  </p>

  <div class="browser-fill-origin">
    <Icon name="shield" size={15} />
    <span>Requesting page</span>
    <code><bdi>{vaultText(request.origin)}</bdi></code>
  </div>

  <form on:submit|preventDefault={() => void confirm(settled)}>
    {#if allowUsername}
      <div class="browser-create-account">
        <label for="browser-create-username">Email or username</label>
        <input
          id="browser-create-username"
          name="browser-create-username"
          type="text"
          autocomplete="off"
          spellcheck="false"
          maxlength="2048"
          placeholder="Leave blank to fill password only"
          disabled={working}
          bind:value={username}
          on:input={() => { errorMessage = '' }}
        />
        {#if errorMessage}
          <p class="browser-create-error" role="alert">{errorMessage}</p>
        {/if}
        {#if request.suggestions && request.suggestions.length > 0}
          <div class="browser-create-suggestions" role="group" aria-label="Saved email suggestions">
            {#each request.suggestions as suggestion (suggestion)}
              <button
                type="button"
                class="browser-create-suggestion"
                class:selected={trimmedUsername === stripHiddenChars(suggestion)}
                disabled={working}
                on:click={() => { username = stripHiddenChars(suggestion); errorMessage = '' }}
              >
                <bdi>{vaultText(suggestion)}</bdi>
              </button>
            {/each}
            {#if trimmedUsername}
              <button
                type="button"
                class="browser-create-suggestion quiet"
                disabled={working}
                on:click={() => { username = ''; errorMessage = '' }}
              >
                Password only
              </button>
            {/if}
          </div>
        {/if}
      </div>
    {:else if errorMessage}
      <p class="browser-create-error" role="alert">{errorMessage}</p>
    {/if}

    <div class="browser-fill-footer">
      <span>{approvalFooterText(remaining, $approvalWait)}</span>
      <div class="confirm-actions">
        <button type="button" class="secondary-button" disabled={working} on:click={cancel}>Not now</button>
        <button type="submit" class="primary-button" disabled={working || remaining === 0 || $approvalWait.ms > 0 || !settled}>
          {working ? 'Creating…' : 'Create login'}
        </button>
      </div>
    </div>
  </form>
</ModalShell>

<style>
  .browser-create-account { display: grid; gap: var(--space-2); margin-top: var(--space-4); }
  .browser-create-account label { color: var(--text-heading); font-size: var(--type-2); font-weight: var(--weight-medium); }
  .browser-create-account input { box-sizing: border-box; width: 100%; min-height: var(--control-h-md); border: 1px solid var(--border-input); border-radius: var(--radius-sm); padding: 0 var(--space-3); color: var(--text); background: var(--surface-inset); font: var(--weight-regular) var(--type-3) var(--font-ui); }
  .browser-create-account input:focus-visible { outline: 2px solid var(--focus-ring); outline-offset: 2px; }
  .browser-create-error { margin: 0; color: var(--danger); font-size: var(--type-2); line-height: 1.4; }
  .browser-create-suggestions { display: flex; flex-wrap: wrap; gap: var(--space-2); }
  .browser-create-suggestion { max-width: 100%; overflow: hidden; border: 1px solid var(--border-soft); border-radius: var(--radius-pill); padding: 4px 10px; color: var(--text-2); background: var(--surface-inset); font: var(--weight-medium) var(--type-2) var(--font-ui); text-overflow: ellipsis; white-space: nowrap; cursor: pointer; }
  .browser-create-suggestion:hover:not(:disabled) { background: var(--tint-hover); color: var(--text-heading); }
  .browser-create-suggestion.selected { border-color: var(--accent); color: var(--accent-link); background: var(--tint); }
  .browser-create-suggestion.quiet { border-color: transparent; background: transparent; color: var(--text-muted); }
  .browser-create-suggestion:focus-visible { outline: 2px solid var(--focus-ring); outline-offset: 2px; }
</style>
