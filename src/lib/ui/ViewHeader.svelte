<script lang="ts">
  export let title: string
  export let description = ''
</script>

<header class="view-header">
  <div>
    <h2>{title}</h2>
    {#if description}<p>{description}</p>{/if}
  </div>
  <slot name="aside" />
</header>
