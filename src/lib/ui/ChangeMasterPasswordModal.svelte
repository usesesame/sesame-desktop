<script lang="ts">
  import Icon from '../Icon.svelte'
  import ModalShell from './ModalShell.svelte'

  export let step: 'verify' | 'details' = 'verify'
  export let currentPassword = ''
  export let currentRecoveryKit = ''
  export let newPassword = ''
  export let confirmPassword = ''
  export let recoveryKit = ''
  export let backupsRemaining: number | null = null
  export let keyChanged = true
  export let recoveryConfirmed = false
  export let errorMessage = ''
  export let working = false
  export let onCancel: () => void
  export let onVerify: () => void
  export let onUseRecoveryKit: () => void
  export let onBack: () => void
  export let onRequestNewKit: () => void = () => {}
  export let onSave: () => void
  export let onDone: () => void
  export let vaultKeyChangeOffered = false
  export let vaultKeyChangeBlocked = ''
  export let alsoChangeVaultKey = false
  export let stagedRecoveryKit = ''
  export let stagedRecoveryConfirmed = false
  export let passwordChangedBeforeKey = false
  export let vaultKeyChange: '' | 'changed' | 'failed' = ''
  export let vaultKeyChangeError = ''
  export let onConfirmStagedKit: () => void = () => {}
  export let onRetryVaultKeyChange: () => void = () => {}
  export let onFinishBoth: () => void = () => {}

  $: passwordsMatch = newPassword === confirmPassword
  $: canSave = currentRecoveryKit.trim().length > 0 && newPassword.length >= 12 && passwordsMatch
  $: usingRecoveryOnly = step === 'details' && currentPassword.length === 0
  $: showingRecoveryKit = Boolean(recoveryKit)
  $: keyChangeUnavailable = usingRecoveryOnly
    ? 'Changing the vault key needs your current master password. Go back and enter it to use this.'
    : vaultKeyChangeBlocked

  function requestClose() {
    if (working) return
    if (vaultKeyChange) {
      onFinishBoth()
      return
    }
    if (passwordChangedBeforeKey) return
    if (showingRecoveryKit) {
      if (recoveryConfirmed) onDone()
      return
    }
    onCancel()
  }
</script>

<ModalShell
  open={true}
  onClose={requestClose}
  labelledby="change-master-password-heading"
  describedby="change-master-password-description"
  modalClass="change-master-password-modal"
  ariaBusy={working}
>
  {#if vaultKeyChange === 'changed'}
    <span class="confirm-icon"><Icon name="key" size={20} /></span>
    <h2 id="change-master-password-heading">Password and vault key changed</h2>
    <p id="change-master-password-description">Other devices receive the new key on their next sync, and PIN and Windows Hello are off for now. Use the kit you just saved from now on.</p>
    <div class="confirm-actions"><button type="button" class="primary-button" on:click={onFinishBoth}>Done</button></div>
  {:else if vaultKeyChange === 'failed'}
    <span class="confirm-icon"><Icon name="key" size={20} /></span>
    <h2 id="change-master-password-heading">The vault key did not change</h2>
    <p id="change-master-password-description">Your master password and new recovery kit are active, but the vault key rotation failed.</p>
    <p class="form-error" role="alert">{vaultKeyChangeError}</p>
    <div class="confirm-actions"><button type="button" class="secondary-button" disabled={working} on:click={onFinishBoth}>Close</button><button type="button" class="primary-button" disabled={working} on:click={onRetryVaultKeyChange}>{working ? 'Trying…' : 'Try again'}</button></div>
  {:else if stagedRecoveryKit}
    <span class="confirm-icon"><Icon name="file-key" size={20} /></span>
    <h2 id="change-master-password-heading">Save this recovery kit</h2>
    <p id="change-master-password-description">Save this kit before continuing. It replaces your current kit once the change completes.</p>
    <code class="recovery-code">{stagedRecoveryKit}</code>
    <label class="recovery-confirm"><input name="staged-recovery-kit-saved" type="checkbox" bind:checked={stagedRecoveryConfirmed} disabled={working || passwordChangedBeforeKey} /> <span>I saved this outside Sesame.</span></label>
    {#if errorMessage}<p class="form-error" role="alert">{errorMessage}</p>{/if}
    <div class="confirm-actions"><button type="button" class="secondary-button" disabled={working || passwordChangedBeforeKey} on:click={onCancel}>Cancel</button><button type="button" class="primary-button" disabled={working || passwordChangedBeforeKey || !stagedRecoveryConfirmed} on:click={onConfirmStagedKit}>{working || passwordChangedBeforeKey ? 'Changing…' : 'Change password and vault key'}</button></div>
  {:else if showingRecoveryKit}
    <span class="confirm-icon"><Icon name="file-key" size={20} /></span>
    <h2 id="change-master-password-heading">Save this new kit</h2>
    {#if keyChanged}
      <p id="change-master-password-description">Your old kit no longer opens this vault, and PIN and Windows Hello are off. Earlier backups saved elsewhere still open with your old password and kit.</p>
    {:else}
      <p id="change-master-password-description">Your old password and kit no longer open this vault, and PIN and Windows Hello are off. Sync kept the vault key, so use Change vault key in Sync if an old copy may be exposed.</p>
    {/if}
    {#if backupsRemaining === 0}
      <p class="backup-removal-note">Local backups in this vault folder were removed.</p>
    {:else if backupsRemaining === null}
      <p class="backup-removal-warning" role="alert">Sesame could not confirm local backup removal. Any remaining copies still open with your old password.</p>
    {:else}
      <p class="backup-removal-warning" role="alert">Sesame could not remove {backupsRemaining} local backup {backupsRemaining === 1 ? 'copy' : 'copies'}, which still {backupsRemaining === 1 ? 'opens' : 'open'} with your old password.</p>
    {/if}
    <code class="recovery-code">{recoveryKit}</code>
    <label class="recovery-confirm"><input name="replacement-recovery-kit-saved" type="checkbox" bind:checked={recoveryConfirmed} /> <span>I saved this outside Sesame.</span></label>
    <div class="confirm-actions"><button type="button" class="primary-button" disabled={!recoveryConfirmed} on:click={onDone}>Done</button></div>
  {:else if step === 'verify'}
    <span class="confirm-icon"><Icon name="key" size={20} /></span>
    <h2 id="change-master-password-heading">Change master password</h2>
    <p id="change-master-password-description">Step 1 of 2. Enter your current master password, then verify your recovery kit next.</p>
    <form on:submit|preventDefault={onVerify}>
      <label>Current master password<input name="current-master-password" type="password" bind:value={currentPassword} autocomplete="current-password" /></label>
      {#if errorMessage}<p class="form-error" role="alert">{errorMessage}</p>{/if}
      <button type="button" class="text-button change-password-forgot" disabled={working} on:click={onUseRecoveryKit}>Forgot it? Use your recovery kit instead</button>
      <div class="confirm-actions"><button type="button" class="secondary-button" disabled={working} on:click={onCancel}>Cancel</button><button type="submit" class="primary-button" disabled={working || !currentPassword}>{working ? 'Checking…' : 'Continue'}</button></div>
    </form>
  {:else}
    <span class="confirm-icon"><Icon name="file-key" size={20} /></span>
    <h2 id="change-master-password-heading">{usingRecoveryOnly ? 'Reset master password' : 'Change master password'}</h2>
    <p id="change-master-password-description">{usingRecoveryOnly ? 'Enter your recovery kit and choose a new master password.' : 'Step 2 of 2. Enter your recovery kit and choose a new master password.'} {vaultKeyChangeOffered ? 'Sync keeps the vault key unless checked below, issues a new kit, and turns off PIN and Windows Hello.' : 'This issues a new vault key and recovery kit, and turns off PIN and Windows Hello.'}</p>
    <form on:submit|preventDefault={onSave}>
      <label>Recovery kit<input name="current-recovery-kit" type="password" bind:value={currentRecoveryKit} autocomplete="off" spellcheck="false" autocapitalize="characters" /></label>
      <button type="button" class="text-button change-password-forgot" disabled={working} on:click={onRequestNewKit}>No recovery kit? Request a new one</button>
      <label>New master password<input name="new-master-password" type="password" bind:value={newPassword} autocomplete="new-password" /></label>
      <label>Confirm new master password<input name="confirm-new-master-password" type="password" bind:value={confirmPassword} autocomplete="new-password" /></label>
      {#if vaultKeyChangeOffered}
        <label class="recovery-confirm"><input name="also-change-vault-key" type="checkbox" bind:checked={alsoChangeVaultKey} disabled={working || Boolean(keyChangeUnavailable)} /> <span>Also change the vault key on all your devices</span></label>
        <p class="change-password-note">{keyChangeUnavailable || 'Use this if someone may know your old password.'}</p>
      {/if}
      {#if confirmPassword && !passwordsMatch}<p class="form-error" role="alert">Those new passwords do not match.</p>{:else if errorMessage}<p class="form-error" role="alert">{errorMessage}</p>{/if}
      <div class="confirm-actions"><button type="button" class="secondary-button" disabled={working} on:click={onBack}>Back</button><button type="submit" class="primary-button" disabled={working || !canSave}>{working ? 'Updating…' : 'Change master password'}</button></div>
    </form>
  {/if}
</ModalShell>
