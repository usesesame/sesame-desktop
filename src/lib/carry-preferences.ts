import { onPreferencesChanged, readCarriedPreferences } from './preferences'
import { saveDesktopPreferences } from './vault'

export function startCarryingPreferences(save = saveDesktopPreferences): () => void {
  let waiting = false
  let saving = false

  async function flush() {
    if (saving) return
    saving = true
    while (waiting) {
      waiting = false
      await save(readCarriedPreferences()).catch(() => undefined)
    }
    saving = false
  }

  function changed() {
    waiting = true
    queueMicrotask(() => void flush())
  }

  onPreferencesChanged(changed)
  changed()
  return () => onPreferencesChanged(null)
}
