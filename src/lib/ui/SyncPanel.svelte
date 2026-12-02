<script lang="ts">
  import { vaultText } from '../vault-text'
  import { onMount } from 'svelte'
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
    pairing: 'This device is waiting to join your synced vault',
    joining: 'Joining is paused and you can finish it here',
    approved: 'Sync is active and your vault is encrypted before it reaches the server',
    removed: 'This device was removed from your synced vault',
    older_keys: 'This device made its Sync keys with an older Sesame, and this version cannot use them',
    mismatch: 'The Sync records saved on this device do not match its keys',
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
  let leaving = false
  let leavePassword = ''
  let forgetting = false
  let forgetPassword = ''
  let resetting = false
  let resetPassword = ''
  let showBackups = false

  $: coordinatorNote = describeCoordinatorState($syncPanel.coordinator)
  $: stopped = $syncPanel.state === 'approved' && $syncPanel.coordinator.phase === 'halted'
  const FORGET_REASONS: Record<string, string> = {
    removed: 'This device was removed from the vault.',
    mismatch: 'Sesame cannot trust the Sync records saved on this device.',
    older_keys: 'Use this when another device has already set Sync up again. This device then joins it with a code and nothing is deleted on the server.',
    joining: 'This device stops joining. Before you join again with a new code, remove this device on a device that already syncs, if it is listed there.',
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
    if (skipped) return 'Sesame could not check what your other devices last saw, so it could not rule out an old copy of this vault. It checks again on the next sync.'
    if (confirmedAt === 0) return 'No other device has confirmed this vault yet.'
    return `Another device last confirmed this vault on ${new Date(confirmedAt * 1000).toLocaleString()}.`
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
    removalPassword = ''
    removing = ''
    kitSaved = false
  }

  async function confirmRotation() {
    await syncPanel.rotateVaultKey(rotationPassword)
    rotationPassword = ''
    rotating = false
    kitSaved = false
  }

  async function confirmKey() {
    await syncPanel.takeNewKey(keyPassword)
    keyPassword = ''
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
          {#if $syncPanel.state === 'approved'}
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || $syncPanel.needsNewKey} on:click={syncPanel.syncNow}>
              {$syncPanel.working ? 'Syncing…' : 'Sync now'}
            </button>
            <button type="button" class="secondary-button settings-manage" disabled={$syncPanel.working || $syncPanel.needsNewKey} on:click={syncPanel.openPairing}>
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
      {#if resetting && $syncPanel.state === 'older_keys'}
        <div class="sync-own-code">
          <strong>Set Sync up again</strong>
          <p>This deletes the synced copy of your vault on the server and forgets the old Sync keys on this device. Your local vault stays here. Afterwards, set Sync up on this device. On each other device, choose Turn Sync off here and then add it again with a code. If another device has already set Sync up again, cancel this and choose Turn Sync off here instead.</p>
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
          <p>Use this when joining cannot finish. This device forgets its Sync keys and your local vault stays here.</p>
        </div>
        <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => (forgetting = true)}>
          Stop joining
        </button>
      </article>
    {/if}
    {#if forgetting && forgetReason}
      <div class="sync-own-code">
        <strong>{$syncPanel.state === 'joining' ? 'Stop joining on this device' : 'Turn Sync off on this device'}</strong>
        <p>{forgetReason} Enter your master password to forget its Sync keys here. Your local vault stays here.</p>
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
        <p>
          A device was removed and the vault key changed. This device needs the new key before it can
          sync again. Enter your master password to continue and get a new recovery kit.
        </p>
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
        <p>Save this kit now, because your vault key changed and your previous kit no longer works.</p>
        <code>{$syncPanel.removalRecoveryKit}</code>
        <button type="button" class="text-button" on:click={syncPanel.dismissRecoveryKit}>
          I have written it down
        </button>
      </div>
    {/if}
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
          <p>Sesame saves a copy of this vault on this device before Sync replaces it and before you restore a copy. It keeps up to 12 copies and removes the oldest first.</p>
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
                  <p>
                    It opens with the master password and recovery kit this device had before joining.
                    Sesame cannot restore it over the synced vault. It keeps the newest three copies from before joining and removes older ones.
                  </p>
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
    <article>
      <div class="setting-copy">
        <strong>Not independently reviewed</strong>
        <p>Sync has not had an independent security review. Keep backups while you try it.</p>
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
            <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => (removing = device.deviceId)}>
              Remove
            </button>
          {/if}
        </article>
      {/each}
      {#if removing}
        <div class="sync-own-code">
          <strong>Remove this device</strong>
          {#if !$syncPanel.preparedRecoveryKit}
            <p>
              Sesame will change your vault key and give the new one to the devices
              that are staying, so the removed device cannot read future changes.
              Your current recovery kit stops working when the key changes, so Sesame shows the new
              kit first. Enter your master password to see it.
            </p>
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

  <section class="settings-group" aria-labelledby="settings-group-sync-key">
    <h3 id="settings-group-sync-key">Vault key</h3>
    <div class="settings-list">
      {#if thisDevice && !thisDevice.newerKey}
        <article>
          <div class="setting-copy">
            <strong>This device's key</strong>
            <p>
              This device still uses the older key exchange. Upgrading replaces the key that other devices
              use to send it the vault key, and it needs a Sync server that has been updated.
            </p>
          </div>
          <button type="button" class="text-button" disabled={$syncPanel.working} on:click={syncPanel.upgradeDeviceKey}>
            Upgrade this device's key
          </button>
        </article>
      {/if}
      {#if allNewer && !rotating && !leaving}
        <article>
          <div class="setting-copy">
            <strong>Change the vault key</strong>
            <p>Every device has the newer key, so the vault key can be changed.</p>
          </div>
          <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => (rotating = true)}>
            Change the vault key
          </button>
        </article>
      {/if}
      {#if rotating}
        <div class="sync-own-code">
          <strong>Change the vault key</strong>
          {#if !$syncPanel.preparedRecoveryKit}
            <p>
              Every device now has the newer key. Changing the vault key means new changes are written
              under a key that was only sent with the newer key exchange. It does not protect anything
              written before the change, because someone who recorded the earlier transfer and the
              earlier data can still read both. Your current recovery kit stops working when the key
              changes, so Sesame shows the new kit first. Enter your master password to see it.
            </p>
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
            <p>This device leaves the vault and the vault key changes for the devices that stay. Your local vault stays here.</p>
          </div>
          <button type="button" class="text-button" disabled={$syncPanel.working} on:click={() => (leaving = true)}>
            Turn Sync off
          </button>
        </article>
      {:else}
        <div class="sync-own-code">
          <strong>Turn Sync off on this device</strong>
          <p>
            This device leaves the vault and the vault key changes for the devices that stay. Your local
            vault stays here. Enter your master password to confirm.
          </p>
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
    </div>
  </section>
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
</style>
