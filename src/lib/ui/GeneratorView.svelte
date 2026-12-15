<script lang="ts">
  import GeneratorOutput from './GeneratorOutput.svelte'
  import GeneratorRange from './GeneratorRange.svelte'
  import Icon from '../Icon.svelte'
  import { generatorLabels, generatorOptionKeys } from '../generator'
  import { useAppStores } from '../stores/app-stores'

  export let onCopy: (value: string, label: string) => void
  export let onUseInLogin: () => void

  const { generator } = useAppStores()
</script>

<section class="generator-view">
  <div class="generator-panel">
    <GeneratorOutput
      kind="password"
      value={$generator.password}
      quantity={`${$generator.length} characters`}
      entropy={$generator.entropy}
      strength={$generator.strength}
      percent={$generator.strengthPercent}
      onGenerate={generator.generate}
      {onCopy}
      {onUseInLogin}
    />
    <section class="generator-settings" aria-label="Password settings">
      <GeneratorRange
        label="Password length"
        value={$generator.length} min={12} max={64}
        decrease="Shorten password" increase="Lengthen password"
        step={generator.changeLength} onChange={generator.setLength}
      />
      <div class="character-setting"><div><strong>Characters</strong><span>Every enabled group appears at least once.</span></div><div class="generator-toggles">{#each generatorOptionKeys as option (option)}<button class:active={$generator.options[option]} aria-pressed={$generator.options[option]} on:click={() => generator.toggleOption(option)}><span class="toggle-check">{#if $generator.options[option]}<Icon name="check" size={12} />{/if}</span>{generatorLabels[option]}</button>{/each}</div></div>

      <button class="ambiguity-toggle" class:active={$generator.avoidAmbiguous} aria-pressed={$generator.avoidAmbiguous} on:click={generator.toggleAmbiguous}><span class="toggle-switch"><span></span></span><span><strong>Avoid similar characters</strong><small>Removes I, l, 1, O, 0, and o.</small></span></button>
    </section>
  </div>
</section>
