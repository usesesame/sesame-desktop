<script lang="ts">
  import { slidingSelection } from './sliding-selection'
  import { platformCapabilities } from '../platform'
  import { MAX_PIN_DIGITS, MIN_PIN_DIGITS } from '../pin-rules'
  import type { RecoveryReplacementStatus } from '../types'
  import { recoveryRequestPending } from '../recovery-replacement'
  import { outdatedWebEngine, webEngineMessage } from '../web-engine-notice'

  export let autoLockMinutes = 5
  export let autoLockOptions: number[] = []
  export let onSetAutoLockMinutes: (minutes: number) => void
  export let pinUnlockAvailable = false
  export let pinWorking = false
  export let onTogglePin: () => void
  export let helloUnlockAvailable = false
  export let helloWorking = false
  export let onToggleHello: () => void
  export let screenCaptureAllowed = false
  export let screenCaptureKnown = true
  export let screenCaptureWorking = false
  export let onToggleScreenCapture: () => void = () => {}
  export let requirePasswordForSecrets = false
  export let requirePasswordForSecretsKnown = true
  export let requirePasswordForSecretsWorking = false
  export let onToggleRequirePasswordForSecrets: () => void = () => {}
  export let clipboardClearSeconds = 30
  export let clipboardClearOptions: number[] = []
  export let onSetClipboardClearSeconds: (seconds: number) => void
  export let onChangeMasterPassword: () => void
  export let recoveryReplacement: RecoveryReplacementStatus | null = null
  export let recoveryWorking = false
  export let onRequestRecoveryKit: () => void = () => {}
  export let onIssueRecoveryKit: () => void = () => {}
  export let onCancelRecoveryRequest: () => void = () => {}

  function formatMoment(seconds: number | undefined): string {
    return seconds === undefined ? '' : new Date(seconds * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
  }

  $: recoveryRequested = recoveryRequestPending(recoveryReplacement)
</script>

<div class="settings-groups">
  <section class="settings-group" aria-labelledby="settings-group-security-device">
    <h3 id="settings-group-security-device">This device</h3>
    <div class="settings-list">
      {#if $platformCapabilities.sessionAutoLock}
      <article>
        <div class="setting-copy"><strong>Automatic lock</strong><p>{$platformCapabilities.systemIdle ? 'Lock the vault after inactivity.' : 'Lock after inactivity in Sesame. Activity in other apps does not count.'}</p></div>
        <div class="auto-lock-options" role="group" aria-label="Automatic lock delay" use:slidingSelection>{#each autoLockOptions as minutes (minutes)}<button type="button" class:active={autoLockMinutes === minutes} aria-pressed={autoLockMinutes === minutes} aria-label={`${minutes} ${minutes === 1 ? 'minute' : 'minutes'}`} on:click={() => onSetAutoLockMinutes(minutes)}>{minutes}m</button>{/each}</div>
      </article>
      {/if}
      {#if outdatedWebEngine($platformCapabilities.webEngine)}
      <article>
        <div class="setting-copy"><strong>Web engine</strong><p>{webEngineMessage($platformCapabilities.webEngine)}</p></div>
      </article>
      {/if}
      {#if $platformCapabilities.os === 'linux' && !$platformCapabilities.screenLockMonitoring}
      <article>
        <div class="setting-copy"><strong>Screen lock</strong><p>Lock the vault yourself before stepping away on this desktop.</p></div>
      </article>
      {/if}
      {#if $platformCapabilities.pinUnlock}
      <article>
        <div class="setting-copy"><strong>Unlock with PIN</strong><p>Use a {MIN_PIN_DIGITS} to {MAX_PIN_DIGITS}-digit PIN on this device.</p></div>
        <button type="button" class="switch" class:active={pinUnlockAvailable} role="switch" aria-checked={pinUnlockAvailable} aria-label="Unlock with PIN" disabled={pinWorking} on:click={onTogglePin}><span></span></button>
      </article>
      {/if}
      {#if $platformCapabilities.biometricUnlock}
      <article>
        <div class="setting-copy"><strong>Unlock with Windows Hello</strong><p>Unlock with Windows Hello without sharing biometric data with Sesame.</p></div>
        <button type="button" class="switch" class:active={helloUnlockAvailable} role="switch" aria-checked={helloUnlockAvailable} aria-label="Unlock with Windows Hello" disabled={helloWorking} on:click={onToggleHello}><span></span></button>
      </article>
      {/if}
      {#if $platformCapabilities.os === 'windows'}
      <article>
        <div class="setting-copy"><strong>Allow screen capture</strong><p>Show Sesame in screenshots and screen sharing during support only.</p></div>
        <button type="button" class="switch" class:active={screenCaptureKnown && screenCaptureAllowed} role="switch" aria-checked={screenCaptureKnown ? screenCaptureAllowed : "mixed"} aria-label="Allow screen capture" disabled={screenCaptureWorking || !screenCaptureKnown} on:click={onToggleScreenCapture}><span></span></button>
      </article>
      {/if}
      <article>
        <div class="setting-copy"><strong>Ask for master password before showing or copying</strong><p>Showing, copying or auto-typing a password or hidden field needs your master password from the last two minutes. One-time codes still show.</p></div>
        <button type="button" class="switch" class:active={requirePasswordForSecretsKnown && requirePasswordForSecrets} role="switch" aria-checked={requirePasswordForSecretsKnown && requirePasswordForSecrets} aria-label="Ask for master password before showing or copying" disabled={requirePasswordForSecretsWorking || !requirePasswordForSecretsKnown} on:click={onToggleRequirePasswordForSecrets}><span></span></button>
      </article>
      <article>
        <div class="setting-copy"><strong>Clipboard timeout</strong><p>Clear copied passwords and codes from the clipboard automatically.</p></div>
        <div class="clipboard-clear-options" role="group" aria-label="Clipboard clear delay" use:slidingSelection>{#each clipboardClearOptions as seconds (seconds)}<button type="button" class:active={clipboardClearSeconds === seconds} aria-pressed={clipboardClearSeconds === seconds} aria-label={`${seconds} seconds`} on:click={() => onSetClipboardClearSeconds(seconds)}>{seconds}s</button>{/each}</div>
      </article>
    </div>
  </section>
  <section class="settings-group" aria-labelledby="settings-group-security-key">
    <h3 id="settings-group-security-key">Your vault key</h3>
    <div class="settings-list">
      <article>
        <div class="setting-copy"><strong>Master password</strong><p>Change your master password and issue a new recovery kit.</p></div>
        <button type="button" class="secondary-button settings-manage" on:click={onChangeMasterPassword}>Change</button>
      </article>
      <article>
        {#if recoveryRequested && recoveryReplacement?.ready}
          <div class="setting-copy"><strong>Recovery kit</strong><p>Your new recovery kit from {formatMoment(recoveryReplacement.requestedAt)} is ready and replaces the current one.</p></div>
          <div class="diagnostic-actions"><button type="button" class="text-button" disabled={recoveryWorking} on:click={onCancelRecoveryRequest}>Cancel request</button><button type="button" class="secondary-button settings-manage" disabled={recoveryWorking} on:click={onIssueRecoveryKit}>Get new kit</button></div>
        {:else if recoveryRequested}
          <div class="setting-copy"><strong>Recovery kit</strong><p class="recovery-request-warning">Requested on {formatMoment(recoveryReplacement?.requestedAt)}, ready on {formatMoment(recoveryReplacement?.availableAt)}. Cancel and change your password if you did not ask for this.</p>{#if !recoveryReplacement?.timeConfirmed}<p>Connect to the internet so Sesame can confirm the time before issuing the kit.</p>{/if}</div>
          <button type="button" class="secondary-button settings-manage" disabled={recoveryWorking} on:click={onCancelRecoveryRequest}>Cancel request</button>
        {:else}
          <div class="setting-copy"><strong>Recovery kit</strong><p>Request a new recovery kit with a 72-hour waiting period.</p></div>
          <button type="button" class="secondary-button settings-manage" disabled={recoveryWorking} on:click={onRequestRecoveryKit}>Request new kit</button>
        {/if}
      </article>
    </div>
  </section>
</div>
