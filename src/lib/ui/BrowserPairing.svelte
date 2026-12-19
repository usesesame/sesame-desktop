<script lang="ts">
  import { onDestroy } from 'svelte'
  import { manageBrowserPairing } from '../vault'
  import { messageFor } from '../controllers/feedback-controller'

  let waiting = ''
  let destroyed = false
  let removing = false
  let working = false
  let notice = ''
  let expiryTimer: ReturnType<typeof setTimeout> | undefined
  let checkTimer: ReturnType<typeof setTimeout> | undefined

  function stopWaiting() {
    clearTimeout(expiryTimer)
    clearTimeout(checkTimer)
    waiting = ''
  }

  function observe(token: string) {
    checkTimer = setTimeout(async () => {
      const current = await manageBrowserPairing('status').catch(() => token)
      if (destroyed || waiting !== token) return
      if (current !== token) {
        stopWaiting()
        notice = 'Check the extension to finish pairing or start again here.'
      } else {
        observe(token)
      }
    }, 1000)
  }

  async function change(action: 'start' | 'cancel' | 'forget') {
    if (working) return
    notice = ''
    working = true
    try {
      const cancel = await manageBrowserPairing(action === 'cancel' ? waiting : action)
      if (destroyed) {
        if (cancel) await manageBrowserPairing(cancel)
        return
      }
      stopWaiting()
      waiting = cancel
      removing = false
      if (waiting) {
        expiryTimer = setTimeout(() => {
          stopWaiting()
          notice = 'Pairing expired. Choose Pair browser to start again.'
        }, 120_000)
        observe(waiting)
      }
      if (action === 'forget') notice = 'All browsers have been disconnected.'
    } catch (error) {
      notice = messageFor(error)
    } finally {
      working = false
    }
  }

  onDestroy(() => {
    destroyed = true
    if (waiting) void manageBrowserPairing(waiting).catch(() => {})
    stopWaiting()
  })
</script>

<section class="settings-group" aria-labelledby="browser-pairing-title">
  <h3 id="browser-pairing-title">Browser pairing</h3>
  <div class="settings-list">
    <article class="settings-browser-row">
      <div class="setting-copy" aria-live="polite">
        <strong>{removing ? 'Disconnect every browser?' : 'Connect an extension'}</strong>
        {#if removing}
          <p>Each browser profile will need to pair again before it can fill or save.</p>
        {:else if waiting}
          <p>Within two minutes, open the Sesame extension options and choose Pair with desktop. Compare the codes in both windows before you approve.</p>
        {:else if !notice}
          <p>Pair each browser profile once. Unlock this vault before using the extension.</p>
        {/if}
        {#if notice}<p>{notice}</p>{/if}
      </div>
      <div class="browser-setting-actions">
        {#if removing}
          <button type="button" class="secondary-button" disabled={working} on:click={() => change('forget')}>Disconnect all</button>
          <button type="button" class="text-button" disabled={working} on:click={() => removing = false}>Cancel</button>
        {:else if waiting}
          <button type="button" class="secondary-button" disabled={working} on:click={() => change('cancel')}>Close pairing</button>
        {:else}
          <button type="button" class="secondary-button" disabled={working} on:click={() => change('start')}>Pair browser</button>
          <button type="button" class="text-button" disabled={working} on:click={() => removing = true}>Disconnect all</button>
        {/if}
      </div>
    </article>
  </div>
</section>
