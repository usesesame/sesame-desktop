<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { vaultText } from '../vault-text'
  import Icon from '../Icon.svelte'
  import OpeningFrame from './OpeningFrame.svelte'
  import SetupProgress from './SetupProgress.svelte'
  import type { VaultStatus } from '../types'
  import type { CliUnlockRequestEvent } from '../generated/CliUnlockRequestEvent'
  import { unlockLine } from '../terminal-text'
  import { platformCapabilities } from '../platform'
  import { MAX_PIN_DIGITS, MIN_PIN_DIGITS, pinDigits as keepPinDigits } from '../pin-rules'

  export let status: VaultStatus
  export let recoveryUnlockOpen = false
  export let masterPassword = ''
  export let unlockPin = ''
  export let confirmPassword = ''
  export let errorMessage = ''
  export let isWorking = false
  export let restoreMessage = ''
  export let terminalWaiting: CliUnlockRequestEvent | null = null
  export let browserWaiting: string | null = null
  export let updateLine = ''
  export let onUnlockWithPin: () => void
  export let onUnlockWithHello: () => void
  export let onSubmitMasterPassword: () => void

  let pinField: HTMLInputElement
  let masterPasswordInput: HTMLInputElement

  $: pinDots = Array.from({ length: Math.max(MIN_PIN_DIGITS, unlockPin.length) }, (_, index) => index < unlockPin.length)
  $: pinReady = unlockPin.length >= MIN_PIN_DIGITS

  function onPinInput(event: Event) {
    const field = event.currentTarget as HTMLInputElement
    const digits = keepPinDigits(field.value)
    if (field.value !== digits) field.value = digits
    unlockPin = digits
    errorMessage = ''
  }

  $: if (pinField && pinField.value !== unlockPin) pinField.value = unlockPin

  function focusPin() {
    pinField?.focus()
  }

  async function openRecovery() {
    recoveryUnlockOpen = true
    errorMessage = ''
    masterPassword = ''
    unlockPin = ''
    await tick()
    masterPasswordInput?.focus()
  }

  async function closeRecovery() {
    recoveryUnlockOpen = false
    errorMessage = ''
    masterPassword = ''
    await tick()
    if (showPin) focusPin()
    else masterPasswordInput?.focus()
  }

  $: showPin = status.exists && status.pinUnlockAvailable && $platformCapabilities.pinUnlock && !recoveryUnlockOpen
  $: showHello = status.exists && status.helloUnlockAvailable && $platformCapabilities.biometricUnlock && !recoveryUnlockOpen

  function submitPin() {
    if (pinReady && !isWorking) onUnlockWithPin()
  }

  onMount(async () => {
    await tick()
    if (showPin) focusPin()
    else masterPasswordInput?.focus()
  })
</script>

<OpeningFrame animate={status.exists && !errorMessage && !restoreMessage}>
  <section class="unlock-card" aria-labelledby="unlock-heading" aria-busy={isWorking}>
    {#if !status.exists}<SetupProgress step={1} />{/if}
    <h1 id="unlock-heading">{!status.exists ? 'Create your vault' : recoveryUnlockOpen ? 'Use another unlock method' : showPin ? 'Enter your PIN' : 'Enter your master password'}</h1>
    {#if !showPin}<p>{!status.exists ? 'Choose a master password. You will get a one-time recovery kit to write down.' : recoveryUnlockOpen ? 'Enter the master password or the recovery kit for this vault.' : 'This vault opens with the master password you chose.'}</p>{/if}
    {#if restoreMessage}<div class="restore-success" role="status"><Icon name="check" size={16} /><span>{restoreMessage}</span></div>{/if}
    {#if terminalWaiting && status.exists}<p class="terminal-waiting" role="status"><Icon name="keyboard" size={16} /><span>{unlockLine(terminalWaiting)}{terminalWaiting.remote ? ' It came through a remote login.' : ''}</span></p>{/if}
    {#if browserWaiting && status.exists}<p class="terminal-waiting" role="status"><Icon name="browser" size={16} /><span>Unlock to continue for <bdi>{vaultText(browserWaiting)}</bdi>.</span></p>{/if}

    {#if showHello}
      <button type="button" class="secondary-button full hello-unlock" disabled={isWorking} on:click={onUnlockWithHello}>
        <Icon name="shield" size={16} /> Unlock with Windows Hello
      </button>
    {/if}

    {#if showPin}
      <form novalidate on:submit|preventDefault={submitPin}>
        <div class="pin-field" class:rejected={Boolean(errorMessage)}>
          <input
            bind:this={pinField}
            class="pin-entry"
            name="unlock-pin"
            type="password"
            inputmode="numeric"
            autocomplete="off"
            spellcheck="false"
            maxlength={MAX_PIN_DIGITS}
            disabled={isWorking}
            aria-label={`PIN, ${MIN_PIN_DIGITS} to ${MAX_PIN_DIGITS} digits`}
            aria-invalid={Boolean(errorMessage)}
            aria-describedby={errorMessage ? 'unlock-error' : undefined}
            on:input={onPinInput}
          />
          <span class="pin-dots" aria-hidden="true">
            {#each pinDots as filled, index (index)}<span class="pin-dot" class:filled></span>{/each}
          </span>
        </div>
        {#if errorMessage}
          <p id="unlock-error" class="form-error" role="alert">{errorMessage}</p>
        {/if}
        <button class="primary-button full pin-submit" type="submit" disabled={isWorking || !pinReady}>{isWorking ? 'Unlocking…' : 'Unlock vault'}</button>
      </form>
      <button type="button" class="text-button unlock-alternative" on:click={openRecovery}>Use master password or recovery kit</button>
    {:else}
      <form on:submit|preventDefault={onSubmitMasterPassword}>
        <label for="master-password">{recoveryUnlockOpen ? 'Master password or recovery kit' : 'Master password'}</label>
        <input bind:this={masterPasswordInput} id="master-password" name="master-password" type="password" bind:value={masterPassword} autocomplete={recoveryUnlockOpen ? 'off' : status.exists ? 'current-password' : 'new-password'} spellcheck="false" aria-invalid={Boolean(errorMessage)} aria-describedby={errorMessage ? 'unlock-error' : undefined} />
        {#if !status.exists}
          <label for="confirm-password">Confirm master password</label>
          <input id="confirm-password" name="confirm-password" type="password" bind:value={confirmPassword} autocomplete="new-password" />
        {/if}
        {#if errorMessage}<p id="unlock-error" class="form-error" role="alert">{errorMessage}</p>{/if}
        <button class="primary-button full" type="submit" disabled={isWorking}>
          {status.exists ? 'Unlock vault' : 'Create local vault'}
        </button>
        {#if status.exists && recoveryUnlockOpen}
          <button type="button" class="text-button unlock-alternative" on:click={closeRecovery}>{status.pinUnlockAvailable ? 'Use PIN instead' : 'Go back'}</button>
        {:else if status.exists && !status.pinUnlockAvailable}
          <button type="button" class="text-button unlock-alternative" on:click={openRecovery}>Use recovery kit instead</button>
        {/if}
      </form>
    {/if}
    {#if updateLine && status.exists}<p class="update-line" role="status">{updateLine}</p>{/if}
    {#if status.preview}
      <p class="tiny-note">Browser preview only. No vault file is created here.</p>
    {:else if !status.exists}
      <p class="tiny-note">Keep an encrypted backup somewhere safe.</p>
    {/if}
  </section>
</OpeningFrame>

<style>
  .hello-unlock { width: 100%; margin-top: var(--space-3); background: var(--vault-control); }
  .hello-unlock:hover { background: var(--sidebar-active-layer); }
  .terminal-waiting { display: flex; align-items: flex-start; gap: var(--space-2); margin: var(--space-4) 0 0; border-top: 1px solid var(--border-soft); padding-top: var(--space-3); color: var(--text-2); font-size: var(--type-2); line-height: 1.45; }
  .update-line { margin: var(--space-4) 0 0; border-top: 1px solid var(--border-soft); padding-top: var(--space-3); color: var(--text-2); font-size: var(--type-2); line-height: 1.45; }
  .terminal-waiting :global(svg) { flex: none; margin-top: 1px; color: var(--text-muted); }
</style>
