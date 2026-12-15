<script lang="ts">
  import Icon from '../Icon.svelte'

  export let kind: 'password' | 'passphrase'
  export let value: string
  export let quantity: string
  export let entropy: number
  export let strength: string
  export let percent: number
  export let onGenerate: () => void
  export let onCopy: (value: string, label: string) => void
  export let onUseInLogin: () => void

  let announcement = ''
  $: if (value) {
    const ready = `Your new ${kind} is ready.`
    announcement = announcement === ready ? `Generated a new ${kind}.` : ready
  } else {
    announcement = ''
  }
</script>

<section class="password-output" aria-label={`Generated ${kind}`}>
  <div class="output-heading">
    <span>{value ? `Generated ${kind}` : kind === 'password' ? 'Password' : 'Passphrase'}</span>
    {#if value}<span class="strength-label" class:weak={strength === 'Weak'} class:fair={strength === 'Fair'}>{strength}</span>{/if}
  </div>
  <span class="sr-only" role="status" aria-live="polite" aria-atomic="true">{announcement}</span>
  <div class="output-value">
    <code class:placeholder={!value}>{value || `Your ${kind} will appear here`}</code>
    {#if value}
      <button type="button" class="icon-button" aria-label={`Copy generated ${kind}`} title={`Copy generated ${kind}`} on:click={() => onCopy(value, kind === 'password' ? 'New password' : 'New passphrase')}>
        <Icon name="copy" />
      </button>
    {/if}
  </div>
  <div class="strength-track" aria-hidden="true">
    <span class:weak={strength === 'Weak'} class:fair={strength === 'Fair'} style:transform={`scaleX(${percent / 100})`}></span>
  </div>
  <div class="output-meta"><span>{quantity}</span><span>About {entropy} bits</span></div>
  <div class="generator-footer">
    <button type="button" class="primary-button" on:click={onGenerate}>
      <Icon name="refresh" size={16} />{value ? 'Generate again' : `Generate ${kind}`}
    </button>
    {#if value}<button type="button" class="secondary-button" on:click={onUseInLogin}>Use in a login</button>{/if}
  </div>
</section>
