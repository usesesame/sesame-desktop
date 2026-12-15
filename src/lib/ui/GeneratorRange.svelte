<script lang="ts">
  export let value: number
  export let min: number
  export let max: number
  export let label: string
  export let decrease: string
  export let increase: string
  export let step: (delta: number) => void
  export let onChange: (value: number) => void
</script>

<div class="length-setting">
  <strong>{label}</strong>
  <div class="length-stepper">
    <button type="button" aria-label={decrease} disabled={value <= min} on:click={() => step(-1)}>&minus;</button>
    <output>{value}</output>
    <button type="button" aria-label={increase} disabled={value >= max} on:click={() => step(1)}>+</button>
  </div>
</div>
<input class="length-range" aria-label={label} type="range" {min} {max} {value}
  style:--progress={`${100 * (value - min) / (max - min)}%`}
  on:input={(event) => onChange(Number(event.currentTarget.value))} />
<div class="range-ends" aria-hidden="true"><span>{min}</span><span>{max}</span></div>
