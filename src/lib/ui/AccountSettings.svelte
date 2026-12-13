<script lang="ts">
  import type { ServerInspection, ServiceAccount, ServiceConnectionStatus } from '../types'
  import { describePlan } from '../account-plan-text'
  import Icon from '../Icon.svelte'
  import AccountConnectionSetting from './AccountConnectionSetting.svelte'
  import CustomServerSetting from './CustomServerSetting.svelte'

  export let serviceConnection: ServiceConnectionStatus = { state: 'disconnected', connected: false, online: false, syncAvailable: false, browserHelperAvailable: false }
  export let serviceWorking = false
  export let serviceConnectionAvailable = true
  export let onLinkService: (code: string) => void
  export let onInspectServer: (input: string) => Promise<ServerInspection | null>
  export let onConnectServer: (input: string, code: string, fingerprint: string) => Promise<boolean>
  export let onDisconnectService: () => void
  export let onRefreshService: () => void
  export let serviceAccount: ServiceAccount | null = null
  export let onOpenAccountPage: (page: 'account' | 'billing') => void = () => {}

  $: plan = serviceConnection.connected && !serviceConnection.serverAddress && serviceAccount ? describePlan(serviceAccount) : null
</script>

<div class="settings-groups">
  {#if !serviceConnection.serverAddress}
    <section class="settings-group" aria-labelledby="settings-group-account-sesame">
      <h3 id="settings-group-account-sesame">Sesame account</h3>
      <div class="settings-list">
        <AccountConnectionSetting accountName={serviceAccount?.username ?? serviceAccount?.email ?? null} connection={serviceConnection} working={serviceWorking} available={serviceConnectionAvailable} onConnect={onLinkService} onDisconnect={onDisconnectService} onRefresh={onRefreshService} />
      </div>
    </section>
  {/if}
  {#if plan}
    <section class="settings-group" aria-labelledby="settings-group-account-plan">
      <h3 id="settings-group-account-plan">Plan</h3>
      <div class="settings-list">
        <article>
          <div class="setting-copy"><strong class="plan-title">{plan.title}{#if plan.paymentDue}<span class="status-pill warning">Payment due</span>{/if}</strong>{#if plan.detail}<p>{plan.detail}</p>{/if}</div>
          {#if plan.action}
            {@const action = plan.action}
            <button type="button" class={action.primary ? 'primary-button' : 'secondary-button settings-manage'} on:click={() => onOpenAccountPage(action.page)}>{action.label} <Icon name="external" size={14} /></button>
          {/if}
        </article>
      </div>
    </section>
  {/if}
  <section class="settings-group" aria-labelledby="settings-group-account-server">
    <h3 id="settings-group-account-server">Your own server</h3>
    <div class="settings-list">
      <CustomServerSetting connection={serviceConnection} working={serviceWorking} available={serviceConnectionAvailable} onInspect={onInspectServer} onConnect={onConnectServer} onDisconnect={onDisconnectService} onRefresh={onRefreshService} />
    </div>
  </section>
</div>

<style>
  .plan-title { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); }
  .plan-title :global(.status-pill) { margin-left: 0; }
</style>
