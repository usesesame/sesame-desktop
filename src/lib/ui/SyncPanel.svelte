<script lang="ts">
  import { vaultText } from '../vault-text'
  import { onMount } from 'svelte'
  import Icon from '../Icon.svelte'
  import SyncEnableModal from './SyncEnableModal.svelte'
  import SyncPairingModal from './SyncPairingModal.svelte'
  import SyncJoinModal from './SyncJoinModal.svelte'
  import SyncConflictModal from './SyncConflictModal.svelte'
  import { syncController as syncPanel } from '../sync'
  import { FIRST_UPLOAD_RETRY, describeCoordinatorState, describeFloorCheck, describeInvalidCheckpoints } from '../controllers/sync-controller'

  onMount(() => {
    void syncPanel.refresh()
  })

  const stateLabels: Record<string, string> = {
    not_enrolled: 'Not set up on this device',
    no_vault: 'Not set up',
    pairing: 'Waiting to be added',
    joining: 'Joining is paused',
    approved: 'Active',
    removed: 'Removed',
    older_keys: 'Needs setting up again',
    mismatch: 'Needs joining again',
  }

  const statusMessages: Record<string, string> = {
    not_enrolled: 'Start a synced vault or join one with a code',
    no_vault: 'This account has no synced vault yet',
    pairing: 'Waiting to join your synced vault',
    joining: 'Joining is paused and can finish here',
    approved: 'Sync is active and encrypts your vault before upload',
    removed: 'This device was removed from your synced vault',
    older_keys: 'This device uses older Sync keys this version cannot open',
    mismatch: 'The local Sync records do not match this device key',
  }

  $: summary = statusMessages[$syncPanel.state] ?? 'Sesame could not read the Sync status'
  $: others = $syncPanel.devices.filter((device) => !device.isThisDevice && device.state === 'approved')
  $: members = $syncPanel.devices.filter((device) => device.state === 'approved')
  $: thisDevice = members.find((device) => device.isThisDevice)
  $: allNewer = members.length > 1 && members.every((device) => device.newerKey)

  let removing = ''
  let removalPassword = ''
  let rotating = false
  let kitSaved = false
  let rotationPassword = ''
  let keyPassword = ''
  let checkingAgain = false
  let checkPassword = ''
  let leaving = false
  let leavePassword = ''
  let forgetting = false
  let forgetPassword = ''
  let resetting = false
  let resetPassword = ''
  let showBackups = false
  let troubleshootingOpen = false
  let autoOpenedForOlderKey = false

  $: if (thisDevice && !thisDevice.newerKey) {
    if (!autoOpenedForOlderKey) {
      troubleshootingOpen = true
      autoOpenedForOlderKey = true
    }
  } else {
    autoOpenedForOlderKey = false
  }

  function handleTroubleshootingToggle(event: Event) {
    const details = event.currentTarget as HTMLDetailsElement
    troubleshootingOpen = details.open
    if (!details.open) {
      if (rotating) {
        rotating = false
        rotationPassword = ''
        void cancelKeyChange()
      }
      if (leaving) {
        leaving = false
        leavePassword = ''
      }
    }
  }

  $: coordinatorNote = describeCoordinatorState($syncPanel.coordinator)
  $: stopped = $syncPanel.state === 'approved' && $syncPanel.coordinator.phase === 'halted'
  const FORGET_REASONS: Record<string, string> = {
    removed: 'This device was removed from the vault.',
    mismatch: 'Sesame cannot trust the Sync records saved on this device.',
    older_keys: 'Choose this if another device already reset Sync, then join with a code.',
    joining: 'This stops joining. Remove this device on a synced device first if it appears there.',
  }
  $: forgetReason = FORGET_REASONS[$syncPanel.state] ?? ''
  $: needsSettingUp = $syncPanel.state === 'older_keys' || $syncPanel.state === 'mismatch'
  $: refreshTrouble = $syncPanel.state === 'approved' && $syncPanel.refreshFailed && Boolean($syncPanel.loadError) && !stopped
  $: statusLabel = $syncPanel.needsNewKey ? 'Needs the new key' : stopped || refreshTrouble ? 'Needs attention' : (stateLabels[$syncPanel.state] ?? 'Unknown')
  $: statusLine = $syncPanel.needsNewKey
    ? 'This device needs the new vault key before it can sync.'
    : stopped
      ? coordinatorNote
      : refreshTrouble
        ? $syncPanel.loadError
        : [summary + '.', needsSettingUp ? '' : coordinatorNote].filter(Boolean).join(' ')
  $: troubled = stopped || refreshTrouble || ($syncPanel.state === 'approved' && ['retrying', 'gave_up', 'busy'].includes($syncPanel.coordinator.phase))
  $: transferNote = troubled ? '' : $syncPanel.lastTransfer
  $: extraNote = $syncPanel.loadError && !statusLine.includes($syncPanel.loadError) ? $syncPanel.loadError : ''
  $: uploadNote = $syncPanel.state === 'approved' && $syncPanel.firstUploadPending && !statusLine.includes(FIRST_UPLOAD_RETRY) && !extraNote.includes(FIRST_UPLOAD_RETRY) ? FIRST_UPLOAD_RETRY : ''
  $: nothingToReport = ($syncPanel.state === 'not_enrolled' || $syncPanel.state === 'joining') && !$syncPanel.alarm && !$syncPanel.loadError && !$syncPanel.lastTransfer
  $: floorCheck = describeFloorCheck($syncPanel.state, $syncPanel.floorCheckedAt)
  $: confirmation = describeConfirmation($syncPanel.state, $syncPanel.confirmedAt, others.length, $syncPanel.peerChecksSkipped)

  function describeConfirmation(state: string, confirmedAt: number, peers: number, skipped: boolean): string {
    if (state !== 'approved' || peers === 0) return ''
    if (skipped) return 'Sesame could not check your other devices and will retry on the next sync.'
    if (confirmedAt === 0) return 'No other device has confirmed this vault yet.'
    return `Last confirmed by another device on ${new Date(confirmedAt * 1000).toLocaleString()}.`
  }

  function deviceNote(device: { isThisDevice: boolean; state: string; newerKey: boolean }): string {
    const key = device.newerKey ? 'newer key' : 'older key'
    if (device.isThisDevice) return $syncPanel.needsNewKey ? 'This device, needs the new vault key' : `This device, ${key}`
    return `${stateLabels[device.state] ?? device.state}, ${key}`
  }

  async function cancelKeyChange() {
    kitSaved = false
    await syncPanel.cancelKeyChange()
  }

  async function confirmRemoval() {
    await syncPanel.removeDevice(removing, removalPassword)
    if ($syncPanel.preparedRecoveryKit) return
    removalPassword = ''
    removing = ''
    kitSaved = false
  }

  async function confirmRotation() {
    await syncPanel.rotateVaultKey(rotationPassword)
    if ($syncPanel.preparedRecoveryKit) return
    rotationPassword = ''
    rotating = false
    kitSaved = false
  }

  async function confirmKey() {
    await syncPanel.takeNewKey(keyPassword)
    keyPassword = ''
  }

  async function confirmCheckAgain() {
    const cleared = await syncPanel.checkForkAgain(checkPassword)
    checkPassword = ''
    if (cleared) checkingAgain = false
  }

  async function confirmLeave() {
    await syncPanel.leave(leavePassword, false)
    leavePassword = ''
    leaving = false
  }

  async function confirmReset() {
    await syncPanel.resetVault(resetPassword)
    resetPassword = ''
    resetting = false
  }

  async function confirmForget() {
    await syncPanel.leave(forgetPassword, true)
    forgetPassword = ''
    forgetting = false
  }
</script>

<section class="settings-group" aria-labelledby="settings-group-sync">
  <h3 id="settings-group-sync">Sesame Sync</h3>
  <div class="settings-list">
    {#if !nothingToReport}
      <article>
        <div class="setting-copy">
          <strong>{statusLabel}</strong>
          <p role="status">{statusLine}</p>
          {#if $syncPanel.alarm}
            <p class="sync-alarm" role="alert">
              {$syncPanel.alarm} Sync is paused and nothing was changed on this device.
            </p>
          {/if}
          {#if $syncPanel.refreshError}
            <p class="sync-note">{$syncPanel.refreshError}</p>
          {/if}
          {#if $syncPanel.invalidCheckpoints > 0}
            <p class="sync-note">{describeInvalidCheckpoints($syncPanel.invalidCheckpoints)}</p>
          {/if}
          {#if extraNote}
            <p class="sync-note">{extraNote}</p>
          {/if}
          {#if uploadNote}
            <p class="sync-note">{uploadNote}</p>
          {/if}
          {#if transferNote}
            <p class="sync-done">{transferNote}</p>
          {/if}
        </div>
        <div class="sync-actions">
          {#if $syncPanel.alarm}
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || checkingAgain} on:click={() => (checkingAgain = true)}>
              Check again
            </button>
          {/if}
          {#if $syncPanel.state === 'approved'}
            {#if !$syncPanel.alarm}
              <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || $syncPanel.needsNewKey} on:click={syncPanel.syncNow}>
                {$syncPanel.working ? 'Syncing…' : 'Sync now'}
              </button>
            {/if}
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || $syncPanel.needsNewKey || Boolean($syncPanel.alarm)} on:click={syncPanel.openPairing}>
              Add a device
            </button>
          {:else if $syncPanel.state === 'older_keys'}
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || resetting || forgetting} on:click={() => (resetting = true)}>
              Set Sync up again
            </button>
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || resetting || forgetting} on:click={() => (forgetting = true)}>
              Turn Sync off here
            </button>
          {:else if $syncPanel.state === 'removed' || $syncPanel.state === 'mismatch'}
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || forgetting} on:click={() => (forgetting = true)}>
              Turn Sync off here
            </button>
          {/if}
          <button type="button" class="text-button" disabled={$syncPanel.working} on:click={syncPanel.refresh}>
            Refresh
          </button>
        </div>
      </article>
      {#if checkingAgain && $syncPanel.alarm}
        <div class="sync-own-code">
          <strong>Check again</strong>
          <p>Sesame clears this alarm and checks your devices again. If they still disagree, Sync pauses again.</p>
          <input type="password" bind:value={checkPassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
          {#if $syncPanel.error}
            <p class="sync-alarm" role="alert">{$syncPanel.error}</p>
          {/if}
          <div class="modal-actions">
            <button
              type="button"
              class="secondary-button"
              disabled={$syncPanel.working}
              on:click={() => {
                checkingAgain = false
                checkPassword = ''
              }}
            >
              Cancel
            </button>
            <button type="button" class="primary-button" disabled={!checkPassword || $syncPanel.working} on:click={confirmCheckAgain}>
              Check again
            </button>
          </div>
        </div>
      {/if}
      {#if resetting && $syncPanel.state === 'older_keys'}
        <div class="sync-own-code">
          <strong>Set Sync up again</strong>
          <p>This deletes the synced copy on the server and keeps your local vault. If another device already reset Sync, cancel and choose Turn Sync off here.</p>
          <input type="password" bind:value={resetPassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
          <div class="modal-actions">
            <button
              type="button"
              class="secondary-button"
              disabled={$syncPanel.working}
              on:click={() => {
                resetting = false
                resetPassword = ''
              }}
            >
              Cancel
            </button>
            <button type="button" class="primary-button" disabled={!resetPassword || $syncPanel.working} on:click={confirmReset}>
              Delete the synced copy and start again
            </button>
          </div>
        </div>
      {/if}
    {/if}
    {#if $syncPanel.state === 'joining' && !forgetting}
      <article>
        <div class="setting-copy">
          <strong>Stop joining</strong>
          <p>Forget this device's Sync keys and keep your local vault.</p>
        </div>
        <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => (forgetting = true)}>
          Stop joining
        </button>
      </article>
    {/if}
    {#if forgetting && forgetReason}
      <div class="sync-own-code">
        <strong>{$syncPanel.state === 'joining' ? 'Stop joining on this device' : 'Turn Sync off on this device'}</strong>
        <p>{forgetReason} Enter your master password to forget local Sync keys and keep your local vault.</p>
        <input type="password" bind:value={forgetPassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
        <div class="modal-actions">
          <button
            type="button"
            class="secondary-button"
            disabled={$syncPanel.working}
            on:click={() => {
              forgetting = false
              forgetPassword = ''
            }}
          >
            Cancel
          </button>
          <button type="button" class="primary-button" disabled={!forgetPassword || $syncPanel.working} on:click={confirmForget}>
            {$syncPanel.state === 'joining' ? 'Stop joining' : 'Turn Sync off'}
          </button>
        </div>
      </div>
    {/if}
    {#if $syncPanel.needsNewKey}
      <div class="sync-own-code">
        <strong>Take the new vault key</strong>
        <p>The vault key changed or a device left. Enter your master password to get a new key and a new recovery kit.</p>
        <input type="password" bind:value={keyPassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
        <div class="modal-actions">
          <button type="button" class="primary-button" disabled={!keyPassword || $syncPanel.working} on:click={confirmKey}>
            Take the new key
          </button>
        </div>
      </div>
    {/if}
    {#if $syncPanel.removalRecoveryKit}
      <div class="sync-own-code" role="status">
        <strong>Write down your new recovery kit</strong>
        <p>Save this kit now. Your previous kit no longer opens this vault.</p>
        <code>{$syncPanel.removalRecoveryKit}</code>
        {#if $syncPanel.kitConfirmError}
          <p class="sync-alarm" role="alert">{$syncPanel.kitConfirmError}</p>
        {/if}
        <button type="button" class="text-button" on:click={syncPanel.dismissRecoveryKit}>
          I have written it down
        </button>
      </div>
    {/if}
    <article>
      <div class="setting-copy">
        <strong>Not independently reviewed</strong>
        <p>Sync has not had an independent security review. Keep backups while you use it.</p>
      </div>
    </article>
  </div>
</section>

{#if $syncPanel.state === 'approved' && members.length > 0}
  <section class="settings-group" aria-labelledby="settings-group-sync-devices">
    <h3 id="settings-group-sync-devices">Devices</h3>
    <div class="settings-list">
      {#each members as device (device.deviceId)}
        <article>
          <div class="setting-copy">
            <strong><bdi>{vaultText(device.label) || 'Unnamed device'}</bdi></strong>
            <p>{deviceNote(device)}</p>
          </div>
          {#if !device.isThisDevice}
            <button type="button" class="text-button" disabled={$syncPanel.working || $syncPanel.needsNewKey || Boolean($syncPanel.alarm)} on:click={() => (removing = device.deviceId)}>
              Remove
            </button>
          {/if}
        </article>
      {/each}
      {#if removing}
        <div class="sync-own-code">
          <strong>Remove this device</strong>
          {#if !$syncPanel.preparedRecoveryKit}
            <p>Sesame rotates the vault key so this device cannot read future changes, and your old recovery kit stops working. Enter your master password to see the new kit first.</p>
            <input type="password" bind:value={removalPassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
            <div class="modal-actions">
              <button
                type="button"
                class="secondary-button"
                disabled={$syncPanel.working}
                on:click={() => {
                  removing = ''
                  removalPassword = ''
                }}
              >
                Cancel
              </button>
              <button type="button" class="primary-button" disabled={!removalPassword || $syncPanel.working} on:click={() => syncPanel.prepareKeyChange(removalPassword)}>
                Show the new recovery kit
              </button>
            </div>
          {:else}
            <p>Save this recovery kit now. It replaces your current kit once the device is removed.</p>
            <code>{$syncPanel.preparedRecoveryKit}</code>
            <label class="sync-kit-saved">
              <input type="checkbox" bind:checked={kitSaved} />
              I have saved the new recovery kit
            </label>
            <div class="modal-actions">
              <button type="button" class="secondary-button" disabled={$syncPanel.working} on:click={cancelKeyChange}>
                Cancel
              </button>
              <button type="button" class="primary-button" disabled={!kitSaved || $syncPanel.working} on:click={confirmRemoval}>
                Remove device
              </button>
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </section>
{/if}

{#if $syncPanel.enrolled || ($syncPanel.state === 'approved' && members.length > 0)}
  <details class="sync-troubleshooting" open={troubleshootingOpen} on:toggle={handleTroubleshootingToggle}>
    <summary><Icon name="chevron-right" size={14} /><span>Troubleshooting and recovery</span></summary>
    <div class="settings-list">
      {#if confirmation || floorCheck}
        <article>
          <div class="setting-copy">
            <strong>Checks</strong>
            {#if confirmation}<p>{confirmation}</p>{/if}
            {#if floorCheck}<p>{floorCheck}</p>{/if}
          </div>
        </article>
      {/if}
      {#if $syncPanel.enrolled}
        <article>
          <div class="setting-copy">
            <strong>Recovery copies</strong>
            <p>Keeps up to 12 local vault copies saved before Sync replaces or restores it.</p>
          </div>
          <button
            type="button"
            class="text-button"
            disabled={$syncPanel.working}
            on:click={() => {
              showBackups = !showBackups
              if (showBackups) void syncPanel.loadBackups()
            }}
          >
            {showBackups ? 'Hide' : 'Show'}
          </button>
        </article>
        {#if showBackups}
          {#if $syncPanel.backups.length === 0}
            <p class="sync-empty">No recovery copies on this device.</p>
          {:else}
            <ul class="sync-devices">
              {#each $syncPanel.backups as backup (backup.name)}
                {#if backup.side === 'before-join'}
                  <li class="sync-before-join">
                    <span class="sync-device-label">Vault from before joining</span>
                    <p>Opens with your pre-join password and recovery kit, cannot restore over the synced vault, and keeps the newest three copies.</p>
                  </li>
                {:else}
                  <li>
                    <span class="sync-device-label">
                      {backup.side === 'this-device' ? 'This device' : 'Other device'}, version
                      {backup.revision}
                    </span>
                    <span class="sync-device-state">{backup.entryCount} logins</span>
                    <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => syncPanel.restoreBackup(backup.name)}>
                      Restore
                    </button>
                  </li>
                {/if}
              {/each}
            </ul>
          {/if}
        {/if}
      {/if}
      {#if $syncPanel.state === 'approved' && members.length > 0}
        {#if thisDevice && !thisDevice.newerKey}
          <article>
            <div class="setting-copy">
              <strong>This device's key</strong>
              <p>Upgrade this device to the newer key exchange on an updated Sync server.</p>
            </div>
            <button type="button" class="text-button" disabled={$syncPanel.working || Boolean($syncPanel.alarm)} on:click={syncPanel.upgradeDeviceKey}>
              Upgrade this device's key
            </button>
          </article>
        {/if}
        {#if allNewer && !rotating && !leaving}
          <article>
            <div class="setting-copy">
              <strong>Change the vault key</strong>
              <p>Every device has the newer key, so you can rotate the vault key.</p>
            </div>
            <button type="button" class="text-button" disabled={$syncPanel.working || $syncPanel.needsNewKey || Boolean($syncPanel.alarm)} on:click={() => (rotating = true)}>
              Change the vault key
            </button>
          </article>
        {/if}
        {#if rotating}
          <div class="sync-own-code">
            <strong>Change the vault key</strong>
            {#if !$syncPanel.preparedRecoveryKit}
              <p>Future changes use a new key, earlier recorded data is not retroactively protected, and your old recovery kit stops working. Enter your master password to see the new kit first.</p>
              <input type="password" bind:value={rotationPassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
              <div class="modal-actions">
                <button
                  type="button"
                  class="secondary-button"
                  disabled={$syncPanel.working}
                  on:click={() => {
                    rotating = false
                    rotationPassword = ''
                  }}
                >
                  Cancel
                </button>
                <button type="button" class="primary-button" disabled={!rotationPassword || $syncPanel.working} on:click={() => syncPanel.prepareKeyChange(rotationPassword)}>
                  Show the new recovery kit
                </button>
              </div>
            {:else}
              <p>Save this recovery kit now. It replaces your current kit once the vault key changes.</p>
              <code>{$syncPanel.preparedRecoveryKit}</code>
              <label class="sync-kit-saved">
                <input type="checkbox" bind:checked={kitSaved} />
                I have saved the new recovery kit
              </label>
              <div class="modal-actions">
                <button type="button" class="secondary-button" disabled={$syncPanel.working} on:click={cancelKeyChange}>
                  Cancel
                </button>
                <button type="button" class="primary-button" disabled={!kitSaved || $syncPanel.working} on:click={confirmRotation}>
                  Change vault key
                </button>
              </div>
            {/if}
          </div>
        {/if}
        {#if !leaving}
          <article>
            <div class="setting-copy">
              <strong>Turn Sync off on this device</strong>
              <p>Leave the synced vault, rotate the key for remaining devices, and keep your local vault.</p>
            </div>
            <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => (leaving = true)}>
              Turn Sync off
            </button>
          </article>
        {:else}
          <div class="sync-own-code">
            <strong>Turn Sync off on this device</strong>
            <p>This device leaves the synced vault and remaining devices get a new key. Your local vault stays here.</p>
            <input type="password" bind:value={leavePassword} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
            <div class="modal-actions">
              <button
                type="button"
                class="secondary-button"
                disabled={$syncPanel.working}
                on:click={() => {
                  leaving = false
                  leavePassword = ''
                }}
              >
                Cancel
              </button>
              <button type="button" class="primary-button" disabled={!leavePassword || $syncPanel.working} on:click={confirmLeave}>
                Turn Sync off
              </button>
            </div>
          </div>
        {/if}
      {/if}
    </div>
  </details>
{/if}

<SyncEnableModal
  open={$syncPanel.enableOpen}
  working={$syncPanel.working}
  error={$syncPanel.error}
  onCancel={syncPanel.closeEnable}
  onEnable={syncPanel.enable}
/>
<SyncPairingModal
  open={$syncPanel.pairingOpen}
  code={$syncPanel.pairingCode}
  phase={$syncPanel.pairingPhase}
  secondsLeft={$syncPanel.pairingSecondsLeft}
  doneLabel={$syncPanel.pairingDone}
  error={$syncPanel.error}
  olderKeyRefused={$syncPanel.olderKeyRefused}
  bind:allowOlderKeys={$syncPanel.allowOlderKeys}
  onClose={syncPanel.closePairing}
  onRetry={syncPanel.askPairingPassword}
  onStart={syncPanel.startPairing}
/>
<SyncJoinModal
  open={$syncPanel.joinOpen}
  working={$syncPanel.working}
  resuming={$syncPanel.state === 'joining'}
  error={$syncPanel.error}
  onCancel={syncPanel.closeJoin}
  onJoin={syncPanel.join}
/>
<SyncConflictModal
  open={$syncPanel.conflictOpen}
  thisDevice={$syncPanel.conflictThisDevice}
  otherDevice={$syncPanel.conflictOtherDevice}
  working={$syncPanel.working}
  error={$syncPanel.error}
  detailsLoaded={$syncPanel.conflictDetailsLoaded}
  detailsError={$syncPanel.conflictDetailsError}
  onCancel={syncPanel.closeConflict}
  onKeep={(choice) => void syncPanel.resolveConflict(choice)}
/>

<style>
  .sync-note {
    margin: var(--space-2) 0 0;
    color: var(--text-muted);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .sync-done {
    margin: var(--space-2) 0 0;
    color: var(--ok-text, var(--accent-link));
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .sync-alarm {
    margin: var(--space-2) 0 0;
    color: var(--danger);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .sync-empty {
    margin: 0;
    padding: var(--space-3) 0;
    color: var(--text-muted);
    font-size: var(--type-2);
    border-bottom: 1px solid var(--border-soft);
  }

  article .setting-copy {
    flex: 1 1 16rem;
  }

  .sync-actions {
    display: flex;
    flex: 0 1 auto;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: var(--space-2) var(--space-3);
  }

  .sync-own-code {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-4) 0;
    border-bottom: 1px solid var(--border-soft);
  }
  .sync-own-code strong {
    color: var(--text-heading);
    font-size: var(--type-3);
  }
  .sync-own-code p {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .sync-own-code .sync-alarm {
    color: var(--danger);
  }
  .sync-own-code code {
    justify-self: start;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    background: var(--surface-inset);
    color: var(--text-heading);
    font-family: var(--font-code);
    font-size: var(--type-3);
    letter-spacing: 0.08em;
  }
  .sync-own-code input:not([type="checkbox"]) {
    justify-self: start;
    width: min(100%, 22rem);
    padding: 10px var(--space-3);
    border: 1px solid var(--field-border);
    border-radius: var(--radius-md);
    color: var(--text);
    background: var(--field-bg);
    font-size: var(--type-3);
  }

  .sync-devices {
    display: grid;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .sync-devices li {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) 0;
    border-bottom: 1px solid var(--border-soft);
  }
  .sync-device-label {
    flex: 1;
    min-width: 0;
    color: var(--text);
    font-size: var(--type-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sync-devices li.sync-before-join {
    display: grid;
    gap: var(--space-1);
  }
  .sync-before-join p {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--type-2);
    line-height: 1.5;
  }
  .sync-kit-saved {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text);
    font-size: var(--type-3);
  }
  .sync-device-state {
    flex: none;
    color: var(--text-muted);
    font-size: var(--type-2);
  }
  .sync-troubleshooting {
    margin-top: var(--space-5);
    padding-top: var(--space-3);
    border-top: 1px solid var(--border-soft);
  }
  .sync-troubleshooting summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) 0;
    cursor: pointer;
    color: var(--text-heading);
    font-size: var(--type-3);
    font-weight: var(--weight-medium);
    list-style: none;
  }
  .sync-troubleshooting summary::-webkit-details-marker {
    display: none;
  }
  .sync-troubleshooting summary:focus-visible {
    border-radius: var(--radius-sm);
    outline: 2px solid var(--focus-ring);
    outline-offset: 2px;
  }
  .sync-troubleshooting summary :global(svg) {
    flex: none;
    color: var(--text-faint);
    transition: transform var(--t-fast) ease;
  }
  .sync-troubleshooting[open] summary :global(svg) {
    transform: rotate(90deg);
  }
  .sync-troubleshooting[open] summary {
    margin-bottom: var(--space-3);
  }
</style>
