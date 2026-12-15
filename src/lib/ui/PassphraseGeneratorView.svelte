<script lang="ts">
  import GeneratorOutput from './GeneratorOutput.svelte'
  import GeneratorRange from './GeneratorRange.svelte'
  import { useAppStores } from '../stores/app-stores'

  export let onCopy: (value: string, label: string) => void
  export let onUseInLogin: () => void

  const { passphrase } = useAppStores()

  const separators: { value: string; label: string }[] = [
    { value: '-', label: 'Hyphen' },
    { value: '_', label: 'Underscore' },
    { value: '.', label: 'Period' },
    { value: ' ', label: 'Space' },
  ]
</script>

<section class="passphrase-view">
  <div class="generator-panel">
    <GeneratorOutput
      kind="passphrase"
      value={$passphrase.passphrase}
      quantity={`${$passphrase.wordCount} words`}
      entropy={$passphrase.entropy}
      strength={$passphrase.strength}
      percent={$passphrase.strengthPercent}
      onGenerate={passphrase.generate}
      {onCopy}
      {onUseInLogin}
    />
    <section class="generator-settings" aria-label="Passphrase settings">
      <GeneratorRange
        label="Word count"
        value={$passphrase.wordCount} min={4} max={12}
        decrease="Fewer words" increase="More words"
        step={passphrase.changeWordCount} onChange={passphrase.setWordCount}
      />
      <div class="character-setting"><div><strong>Separator</strong><span>Choose what goes between words.</span></div><div class="generator-toggles">{#each separators as item (item.value)}<button type="button" class:active={$passphrase.separator === item.value} aria-pressed={$passphrase.separator === item.value} on:click={() => passphrase.setSeparator(item.value)}><span class="separator-sample" aria-hidden="true">{item.value === ' ' ? '␣' : item.value}</span>{item.label}</button>{/each}</div></div>

      <button type="button" class="setting-toggle" class:active={$passphrase.capitalize} aria-pressed={$passphrase.capitalize} on:click={passphrase.toggleCapitalize}><span class="toggle-switch"><span></span></span><span><strong>Capitalize each word</strong></span></button>
      <button type="button" class="setting-toggle" class:active={$passphrase.includeNumber} aria-pressed={$passphrase.includeNumber} on:click={passphrase.toggleIncludeNumber}><span class="toggle-switch"><span></span></span><span><strong>Include a number</strong><small>Appends one digit to a random word.</small></span></button>
    </section>
  </div>
</section>
