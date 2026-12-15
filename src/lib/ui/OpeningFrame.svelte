<script lang="ts">
  import OpeningScene from './OpeningScene.svelte'

  export let animate: boolean
</script>

<main class="opening-frame">
  <div class="opening-panel">
    <div class="illustration"><OpeningScene {animate} /></div>
    <slot />
  </div>
</main>

<style>
  .opening-frame {
    position: fixed;
    inset: 36px 0 0;
    display: flex;
    overflow: auto;
    padding: var(--space-5);
    --text-heading: var(--vault-ink);
    --text-muted: var(--vault-muted);
    --text: var(--vault-ink);
    --text-2: var(--vault-muted);
    --field-bg: var(--vault-control);
    --field-bg-focus: var(--vault-control);
    color: var(--vault-ink);
    background: var(--vault-backdrop);
  }
  .opening-panel {
    display: grid;
    grid-template-columns: minmax(0, .9fr) minmax(0, 1fr);
    gap: var(--space-7);
    align-items: center;
    width: min(100%, 56rem);
    min-height: min(28rem, calc(100dvh - 36px - 2 * var(--space-5)));
    flex: none;
    margin: auto;
    padding: var(--space-7);
    background: var(--vault-panel);
    border-radius: var(--radius-2xl);
    box-shadow: var(--shadow-btn);
  }
  .illustration { width: 100%; max-width: 23rem; justify-self: center; }
  .opening-panel :global(.primary-button.full) {
    color: var(--gold-mark-text);
    background: var(--gold);
    font-size: var(--type-3);
    box-shadow: none;
  }
  .opening-panel :global(.primary-button.full:not(:disabled):hover) { filter: brightness(.96); }
  @media (max-width: 48rem) {
    .opening-frame { padding: var(--space-3); }
    .opening-panel {
      max-width: 29rem;
      min-height: 0;
      grid-template-columns: minmax(0, 1fr);
      gap: var(--space-5);
      padding: var(--space-5);
    }
    .illustration { max-width: min(13rem, 24vh); }
  }
  @media (max-width: 48rem) and (max-height: 42rem) {
    .illustration { display: none; }
    .opening-panel { padding: var(--space-4); }
  }
</style>
