<script lang="ts">
  import { slidingSelection } from './sliding-selection'
  import Icon from '../Icon.svelte'
  import { SHORTCUTS } from '../shortcuts'
  import { platformCapabilities } from '../platform'
  import type { Theme } from '../types'

  export let theme: Theme = 'auto'
  export let onSetTheme: (value: Theme) => void
  export let siteIconsEnabled = false
  export let siteIconsWorking = false
  export let onSetSiteIconsEnabled: (enabled: boolean) => void
  export let websiteIconCacheWorking = false
  export let websiteIconCacheEntryCount = 0
  export let websiteIconCacheIconCount = 0
  export let websiteIconCacheSizeBytes = 0
  export let onClearWebsiteIconCache: () => void
  export let keepInTray = true
  export let trayWorking = false
  export let onToggleTray: () => void
  export let autostartEnabled = false
  export let autostartWorking = false
  export let onToggleAutostart: () => void
  export let quickAccessShortcut = 'Ctrl+Alt+S'
  export let quickAccessShortcutWorking = false
  export let onUpdateQuickAccessShortcut: (accelerator: string) => void

  const themes = [
    { value: 'light', label: 'Light', icon: 'sun' },
    { value: 'auto', label: 'System', icon: 'monitor' },
    { value: 'dark', label: 'Dark', icon: 'moon' },
  ] as const
  const themeButtons: HTMLButtonElement[] = []

  function navigateThemes(event: KeyboardEvent, index: number) {
    if (event.defaultPrevented || event.isComposing || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return
    let next: number
    switch (event.key) {
      case 'ArrowLeft': next = (index + themes.length - 1) % themes.length; break
      case 'ArrowRight': next = (index + 1) % themes.length; break
      case 'Home': next = 0; break
      case 'End': next = themes.length - 1; break
      default: return
    }
    event.preventDefault()
    themeButtons[next].focus()
    onSetTheme(themes[next].value)
  }

  let recordingShortcut = false

  function formatAccelerator(value: string): string {
    return value.split('+').join(' + ')
  }

  function startRecordingShortcut() {
    recordingShortcut = true
  }

  function cancelRecordingShortcut() {
    recordingShortcut = false
  }

  const NAMED_CODE_TOKENS: Record<string, string> = {
    Space: 'Space', Tab: 'Tab', Enter: 'Return', Backspace: 'Backspace', Delete: 'Delete',
    Minus: '-', Equal: '=', Comma: ',', Period: '.', Slash: '/', Semicolon: ';', Quote: "'",
    BracketLeft: '[', BracketRight: ']', Backslash: '\\', Backquote: '`',
  }

  function tokenForCode(code: string): string | null {
    if (code.startsWith('Key')) return code.slice(3)
    if (code.startsWith('Digit')) return code.slice(5)
    if (code.startsWith('Numpad')) return `Num${code.slice(6)}`
    if (code.startsWith('Arrow')) return code
    if (/^F\d{1,2}$/.test(code)) return code
    return NAMED_CODE_TOKENS[code] ?? null
  }

  // Meta is left out: its token name in the shortcut crate is not confirmed.
  function handleShortcutKeydown(event: KeyboardEvent) {
    if (!recordingShortcut) return
    event.preventDefault()
    if (event.key === 'Escape') {
      cancelRecordingShortcut()
      return
    }
    if (event.key === 'Control' || event.key === 'Alt' || event.key === 'Shift' || event.key === 'Meta') return
    const token = tokenForCode(event.code)
    if (!token) return
    const modifiers: string[] = []
    if (event.ctrlKey) modifiers.push('Ctrl')
    if (event.altKey) modifiers.push('Alt')
    if (event.shiftKey) modifiers.push('Shift')
    if (modifiers.length === 0) return
    recordingShortcut = false
    onUpdateQuickAccessShortcut([...modifiers, token].join('+'))
  }

  function formatBytes(bytes: number) {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${Math.max(0.1, bytes / 1024).toFixed(1)} KB`
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  }

  $: websiteIconCacheLabel = websiteIconCacheEntryCount === 0
    ? 'The cache is empty.'
    : `${websiteIconCacheIconCount} ${websiteIconCacheIconCount === 1 ? 'icon' : 'icons'} cached (${formatBytes(websiteIconCacheSizeBytes)}).`
</script>

<svelte:window on:keydown|capture={handleShortcutKeydown} />

<div class="settings-groups">
  <section class="settings-group" aria-labelledby="settings-group-general-appearance">
    <h3 id="settings-group-general-appearance">Appearance</h3>
    <div class="settings-list">
      <article>
        <div class="setting-copy"><strong>Theme</strong><p>System follows your device's appearance.</p></div>
        <div class="theme-toggle" role="group" aria-label="Theme" use:slidingSelection>
          {#each themes as choice, index (choice.value)}
            <button type="button" bind:this={themeButtons[index]} class:active={theme === choice.value}
              aria-pressed={theme === choice.value} on:click={() => onSetTheme(choice.value)}
              on:keydown={(event) => navigateThemes(event, index)}>
              <Icon name={choice.icon} size={18} strokeWidth={2} /><span>{choice.label}</span>
            </button>
          {/each}
        </div>
      </article>
      <article>
        <div class="setting-copy"><strong>Website icons</strong><p>Sesame fetches each site's icon once and keeps it for 30 days, so each saved site sees one request. {websiteIconCacheLabel}</p></div>
        <div class="website-icon-actions"><button type="button" class="text-button" disabled={websiteIconCacheWorking || websiteIconCacheEntryCount === 0} on:click={onClearWebsiteIconCache}>Clear cache</button><button type="button" class="switch" class:active={siteIconsEnabled} role="switch" aria-checked={siteIconsEnabled} aria-label="Website icons" disabled={siteIconsWorking} on:click={() => onSetSiteIconsEnabled(!siteIconsEnabled)}><span></span></button></div>
      </article>
    </div>
  </section>
  <section class="settings-group" aria-labelledby="settings-group-general-app">
    <h3 id="settings-group-general-app">This app</h3>
    <div class="settings-list">
      <article>
        <div class="setting-copy"><strong>Keep Sesame in the tray</strong><p>Closing the window keeps it running. Turn off to quit on close.</p></div>
        <button type="button" class="switch" class:active={keepInTray} role="switch" aria-checked={keepInTray} aria-label="Keep Sesame in the tray" disabled={trayWorking} on:click={onToggleTray}><span></span></button>
      </article>
      <article>
        <div class="setting-copy"><strong>Start at sign-in</strong><p>Opens in the tray when you sign in. The vault stays locked until you unlock it.</p></div>
        <button type="button" class="switch" class:active={autostartEnabled} role="switch" aria-checked={autostartEnabled} aria-label="Start at sign-in" disabled={autostartWorking} on:click={onToggleAutostart}><span></span></button>
      </article>
    </div>
  </section>
  <section class="settings-group" aria-labelledby="settings-group-general-shortcuts">
    <h3 id="settings-group-general-shortcuts">Shortcuts</h3>
    <div class="settings-list">
      {#if $platformCapabilities.quickAccessShortcut}
      <article>
        <div class="setting-copy"><strong>Quick access shortcut</strong><p>Opens the quick access popup from anywhere, even while Sesame is in the tray.</p></div>
        <button type="button" class="text-button" disabled={quickAccessShortcutWorking} on:click={recordingShortcut ? cancelRecordingShortcut : startRecordingShortcut}>
          {recordingShortcut ? 'Press keys (Esc cancels)' : formatAccelerator(quickAccessShortcut)}
        </button>
      </article>
      {/if}
      <article>
        <div class="setting-copy">
          <strong>Keyboard shortcuts</strong>
          <dl class="shortcut-list">
            {#each SHORTCUTS as shortcut (shortcut.keys)}
              <div><dt>{shortcut.label}</dt><dd>{#each shortcut.keys.split(' ') as key (key)}<kbd>{key}</kbd>{/each}</dd></div>
            {/each}
          </dl>
        </div>
      </article>
    </div>
  </section>
</div>
