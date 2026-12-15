<script lang="ts">
  import { vaultText } from '../vault-text'
  import { groupedFingerprint, pairingInputHasCode } from '../server-pairing'
  import type { ServerInspection, ServiceConnectionStatus } from '../types'

  export let connection: ServiceConnectionStatus
  export let working = false
  export let available = true
  export let onInspect: (input: string) => Promise<ServerInspection | null>
  export let onConnect: (input: string, code: string, fingerprint: string) => Promise<boolean>
  export let onDisconnect: () => void
  export let onRefresh: () => void

  let input = ''
  let code = ''
  let inspection: ServerInspection | null = null

  $: custom = Boolean(connection.serverAddress)
  $: accountLinked = connection.connected && !custom
  $: needsCode = !pairingInputHasCode(input)
  $: if (!needsCode && code) code = ''
  $: canCheck = input.trim().length > 0 && (!needsCode || code.trim().length > 0) && !working

  const problems: Partial<Record<ServiceConnectionStatus['state'], string>> = {
    serverKeyChanged: 'This server key changed from the pinned one, so nothing was sent. Disconnect and pair again only if expected.',
    serverClockDiffers: "This computer's clock and the server's clock differ. Fix the time on both and retry.",
    serverIncompatible: 'This server and Sesame version cannot work together. Update the older one.',
    offline: 'Sesame could not reach the server.',
    rateLimited: 'Status checks are temporarily limited. Wait a moment, then try again.',
    serviceUnavailable: 'The server is temporarily unavailable. Try again later.',
    needsAttention: 'The server answered unexpectedly. Retry, or disconnect and pair again.',
  }
  $: problem = problems[connection.state]

  $: endedNote = connection.state === 'expired'
    ? 'The link between this desktop and the server expired. Pair again with a new code.'
    : connection.state === 'revoked'
      ? 'This desktop was removed on the server. Pair again with a new code.'
      : ''

  async function check() {
    if (!canCheck) return
    inspection = await onInspect(input.trim())
  }

  async function pair() {
    if (!inspection || working) return
    const paired = await onConnect(input.trim(), needsCode ? code.trim() : '', inspection.fingerprint)
    if (paired) reset()
  }

  function reset() {
    inspection = null
    input = ''
    code = ''
  }
</script>

<article class="settings-server-row">
  {#if !available}
    <div class="setting-copy">
      <p>Pairing with your own server is available in the installed desktop app.</p>
    </div>
  {:else if custom}
    <div class="setting-copy">
      <strong>{connection.serverName || 'Paired server'}</strong>
      <p>Linked to <span class="server-address">{connection.serverAddress}</span> as <bdi>{vaultText(connection.deviceName) || 'this desktop'}</bdi>.</p>
      {#if problem}<p class="server-problem">{problem}</p>{/if}
      {#if connection.serverFingerprint}
        <dl class="server-facts">
          <dt>Fingerprint you confirmed</dt>
          <dd class="server-fingerprint">{groupedFingerprint(connection.serverFingerprint)}</dd>
        </dl>
      {/if}
    </div>
    <div class="settings-service-actions">
      {#if connection.state !== 'connected'}
        <button type="button" class="secondary-button settings-manage" on:click={onRefresh} disabled={working}>Retry</button>
      {/if}
      <button type="button" class="text-button" on:click={onDisconnect} disabled={working}>{connection.state === 'connected' ? 'Disconnect' : 'Remove link'}</button>
    </div>
  {:else if accountLinked}
    <div class="setting-copy">
      <p>This desktop is linked to a Sesame account. Disconnect it before pairing with a server you run.</p>
    </div>
  {:else if inspection}
    <div class="setting-copy server-confirm">
      <strong>Check this server before you pair</strong>
      <dl class="server-facts">
        <dt>Address</dt>
        <dd class="server-address">{inspection.address}</dd>
        {#if inspection.name}
          <dt>Name</dt>
          <dd>{inspection.name}</dd>
        {/if}
        <dt>Fingerprint</dt>
        <dd class="server-fingerprint">{groupedFingerprint(inspection.fingerprint)}</dd>
      </dl>
      {#if inspection.fingerprintInLink}
        <p>The fingerprint matches your pairing link.</p>
      {:else}
        <p class="server-problem">Your link had no fingerprint. Verify this fingerprint against your server before continuing.</p>
      {/if}
      {#if inspection.plainHttp}
        <p>This address uses plain http on this computer.</p>
      {/if}
      <p>Pairing sends only the one-time code and device name, not your vault. Pair only with a server you trust.</p>
      <div class="settings-service-actions">
        <button type="button" class="primary-button settings-manage" on:click={pair} disabled={working}>{working ? 'Pairing…' : 'Pair with this server'}</button>
        <button type="button" class="text-button" on:click={reset} disabled={working}>Cancel</button>
      </div>
    </div>
  {:else}
    <form class="setting-copy server-form" on:submit|preventDefault={check}>
      <p>Paste a pairing link or enter your server address and one-time code. Sesame checks the server details before pairing.</p>
      {#if endedNote}<p class="server-problem">{endedNote}</p>{/if}
      <label for="own-server-input">Pairing link or server address</label>
      <input
        id="own-server-input"
        name="own-server-input"
        bind:value={input}
        placeholder="https://sesame.example.com"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        disabled={working}
      />
      {#if input.trim() && needsCode}
        <label for="own-server-code">One-time pairing code</label>
        <input
          id="own-server-code"
          name="own-server-code"
          bind:value={code}
          autocomplete="off"
          spellcheck="false"
          disabled={working}
        />
      {/if}
      <div class="settings-service-actions">
        <button type="submit" class="secondary-button settings-manage" disabled={!canCheck}>{working ? 'Checking…' : 'Check server'}</button>
      </div>
    </form>
  {/if}
</article>
