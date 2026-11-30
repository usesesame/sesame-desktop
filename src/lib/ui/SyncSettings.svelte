<script lang="ts">
  import type { ServerInspection, ServiceConnectionStatus } from '../types'
  import { syncController } from '../sync'
  import { readSyncOffer } from '../sync-offer'
  import AccountConnectionSetting from './AccountConnectionSetting.svelte'
  import CustomServerSetting from './CustomServerSetting.svelte'
  import SyncPanel from './SyncPanel.svelte'
  import SyncSetupSteps from './SyncSetupSteps.svelte'

  export let serviceConnection: ServiceConnectionStatus = { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }
  export let serviceWorking = false
  export let serviceConnectionAvailable = true
  export let onLinkService: (code: string) => void
  export let onInspectServer: (input: string) => Promise<ServerInspection | null>
  export let onConnectServer: (input: string, code: string, fingerprint: string) => Promise<boolean>
  export let onDisconnectService: () => void
  export let onRefreshService: () => void

  const SETUP_STATES = new Set(['not_enrolled', 'pairing', 'no_vault', 'joining'])

  let offer: boolean | null | undefined = undefined
  let askedFor = ''

  $: settingUp = SETUP_STATES.has($syncController.state)
  $: linked = serviceConnection.connected
  $: linkInSteps = settingUp && !linked
  $: offerFor = settingUp && linked ? serviceConnection.serverAddress || 'sesame-account' : ''
  $: if (offerFor !== askedFor) void askForOffer(offerFor)

  async function askForOffer(target: string) {
    askedFor = target
    offer = undefined
    if (!target) return
    const answer = await readSyncOffer()
    if (askedFor === target) offer = answer
  }
</script>

<div class="settings-groups">
  {#if settingUp}
    <SyncSetupSteps
      connection={serviceConnection}
      {offer}
      state={$syncController.state}
      working={$syncController.working}
      onStart={syncController.openEnable}
      onJoin={syncController.openJoin}
      onCheckAgain={() => void askForOffer(offerFor)}
    >
      <div class="settings-list sync-step-links">
        <AccountConnectionSetting connection={serviceConnection} working={serviceWorking} available={serviceConnectionAvailable} onConnect={onLinkService} onDisconnect={onDisconnectService} onRefresh={onRefreshService} />
        <h4 class="sync-step-option">Your own server</h4>
        <CustomServerSetting connection={serviceConnection} working={serviceWorking} available={serviceConnectionAvailable} onInspect={onInspectServer} onConnect={onConnectServer} onDisconnect={onDisconnectService} onRefresh={onRefreshService} />
      </div>
    </SyncSetupSteps>
  {/if}
  {#if !linkInSteps && !serviceConnection.serverAddress}
    <section class="settings-group" aria-labelledby="settings-group-sync-account">
      <h3 id="settings-group-sync-account">Sesame account</h3>
      <div class="settings-list">
        <AccountConnectionSetting connection={serviceConnection} working={serviceWorking} available={serviceConnectionAvailable} onConnect={onLinkService} onDisconnect={onDisconnectService} onRefresh={onRefreshService} />
      </div>
    </section>
  {/if}
  <SyncPanel />
  {#if !linkInSteps}
    <section class="settings-group" aria-labelledby="settings-group-sync-server">
      <h3 id="settings-group-sync-server">Your own server</h3>
      <div class="settings-list">
        <CustomServerSetting connection={serviceConnection} working={serviceWorking} available={serviceConnectionAvailable} onInspect={onInspectServer} onConnect={onConnectServer} onDisconnect={onDisconnectService} onRefresh={onRefreshService} />
      </div>
    </section>
  {/if}
</div>

<style>
  .sync-step-links {
    padding: 0;
    border-radius: 0;
    background: transparent;
    box-shadow: none;
  }
  .sync-step-option {
    margin: var(--space-3) 0 0;
    color: var(--text-heading);
    font-size: var(--type-3);
    font-weight: var(--weight-bold);
  }
  .sync-step-links :global(article.settings-server-row) {
    padding-top: var(--space-1);
  }
  @media (max-width: 760px) {
    .sync-step-links :global(.settings-service-connect) {
      width: 100%;
      margin-left: 0;
    }
  }
</style>
