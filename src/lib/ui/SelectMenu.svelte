<script module lang="ts">
  let menuCount = 0
</script>

<script lang="ts">
  import { tick } from 'svelte'
  import Icon from '../Icon.svelte'
  import { handleMenuItemKeydown, handleMenuTriggerKeydown, menuItemsIn } from '../menu-keys'
  import { placeMenu } from '../place-menu'
  import { holdsApprovals } from '../controllers/approval-gate'
  import { vaultText } from '../vault-text'
  export let value: string
  export let options: Array<{ value: string; label: string }>
  export let onChange: (value: string) => void
  export let label: string
  export let id: string | undefined = undefined
  export let disabled = false
  export let describeValue = false
  export let triggerClass = ''

  const listId = `select-menu-${++menuCount}`
  let open = false
  let container: HTMLElement
  let trigger: HTMLButtonElement

  $: selectedLabel = options.find((option) => option.value === value)?.label ?? ''

  $: if (disabled && open) close(false)

  async function openWithFocus() {
    if (disabled) return
    open = true
    await tick()
    if (!open) return
    const buttons = menuItemsIn(container)
    const selected = buttons.find((button) => button.getAttribute('aria-selected') === 'true')
    const target = selected ?? buttons[0]
    target?.focus()
  }

  function close(returnFocus: boolean) {
    open = false
    if (returnFocus) trigger?.focus()
  }

  function choose(next: string) {
    onChange(next)
    close(true)
  }

  function handleTriggerKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && open) {
      event.preventDefault()
      event.stopPropagation()
      close(true)
      return
    }
    handleMenuTriggerKeydown(event, openWithFocus)
  }
</script>

<div class="sort-control" bind:this={container}>
  <button
    bind:this={trigger}
    {id}
    type="button"
    class="sort-select-trigger {triggerClass}"
    aria-haspopup="listbox"
    aria-expanded={open}
    aria-controls={open ? listId : undefined}
    aria-describedby={describeValue ? `${listId}-value` : undefined}
    aria-label={!describeValue && selectedLabel ? `${label}: ${vaultText(selectedLabel)}` : label}
    {disabled}
    on:click={() => open ? close(false) : openWithFocus()}
    on:keydown={handleTriggerKeydown}
  >
    <span id={`${listId}-value`}><bdi>{vaultText(selectedLabel)}</bdi></span>
    <svg class="menu-chevron" viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 4.5 6 8l3.5-3.5" /></svg>
  </button>
  {#if open}
    <div use:holdsApprovals use:placeMenu={() => close(false)} class="choice-menu sort-menu" id={listId} role="listbox" aria-label={label}>
      {#each options as option (option.value)}
        <button
          type="button"
          role="option"
          aria-selected={option.value === value}
          tabindex="-1"
          on:click={() => choose(option.value)}
          on:keydown={(event) => handleMenuItemKeydown(event, container, close)}
        >
          <bdi>{vaultText(option.label)}</bdi>
          <span class="menu-check"><Icon name="check" size={16} /></span>
        </button>
      {/each}
    </div>
  {/if}
</div>
